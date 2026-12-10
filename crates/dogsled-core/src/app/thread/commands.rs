//! The composer's command menu lists the commands a live Pi session runs from its prompt.
//! Pi loads some of them after its session starts, so each opening asks Pi for a fresh
//! report. The menu shows the last report meanwhile and keeps it when a report fails.

use super::{Cmd, Completion, Key, Model, Region, Stamp, completed, path, render};
use crate::app::command_menu::{CommandMenu, choices, query};
use crate::{api_request, request_failure::RequestFailure};
use dogsled_contract::{
    endpoints::{RefreshAgentSettings, SettingsRefusal},
    models::{AgentSettings, SessionCommand},
};

#[derive(Default)]
pub(super) struct State {
    key: Option<Key>,
    commands: Vec<SessionCommand>,
    reported: bool,
    open: bool,
    refresh: Option<Stamp>,
}

/// Only a live Pi session runs these commands from its prompt.
fn offered(model: &Model) -> Option<Key> {
    let key = model.thread.key()?;
    (model.thread.wants(Region::Composer)
        && crate::app::inventory(model, &key.target)
            .is_some_and(|a| a.agent.as_deref() == Some("pi")))
    .then(|| key.clone())
}

pub(super) fn menu(model: &Model) -> Option<CommandMenu> {
    let state = &model.thread.commands;
    let key = state.key.as_ref()?;
    let draft = model.drafts.get(key)?;
    let query = query(&draft.text)?;
    let loading = !state.reported && state.refresh.is_some();
    let choices = choices(&state.commands, query);
    (loading || !choices.is_empty()).then(|| CommandMenu {
        query: query.to_owned(),
        choices,
        loading,
        notice: None,
    })
}

/// Opening the menu asks Pi once. Typing more of the name only filters the report.
pub(super) fn sync(model: &mut Model) -> Cmd {
    let key = offered(model);
    if model.thread.commands.key != key {
        model.thread.commands = State {
            key: key.clone(),
            ..State::default()
        };
    }
    let Some(key) = key else {
        return Cmd::done();
    };
    let typing = model
        .drafts
        .get(&key)
        .is_some_and(|d| query(&d.text).is_some());
    let writable = super::composer::writable(model, &key);
    let state = &mut model.thread.commands;
    if !typing || !writable {
        state.open = false;
        return Cmd::done();
    }
    if state.open {
        return Cmd::done();
    }
    state.open = true;
    if state.refresh.is_some() {
        return Cmd::done();
    }
    let stamp = model.thread.stamp(key.clone(), model.session.identity());
    model.thread.commands.refresh = Some(stamp.clone());
    api_request::portal_write::<RefreshAgentSettings, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path(&key),
        &(),
        move |r| completed(stamp, Completion::Commands(r)),
    )
    .and(render())
}

pub(super) fn received(
    model: &mut Model,
    stamp: &Stamp,
    result: Result<AgentSettings, RequestFailure<SettingsRefusal>>,
) -> Cmd {
    if model.thread.commands.refresh.as_ref() != Some(stamp) {
        return Cmd::done();
    }
    if let Err(f) = &result
        && let Some(c) = super::refusal(model, stamp, f)
    {
        return c;
    }
    let state = &mut model.thread.commands;
    state.refresh = None;
    state.reported = true;
    if let Ok(settings) = result {
        state.commands = settings.commands;
    }
    render()
}
