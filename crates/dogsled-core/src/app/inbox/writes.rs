//! The owner's writes: edits, answer, rejection, one key and a prompt reply. Each write is
//! checked at event time and sent at most once.

use crux_core::Command;
use dogsled_contract::{
    NoError,
    agents::{KeysBody, PromptBody},
    endpoints::{
        AgentPath, AnswerQuestion, QuestionPath, RejectQuestion, SendAgentKeys, SendPromptReply,
    },
    questions::{AnswerBody, Answered, Pending, Question, Rejected, Rejection},
};

use super::{
    AgentKey, Effect, Event, Fence, Model, QuestionKey, Resolution, form, prompt, render,
    resolve::{self, Resolved},
};
use crate::{
    api_request,
    app::{Event as AppEvent, session},
    messages,
    region::{RequestError, Submission},
    request_failure::RequestFailure,
};

/// The answer or rejection in flight. One latch for both.
pub(super) struct FormWrite {
    request: u64,
    credential: u64,
    pub(super) question: QuestionKey,
    form: form::FormKey,
    pub(super) reject: bool,
}

/// The newest key of one target.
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

/// Why a write failed: refused (nothing applied), renewed sign-in, or unconfirmed.
fn write_failed<D>(failure: &RequestFailure<D>, title: &str) -> RequestError {
    match failure {
        RequestFailure::SignedOut { .. } | RequestFailure::Denied { .. } => error(
            title,
            "Your sign-in was renewed while this was sent. Nothing was sent; send it again.",
        ),
        RequestFailure::NotFound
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

/// The form that the detail shows now, if it is `question`.
fn shown<'a>(model: &'a Model, question: &QuestionKey) -> Option<&'a Pending> {
    let Resolved::Question(wanted) = resolve::resolve(model) else {
        return None;
    };
    resolve::find(model, &wanted)
        .filter(|pending| pending.host == question.host && pending.id == question.id)
}

/// Edit one field of the shown form's draft. Another form's draft never changes.
pub(super) fn edit(
    model: &mut Model,
    question: &QuestionKey,
    field: &str,
    change: impl FnOnce(&mut form::Values, &Question) -> bool,
) -> Command<Effect, AppEvent> {
    let Some(pending) = shown(model, question) else {
        return Command::done();
    };
    let Some(field) = pending
        .questions
        .questions
        .iter()
        .find(|candidate| candidate.id == field)
        .cloned()
    else {
        return Command::done();
    };
    let key = form::FormKey::of(pending);
    let fresh = form::Draft::new(pending);
    let draft = model.inbox.drafts.entry(key).or_insert(fresh);
    if change(&mut draft.values, &field) {
        render()
    } else {
        Command::done()
    }
}

pub(super) fn edit_reason(
    model: &mut Model,
    question: &QuestionKey,
    reason: String,
) -> Command<Effect, AppEvent> {
    let Some(pending) = shown(model, question) else {
        return Command::done();
    };
    let key = form::FormKey::of(pending);
    let fresh = form::Draft::new(pending);
    model.inbox.drafts.entry(key).or_insert(fresh).reason = reason;
    render()
}

/// The shown form, if the intent's generation is current, no write is in flight and the form
/// is confirmed: with its draft.
fn writable(
    model: &Model,
    question: &QuestionKey,
    generation: u64,
) -> Option<(Pending, form::Draft)> {
    let pending = shown(model, question)?;
    let inbox = &model.inbox;
    if generation != inbox.generation
        || inbox.write.is_some()
        || !resolve::form_writable(model, pending)
    {
        return None;
    }
    let draft = inbox
        .drafts
        .get(&form::FormKey::of(pending))
        .cloned()
        .unwrap_or_else(|| form::Draft::new(pending));
    Some((pending.clone(), draft))
}

fn begin(model: &mut Model, pending: &Pending, reject: bool) -> (Fence, QuestionPath) {
    let credential = model.session.credential();
    let inbox = &mut model.inbox;
    let request = inbox.next_request();
    let question = QuestionKey {
        host: pending.host.clone(),
        id: pending.id.clone(),
    };
    inbox.failure = None;
    inbox.write = Some(FormWrite {
        request,
        credential,
        question,
        form: form::FormKey::of(pending),
        reject,
    });
    let fence = Fence {
        request,
        identity: inbox.identity,
        credential,
    };
    let path = QuestionPath {
        host: pending.host.clone(),
        id: pending.id.clone(),
    };
    (fence, path)
}

/// "Send answers": one answer per answer field, in form order. A selected Other needs its
/// answer first.
pub(super) fn submit(
    model: &mut Model,
    question: QuestionKey,
    generation: u64,
) -> Command<Effect, AppEvent> {
    let Some((pending, mut draft)) = writable(model, &question, generation) else {
        return Command::done();
    };
    let questions = &pending.questions.questions;
    if form::missing_other(questions, &draft.values) {
        draft.attempted = true;
        model
            .inbox
            .drafts
            .insert(form::FormKey::of(&pending), draft);
        return render();
    }
    let body = AnswerBody {
        responses: form::responses(questions, &draft.values),
    };
    let (fence, path) = begin(model, &pending, false);
    api_request::portal_write::<AnswerQuestion, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &body,
        move |result| {
            AppEvent::Inbox(Event::Resolved {
                fence,
                question,
                outcome: Box::new(Resolution::Answer(result)),
            })
        },
    )
    .and(render())
}

/// "Reject questions": only the reason, which may be empty. It checks no field.
pub(super) fn reject(
    model: &mut Model,
    question: QuestionKey,
    generation: u64,
) -> Command<Effect, AppEvent> {
    let Some((pending, draft)) = writable(model, &question, generation) else {
        return Command::done();
    };
    let body = Rejection {
        reason: draft.reason,
    };
    let (fence, path) = begin(model, &pending, true);
    api_request::portal_write::<RejectQuestion, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &body,
        move |result| {
            AppEvent::Inbox(Event::Resolved {
                fence,
                question,
                outcome: Box::new(Resolution::Reject(result)),
            })
        },
    )
    .and(render())
}

/// The reply of the write in flight. A saved or a closed question leaves the detail: the next
/// request, or the conversation, takes its place. Any other failure keeps the draft.
pub(super) fn resolved(
    model: &mut Model,
    fence: Fence,
    question: &QuestionKey,
    outcome: Resolution,
) -> Command<Effect, AppEvent> {
    let current = model.session.credential();
    let inbox = &mut model.inbox;
    let identity = inbox.identity;
    let Some(write) = inbox.write.take_if(|write| {
        fence.identity == identity && write.request == fence.request && write.question == *question
    }) else {
        return Command::done();
    };
    let title = if write.reject {
        "Could not reject the questions"
    } else {
        "Could not send the answers"
    };
    let unconfirmed = || {
        error(
            title,
            "Response not confirmed. Check the question before submitting again.",
        )
    };
    let failure = match outcome {
        Resolution::Answer(Ok(Answered { id, answered: true }))
        | Resolution::Reject(Ok(Rejected { id, rejected: true }))
            if id == question.id =>
        {
            None
        }
        Resolution::Answer(Ok(_)) | Resolution::Reject(Ok(_)) => Some(unconfirmed()),
        // Closed elsewhere: it leaves, without saying that this client saved it.
        Resolution::Answer(Err(RequestFailure::Declared(_)))
        | Resolution::Reject(Err(RequestFailure::Declared(_))) => None,
        Resolution::Answer(Err(failure)) | Resolution::Reject(Err(failure)) => {
            if let Some(refused) = refusal(&failure)
                && write.credential == current
            {
                return session::refused(model, refused);
            }
            Some(write_failed(&failure, title))
        }
    };
    match failure {
        None => {
            inbox.drafts.remove(&write.form);
            inbox.resolved.insert(question.clone());
            inbox.settled = inbox.settled.wrapping_add(1);
        }
        Some(error) => inbox.failure = Some((question.clone(), error)),
    }
    render()
}

/// One key to `target`'s terminal, from a Home card or the shown prompt, without navigating.
pub(super) fn send_key(
    model: &mut Model,
    target: AgentKey,
    key: String,
    generation: u64,
) -> Command<Effect, AppEvent> {
    let busy = model
        .inbox
        .keys
        .get(&target)
        .is_some_and(|write| write.state == Submission::Pending);
    let panel = resolve::resolve(model) == Resolved::Prompt(target.clone())
        && resolve::prompt_writable(model, &target)
        && prompt::panel_offers(resolve::terminal(model, &target).prompt.as_ref(), &key);
    if generation != model.inbox.generation
        || busy
        || !(panel || resolve::inline_key(model, &target, &key))
    {
        return Command::done();
    }
    let credential = model.session.credential();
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
    let fence = Fence {
        request,
        identity: inbox.identity,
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
    result: Result<(), RequestFailure<NoError>>,
) -> Command<Effect, AppEvent> {
    let current = model.session.credential();
    let inbox = &mut model.inbox;
    let identity = inbox.identity;
    let Some(write) = inbox
        .keys
        .get_mut(target)
        .filter(|write| fence.identity == identity && write.request == fence.request)
    else {
        return Command::done();
    };
    match result {
        Ok(()) => {
            inbox.keys.remove(target);
        }
        Err(failure) => {
            if let Some(refused) = refusal(&failure)
                && write.credential == current
            {
                return session::refused(model, refused);
            }
            write.state = Submission::Failed(write_failed(&failure, "Could not send the key"));
        }
    }
    render()
}

pub(super) fn edit_reply(
    model: &mut Model,
    target: AgentKey,
    text: String,
) -> Command<Effect, AppEvent> {
    model.inbox.prompt.replies.insert(target, text);
    render()
}

/// Send the reply draft to the shown prompt, with `reply: true`. The draft clears; a failure
/// restores it unless the owner typed again.
pub(super) fn send_reply(
    model: &mut Model,
    target: AgentKey,
    generation: u64,
) -> Command<Effect, AppEvent> {
    let shown = resolve::resolve(model) == Resolved::Prompt(target.clone());
    let inbox = &model.inbox;
    let text = inbox
        .prompt
        .replies
        .get(&target)
        .filter(|text| !text.trim().is_empty())
        .cloned();
    let Some(text) = text.filter(|_| {
        shown
            && generation == inbox.generation
            && inbox.prompt.reply.is_none()
            && resolve::prompt_writable(model, &target)
    }) else {
        return Command::done();
    };
    let credential = model.session.credential();
    let inbox = &mut model.inbox;
    let request = inbox.next_request();
    inbox.prompt.replies.remove(&target);
    inbox.prompt.reply_failure = None;
    inbox.prompt.reply = Some(prompt::ReplyWrite {
        request,
        credential,
        target: target.clone(),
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
                result: Box::new(result),
            })
        },
    )
    .and(render())
}

pub(super) fn reply_sent(
    model: &mut Model,
    fence: Fence,
    target: &AgentKey,
    result: Result<(), RequestFailure<NoError>>,
) -> Command<Effect, AppEvent> {
    let current = model.session.credential();
    let inbox = &mut model.inbox;
    let identity = inbox.identity;
    let Some(reply) = inbox.prompt.reply.take_if(|reply| {
        fence.identity == identity && reply.request == fence.request && reply.target == *target
    }) else {
        return Command::done();
    };
    if let Err(failure) = result {
        if let Some(refused) = refusal(&failure)
            && reply.credential == current
        {
            return session::refused(model, refused);
        }
        let draft = inbox.prompt.replies.entry(target.clone()).or_default();
        if draft.is_empty() {
            *draft = reply.text;
        }
        inbox.prompt.reply_failure = Some((
            target.clone(),
            write_failed(&failure, "Could not send the reply"),
        ));
    }
    render()
}
