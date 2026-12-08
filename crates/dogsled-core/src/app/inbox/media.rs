//! The host attachments of the shown form: a display read of each image that the shell asks
//! for, fenced like the inbox's other reads.
//!
//! The shell sends `ShowAttachment` for one named attachment of the shown form. Only a
//! `HostAttachment` image of that form, on that form's host, is read. The read goes through
//! the core's Http effect with the bearer in its `Authorization` header, never in a URL. Its
//! reply is kept while the form is shown and dropped when the form leaves; the shell then
//! revokes its object URL. A refusal of the current credential ends the identity. A refusal
//! of a superseded credential changes nothing: a rotation retires the read in flight and
//! reads again with the new credential.

pub use crate::app::media::{AttachmentState, Bytes, Fetched};
use crux_core::Command;
use dogsled_contract::NoError;
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::{
    AttachmentKey, Effect, Event, Fence, Model, QuestionKey, render,
    resolve::{self, Resolved},
};
use crate::{
    app::{Event as AppEvent, session},
    messages,
    region::RequestError,
    request_failure::RequestFailure,
};

/// One attachment of the shown form, for the shell's object URL.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttachmentView {
    pub key: AttachmentKey,
    pub state: AttachmentState,
}

/// The attachments that the shell asked for, by key.
#[derive(Default)]
pub(super) struct Media {
    wanted: BTreeMap<AttachmentKey, Wanted>,
}

struct Wanted {
    /// The read in flight: its request and its credential.
    request: Option<(u64, u64)>,
    outcome: Option<Result<(String, Bytes), RequestError>>,
}

/// The attachments that the shown form names, as `(question, host, name)`.
fn named(model: &Model) -> Vec<AttachmentKey> {
    let Resolved::Question(wanted) = resolve::resolve(model) else {
        return Vec::new();
    };
    let Some(pending) = resolve::find(model, &wanted) else {
        return Vec::new();
    };
    let question = QuestionKey {
        host: pending.host.clone(),
        id: pending.id.clone(),
    };
    super::form::attachments(pending)
        .map(|name| AttachmentKey {
            question: question.clone(),
            name: name.to_owned(),
        })
        .collect()
}

/// "Show this attachment": only one that the shown form names.
pub(super) fn show(model: &mut Model, key: AttachmentKey) -> Command<Effect, AppEvent> {
    if model.inbox.media.wanted.contains_key(&key) || !named(model).contains(&key) {
        return Command::done();
    }
    model.inbox.media.wanted.insert(
        key,
        Wanted {
            request: None,
            outcome: None,
        },
    );
    render()
}

/// After each event: forget the attachments that the shown form no longer names, and read
/// each wanted one that has no outcome and no read with the current credential.
pub(super) fn sync(model: &mut Model) -> Command<Effect, AppEvent> {
    let named = named(model);
    let before = model.inbox.media.wanted.len();
    model
        .inbox
        .media
        .wanted
        .retain(|key, _| named.contains(key));
    let pruned = model.inbox.media.wanted.len() != before;
    let credential = model.session.credential();
    let due: Vec<AttachmentKey> = model
        .inbox
        .media
        .wanted
        .iter()
        .filter(|(key, wanted)| {
            wanted.outcome.is_none()
                && wanted
                    .request
                    .is_none_or(|(_, sent_with)| sent_with != credential)
                && resolve::readable(model, &key.question.host)
        })
        .map(|(key, _)| key.clone())
        .collect();
    let mut command = if pruned { render() } else { Command::done() };
    for key in due {
        command = command.and(read(model, key));
    }
    command
}

fn read(model: &mut Model, key: AttachmentKey) -> Command<Effect, AppEvent> {
    let credential = model.session.credential();
    let request = model.inbox.next_request();
    let fence = Fence {
        request,
        identity: model.inbox.identity,
        credential,
    };
    if let Some(wanted) = model.inbox.media.wanted.get_mut(&key) {
        wanted.request = Some((request, credential));
    }
    crate::app::media::get(model, &key.question.host, &key.name, {
        let key = key.clone();
        move |fetched| {
            AppEvent::Inbox(Event::AttachmentRead {
                fence,
                key,
                fetched: Box::new(fetched),
            })
        }
    })
}

/// The reply of the read in flight for `key`, for its identity. A reply of a retired read,
/// a refusal included, changes nothing.
pub(super) fn read_done(
    model: &mut Model,
    fence: Fence,
    key: &AttachmentKey,
    fetched: Fetched,
) -> Command<Effect, AppEvent> {
    let current = model.session.credential();
    let identity = model.inbox.identity;
    let Some(wanted) = model.inbox.media.wanted.get_mut(key).filter(|wanted| {
        fence.identity == identity
            && wanted
                .request
                .is_some_and(|(request, _)| request == fence.request)
    }) else {
        return Command::done();
    };
    wanted.request = None;
    let refused = match fetched {
        Fetched::Image {
            content_type,
            bytes,
        } => {
            wanted.outcome = Some(Ok((content_type, bytes)));
            None
        }
        Fetched::SignedOut => Some(RequestFailure::<NoError>::SignedOut {
            message: String::new(),
        }),
        Fetched::Denied => Some(RequestFailure::<NoError>::Denied {
            message: String::new(),
        }),
        Fetched::Failed => {
            wanted.outcome = Some(Err(failed()));
            None
        }
    };
    match refused {
        // A refusal of the current credential ends the identity.
        Some(refused) if fence.credential == current => session::refused(model, refused),
        // A superseded credential's refusal: the next sync reads with the current one.
        Some(_) => Command::done(),
        None => render(),
    }
}

fn failed() -> RequestError {
    RequestError::Unavailable {
        view: messages::error("Image not available", "", None),
        message: String::new(),
    }
}

/// The shown form's attachments, in the order that the shell asked for them.
pub(super) fn view(model: &Model) -> Vec<AttachmentView> {
    model
        .inbox
        .media
        .wanted
        .iter()
        .map(|(key, wanted)| AttachmentView {
            key: key.clone(),
            state: match &wanted.outcome {
                None => AttachmentState::Loading,
                Some(Ok((content_type, bytes))) => AttachmentState::Ready {
                    content_type: content_type.clone(),
                    bytes: bytes.clone(),
                },
                Some(Err(error)) => AttachmentState::Failed(error.clone()),
            },
        })
        .collect()
}
