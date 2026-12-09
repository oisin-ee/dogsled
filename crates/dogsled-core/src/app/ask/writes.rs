use std::collections::VecDeque;

use dogsled_contract::{
    Endpoint,
    asks::{AnswersBody, NotesBody, OutcomeBody, OutcomeKind, OutcomeRefusal},
    endpoints::{
        AskPath, AskRefused, HostPath, PutAskAnswers, PutAskGeneral, PutAskNotes, SendAskOutcome,
        UploadHostAttachment,
    },
    questions::{ResponseItem, has_answer},
    reviews::{Annotation, Attachment, GeneralBody},
};
use facet::Facet;
use serde::Serialize;

use super::{
    AskOutcomeKind, Cmd, Completion, Document, Model, Read, Stamp, Write, allowed, complete, reads,
    render, session,
};
use crate::{
    api_request::{self, Body},
    app::{inbox::form, review::editor},
    messages,
    region::{RequestError, ViewError},
    request_failure::RequestFailure,
};

/// Why an ask write did not happen: the service's declared refusal, or a newer revision the
/// core saw before it sent anything.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(C)]
pub enum AskRefusal {
    Closed,
    Gone,
    Unanswered,
    Stale,
}

#[derive(Facet, Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[repr(C)]
pub enum AskFailure {
    Common(RequestError),
    Declared { error: AskRefusal, view: ViewError },
}

impl From<RequestError> for AskFailure {
    fn from(error: RequestError) -> Self {
        Self::Common(error)
    }
}

#[derive(Facet, Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[repr(C)]
pub enum AskSubmission {
    #[default]
    Idle,
    Pending,
    Failed(AskFailure),
}

const TITLE: &str = "Could not save this ask";
const UNCONFIRMED: &str =
    "The service did not confirm the write. Check the ask before trying again.";

pub(super) fn stale() -> AskFailure {
    AskFailure::Declared {
        error: AskRefusal::Stale,
        view: messages::error(
            "A newer revision is available",
            "Nothing was sent. Read the new revision before trying again.",
            None,
        ),
    }
}

fn refused(error: AskRefusal, description: &str) -> AskFailure {
    AskFailure::Declared {
        error,
        view: messages::error(TITLE, description, None),
    }
}

fn failure(error: RequestFailure<AskRefused>) -> AskFailure {
    super::super::owner_error(
        error,
        TITLE,
        "The service refused the write.",
        UNCONFIRMED,
        |declared| match declared {
            AskRefused::Closed => refused(AskRefusal::Closed, "This ask is already closed."),
            AskRefused::Gone => refused(AskRefusal::Gone, "This ask is no longer available."),
            AskRefused::Unanswered => refused(
                AskRefusal::Unanswered,
                "Answer every question before you approve.",
            ),
            AskRefused::Stale => stale(),
        },
    )
}

fn invalid_reply() -> AskFailure {
    RequestError::InvalidReply {
        view: messages::error(TITLE, UNCONFIRMED, None),
    }
    .into()
}

pub(super) enum UploadTarget {
    Note(u64),
    Answer(String),
}

enum Operation {
    Answers(Vec<ResponseItem>, Option<OutcomeBody>),
    General(String, Option<OutcomeBody>),
    Notes(Vec<Annotation>, Option<u64>),
    Outcome(OutcomeBody),
    Upload(UploadTarget, VecDeque<Vec<u8>>),
}

pub(super) struct Pending {
    stamp: Stamp,
    generation: u64,
    operation: Operation,
}

fn start(model: &mut Model, operation: Operation) -> Option<Stamp> {
    let target = model.ask.target.as_ref()?;
    if model.ask.writes.contains_key(&target.key) {
        return None;
    }
    let stamp = model
        .ask
        .stamp(model.session.identity(), target.key.clone());
    model.ask.writes.insert(
        stamp.key.clone(),
        Pending {
            stamp: stamp.clone(),
            generation: model.ask.generation,
            operation,
        },
    );
    model.ask.submission = AskSubmission::Pending;
    Some(stamp)
}

fn send<E>(model: &mut Model, body: &E::Body, operation: Operation) -> Cmd
where
    E: Endpoint<Path = AskPath, Query = (), Response = Document, Error = AskRefused> + 'static,
    E::Body: Serialize,
{
    let Some(stamp) = start(model, operation) else {
        return Cmd::done();
    };
    let path = (&stamp.key).into();
    api_request::portal_write::<E, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        body,
        move |result| complete(stamp, Completion::Written(result)),
    )
    .and(render())
}

pub(super) fn answers(model: &mut Model) -> Cmd {
    save_answers(model, None)
}

fn save_answers(model: &mut Model, then: Option<OutcomeBody>) -> Cmd {
    if let Some(answers) = model.ask.draft.answers_to_save() {
        send::<PutAskAnswers>(
            model,
            &AnswersBody {
                answers: answers.clone(),
            },
            Operation::Answers(answers, then),
        )
    } else {
        save_general(model, then, false)
    }
}

pub(super) fn general(model: &mut Model) -> Cmd {
    save_general(model, None, true)
}

fn save_general(model: &mut Model, then: Option<OutcomeBody>, standalone: bool) -> Cmd {
    if (standalone || then.is_some())
        && let Some(general) = model.ask.draft.general_to_save()
    {
        send::<PutAskGeneral>(
            model,
            &GeneralBody {
                general: general.clone(),
            },
            Operation::General(general, then),
        )
    } else if let Some(body) = then {
        post(model, body)
    } else {
        Cmd::done()
    }
}

pub(super) fn notes(model: &mut Model, notes: Vec<Annotation>, editor: Option<u64>) -> Cmd {
    send::<PutAskNotes>(
        model,
        &NotesBody {
            notes: notes.clone(),
        },
        Operation::Notes(notes, editor),
    )
}

pub(super) fn answered(
    draft: &super::drafts::Draft,
    question: &dogsled_contract::questions::Question,
) -> bool {
    if form::missing_other(std::slice::from_ref(question), &draft.values(question)) {
        return false;
    }
    draft.answer(&question.id).map_or_else(
        || {
            question.recommended.as_ref().is_some_and(|value| {
                has_answer(&ResponseItem {
                    id: question.id.clone(),
                    value: value.clone(),
                    attachments: None,
                })
            })
        },
        has_answer,
    )
}

/// Whether `kind` fits the latest revision of an open ask, whatever its answers.
pub(super) fn fits(doc: &Document, kind: OutcomeKind) -> bool {
    doc.latest().is_some_and(|revision| {
        matches!(
            doc.check_outcome(kind, revision.n),
            Ok(()) | Err(OutcomeRefusal::Unanswered(_))
        )
    })
}

/// Whether the drafts let the owner send `kind`. Approve needs an answer for every question
/// (the owner's decision). Send answers and Request changes need only the text of a selected
/// Other, as the question form's Send answers does. Reject never checks the answers.
pub(super) fn permits(doc: &Document, draft: &super::drafts::Draft, kind: OutcomeKind) -> bool {
    fits(doc, kind)
        && match kind {
            OutcomeKind::Approve => doc.questions().all(|question| answered(draft, question)),
            OutcomeKind::RequestChanges | OutcomeKind::SendAnswers => {
                !doc.questions().any(|question| {
                    form::missing_other(std::slice::from_ref(question), &draft.values(question))
                })
            }
            OutcomeKind::Reject => true,
        }
}

pub(super) fn outcome(model: &mut Model, kind: AskOutcomeKind) -> Cmd {
    let kind = kind.into();
    let Some(doc) = model.ask.read.value.as_ref() else {
        return Cmd::done();
    };
    if !permits(doc, &model.ask.draft, kind) {
        model.ask.draft.attempted = true;
        return render();
    }
    let Some(revision) = doc.latest() else {
        return Cmd::done();
    };
    let body = OutcomeBody {
        kind,
        revision: revision.n,
        reason: if kind == OutcomeKind::Reject {
            model.ask.draft.reason.clone()
        } else {
            String::new()
        },
    };
    if kind == OutcomeKind::Reject {
        post(model, body)
    } else {
        save_answers(model, Some(body))
    }
}

fn post(model: &mut Model, body: OutcomeBody) -> Cmd {
    if !allowed(model)
        || !model.ask.read.value.as_ref().is_some_and(|doc| {
            doc.check_outcome(body.kind, body.revision).is_ok()
                && permits(doc, &model.ask.draft, body.kind)
        })
    {
        return reconcile(model, stale());
    }
    send::<SendAskOutcome>(model, &body, Operation::Outcome(body.clone()))
}

pub(super) fn upload(model: &mut Model, target: UploadTarget, mut files: VecDeque<Vec<u8>>) -> Cmd {
    let Some(bytes) = files.pop_front() else {
        return Cmd::done();
    };
    if !editor::valid_image(&bytes) {
        model.ask.submission = AskSubmission::Failed(
            RequestError::BadInput {
                view: messages::error(
                    "Could not upload this image",
                    "Use a PNG, JPEG, GIF, or WebP of at most 10 MB.",
                    None,
                ),
                message: String::new(),
            }
            .into(),
        );
        return render();
    }
    let Some(stamp) = start(model, Operation::Upload(target, files)) else {
        return Cmd::done();
    };
    let path = HostPath {
        host: stamp.key.host.clone(),
    };
    api_request::portal_request::<UploadHostAttachment, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &(),
        Body::Raw(&bytes),
        move |result| complete(stamp, Completion::Uploaded(result)),
    )
    .and(render())
}

fn take(model: &mut Model, stamp: &Stamp) -> Option<Pending> {
    model
        .ask
        .writes
        .get(&stamp.key)
        .filter(|pending| pending.stamp == *stamp)?;
    model.ask.writes.remove(&stamp.key)
}

fn visible(model: &Model, stamp: &Stamp) -> bool {
    model
        .ask
        .target
        .as_ref()
        .is_some_and(|target| target.key == stamp.key)
}

fn reconcile(model: &mut Model, error: AskFailure) -> Cmd {
    model.ask.submission = AskSubmission::Failed(error);
    model.ask.read.invalidate();
    render()
}

fn saved_notes(sent: &[Annotation], got: &[Annotation]) -> bool {
    sent.len() == got.len()
        && sent.iter().zip(got).all(|(sent, got)| {
            (sent.id.is_empty() || sent.id == got.id)
                && !got.id.is_empty()
                && sent.start_line == got.start_line
                && sent.end_line == got.end_line
                && sent.quote == got.quote
                && sent.comment == got.comment
                && sent.images == got.images
        })
}

fn confirmed(model: &Model, stamp: &Stamp, doc: &Document, operation: &Operation) -> bool {
    reads::valid_document(model, &stamp.key, doc)
        && model
            .ask
            .read
            .value
            .as_ref()
            .is_some_and(|old| reads::same_revision(old, doc))
        && match operation {
            Operation::Answers(answers, _) => !doc.is_closed() && doc.answers == *answers,
            Operation::General(general, _) => !doc.is_closed() && doc.general == *general,
            Operation::Notes(notes, _) => !doc.is_closed() && saved_notes(notes, &doc.notes),
            Operation::Outcome(body) => doc.outcome.as_ref().is_some_and(|outcome| {
                outcome.kind == body.kind
                    && outcome.reason == body.reason
                    && !outcome.text.is_empty()
            }),
            Operation::Upload(..) => false,
        }
}

pub(super) fn written(model: &mut Model, stamp: &Stamp, result: Write<Document>) -> Cmd {
    let Some(pending) = take(model, stamp) else {
        return Cmd::done();
    };
    if let Err(failure) = &result
        && let Some(refusal) = session::auth_refusal(&model.session, stamp.credential, failure)
    {
        return session::refused(model, refusal);
    }
    if !visible(model, stamp) {
        return render();
    }
    let doc = match result {
        Ok(doc) => doc,
        Err(error) => return reconcile(model, failure(error)),
    };
    if pending.generation != model.ask.generation
        || !confirmed(model, stamp, &doc, &pending.operation)
    {
        return reconcile(model, invalid_reply());
    }
    model.ask.submission = AskSubmission::Idle;
    let then = match pending.operation {
        Operation::Answers(_, then) => {
            model.ask.draft.saved_answers(&doc);
            then
        }
        Operation::General(_, then) => {
            model.ask.draft.saved_general(&doc);
            then
        }
        Operation::Notes(_, editor) => {
            if model
                .ask
                .draft
                .editor
                .as_ref()
                .is_some_and(|draft| Some(draft.instance) == editor)
            {
                model.ask.draft.editor = None;
            }
            None
        }
        Operation::Outcome(_) => {
            reads::remember_closed(model, stamp, &doc);
            model.ask.draft = super::drafts::Draft::from_document(&doc);
            model.ask.bump();
            None
        }
        Operation::Upload(..) => None,
    };
    model.ask.read.value = Some(doc);
    if then.is_some() {
        save_general(model, then, false).and(render())
    } else {
        render()
    }
}

pub(super) fn uploaded(model: &mut Model, stamp: &Stamp, result: Read<Attachment>) -> Cmd {
    let Some(pending) = take(model, stamp) else {
        return Cmd::done();
    };
    if let Err(error) = &result
        && let Some(refusal) = session::auth_refusal(&model.session, stamp.credential, error)
    {
        return session::refused(model, refusal);
    }
    if !visible(model, stamp) {
        return render();
    }
    model.ask.submission = AskSubmission::Idle;
    if pending.generation != model.ask.generation || !allowed(model) {
        return render();
    }
    let Operation::Upload(target, remaining) = pending.operation else {
        return Cmd::done();
    };
    let path = match result {
        Ok(reply) if reply.path.starts_with('/') && reads::filename(&reply.path).is_some() => {
            reply.path
        }
        Ok(_) => return reconcile(model, invalid_reply()),
        Err(error) => {
            let error: RequestError = super::super::owner_error(
                error,
                "Could not upload this image",
                "The service refused the image.",
                UNCONFIRMED,
                |never| match never {},
            );
            model.ask.submission = AskSubmission::Failed(error.into());
            return render();
        }
    };
    match &target {
        UploadTarget::Note(instance) => {
            let Some(editor) = model
                .ask
                .draft
                .editor
                .as_mut()
                .filter(|editor| editor.instance == *instance)
            else {
                return render();
            };
            editor.note.images.push(path);
        }
        UploadTarget::Answer(field) => model.ask.draft.add_image(field.clone(), path),
    }
    upload(model, target, remaining).and(render())
}
