//! The note editor instance owns file callbacks. Only names present in a displayed note can be read.
use super::{
    Cmd, Completion, Feedback, Intent, Model, Stamp, Tab, complete, draft,
    media::{self, AttachmentState, Fetched},
    permit, reads, render, writes,
};
use crate::{messages, region::RequestError, request_failure::RequestFailure};
use dogsled_contract::reviews::Annotation;

pub(in crate::app) struct Draft {
    pub(in crate::app) instance: u64,
    pub(in crate::app) note: Annotation,
}
pub(super) struct Resource {
    stamp: Option<Stamp>,
    pub(super) state: AttachmentState,
}
fn available(model: &Model) -> bool {
    model
        .review
        .target
        .as_ref()
        .is_some_and(|t| !model.review.writes.contains_key(&t.key))
}
fn open(model: &mut Model, note: Annotation) -> Cmd {
    if model.review.editor.is_some() || !available(model) {
        return Cmd::done();
    }
    model.review.feedback = None;
    model.review.editor = Some(Draft {
        instance: model.review.next(),
        note,
    });
    render()
}
fn edit(model: &mut Model, id: &str) -> Cmd {
    let Some(note) = model
        .review
        .doc
        .value
        .as_ref()
        .and_then(|d| d.annotations.iter().find(|a| a.id == id))
        .cloned()
    else {
        return Cmd::done();
    };
    open(model, note)
}
fn begin(model: &mut Model, quote: String, start: u32, end: u32) -> Cmd {
    let Some(revision) = model
        .review
        .doc
        .value
        .as_ref()
        .and_then(|d| d.revisions.last())
    else {
        return Cmd::done();
    };
    if quote.trim().is_empty()
        || start == 0
        || end < start
        || end as usize > revision.content.lines().count()
    {
        return Cmd::done();
    }
    open(
        model,
        Annotation {
            id: String::new(),
            revision: revision.n,
            start_line: start as usize,
            end_line: end as usize,
            quote,
            comment: String::new(),
            images: Vec::new(),
        },
    )
}
fn dialog(model: &Model, instance: u64) -> bool {
    available(model)
        && model
            .review
            .editor
            .as_ref()
            .is_some_and(|e| e.instance == instance)
}
fn quote(model: &mut Model) -> Cmd {
    let Some(target) = model.review.target.as_ref().and_then(super::Target::agent) else {
        return Cmd::done();
    };
    let Some(e) = &model.review.editor else {
        return Cmd::done();
    };
    let text = quoted(&e.note);
    if !draft::append(model, target, &text) {
        return Cmd::done();
    }
    model.review.editor = None;
    render()
}
pub(in crate::app) fn quoted(note: &Annotation) -> String {
    let text = note
        .quote
        .lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{text}\n(plan lines {}–{})", note.start_line, note.end_line)
}

pub(super) fn act(model: &mut Model, intent: Intent) -> Cmd {
    let s = &model.review;
    match intent {
        Intent::Tab(tab)
            if s.target
                .as_ref()
                .is_some_and(|t| !t.recorded && !super::project::closed(model, t))
                && (tab != Tab::Changes
                    || s.doc.value.as_ref().is_some_and(|d| d.revisions.len() > 1)) =>
        {
            model.review.tab = tab;
            render()
        }
        Intent::Retry
            if s.target
                .as_ref()
                .is_some_and(|t| super::project::can_retry(model, t)) =>
        {
            model.review.attempt = model.review.attempt.wrapping_add(1);
            model.review.feedback = None;
            render()
        }
        Intent::ShowImage { name } if named(model, &name) && !s.images.contains_key(&name) => {
            model.review.images.insert(
                name,
                Resource {
                    stamp: None,
                    state: AttachmentState::Loading,
                },
            );
            render()
        }
        Intent::Cancel { editor } if dialog(model, editor) => {
            model.review.editor = None;
            render()
        }
        _ if !permit(model)
            || s.target
                .as_ref()
                .is_some_and(|target| super::dismiss_pending(model, &target.key)) =>
        {
            Cmd::done()
        }
        Intent::Begin {
            quote,
            start_line,
            end_line,
        } => begin(model, quote, start_line, end_line),
        Intent::Edit { id } => edit(model, &id),
        Intent::Comment { editor, text }
            if s.editor.as_ref().is_some_and(|e| e.instance == editor)
                && (available(model)
                    || s.target
                        .as_ref()
                        .and_then(|t| s.writes.get(&t.key))
                        .is_some_and(|p| p.uploads().is_some())) =>
        {
            if let Some(e) = &mut model.review.editor {
                e.note.comment = text;
            }
            render()
        }
        Intent::RemoveImage { editor, index } if dialog(model, editor) => {
            if let Some(e) = &mut model.review.editor
                && (index as usize) < e.note.images.len()
            {
                e.note.images.remove(index as usize);
            }
            render()
        }
        Intent::Quote { editor } if dialog(model, editor) => quote(model),
        Intent::Upload { editor, files } if dialog(model, editor) => {
            writes::upload(model, editor, files)
        }
        Intent::Save { editor } if dialog(model, editor) => writes::annotations(model, None),
        Intent::Delete { id } if available(model) && s.editor.is_none() => {
            writes::annotations(model, Some(&id))
        }
        Intent::EditGeneral { text } if available(model) && s.editor.is_none() => {
            model.review.general = text;
            render()
        }
        Intent::BlurGeneral
            if available(model)
                && s.editor.is_none()
                && s.doc.value.as_ref().is_some_and(|d| d.general != s.general) =>
        {
            writes::blur(model)
        }
        Intent::Approve { notes } if s.editor.is_none() => writes::decide(
            model,
            writes::Decision::Approve(notes.filter(|n| !n.trim().is_empty())),
        ),
        Intent::RequestChanges
            if s.editor.is_none()
                && (!s.general.trim().is_empty()
                    || s.doc
                        .value
                        .as_ref()
                        .is_some_and(|d| !d.annotations.is_empty())) =>
        {
            writes::decide(model, writes::Decision::Changes)
        }
        _ => Cmd::done(),
    }
}
fn named(model: &Model, name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\\'])
        && model
            .review
            .target
            .as_ref()
            .is_some_and(|t| !t.recorded && !super::project::closed(model, t))
        && model
            .review
            .doc
            .value
            .iter()
            .flat_map(|d| &d.annotations)
            .chain(model.review.editor.iter().map(|e| &e.note))
            .flat_map(|a| &a.images)
            .any(|p| p.rsplit('/').next() == Some(name))
}
pub(super) fn sync_images(model: &mut Model) -> Cmd {
    if model.review.images.is_empty() {
        return Cmd::done();
    }
    let Some(t) = &model.review.target else {
        return Cmd::done();
    };
    let key = t.key.clone();
    let host = key.host.as_str();
    let cred = model.session.identity();
    let readable = reads::readable(model, host, t.recorded);
    let mut cmd = Cmd::done();
    let keys: Vec<_> = model.review.images.keys().cloned().collect();
    for name in keys {
        if !named(model, &name) {
            model.review.images.remove(&name);
            continue;
        }
        let Some(resource) = model.review.images.get_mut(&name) else {
            continue;
        };
        if !readable {
            resource.stamp = None;
            continue;
        }
        if resource.state != AttachmentState::Loading
            || resource
                .stamp
                .as_ref()
                .is_some_and(|s| s.credential == cred)
        {
            continue;
        }
        let stamp = model.review.stamp(cred, super::Owner::Review(key.clone()));
        if let Some(r) = model.review.images.get_mut(&name) {
            r.stamp = Some(stamp.clone());
        }
        let received = name.clone();
        cmd = cmd.and(media::get(model, host, &name, move |f| {
            complete(stamp, Completion::Image(received, f))
        }));
    }
    cmd
}
pub(super) fn fetched(model: &mut Model, stamp: &Stamp, name: &str, fetched: Fetched) -> Cmd {
    let Some(r) = model
        .review
        .images
        .get_mut(name)
        .filter(|r| r.stamp.as_ref() == Some(stamp))
    else {
        return Cmd::done();
    };
    r.state = match fetched {
        Fetched::Image {
            content_type,
            bytes,
        } => AttachmentState::Ready {
            content_type,
            bytes,
        },
        Fetched::SignedOut => {
            return crate::app::session::refused(
                model,
                RequestFailure::SignedOut {
                    message: String::new(),
                },
            );
        }
        Fetched::Denied => {
            return crate::app::session::refused(
                model,
                RequestFailure::Denied {
                    message: String::new(),
                },
            );
        }
        Fetched::Failed => AttachmentState::Failed(RequestError::Unavailable {
            view: messages::error("Image not available", "", None),
            message: String::new(),
        }),
    };
    render()
}
pub(in crate::app) fn valid_image(bytes: &[u8]) -> bool {
    bytes.len() <= 10 * 1024 * 1024
        && (bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.starts_with(&[0xff, 0xd8, 0xff])
            || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")))
}
pub(super) fn invalid_image(model: &mut Model) -> Cmd {
    model.review.feedback = Some(Feedback::InvalidImage);
    render()
}
