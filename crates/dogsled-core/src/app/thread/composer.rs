//! Explicit sends serialize per native session. Neither observation nor reconnect
//! dispatches a queued message. Only Send or its predecessor's reply can.
pub use ThreadComposer as Composer;

use super::ThreadError;
use super::{
    Cmd, Completion, Image, Intent, Key, Model, Region, Stamp, blocked, completed, draft, healthy,
    media, path, refusal, render,
};
use crate::{
    api_request::{self, Body},
    request_failure::RequestFailure,
};
use crate::{messages, region::RequestError};
use dogsled_contract::{
    NoError,
    agents::{PromptBody, Turn},
    endpoints::{BlockedNonReply, HostPath, SendPromptReply, UploadHostAttachment},
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Delivery {
    Sending,
    Queued,
    Sent,
    NotConfirmed,
    NotSent,
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outgoing {
    pub id: u64,
    pub message: String,
    pub delivery: Delivery,
}
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
/// Text and Send revision come from the same root `message_draft` that Review edits.
pub struct ThreadComposer {
    pub writable: bool,
    pub can_send: bool,
    pub uploading: bool,
    pub images: Vec<Image>,
    pub outbox: Vec<Outgoing>,
    pub error: Option<ThreadError>,
    pub preview: Option<media::AttachmentState>,
    pub preview_id: Option<u64>,
    pub commands: Option<super::CommandMenu>,
    pub settings: Option<crate::app::lead::SessionSettings>,
}
struct Entry {
    stamp: Stamp,
    text: String,
    images: Vec<draft::Attachment>,
    message: String,
    after: Option<String>,
    queued: bool,
    issued: bool,
    matched: bool,
    delivery: Delivery,
}
#[derive(Default)]
struct Queue {
    // A raced prompt 409 is newer evidence than the agent event used to issue it.
    blocked_after: Option<(u64, u64)>,
    entries: Vec<Entry>,
    used: BTreeSet<String>,
    error: Option<ThreadError>,
}
#[derive(Default)]
pub(super) struct State {
    queues: BTreeMap<Key, Queue>,
    upload: Option<Stamp>,
    preview: Option<Preview>,
}
impl State {
    pub(super) fn refused_at(&self, key: &Key, selection: u64, agent_frame: u64) -> bool {
        self.queues.get(key).and_then(|q| q.blocked_after) == Some((selection, agent_frame))
    }
    pub(super) fn empty(&self, key: &Key) -> bool {
        self.queues
            .get(key)
            .is_none_or(|q| q.entries.iter().all(|e| e.matched))
    }
}
struct Preview {
    id: u64,
    stamp: Stamp,
    state: media::AttachmentState,
}

/// A reader failure makes Chat read-only, not the independent files or activity lanes.
pub(super) fn writable(model: &Model, key: &Key) -> bool {
    healthy(model, key)
        && model.thread.reader.failed_for.is_none()
        && (model.live.selection.transcript_current || model.live.selected_history().is_none())
}

pub(super) fn view(model: &Model) -> Composer {
    let key = model.thread.key();
    let state = &model.thread.composer;
    let draft = key.and_then(|k| model.drafts.get(k));
    let writable = key.is_some_and(|k| writable(model, k));
    let uploading = state.upload.is_some();
    let can_send = writable
        && !uploading
        && key.is_some_and(|k| !blocked(model, &k.target))
        && draft.is_some_and(|d| !d.images.is_empty() || !d.text.trim().is_empty());
    let queue = key.and_then(|k| state.queues.get(k));
    Composer {
        writable,
        can_send,
        uploading,
        images: draft
            .into_iter()
            .flat_map(|d| &d.images)
            .map(|a| a.image.clone())
            .collect(),
        outbox: queue
            .into_iter()
            .flat_map(|q| &q.entries)
            .filter(|e| !e.matched)
            .map(|e| Outgoing {
                id: e.stamp.id,
                message: e.message.clone(),
                delivery: e.delivery,
            })
            .collect(),
        error: queue.and_then(|q| q.error.clone()),
        preview: state.preview.as_ref().map(|p| p.state.clone()),
        preview_id: state.preview.as_ref().map(|p| p.id),
        commands: super::commands::menu(model).filter(|_| writable),
        settings: crate::app::lead::session_settings(model),
    }
}
/// Pi records a command's expansion or output, never the typed `/name`, so no transcript
/// turn settles it. The host's acceptance does.
fn command(message: &str) -> bool {
    message.starts_with('/')
}
fn error(model: &mut Model, key: Key, error: ThreadError) -> Cmd {
    model.thread.composer.queues.entry(key).or_default().error = Some(error);
    render()
}

pub(super) fn act(model: &mut Model, key: Key, intent: Intent) -> Cmd {
    match intent {
        Intent::EditDraft(text) => draft::edit(model, &key.target, model.thread.generation, text),
        Intent::AppendQuote(text) => {
            draft::append(model, key.target, &text);
            render()
        }
        Intent::Recall { earlier } => recall(model, key, earlier),
        Intent::Send { revision } => send(model, key, revision),
        Intent::AttachImage {
            content_type,
            bytes,
        } if model.thread.composer.upload.is_none() => upload(model, key, &content_type, &bytes),
        Intent::RemoveImage { id } if model.thread.composer.upload.is_none() => {
            if let Some(d) = model.drafts.get_mut(&key)
                && let Some(i) = d.images.iter().position(|a| a.image.id == id)
            {
                d.images.remove(i);
                d.changed();
                return render();
            }
            Cmd::done()
        }
        Intent::Preview { id } => preview(model, key, id),
        _ => Cmd::done(),
    }
}
fn recall(model: &mut Model, key: Key, earlier: bool) -> Cmd {
    let d = model.drafts.entry(key.clone()).or_default();
    let next = match (d.recall, earlier) {
        (None, true) if d.text.is_empty() => Some(0),
        (Some(n), true) => n.checked_add(1),
        (Some(n), false) => n.checked_sub(1),
        _ => return Cmd::done(),
    };
    let entries = model
        .thread
        .composer
        .queues
        .get(&key)
        .into_iter()
        .flat_map(|q| q.entries.iter().rev())
        .filter(|e| !e.matched)
        .map(|e| e.message.as_str());
    let turns = model
        .live
        .selected_history()
        .into_iter()
        .flat_map(|h| h.turns.iter().rev())
        .filter(|t| super::history::owner(t))
        .map(|t| t.text.trim());
    let text = if let Some(n) = next {
        let Some(text) = entries.chain(turns).nth(n) else {
            return Cmd::done();
        };
        text.to_owned()
    } else {
        String::new()
    };
    d.text = text;
    d.changed();
    d.recall = next;
    render()
}
fn send(model: &mut Model, key: Key, revision: u64) -> Cmd {
    if model.thread.composer.upload.is_some() || blocked(model, &key.target) {
        return Cmd::done();
    }
    let working = super::activity::working(model, &key.target);
    let Some(d) = model
        .drafts
        .get_mut(&key)
        .filter(|d| d.revision == revision && (!d.text.trim().is_empty() || !d.images.is_empty()))
    else {
        return Cmd::done();
    };
    let text = std::mem::take(&mut d.text);
    let images = std::mem::take(&mut d.images);
    d.changed();
    let message = draft::Attachment::message(&text, &images);
    let stamp = model.thread.stamp(key.clone(), model.session.identity());
    let after = model
        .live
        .selected_history()
        .and_then(|h| h.turns.last())
        .map(|t| t.id.clone());
    let q = model.thread.composer.queues.entry(key.clone()).or_default();
    let queued = working || q.entries.iter().any(|e| !e.matched);
    q.error = None;
    q.entries.push(Entry {
        stamp,
        text,
        images,
        message,
        after,
        queued,
        issued: false,
        matched: false,
        delivery: Delivery::Sending,
    });
    dispatch(model, &key).and(render())
}
fn dispatch(model: &mut Model, key: &Key) -> Cmd {
    if !writable(model, key) || blocked(model, &key.target) {
        return Cmd::done();
    }
    let credential = model.session.identity();
    let generation = model.thread.binding_generation;
    let Some(q) = model.thread.composer.queues.get_mut(key) else {
        return Cmd::done();
    };
    if q.entries
        .iter()
        .any(|e| e.issued && e.delivery == Delivery::Sending)
    {
        return Cmd::done();
    }
    let Some(e) = q.entries.iter_mut().find(|e| {
        !e.issued
            && e.delivery == Delivery::Sending
            && e.stamp.credential == credential
            && e.stamp.generation == generation
    }) else {
        return Cmd::done();
    };
    e.issued = true;
    let stamp = e.stamp.clone();
    api_request::portal_write::<SendPromptReply, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path(key),
        &PromptBody {
            text: e.message.clone(),
            reply: false,
        },
        move |r| completed(stamp, Completion::Prompt(r)),
    )
}
fn restore(model: &mut Model, key: &Key, id: u64, delivery: Delivery, reason: ThreadError) {
    let q = model.thread.composer.queues.entry(key.clone()).or_default();
    let Some(i) = q.entries.iter().position(|e| e.stamp.id == id) else {
        return;
    };
    if delivery != Delivery::NotSent || q.error.is_none() {
        q.error = Some(reason);
    }
    let d = model.drafts.entry(key.clone()).or_default();
    if d.text.is_empty()
        && d.images.is_empty()
        && model
            .thread
            .composer
            .upload
            .as_ref()
            .is_none_or(|u| u.key != *key)
    {
        let e = q.entries.remove(i);
        d.text = e.text;
        d.images = e.images;
        d.changed();
    } else {
        q.entries[i].delivery = delivery;
    }
}
pub(super) fn sent(
    model: &mut Model,
    stamp: &Stamp,
    result: Result<(), RequestFailure<BlockedNonReply>>,
) -> Cmd {
    let Some(q) = model.thread.composer.queues.get_mut(&stamp.key) else {
        return Cmd::done();
    };
    let Some(i) = q
        .entries
        .iter()
        .position(|e| e.stamp == *stamp && e.issued && e.delivery == Delivery::Sending)
    else {
        return Cmd::done();
    };
    if let Err(f) = &result
        && let Some(c) = refusal(model, stamp, f)
    {
        return c;
    }
    let Some(q) = model.thread.composer.queues.get_mut(&stamp.key) else {
        return Cmd::done();
    };
    if matches!(result, Err(RequestFailure::Declared(BlockedNonReply)))
        && model
            .thread
            .bound
            .as_ref()
            .is_some_and(|b| b.key == stamp.key && b.selection == stamp.selection)
    {
        q.blocked_after = Some((stamp.selection, model.thread.agent_frame));
    }
    if q.entries[i].matched || (result.is_ok() && command(&q.entries[i].message)) {
        q.entries.remove(i);
    } else if let Err(f) = result {
        let error = super::write_error(
            f,
            "Message not confirmed",
            "Delivery unknown. Check the chat before sending again.",
            |BlockedNonReply| {
                ThreadError::BlockedNonReply(messages::error(
                    "The agent needs a response",
                    "Select it under Needs you to reply.",
                    None,
                ))
            },
        );
        restore(model, &stamp.key, stamp.id, Delivery::NotConfirmed, error);
    } else {
        let e = &mut q.entries[i];
        e.delivery = if e.queued {
            Delivery::Queued
        } else {
            Delivery::Sent
        };
    }
    dispatch(model, &stamp.key).and(render())
}
/// Invalidate waiting intents immediately, even if health recovers before the first POST returns.
pub(super) fn invalidate(model: &mut Model) {
    if model
        .thread
        .composer
        .upload
        .as_ref()
        .is_some_and(|s| !s.current(model) || !model.thread.wants(Region::Composer))
    {
        model.thread.composer.upload = None;
    }
    let key = model.thread.key().cloned();
    let generation = model.thread.binding_generation;
    let credential = model.session.identity();
    let safe = key
        .as_ref()
        .is_some_and(|k| writable(model, k) && !blocked(model, &k.target))
        && model.thread.wants(Region::Composer);
    let invalid = model
        .thread
        .composer
        .queues
        .iter()
        .flat_map(|(k, q)| {
            let current = safe && Some(k) == key.as_ref();
            q.entries
                .iter()
                .filter(move |e| {
                    !e.issued
                        && e.delivery == Delivery::Sending
                        && !(current
                            && e.stamp.generation == generation
                            && e.stamp.credential == credential)
                })
                .map(|e| (k.clone(), e.stamp.id))
        })
        .collect::<Vec<_>>();
    for (key, id) in invalid {
        restore(
            model,
            &key,
            id,
            Delivery::NotSent,
            ThreadError::NotSent(messages::error(
                "Message not sent",
                "The original conversation is no longer writable.",
                None,
            )),
        );
    }
}
/// Take the service-delivered opening only when its address has a native session.
/// No pending delivery or dispatch is created, even if inventory is not here yet.
pub(super) fn seed(model: &mut Model, key: &Key) -> bool {
    let Some(message) = model.starts.take_sent(&key.target) else {
        return false;
    };
    let stamp = model.thread.stamp(key.clone(), model.session.identity());
    model
        .thread
        .composer
        .queues
        .entry(key.clone())
        .or_default()
        .entries
        .insert(
            0,
            Entry {
                stamp,
                text: String::new(),
                images: Vec::new(),
                message,
                after: None,
                queued: false,
                issued: true,
                matched: false,
                delivery: Delivery::Sent,
            },
        );
    true
}
/// Each transcript ID can settle just one issued send, including between HTTP completions.
pub(super) fn reconcile(state: &mut State, key: &Key, turns: &[Turn]) {
    let Some(q) = state.queues.get_mut(key) else {
        return;
    };
    q.used.retain(|id| turns.iter().any(|t| t.id == *id));
    for e in q.entries.iter_mut().filter(|e| e.issued && !e.matched) {
        let start = e
            .after
            .as_ref()
            .and_then(|id| turns.iter().position(|t| t.id == *id))
            .map_or(0, |i| i + 1);
        if let Some(t) = turns[start..].iter().find(|t| {
            super::history::owner(t) && !q.used.contains(&t.id) && t.text.contains(e.message.trim())
        }) {
            e.matched = true;
            q.used.insert(t.id.clone());
        }
    }
    q.entries
        .retain(|e| !e.matched || e.delivery == Delivery::Sending);
    if q.entries.is_empty() {
        q.used.clear();
    }
}
impl draft::Attachment {
    pub(in crate::app) fn message(text: &str, images: &[Self]) -> String {
        let mut message = text.to_owned();
        if !images.is_empty() {
            message.push_str("\n\nReference images:");
            for image in images {
                message.push_str("\n- ");
                message.push_str(&image.path)
            }
        }
        message
    }
    pub(in crate::app) fn accepted(id: u64, path: String) -> Option<Self> {
        if path.trim().is_empty() || path.chars().any(char::is_control) {
            return None;
        }
        let name = path
            .rsplit('/')
            .next()
            .filter(|n| !matches!(*n, "" | "." | "..") && !n.contains('\\'))?;
        Some(Self {
            image: Image {
                id,
                name: name.into(),
            },
            path,
        })
    }
    pub(in crate::app) fn valid(mime: &str, bytes: &[u8]) -> bool {
        bytes.len() <= 10 * 1024 * 1024
            && match mime {
                "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "image/jpeg" => bytes.starts_with(&[255, 216, 255]),
                "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
                _ => false,
            }
    }
}
fn upload(model: &mut Model, key: Key, mime: &str, bytes: &[u8]) -> Cmd {
    if !draft::Attachment::valid(mime, bytes) {
        return error(
            model,
            key,
            ThreadError::Common(RequestError::BadInput {
                view: messages::error(
                    "Invalid image",
                    "Use a PNG, JPEG or WebP image of at most 10 MiB.",
                    None,
                ),
                message: String::new(),
            }),
        );
    }
    let stamp = model.thread.stamp(key.clone(), model.session.identity());
    model.thread.composer.upload = Some(stamp.clone());
    api_request::portal_request::<UploadHostAttachment, _, _>(
        model.session.api_url(),
        model.session.token(),
        &HostPath {
            host: key.target.host,
        },
        &(),
        Body::Raw(bytes),
        move |r| completed(stamp, Completion::Uploaded(r.map(|a| a.path))),
    )
    .and(render())
}
pub(super) fn uploaded(
    model: &mut Model,
    stamp: &Stamp,
    result: Result<String, RequestFailure<NoError>>,
) -> Cmd {
    if let Err(f) = &result
        && let Some(c) = refusal(model, stamp, f)
    {
        return c;
    }
    if model.thread.composer.upload.as_ref() != Some(stamp) {
        return Cmd::done();
    }
    model.thread.composer.upload = None;
    let key = stamp.key.clone();
    let path = match result {
        Ok(path) => path,
        Err(f) => {
            return error(
                model,
                key,
                super::write_error(
                    f,
                    "Image not attached",
                    "The upload was not confirmed.",
                    |never| match never {},
                ),
            );
        }
    };
    if let Some(image) = draft::Attachment::accepted(stamp.id, path) {
        let d = model.drafts.entry(key.clone()).or_default();
        d.images.push(image);
        d.changed();
        model.thread.composer.queues.entry(key).or_default().error = None;
        render()
    } else {
        error(
            model,
            key,
            ThreadError::Common(RequestError::InvalidReply {
                view: messages::error(
                    "Image not attached",
                    "The host returned no usable image reference.",
                    None,
                ),
            }),
        )
    }
}
fn preview(model: &mut Model, key: Key, id: Option<u64>) -> Cmd {
    let Some(id) = id else {
        model.thread.composer.preview = None;
        return render();
    };
    let Some(image) = model
        .drafts
        .get(&key)
        .and_then(|d| d.images.iter().find(|a| a.image.id == id))
    else {
        return Cmd::done();
    };
    let stamp = model.thread.stamp(key.clone(), model.session.identity());
    model.thread.composer.preview = Some(Preview {
        id,
        stamp: stamp.clone(),
        state: media::AttachmentState::Loading,
    });
    media::get(model, &key.target.host, &image.image.name, move |r| {
        completed(stamp, Completion::Preview(r))
    })
    .and(render())
}
pub(super) fn sync_preview(model: &mut Model) -> Cmd {
    let Some(p) = model.thread.composer.preview.as_ref() else {
        return Cmd::done();
    };
    if !model.thread.wants(Region::Composer)
        || model.thread.key() != Some(&p.stamp.key)
        || !healthy(model, &p.stamp.key)
        || !model
            .drafts
            .get(&p.stamp.key)
            .is_some_and(|d| d.images.iter().any(|a| a.image.id == p.id))
    {
        model.thread.composer.preview = None;
        return render();
    }
    if !p.stamp.current(model) {
        return preview(model, p.stamp.key.clone(), Some(p.id));
    }
    Cmd::done()
}
pub(super) fn previewed(model: &mut Model, stamp: &Stamp, result: media::Fetched) -> Cmd {
    let Some(p) = model
        .thread
        .composer
        .preview
        .as_mut()
        .filter(|p| p.stamp == *stamp)
    else {
        return Cmd::done();
    };
    p.state = match result {
        media::Fetched::Image {
            content_type,
            bytes,
        } => media::AttachmentState::Ready {
            content_type,
            bytes,
        },
        media::Fetched::Failed => {
            media::AttachmentState::Failed(crate::messages::not_observed("Image unavailable"))
        }
        media::Fetched::SignedOut => {
            return super::super::session::refused(
                model,
                RequestFailure::SignedOut {
                    message: String::new(),
                },
            );
        }
        media::Fetched::Denied => return super::super::deny(model),
    };
    render()
}
