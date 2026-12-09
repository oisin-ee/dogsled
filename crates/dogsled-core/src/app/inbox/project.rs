//! The inbox view: only the resolved detail, and the feedback of inline keys.

use dogsled_contract::questions::Pending;

use super::{
    AgentKey, FormView, InboxView, KeyFeedback, Model, PromptView, QuestionDetail, QuestionKey,
    QuestionStatus, ReviewRef, form, prompt,
    resolve::{self, Resolved, Wanted},
    writes,
};
use crate::region::Submission;

/// The footer of a form that cannot answer or reject.
const STALE: &str = "Last known question. Answers are disabled until it is confirmed.";

pub(super) fn view(model: &Model) -> InboxView {
    let inbox = &model.inbox;
    let mut view = InboxView {
        generation: inbox.generation,
        question: None,
        review: None,
        prompt: None,
        keys: inbox
            .keys
            .iter()
            .map(|(target, write)| KeyFeedback {
                target: target.clone(),
                state: write.state.clone(),
            })
            .collect(),
        attachments: super::media::view(model),
    };
    match resolve::resolve(model) {
        Resolved::None => {
            // A direct link can be confirmed absent before it ever showed a form. An
            // automatic lead with no pending work still resolves to ordinary Chat.
            if let Some(wanted) = resolve::reading(model).filter(|wanted| wanted.id.is_some()) {
                view.question = Some(question(model, &wanted));
            }
        }
        Resolved::Question(wanted) => view.question = Some(question(model, &wanted)),
        Resolved::Review(target, id) => view.review = Some(ReviewRef { target, id }),
        Resolved::Ask { .. } => {}
        Resolved::Prompt(target) => view.prompt = Some(prompt_view(model, target)),
    }
    view
}

/// The shown form's age label, for the clock.
pub(super) fn age(model: &Model) -> Option<String> {
    let Resolved::Question(wanted) = resolve::resolve(model) else {
        return None;
    };
    let pending = resolve::find(model, &wanted)?;
    form_age(model, pending)
}

fn form_age(model: &Model, pending: &Pending) -> Option<String> {
    model
        .inbox
        .now_ms
        .map(|now| form::age(now.saturating_sub(pending.created_ms)))
}

fn question(model: &Model, wanted: &Wanted) -> QuestionDetail {
    let form = resolve::find(model, wanted).map(|pending| form_view(model, pending));
    let list = model
        .inbox
        .list
        .as_ref()
        .filter(|list| list.key.host == wanted.host);
    let status = match list {
        Some(list) if list.confirmed && form.is_some() => QuestionStatus::Ready,
        Some(list) if list.confirmed => {
            QuestionStatus::Absent("This question is no longer waiting for an answer.".to_owned())
        }
        Some(list) if list.request.is_some() => QuestionStatus::Loading,
        Some(super::reads::List {
            error: Some(error), ..
        }) => QuestionStatus::Failed(error.clone()),
        _ if !resolve::readable(model, &wanted.host) => QuestionStatus::Delayed(format!(
            "Updates from {} are delayed. The question loads when they resume.",
            wanted.host
        )),
        _ => QuestionStatus::Loading,
    };
    QuestionDetail {
        host: wanted.host.clone(),
        pane: wanted.pane.clone(),
        id: wanted.id.clone(),
        status,
        form,
    }
}

fn form_view(model: &Model, pending: &Pending) -> FormView {
    let inbox = &model.inbox;
    let key = QuestionKey {
        host: pending.host.clone(),
        id: pending.id.clone(),
    };
    let questions = &pending.questions.questions;
    let draft = inbox.drafts.get(&form::FormKey::of(pending));
    let initial;
    let values = if let Some(draft) = draft {
        &draft.values
    } else {
        initial = form::initial(questions);
        &initial
    };
    let attempted = draft.is_some_and(|draft| draft.attempted);
    let (answered, total) = form::answered(questions, values);
    let writable = resolve::form_writable(model, pending);
    let write = inbox.write.as_ref().filter(|write| write.question == key);
    let dismiss = super::dismiss::detail(
        model,
        dogsled_contract::inbox::InboxKind::Question,
        &key.host,
        &pending.pane,
        &key.id,
    );
    let state = if write.is_some() {
        Submission::Pending
    } else {
        inbox
            .failure
            .as_ref()
            .filter(|(question, _)| *question == key)
            .map_or(Submission::Idle, |(_, error)| {
                Submission::Failed(error.clone())
            })
    };
    FormView {
        pane: pending.pane.clone(),
        title: form::title(pending),
        description: pending.questions.description.clone(),
        age: form_age(model, pending),
        fields: form::fields(pending, values, attempted),
        answered,
        total,
        reason: draft.map(|draft| draft.reason.clone()).unwrap_or_default(),
        write: state,
        rejecting: write.is_some_and(|write| write.reject),
        dismiss,
        writable,
        stale: (!writable).then(|| STALE.to_owned()),
        question: key,
    }
}

/// The shown prompt: its draft, its panel key and its reply feedback are those of its current
/// instance only, never of another agent that was at this pane.
fn prompt_view(model: &Model, target: AgentKey) -> PromptView {
    let inbox = &model.inbox;
    let terminal = resolve::terminal(model, &target);
    let writable = inbox.screen_writable() && resolve::prompt_writable(model, &target);
    let instance = writes::instance(model, &target);
    let mine = |other: &prompt::Instance| instance.as_ref() == Some(other);
    let key_write = inbox
        .prompt
        .key
        .as_ref()
        .filter(|write| mine(&write.instance))
        .map(|write| write.state.clone())
        .unwrap_or_default();
    let busy = inbox
        .prompt
        .key
        .as_ref()
        .is_some_and(|write| write.state == Submission::Pending);
    let session = resolve::selected_session(model, &target);
    let screen = inbox
        .prompt
        .screen
        .as_ref()
        .filter(|shown| shown.target == target && session == Some(shown.session.as_str()))
        .map(|shown| shown.text.clone());
    let reply_write = match (&inbox.prompt.reply, &inbox.prompt.reply_failure) {
        (Some(reply), _) if mine(&reply.instance) => Submission::Pending,
        (_, Some((failed, error))) if mine(failed) => Submission::Failed(error.clone()),
        _ => Submission::Idle,
    };
    PromptView {
        title: prompt::title(terminal.prompt.as_ref()),
        screen_refresh: inbox.screen_refresh.clone(),
        screen_note: if !inbox.readable {
            Some("Screen updates are delayed until the host is available.".to_owned())
        } else if screen.is_none() && inbox.screen_refresh == crate::region::Refresh::Idle {
            Some("Agent screen is not available yet.".to_owned())
        } else {
            None
        },
        screen,
        keys: prompt::panel_keys(terminal.prompt.as_ref())
            .into_iter()
            .map(|mut key| {
                key.allowed &= writable && !busy;
                key
            })
            .collect(),
        reply: instance
            .as_ref()
            .and_then(|instance| inbox.prompt.replies.get(instance))
            .cloned()
            .unwrap_or_default(),
        reply_write,
        key_write,
        writable,
        target,
    }
}
