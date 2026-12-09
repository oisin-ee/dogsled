//! The composer's command menu lists the commands a live Pi session runs from its prompt.
//! Pi loads some of them after its session starts, so each opening asks Pi for a fresh
//! report. The menu shows the last report meanwhile and keeps it when a report fails.

use super::{Cmd, Completion, Key, Model, Region, Stamp, completed, path, render};
use crate::{api_request, request_failure::RequestFailure};
use dogsled_contract::{
    endpoints::{RefreshAgentSettings, SettingsRefusal},
    models::{AgentSettings, CommandSource, SessionCommand},
};
use facet::Facet;
use serde::{Deserialize, Serialize};

/// The menu never lists more rows than an owner can scan.
const LIMIT: usize = 100;

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum CommandKind {
    /// A command that a Pi extension registers. The name is not `Extension`,
    /// because the Swift shell cannot declare a case named `extension`.
    Command,
    Prompt,
    Skill,
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandChoice {
    /// The name without the slash. Choosing it makes the draft `/name `.
    pub name: String,
    pub description: Option<String>,
    pub kind: CommandKind,
}
/// Present while the draft is a slash and a name, and Pi has commands to offer for it.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandMenu {
    pub query: String,
    pub choices: Vec<CommandChoice>,
    /// Pi has not reported its commands for this session yet.
    pub loading: bool,
}

#[derive(Default)]
pub(super) struct State {
    key: Option<Key>,
    commands: Vec<SessionCommand>,
    reported: bool,
    open: bool,
    refresh: Option<Stamp>,
}

/// The name typed after a leading slash, before any whitespace ends the command name.
fn query(text: &str) -> Option<&str> {
    text.strip_prefix('/')
        .filter(|name| !name.contains(char::is_whitespace))
}
/// Name prefix, then a `:`-separated part's prefix (`res` finds `skill:research`), then any
/// part of the name, then the description. Pi's order holds within each rank.
fn rank(command: &SessionCommand, needle: &str) -> Option<u8> {
    let name = command.name.to_lowercase();
    if name.starts_with(needle) {
        Some(0)
    } else if name.split(':').any(|part| part.starts_with(needle)) {
        Some(1)
    } else if name.contains(needle) {
        Some(2)
    } else {
        command
            .description
            .as_ref()
            .is_some_and(|d| d.to_lowercase().contains(needle))
            .then_some(3)
    }
}
fn choices(commands: &[SessionCommand], query: &str) -> Vec<CommandChoice> {
    let needle = query.to_lowercase();
    let mut ranked = commands
        .iter()
        .filter_map(|c| rank(c, &needle).map(|r| (r, c)))
        .collect::<Vec<_>>();
    ranked.sort_by_key(|(r, _)| *r);
    ranked
        .into_iter()
        .take(LIMIT)
        .map(|(_, c)| CommandChoice {
            name: c.name.clone(),
            description: c.description.clone(),
            kind: match c.source {
                CommandSource::Extension => CommandKind::Command,
                CommandSource::Prompt => CommandKind::Prompt,
                CommandSource::Skill => CommandKind::Skill,
            },
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, description: Option<&str>) -> SessionCommand {
        SessionCommand {
            name: name.into(),
            description: description.map(Into::into),
            source: CommandSource::Extension,
        }
    }

    #[test]
    fn a_query_ranks_name_part_and_description_matches_in_pi_order() {
        assert_eq!(query("/skill:res"), Some("skill:res"));
        assert_eq!(query("/"), Some(""));
        assert_eq!(query("/review the diff"), None);
        assert_eq!(query("review"), None);
        let commands = [
            command("dogsled", Some("Open the research panel")),
            command("skill:research", None),
            command("prereview", None),
            command("review", None),
        ];
        let names = |query| {
            choices(&commands, query)
                .into_iter()
                .map(|c| c.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("RE"),
            ["review", "skill:research", "prereview", "dogsled"]
        );
        assert_eq!(names("").len(), 4);
        assert!(names("missing").is_empty());
    }
}
