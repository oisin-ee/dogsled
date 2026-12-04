//! Header controls and the independent files-count read. Only an explicit action writes.
use super::{
    AgentKey, Cmd, Completion, Key, Model, Region, Stamp, completed, healthy, path, refusal, render,
};
use crate::{
    api_request,
    app::{inventory, selected_event},
    request_failure::RequestFailure,
};
use dogsled_contract::{
    NoError, RowView, TodoStatusView, TodoView,
    agents::KeysBody,
    autonomy::AutonomyCause,
    endpoints::{CloseAgent, FocusAgent, GetAgentFiles, SendAgentKeys},
    files::{FilesState, by_stage},
    lead_work::LeadTeam,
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
}
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub title: Option<String>,
    pub role: Option<String>,
    pub harness: Option<String>,
    pub branch: Option<String>,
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
}
#[derive(Default)]
pub(super) struct State {
    pending: BTreeMap<Key, (Stamp, Action)>,
    feedback: BTreeMap<Key, super::ThreadError>,
    counts: BTreeMap<Key, u64>,
    read: Option<FileRead>,
}
#[derive(Clone, Copy)]
pub enum FileCount {
    Known(u64),
    Unknown,
    Retain,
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
pub(super) fn team<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a LeadTeam> {
    let teams = model
        .live
        .publications
        .snapshot
        .as_ref()?
        .lead_teams
        .as_ref()?;
    let address = model.live.selection()?;
    teams
        .iter()
        .find(|t| t.address.as_ref() == Some(address))
        .or_else(|| {
            let owner = row(model, target).and_then(|r| r.lead_id.as_deref());
            teams.iter().find(|t| {
                Some(t.lead_id.as_str()) == owner
                    || t.members
                        .iter()
                        .any(|m| m.address.as_ref() == Some(address))
            })
        })
}
pub(super) fn todos<'a>(
    model: &'a Model,
    target: &'a AgentKey,
) -> impl Iterator<Item = &'a TodoView> {
    let row = row(model, target);
    let host = row
        .and_then(|r| r.owner_host.as_deref())
        .unwrap_or(&target.host);
    let pane = row
        .and_then(|r| r.owner_pane.as_deref())
        .unwrap_or(&target.pane);
    model
        .live
        .publications
        .board()
        .into_iter()
        .flat_map(|b| &b.repos)
        .flat_map(|r| &r.todos)
        .filter(move |t| host == "local" && t.pane == pane)
}
pub(super) fn header(model: &Model, target: &AgentKey) -> Header {
    let s = &model.thread;
    let action = &s.actions;
    let key = s.key();
    let a = inventory(model, target);
    let row = row(model, target);
    let team = team(model, target);
    let board = model.live.publications.board();
    let root = team.is_some_and(|t| t.address.as_ref() == model.live.selection());
    let todo = todos(model, target)
        .find_map(|t| (!t.current.trim().is_empty()).then_some(t.current.as_str()));
    let (done, total) =
        todos(model, target)
            .flat_map(|t| &t.sections)
            .fold((0, 0), |(done, total), s| {
                (
                    done + if s.status == TodoStatusView::Completed {
                        s.count as u64
                    } else {
                        0
                    },
                    total + s.count as u64,
                )
            });
    let pending = key.and_then(|k| action.pending.get(k)).map(|(_, a)| *a);
    let allowed = if key.is_some_and(|k| healthy(model, k)) && pending.is_none() {
        vec![Action::Interrupt, Action::Focus, Action::Close]
    } else {
        Vec::new()
    };
    let snapshot = model.live.publications.snapshot.as_ref();
    let pulls = snapshot
        .and_then(|s| s.pull_requests.as_ref())
        .zip(team)
        .and_then(|(index, team)| {
            let mut count = 0;
            let mut known = false;
            for r in &index.repositories {
                let n = r
                    .pulls
                    .iter()
                    .filter(|p| p.lead_id.as_ref() == Some(&team.lead_id))
                    .count();
                if n > 0
                    || a.and_then(|a| a.repository.as_deref())
                        .and_then(|r| r.strip_prefix("github.com/"))
                        .is_some_and(|s| s.eq_ignore_ascii_case(&r.repository))
                {
                    known |= r.fetched_ms.is_some() || n > 0;
                    count += n as u64;
                }
            }
            known.then_some(count)
        });
    Header {
        title: row
            .and_then(|r| {
                r.title
                    .as_ref()
                    .filter(|t| !t.trim().is_empty())
                    .or(Some(&r.name))
            })
            .cloned()
            .or_else(|| target.title(model, todo)),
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
            .or_else(|| row.and_then(|r| r.branch.clone())),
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
        model: a
            .filter(|a| {
                a.agent
                    .as_deref()
                    .is_some_and(|h| !h.eq_ignore_ascii_case("pi"))
            })
            .and_then(|a| a.model.clone()),
        autonomy: a.and_then(|a| a.autonomous).map(|c| {
            match c {
                AutonomyCause::Fleet => "fleet",
                AutonomyCause::Owner => "owner",
                AutonomyCause::Agent => "agent",
            }
            .into()
        }),
        todos: board.map(|_| total),
        completed: board.map(|_| done),
        team: team.map(|t| t.members.len() as u64),
        pulls,
        decisions: a.and_then(|a| a.decisions).map(|d| d.count),
        files: key.and_then(|k| action.counts.get(k)).copied(),
        allowed,
        pending,
        feedback: key.and_then(|k| action.feedback.get(k)).cloned(),
    }
}
pub(super) fn issue(model: &mut Model, key: Key, action: Action) -> Cmd {
    if model.thread.actions.pending.contains_key(&key) {
        return Cmd::done();
    }
    let stamp = model.thread.stamp(key.clone(), model.session.credential());
    model
        .thread
        .actions
        .pending
        .insert(key.clone(), (stamp.clone(), action));
    model.thread.actions.feedback.remove(&key);
    let receive = move |r| completed(stamp, Completion::Action(action, r));
    let origin = model.session.api_url();
    let token = model.session.token();
    let path = path(&key);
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
    }
    .and(render())
}
pub(super) fn finished(
    model: &mut Model,
    stamp: &Stamp,
    action: Action,
    result: Result<(), RequestFailure<NoError>>,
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
                |never| match never {},
            ),
        );
    } else if action == Action::Close && stamp.current(model) {
        return crate::live::select(model, None);
    }
    render()
}
pub(super) fn sync_files(model: &mut Model) -> Cmd {
    let wanted = model
        .thread
        .key()
        .filter(|k| model.thread.wants(Region::Header) && healthy(model, k))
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
    let stamp = model.thread.stamp(key.clone(), model.session.credential());
    model.thread.actions.read = Some(FileRead {
        stamp: stamp.clone(),
        revision,
    });
    api_request::portal_write::<GetAgentFiles, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path(&key),
        &(),
        move |r| {
            completed(
                stamp,
                Completion::Files(r.map(|s| match s {
                    FilesState::Current(f) | FilesState::Stale { files: f, .. } => {
                        FileCount::Known(by_stage(&f.entries).paths as u64)
                    }
                    FilesState::TooMany | FilesState::NotRepository => FileCount::Unknown,
                    FilesState::Unavailable(_) | FilesState::Pending => FileCount::Retain,
                })),
            )
        },
    )
}
pub(super) fn files(
    model: &mut Model,
    stamp: &Stamp,
    result: Result<FileCount, RequestFailure<NoError>>,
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
    match result {
        Ok(FileCount::Known(n)) => {
            model.thread.actions.counts.insert(stamp.key.clone(), n);
        }
        Ok(FileCount::Unknown) => {
            model.thread.actions.counts.remove(&stamp.key);
        }
        Ok(FileCount::Retain) => {}
        Err(f) => {
            if let Some(c) = refusal(model, stamp, &f) {
                return c;
            }
        }
    }
    render()
}
