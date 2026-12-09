//! A pending entry is the per-review latch. A general PUT can carry one captured decision;
//! only its matching, validated success can issue the POST. Recovery never replays a write.
use super::{
    Cmd, Completion, Feedback, Key, Model, Reply, Review, Stamp, complete, editor, permit, reads,
    render, summary,
};
use crate::{
    api_request::{self, Body},
    request_failure::RequestFailure,
};
use dogsled_contract::{
    endpoints::{
        ApproveReview, HostPath, PutReviewAnnotations, PutReviewGeneral, RequestReviewChanges,
        UploadHostAttachment,
    },
    reviews::{
        Annotation, AnnotationsBody, ApproveBody, Attachment, Decision as Recorded, GeneralBody,
    },
};
use std::collections::VecDeque;

pub(super) enum Decision {
    Approve(Option<String>),
    Changes,
}
enum Operation {
    Annotations {
        sent: Vec<Annotation>,
        editor: Option<u64>,
    },
    General {
        text: String,
        then: Option<Decision>,
    },
    Post(Decision),
    Upload {
        editor: u64,
        remaining: VecDeque<Vec<u8>>,
    },
}
pub(super) struct Pending {
    stamp: Stamp,
    generation: u64,
    operation: Operation,
}
impl Pending {
    pub(super) const fn accepts_decision(&self) -> bool {
        matches!(self.operation, Operation::General { then: None, .. })
    }
    pub(super) fn uploads(&self) -> Option<u32> {
        match &self.operation {
            Operation::Upload { remaining, .. } => {
                Some(u32::try_from(remaining.len() + 1).unwrap_or(u32::MAX))
            }
            _ => None,
        }
    }
}
fn start(model: &mut Model, key: &Key, operation: Operation) -> Stamp {
    let state = &mut model.review;
    let stamp = state.stamp(model.session.identity(), super::Owner::Review(key.clone()));
    state.writes.insert(
        key.clone(),
        Pending {
            stamp: stamp.clone(),
            generation: state.generation,
            operation,
        },
    );
    state.feedback = None;
    stamp
}
pub(super) fn annotations(model: &mut Model, delete: Option<&str>) -> Cmd {
    let state = &model.review;
    let Some(target) = &state.target else {
        return Cmd::done();
    };
    let key = target.key.clone();
    let Some(doc) = &state.doc.value else {
        return Cmd::done();
    };
    let mut sent = doc.annotations.clone();
    let editor = state.editor.as_ref().map(|e| e.instance);
    if let Some(id) = delete {
        let len = sent.len();
        sent.retain(|a| a.id != id);
        if len == sent.len() {
            return Cmd::done();
        }
    } else if let Some(note) = state.editor.as_ref().map(|e| &e.note) {
        if note.id.is_empty() {
            sent.push(note.clone());
        } else if let Some(a) = sent.iter_mut().find(|a| a.id == note.id) {
            a.clone_from(note);
        } else {
            return Cmd::done();
        }
    } else {
        return Cmd::done();
    }
    let body = AnnotationsBody {
        annotations: sent.clone(),
    };
    let stamp = start(model, &key, Operation::Annotations { sent, editor });
    api_request::portal_write::<PutReviewAnnotations, _, _>(
        model.session.api_url(),
        model.session.token(),
        &reads::path(&key),
        &body,
        move |r| complete(stamp, Completion::Written(r)),
    )
    .and(render())
}
fn general(model: &mut Model, key: &Key, then: Option<Decision>) -> Cmd {
    let body = GeneralBody {
        general: model.review.general.clone(),
    };
    let stamp = start(
        model,
        key,
        Operation::General {
            text: body.general.clone(),
            then,
        },
    );
    api_request::portal_write::<PutReviewGeneral, _, _>(
        model.session.api_url(),
        model.session.token(),
        &reads::path(key),
        &body,
        move |r| complete(stamp, Completion::Written(r)),
    )
    .and(render())
}
pub(super) fn blur(model: &mut Model) -> Cmd {
    let Some(key) = model.review.target.as_ref().map(|t| t.key.clone()) else {
        return Cmd::done();
    };
    general(model, &key, None)
}
pub(super) fn decide(model: &mut Model, decision: Decision) -> Cmd {
    let state = &mut model.review;
    let Some(t) = &state.target else {
        return Cmd::done();
    };
    let key = t.key.clone();
    if let Some(pending) = state.writes.get_mut(&key) {
        if pending.generation == state.generation
            && let Operation::General { text, then } = &mut pending.operation
            && then.is_none()
            && *text == state.general
        {
            *then = Some(decision);
            return render();
        }
        return Cmd::done();
    }
    general(model, &key, Some(decision))
}
fn post(model: &mut Model, key: &Key, decision: Decision) -> Cmd {
    let no_feedback = model.review.general.trim().is_empty()
        && model
            .review
            .doc
            .value
            .as_ref()
            .is_none_or(|d| d.annotations.is_empty());
    if !permit(model)
        || model.review.editor.is_some()
        || (matches!(decision, Decision::Changes) && no_feedback)
    {
        return render();
    }
    let body = match &decision {
        Decision::Approve(notes) => Some(ApproveBody {
            notes: notes.clone(),
        }),
        Decision::Changes => None,
    };
    let stamp = start(model, key, Operation::Post(decision));
    let receive = move |r| complete(stamp, Completion::Written(r));
    let path = reads::path(key);
    if let Some(body) = body {
        api_request::portal_write::<ApproveReview, _, _>(
            model.session.api_url(),
            model.session.token(),
            &path,
            &body,
            receive,
        )
    } else {
        api_request::portal_write::<RequestReviewChanges, _, _>(
            model.session.api_url(),
            model.session.token(),
            &path,
            &(),
            receive,
        )
    }
    .and(render())
}
fn next_file(model: &mut Model, key: &Key, editor: u64, mut remaining: VecDeque<Vec<u8>>) -> Cmd {
    let Some(bytes) = remaining.pop_front() else {
        return render();
    };
    if !permit(model)
        || model
            .review
            .editor
            .as_ref()
            .is_none_or(|e| e.instance != editor)
    {
        return render();
    }
    if !editor::valid_image(&bytes) {
        return editor::invalid_image(model);
    }
    let stamp = start(model, key, Operation::Upload { editor, remaining });
    api_request::portal_request::<UploadHostAttachment, _, _>(
        model.session.api_url(),
        model.session.token(),
        &HostPath {
            host: key.host.clone(),
        },
        &(),
        Body::Raw(&bytes),
        move |r| complete(stamp, Completion::Uploaded(r)),
    )
    .and(render())
}
pub(super) fn upload(model: &mut Model, editor: u64, files: Vec<Vec<u8>>) -> Cmd {
    let Some(key) = model.review.target.as_ref().map(|t| t.key.clone()) else {
        return Cmd::done();
    };
    next_file(model, &key, editor, files.into())
}
fn take(model: &mut Model, stamp: &Stamp) -> Option<(Key, Pending)> {
    let entries = &mut model.review.writes;
    let super::Owner::Review(key) = &stamp.owner else {
        return None;
    };
    entries.get(key).filter(|p| p.stamp == *stamp)?;
    entries.remove_entry(key)
}
fn reconcile(model: &mut Model, feedback: Feedback) -> Cmd {
    model.review.feedback = Some(feedback);
    model.review.attempt = model.review.attempt.wrapping_add(1);
    render()
}
fn checked<T>(
    model: &mut Model,
    key: &Key,
    pending: &Pending,
    result: Reply<T>,
) -> Result<T, Box<Cmd>> {
    if let Err(f) = &result
        && let Some(cmd) = reads::refusal(model, &pending.stamp, f)
    {
        return Err(Box::new(cmd));
    }
    if model.review.target.as_ref().is_none_or(|t| &t.key != key) {
        return Err(Box::new(render()));
    }
    if model.review.generation != pending.generation || !permit(model) {
        // A possibly applied mutation invalidates this key, not another review's draft.
        model.review.attempt = model.review.attempt.wrapping_add(1);
        return Err(Box::new(render()));
    }
    result.map_err(|f| {
        Box::new(reconcile(
            model,
            match f {
                RequestFailure::Unavailable { .. }
                | RequestFailure::Malformed { .. }
                | RequestFailure::Transport { .. } => Feedback::Unconfirmed,
                RequestFailure::SignedOut { .. }
                | RequestFailure::Denied { .. }
                | RequestFailure::NotFound
                | RequestFailure::BadInput { .. }
                | RequestFailure::RateLimited { .. }
                | RequestFailure::Declared(_) => Feedback::Refused,
            },
        ))
    })
}
fn saved(sent: &[Annotation], doc: &Review) -> bool {
    sent.len() == doc.annotations.len()
        && sent.iter().zip(&doc.annotations).all(|(a, b)| {
            !b.id.is_empty()
                && (a.id.is_empty() || a.id == b.id)
                && a.start_line == b.start_line
                && a.end_line == b.end_line
                && a.quote == b.quote
                && a.comment == b.comment
                && a.images == b.images
                && doc.revisions.last().is_some_and(|r| r.n == b.revision)
        })
}
fn recorded(decision: &Decision, doc: &Review) -> bool {
    match (decision, &doc.decision) {
        (Decision::Approve(a), Some(Recorded::Approved { notes })) => a == notes,
        (Decision::Changes, Some(Recorded::ChangesRequested { .. })) => true,
        _ => false,
    }
}

pub(super) fn written(model: &mut Model, stamp: &Stamp, result: Reply<Review>) -> Cmd {
    let Some((key, pending)) = take(model, stamp) else {
        return Cmd::done();
    };
    let doc = match checked(model, &key, &pending, result) {
        Ok(d) => d,
        Err(cmd) => return *cmd,
    };
    let same_revision = model
        .review
        .doc
        .value
        .as_ref()
        .is_some_and(|prior| prior.revisions.last() == doc.revisions.last());
    if !same_revision || !summary(model, &key).is_some_and(|r| reads::matches(r, &doc)) {
        return reconcile(model, Feedback::Unconfirmed);
    }
    if doc.dismissed_ms.is_some() {
        reads::accept(&mut model.review, doc);
        model.review.settled.insert(key);
        return render();
    }
    match pending.operation {
        Operation::Annotations { sent, editor } if doc.decision.is_none() && saved(&sent, &doc) => {
            reads::accept(&mut model.review, doc);
            if model.review.editor.as_ref().map(|e| e.instance) == editor {
                model.review.editor = None;
            }
        }
        Operation::General { text, then } if doc.decision.is_none() && doc.general == text => {
            reads::accept(&mut model.review, doc);
            if let Some(decision) = then {
                return post(model, &key, decision);
            }
        }
        Operation::Post(decision) if recorded(&decision, &doc) => {
            reads::accept(&mut model.review, doc);
            model.review.settled.insert(key.clone());
            model.review.recorded_here = Some(key);
        }
        _ => return reconcile(model, Feedback::Unconfirmed),
    }
    render()
}
pub(super) fn uploaded(model: &mut Model, stamp: &Stamp, result: Reply<Attachment>) -> Cmd {
    let Some((key, pending)) = take(model, stamp) else {
        return Cmd::done();
    };
    let file = match checked(model, &key, &pending, result) {
        Ok(f) => f,
        Err(cmd) => return *cmd,
    };
    let Operation::Upload { editor, remaining } = pending.operation else {
        return Cmd::done();
    };
    if !file.path.starts_with('/')
        || file
            .path
            .rsplit('/')
            .next()
            .is_none_or(|s| matches!(s, "" | "." | ".."))
    {
        return reconcile(model, Feedback::Unconfirmed);
    }
    let Some(e) = model
        .review
        .editor
        .as_mut()
        .filter(|e| e.instance == editor)
    else {
        return render();
    };
    e.note.images.push(file.path);
    next_file(model, &key, editor, remaining)
}
