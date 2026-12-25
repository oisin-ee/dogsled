//! Header controls and the selected checkout’s shared files read. Only an explicit action writes.
use super::{
    AgentKey, Cmd, Completion, Key, Model, Region, Stamp, completed, connected, healthy, path,
    refusal, render,
};
use crate::{
    api_request,
    app::{inventory, selected_event},
    request_failure::RequestFailure,
};
use dogsled_contract::{
    NoError, RowView,
    agents::{KeysBody, RestartMark, RestartPhase},
    autonomy::AutonomyCause,
    endpoints::{CloseAgent, FocusAgent, GetAgentFiles, RestartAgent, RestartError, SendAgentKeys},
    files::FilesState,
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Action {
    Interrupt,
    Focus,
    Close,
    /// Restart the agent's Pi session when its turn ends, or retry its failed restart.
    Restart,
}
/// Where the selected agent's restart is, as its host published it.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestartNotice {
    pub title: String,
    /// Why the restart failed.
    pub cause: Option<String>,
    /// The end of Pi's output after a failed start.
    pub output: Option<String>,
    /// The command that resumes the session by hand in the agent's pane.
    pub resume: Option<String>,
}
impl RestartNotice {
    fn of(mark: &RestartMark) -> Self {
        let title = match mark.phase {
            // A retry runs only after Pi quit.
            RestartPhase::Quitting if mark.attempts > 1 => "Starting again on its session",
            RestartPhase::Requested | RestartPhase::Quitting => "Restarts after this turn",
            RestartPhase::Starting => "Starting again on its session",
            RestartPhase::Failed => "Restart failed",
        };
        let failed = mark.phase == RestartPhase::Failed;
        Self {
            title: title.into(),
            cause: mark.error.clone().filter(|_| failed),
            output: mark.output.clone().filter(|_| failed),
            resume: failed.then(|| mark.resume.clone()),
        }
    }
}
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub title: Option<String>,
    pub state: Option<String>,
    pub role: Option<String>,
    pub harness: Option<String>,
    pub branch: Option<String>,
    pub repository: Option<String>,
    pub ask_age: Option<String>,
    pub machine: Option<String>,
    pub model: Option<String>,
    pub autonomy: Option<String>,
    pub todos: Option<u64>,
    pub completed: Option<u64>,
    pub team: Option<u64>,
    pub pulls: Option<u64>,
    pub files: Option<u64>,
    pub decisions: Option<u32>,
    pub allowed: Vec<Action>,
    pub pending: Option<Action>,
    pub feedback: Option<super::ThreadError>,
    pub restart: Option<RestartNotice>,
}
#[derive(Default)]
pub(super) struct State {
    pending: BTreeMap<Key, (Stamp, Action)>,
    feedback: BTreeMap<Key, super::ThreadError>,
    capture: Option<(Key, crate::app::team::FileCapture)>,
    read: Option<FileRead>,
    /// Selected inventory state and the last detail frame seen when that state changed.
    inventory_state: Option<(String, u64)>,
}

pub(super) fn observe_inventory(model: &mut Model, target: Option<&AgentKey>) {
    let state = target
        .and_then(|key| inventory(model, key))
        .map(|agent| agent.state.trim())
        .filter(|s| !s.is_empty());
    let previous = &model.thread.actions.inventory_state;
    if previous.as_ref().map(|(value, _)| value.as_str()) != state {
        model.thread.actions.inventory_state = state.map(|s| (s.into(), model.thread.agent_frame));
    }
}

pub(in crate::app) fn file_capture(model: &Model) -> Option<&crate::app::team::FileCapture> {
    let (key, capture) = model.thread.actions.capture.as_ref()?;
    (model.thread.key() == Some(key)).then_some(capture)
}
struct FileRead {
    stamp: Stamp,
    revision: u64,
}
fn row<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a RowView> {
    model
        .live
        .publications
        .board()?
        .repos
        .iter()
        .flat_map(|r| &r.rows)
        .find(|r| {
            r.host == target.host && r.pane.as_ref() == Some(&target.pane) && !r.ownership_stale
        })
}
pub(super) use crate::app::team::{team, todos};
/// The agent's name as its thread header shows it: its board row, then its current todo,
/// its task or its name. Its ask names it the same way.
pub(in crate::app) fn title(model: &Model, target: &AgentKey) -> Option<String> {
    let todo = todos(model, target)
        .find_map(|t| (!t.current.trim().is_empty()).then_some(t.current.as_str()));
    row(model, target)
        .map(|r| {
            r.title
                .as_ref()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or(&r.name)
        })
        .cloned()
        .or_else(|| target.title(model, todo))
}
/// The key that the header's actions use, and the actions it allows now. Pi away after a
/// failed restart has no session to bind, so the pane alone keys its retry.
pub(super) fn permits(model: &Model, target: &AgentKey) -> (Option<Key>, Vec<Action>) {
    let agent = inventory(model, target);
    let restart = agent.and_then(|a| a.restart.as_ref());
    let pi = agent.is_some_and(|a| a.agent.as_deref() == Some("pi"));
    match model.thread.key() {
        Some(key) if healthy(model, key) => {
            let mut allowed = vec![Action::Interrupt, Action::Focus, Action::Close];
            if pi && restart.is_none_or(|r| !r.phase.open()) {
                allowed.push(Action::Restart);
            }
            (Some(key.clone()), allowed)
        }
        None if pi
            && restart.is_some_and(|r| r.phase == RestartPhase::Failed)
            && connected(model, target) =>
        {
            let key = Key {
                target: target.clone(),
                session: String::new(),
            };
            (Some(key), vec![Action::Restart])
        }
        key => (key.cloned(), Vec::new()),
    }
}
pub(super) fn header(model: &Model, target: &AgentKey) -> Header {
    let s = &model.thread;
    let action = &s.actions;
    let (key, mut allowed) = permits(model, target);
    let key = key.as_ref();
    let a = inventory(model, target);
    let row = row(model, target);
    let team = team(model, target);
    let board = model.live.publications.board();
    let root = team.is_some_and(|t| t.address.as_ref() == model.live.selection());
    let counts = crate::app::team::todo_counts(model, target);
    let pending = key.and_then(|k| action.pending.get(k)).map(|(_, a)| *a);
    if pending.is_some() {
        allowed.clear();
    }
    let pulls = crate::app::team::pull_count(model, target, team);
    let published = action.inventory_state.as_ref();
    let state = selected_event(model, target)
        .filter(|_| published.is_none_or(|(_, frame)| *frame != s.agent_frame))
        .and_then(|e| e.state.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| published.map(|(value, _)| value.as_str()));
    Header {
        title: title(model, target),
        state: state.map(str::to_owned),
        role: a.map(|a| {
            if !root && (row.is_some() || team.is_some() || a.launch.is_some()) {
                "worker"
            } else {
                "lead"
            }
            .to_owned()
        }),
        harness: row
            .map(|r| &r.what)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| a.and_then(|a| a.agent.as_ref()))
            .cloned(),
        branch: todos(model, target)
            .find_map(|t| t.branch.clone())
            .or_else(|| row.and_then(|r| r.branch.clone()))
            .or_else(|| a.and_then(|a| a.branch.clone())),
        repository: a
            .and_then(|a| a.repository.clone())
            .or_else(|| row.and_then(|r| r.repository.clone())),
        ask_age: super::activity::ask_age(model, target),
        machine: board
            .and_then(|b| b.hosts.iter().find(|h| h.label == target.host))
            .map(|h| {
                if h.label == "local" && h.os.as_deref() == Some("macos") {
                    "this Mac".into()
                } else {
                    h.hostname
                        .clone()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| h.label.clone())
                }
            }),
        model: crate::app::lead::session_settings(model)
            .filter(|settings| settings.target == *target)
            .and_then(|settings| {
                settings
                    .picker
                    .and_then(|p| p.model.map(|_| p.label))
                    .or(settings.recorded_model)
            })
            .or_else(|| a.and_then(|a| a.model.clone())),
        autonomy: a.and_then(|a| a.autonomous).map(|c| {
            match c {
                AutonomyCause::Fleet => "fleet",
                AutonomyCause::Owner => "owner",
                AutonomyCause::Agent => "agent",
            }
            .into()
        }),
        todos: counts.map(|(_, total)| total),
        completed: counts.map(|(done, _)| done),
        team: team.map(|t| t.members.len() as u64),
        pulls,
        decisions: a.map(|a| a.decisions.map_or(0, |d| d.count)),
        files: file_capture(model).and_then(|c| c.count),
        allowed,
        pending,
        feedback: key.and_then(|k| action.feedback.get(k)).cloned(),
        restart: a.and_then(|a| a.restart.as_ref()).map(RestartNotice::of),
    }
}
/// Issue `action` when the header allows it now.
pub(super) fn act(model: &mut Model, action: Action) -> Cmd {
    let Some(target) = model.thread.target.clone() else {
        return Cmd::done();
    };
    match permits(model, &target) {
        (Some(key), allowed) if allowed.contains(&action) => issue(model, key, action),
        _ => Cmd::done(),
    }
}
pub(super) fn issue(model: &mut Model, key: Key, action: Action) -> Cmd {
    if model.thread.actions.pending.contains_key(&key) {
        return Cmd::done();
    }
    let stamp = model.thread.stamp(key.clone(), model.session.identity());
    model
        .thread
        .actions
        .pending
        .insert(key.clone(), (stamp.clone(), action));
    model.thread.actions.feedback.remove(&key);
    let origin = model.session.api_url();
    let token = model.session.token();
    let path = path(&key);
    let receive = {
        let stamp = stamp.clone();
        move |r| completed(stamp, Completion::Action(action, r))
    };
    match action {
        Action::Interrupt => api_request::portal_write::<SendAgentKeys, _, _>(
            origin,
            token,
            &path,
            &KeysBody {
                keys: vec!["ctrl+c".into()],
            },
            receive,
        ),
        Action::Focus => {
            api_request::portal_write::<FocusAgent, _, _>(origin, token, &path, &(), receive)
        }
        Action::Close => {
            api_request::portal_write::<CloseAgent, _, _>(origin, token, &path, &(), receive)
        }
        Action::Restart => {
            api_request::portal_write::<RestartAgent, _, _>(origin, token, &path, &(), move |r| {
                completed(stamp, Completion::Restart(r))
            })
        }
    }
    .and(render())
}
pub(super) fn finished(
    model: &mut Model,
    stamp: &Stamp,
    action: Action,
    result: Result<(), RequestFailure<NoError>>,
) -> Cmd {
    settle(model, stamp, action, result, |never| match never {})
}
/// The agent's host refused the restart and said why. Nothing was restarted.
pub(super) fn restarted(
    model: &mut Model,
    stamp: &Stamp,
    result: Result<(), RequestFailure<RestartError>>,
) -> Cmd {
    settle(
        model,
        stamp,
        Action::Restart,
        result,
        |RestartError::RestartRefused(refused)| {
            super::ThreadError::NotSent(crate::messages::error(
                "Restart refused",
                &refused.reason,
                None,
            ))
        },
    )
}
fn settle<D>(
    model: &mut Model,
    stamp: &Stamp,
    action: Action,
    result: Result<(), RequestFailure<D>>,
    declared: impl FnOnce(D) -> super::ThreadError,
) -> Cmd {
    if !model
        .thread
        .actions
        .pending
        .get(&stamp.key)
        .is_some_and(|(s, a)| s == stamp && *a == action)
    {
        return Cmd::done();
    }
    model.thread.actions.pending.remove(&stamp.key);
    if let Err(f) = result {
        if let Some(c) = refusal(model, stamp, &f) {
            return c;
        }
        model.thread.actions.feedback.insert(
            stamp.key.clone(),
            super::write_error(
                f,
                "Action not confirmed",
                "Check the agent before trying again.",
                declared,
            ),
        );
    } else if action == Action::Close && stamp.current(model) {
        return crate::live::select(model, None);
    }
    render()
}
pub(super) fn sync_files(model: &mut Model) -> Cmd {
    if model
        .thread
        .actions
        .capture
        .as_ref()
        .is_some_and(|(key, _)| Some(key) != model.thread.key())
    {
        model.thread.actions.capture = None;
    }
    let wanted = model
        .thread
        .key()
        .filter(|k| {
            (model.thread.wants(Region::Header) || crate::app::team::wants_files(model, &k.target))
                && healthy(model, k)
        })
        .and_then(|k| {
            let event = selected_event(model, &k.target)?;
            if event.pending.as_ref().is_some_and(|p| p.files) {
                return None;
            }
            Some((
                k.clone(),
                event
                    .revisions
                    .as_ref()
                    .map_or(model.thread.agent_frame, |r| r.files),
            ))
        });
    let Some((key, revision)) = wanted else {
        model.thread.actions.read = None;
        return Cmd::done();
    };
    if model
        .thread
        .actions
        .read
        .as_ref()
        .is_some_and(|r| r.revision == revision && r.stamp.current(model))
    {
        return Cmd::done();
    }
    let stamp = model.thread.stamp(key.clone(), model.session.identity());
    model.thread.actions.read = Some(FileRead {
        stamp: stamp.clone(),
        revision,
    });
    api_request::portal_write::<GetAgentFiles, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path(&key),
        &(),
        move |r| completed(stamp, Completion::Files(r)),
    )
}
pub(super) fn files(
    model: &mut Model,
    stamp: &Stamp,
    result: Result<FilesState, RequestFailure<NoError>>,
) -> Cmd {
    if !model
        .thread
        .actions
        .read
        .as_ref()
        .is_some_and(|r| r.stamp == *stamp)
    {
        return Cmd::done();
    }
    if let Err(f) = &result
        && let Some(c) = refusal(model, stamp, f)
    {
        return c;
    }
    let previous = model
        .thread
        .actions
        .capture
        .take()
        .map(|(_, capture)| capture);
    let capture = crate::app::team::FileCapture::settle(previous, result);
    model.thread.actions.capture = Some((stamp.key.clone(), capture));
    render()
}
