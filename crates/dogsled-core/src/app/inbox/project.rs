//! The inbox view: only the resolved prompt, and the feedback of inline keys.

use super::{
    AgentKey, InboxView, KeyFeedback, Model, PromptView, prompt,
    resolve::{self, Resolved},
    writes,
};
use crate::region::Submission;

pub(super) fn view(model: &Model) -> InboxView {
    let inbox = &model.inbox;
    let mut view = InboxView {
        generation: inbox.generation,
        prompt: None,
        keys: inbox
            .keys
            .iter()
            .map(|(target, write)| KeyFeedback {
                target: target.clone(),
                state: write.state.clone(),
            })
            .collect(),
    };
    if let Resolved::Prompt(target) = resolve::resolve(model) {
        view.prompt = Some(prompt_view(model, target));
    }
    view
}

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
