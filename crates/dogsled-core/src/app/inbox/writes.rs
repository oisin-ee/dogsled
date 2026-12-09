//! The owner's writes on a terminal prompt: one key and a reply. Each write is
//! checked at event time and sent at most once.

use crux_core::Command;
use dogsled_contract::{
    NoError,
    agents::{KeysBody, PromptBody},
    endpoints::{AgentPath, SendAgentKeys, SendPromptReply},
};

use super::{AgentKey, Effect, Event, Fence, Model, prompt, render, resolve};
use crate::{
    api_request,
    app::{Event as AppEvent, session},
    messages,
    region::{RequestError, Submission},
    request_failure::RequestFailure,
};

/// The newest Home inline key of one target.
pub(super) struct KeyWrite {
    request: u64,
    credential: u64,
    pub(super) state: Submission,
}

/// A refusal of the identity, as the session policy takes it.
pub(super) fn refusal<D>(failure: &RequestFailure<D>) -> Option<RequestFailure<NoError>> {
    match failure {
        RequestFailure::SignedOut { .. } => Some(RequestFailure::SignedOut {
            message: String::new(),
        }),
        RequestFailure::Denied { .. } => Some(RequestFailure::Denied {
            message: String::new(),
        }),
        _ => None,
    }
}

fn error(title: &str, description: &str) -> RequestError {
    RequestError::Unavailable {
        view: messages::error(title, description, None),
        message: String::new(),
    }
}

/// Why a write failed: refused (nothing applied), or unconfirmed.
fn write_failed<D>(failure: &RequestFailure<D>, title: &str) -> RequestError {
    match failure {
        RequestFailure::SignedOut { .. }
        | RequestFailure::Denied { .. }
        | RequestFailure::NotFound
        | RequestFailure::BadInput { .. }
        | RequestFailure::RateLimited { .. }
        | RequestFailure::Declared(_) => error(title, "The service refused it. Nothing was sent."),
        RequestFailure::Unavailable { .. }
        | RequestFailure::Malformed { .. }
        | RequestFailure::Transport { .. } => {
            error(title, "Response not confirmed. Check before sending again.")
        }
    }
}

/// The current prompt instance of `target`: its detail session, while the selection holds an
/// available one. It survives a loss, so the draft stays readable.
pub(super) fn instance(model: &Model, target: &AgentKey) -> Option<prompt::Instance> {
    resolve::selected_session(model, target).map(|session| prompt::Instance {
        target: target.clone(),
        session: session.to_owned(),
    })
}

/// The shown prompt's instance, if `target` is the shown prompt and `generation` is current.
fn shown_prompt(model: &Model, target: &AgentKey, generation: u64) -> Option<prompt::Instance> {
    (generation == model.inbox.generation
        && resolve::resolve(model) == resolve::Resolved::Prompt(target.clone()))
    .then(|| instance(model, target))
    .flatten()
}

/// One key of the shown prompt's panel: only a key that the panel offers for the prompt that
/// the intent's generation showed, while its detail session is current.
pub(super) fn send_key(
    model: &mut Model,
    target: AgentKey,
    key: String,
    generation: u64,
) -> Command<Effect, AppEvent> {
    let Some(instance) = shown_prompt(model, &target, generation) else {
        return Command::done();
    };
    let busy = model
        .inbox
        .prompt
        .key
        .as_ref()
        .is_some_and(|write| write.state == Submission::Pending);
    if busy
        || !resolve::prompt_writable(model, &target)
        || !prompt::panel_offers(resolve::terminal(model, &target).prompt.as_ref(), &key)
    {
        return Command::done();
    }
    let credential = model.session.identity();
    let inbox = &mut model.inbox;
    let request = inbox.next_request();
    inbox.prompt.key = Some(prompt::KeyWrite {
        request,
        credential,
        instance,
        state: Submission::Pending,
    });
    key_request(model, request, credential, target, key, false)
}

/// One option key of a Home card's first item, without navigating or selecting.
pub(super) fn inline_key(
    model: &mut Model,
    item: &super::ItemKey,
    key: String,
) -> Command<Effect, AppEvent> {
    let target = AgentKey {
        host: item.host.clone(),
        pane: item.pane.clone(),
    };
    let busy = model
        .inbox
        .keys
        .get(&target)
        .is_some_and(|write| write.state == Submission::Pending);
    if busy || !resolve::inline_key(model, item, &key) {
        return Command::done();
    }
    let credential = model.session.identity();
    let inbox = &mut model.inbox;
    let request = inbox.next_request();
    inbox.keys.insert(
        target.clone(),
        KeyWrite {
            request,
            credential,
            state: Submission::Pending,
        },
    );
    key_request(model, request, credential, target, key, true)
}

fn key_request(
    model: &Model,
    request: u64,
    credential: u64,
    target: AgentKey,
    key: String,
    inline: bool,
) -> Command<Effect, AppEvent> {
    let fence = Fence {
        request,
        identity: model.inbox.identity,
        credential,
    };
    let path = AgentPath {
        host: target.host.clone(),
        pane: target.pane.clone(),
    };
    api_request::portal_write::<SendAgentKeys, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &KeysBody { keys: vec![key] },
        move |result| {
            AppEvent::Inbox(Event::KeySent {
                fence,
                target,
                inline,
                result: Box::new(result),
            })
        },
    )
    .and(render())
}

/// A 202 accepts the key; it does not say that the agent unblocked.
pub(super) fn key_sent(
    model: &mut Model,
    fence: Fence,
    target: &AgentKey,
    inline: bool,
    result: Result<(), RequestFailure<NoError>>,
) -> Command<Effect, AppEvent> {
    let current = model.session.identity();
    let inbox = &mut model.inbox;
    let identity = inbox.identity;
    let state = if inline {
        inbox
            .keys
            .get_mut(target)
            .filter(|write| fence.identity == identity && write.request == fence.request)
            .map(|write| (write.credential, &mut write.state))
    } else {
        inbox
            .prompt
            .key
            .as_mut()
            .filter(|write| {
                fence.identity == identity
                    && write.request == fence.request
                    && write.instance.target == *target
            })
            .map(|write| (write.credential, &mut write.state))
    };
    let Some((sent_with, state)) = state else {
        return Command::done();
    };
    match result {
        Ok(()) => {
            if inline {
                inbox.keys.remove(target);
            } else {
                inbox.prompt.key = None;
            }
        }
        Err(failure) => {
            if let Some(refused) = refusal(&failure)
                && sent_with == current
            {
                return session::refused(model, refused);
            }
            *state = Submission::Failed(write_failed(&failure, "Could not send the key"));
        }
    }
    render()
}

/// The shown prompt's reply draft. An edit of a prompt that is no longer shown, or of a view
/// before the prompt's instance changed, changes nothing.
pub(super) fn edit_reply(
    model: &mut Model,
    target: &AgentKey,
    text: String,
    generation: u64,
) -> Command<Effect, AppEvent> {
    let Some(instance) = shown_prompt(model, target, generation) else {
        return Command::done();
    };
    model.inbox.prompt.replies.insert(instance, text);
    render()
}

/// Send the reply draft to the shown prompt, with `reply: true`. The draft clears; a failure
/// restores it into the same instance's draft, unless the owner typed again.
pub(super) fn send_reply(
    model: &mut Model,
    target: AgentKey,
    generation: u64,
) -> Command<Effect, AppEvent> {
    let Some(instance) = shown_prompt(model, &target, generation) else {
        return Command::done();
    };
    let inbox = &model.inbox;
    let text = inbox
        .prompt
        .replies
        .get(&instance)
        .filter(|text| !text.trim().is_empty())
        .cloned();
    let Some(text) =
        text.filter(|_| inbox.prompt.reply.is_none() && resolve::prompt_writable(model, &target))
    else {
        return Command::done();
    };
    let credential = model.session.identity();
    let inbox = &mut model.inbox;
    let request = inbox.next_request();
    inbox.prompt.replies.remove(&instance);
    inbox.prompt.reply_failure = None;
    inbox.prompt.reply = Some(prompt::ReplyWrite {
        request,
        credential,
        instance,
        text: text.clone(),
    });
    let fence = Fence {
        request,
        identity: inbox.identity,
        credential,
    };
    let path = AgentPath {
        host: target.host.clone(),
        pane: target.pane.clone(),
    };
    api_request::portal_write::<SendPromptReply, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &PromptBody { text, reply: true },
        move |result| {
            AppEvent::Inbox(Event::ReplySent {
                fence,
                target,
                result: Box::new(result.map_err(reply_failure)),
            })
        },
    )
    .and(render())
}

// A 409 cannot authorize resending a terminal reply. For reply:true it remains
// an ordinary refusal, as on the original S2 endpoint.
fn reply_failure(
    failure: RequestFailure<dogsled_contract::endpoints::BlockedNonReply>,
) -> RequestFailure<NoError> {
    use RequestFailure as F;
    match failure {
        F::Declared(_) => F::BadInput {
            message: String::new(),
        },
        F::BadInput { message } => F::BadInput { message },
        F::NotFound => F::NotFound,
        F::SignedOut { message } => F::SignedOut { message },
        F::Denied { message } => F::Denied { message },
        F::RateLimited { message } => F::RateLimited { message },
        F::Unavailable { message } => F::Unavailable { message },
        F::Transport { cause } => F::Transport { cause },
        F::Malformed { cause } => F::Malformed { cause },
    }
}

/// The reply of the prompt reply in flight. A failure restores the text and shows its error on
/// the instance that it was sent to, never on another agent at that pane.
pub(super) fn reply_sent(
    model: &mut Model,
    fence: Fence,
    target: &AgentKey,
    result: Result<(), RequestFailure<NoError>>,
) -> Command<Effect, AppEvent> {
    let current = model.session.identity();
    let inbox = &mut model.inbox;
    let identity = inbox.identity;
    let Some(reply) = inbox.prompt.reply.take_if(|reply| {
        fence.identity == identity
            && reply.request == fence.request
            && reply.instance.target == *target
    }) else {
        return Command::done();
    };
    if let Err(failure) = result {
        if let Some(refused) = refusal(&failure)
            && reply.credential == current
        {
            return session::refused(model, refused);
        }
        let draft = inbox
            .prompt
            .replies
            .entry(reply.instance.clone())
            .or_default();
        if draft.is_empty() {
            *draft = reply.text;
        }
        inbox.prompt.reply_failure = Some((
            reply.instance,
            write_failed(&failure, "Could not send the reply"),
        ));
    }
    render()
}
