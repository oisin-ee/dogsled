//! Shared filtering and presentation for the Pi slash-command menus.

use dogsled_contract::models::{CommandSource, SessionCommand};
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
    pub notice: Option<CommandNotice>,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum CommandNotice {
    NoLiveSession(String),
    Unavailable(String),
}

/// The name typed after a leading slash, before any whitespace ends the command name.
pub(super) fn query(text: &str) -> Option<&str> {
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
pub(super) fn choices(commands: &[SessionCommand], query: &str) -> Vec<CommandChoice> {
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
