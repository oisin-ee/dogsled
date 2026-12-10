//! A file capture is shared with the header. Only Decisions opens its own read window.
use super::{AgentKey, AppEvent, Cmd, Event, Model, Panel, Reply, detail, render, thread};
use crate::{
    api_request,
    app::{ask::AskKey, inventory, session},
    region::RequestError,
    request_failure::RequestFailure,
};
use dogsled_contract::{
    TodoStatusView as Status,
    autonomy::{DecisionList, DecisionMark, DecisionSource},
    endpoints::{AgentPath, GetAgentDecisions},
    files::{Change, FilesState, by_stage},
    lead_work::{LeadTeam, TeamMemberKind},
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

// serde's rc feature is not needed by the rest of the bridge. Serialize the value, not its pointer.
mod shared {
    use super::*;
    pub fn serialize<T: Serialize, S: serde::Serializer>(
        value: &Arc<T>,
        ser: S,
    ) -> Result<S::Ok, S::Error> {
        value.as_ref().serialize(ser)
    }
    pub fn deserialize<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
        de: D,
    ) -> Result<Arc<T>, D::Error> {
        T::deserialize(de).map(Arc::new)
    }
}
#[derive(Facet, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum FileStatus {
    Loading,
    Current,
    Stale,
    NotRepository,
    TooMany,
    Unavailable,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Files {
    pub status: FileStatus,
    pub notice: Option<String>,
    pub clean: bool,
    #[serde(with = "shared")]
    pub groups: Arc<Vec<FileGroup>>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileGroup {
    pub label: String,
    pub rows: Vec<FileRow>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRow {
    pub key: String,
    pub path: String,
    pub code: String,
    pub previous: Option<String>,
}
pub(in crate::app) struct FileCapture {
    state: FilesState,
    pub count: Option<u64>,
    ids: PathIds,
    view: OnceLock<Files>,
}
/// Only non-UTF-8 paths need an opaque key. Keep their exact bytes inside this session.
#[derive(Default)]
struct PathIds {
    next: u64,
    ids: std::collections::BTreeMap<Vec<u8>, u64>,
}
impl FileCapture {
    pub(in crate::app) fn settle(previous: Option<Self>, result: Reply<FilesState>) -> Self {
        let (old, mut ids) = previous.map(|p| (Some(p.state), p.ids)).unwrap_or_default();
        let state = result.unwrap_or_else(|_| {
            let error = "File status unavailable.".to_owned();
            match old {
                Some(FilesState::Current(files) | FilesState::Stale { files, .. }) => {
                    FilesState::Stale { files, error }
                }
                _ => FilesState::Unavailable(error),
            }
        });
        let count = match &state {
            FilesState::Current(f) | FilesState::Stale { files: f, .. } => {
                let mut retained = std::collections::BTreeMap::new();
                for bytes in f.entries.iter().filter_map(|e| e.path.bytes.as_ref()) {
                    let id = ids.ids.get(bytes).copied().unwrap_or_else(|| {
                        ids.next += 1;
                        ids.next
                    });
                    retained.insert(bytes.clone(), id);
                }
                ids.ids = retained;
                Some(by_stage(&f.entries).paths as u64)
            }
            _ => None,
        };
        Self {
            state,
            count,
            ids,
            view: OnceLock::new(),
        }
    }
}
fn file_notice(status: FileStatus, notice: &str) -> Files {
    Files {
        status,
        notice: Some(notice.into()),
        clean: false,
        groups: Arc::default(),
    }
}
pub(super) fn files(model: &Model, target: &AgentKey) -> Files {
    if crate::app::selected_event(model, target)
        .is_some_and(|e| e.pending.as_ref().is_some_and(|p| p.files))
    {
        return file_notice(FileStatus::Loading, "Loading file status");
    }
    let Some(capture) = thread::file_capture(model) else {
        return if thread::connected(model, target) {
            file_notice(FileStatus::Loading, "Loading file status")
        } else {
            file_notice(FileStatus::Unavailable, "File status unavailable.")
        };
    };
    let mut view = capture
        .view
        .get_or_init(|| file_view(&capture.state, &capture.ids))
        .clone();
    if !thread::connected(model, target) && view.notice.is_none() {
        view.status = FileStatus::Stale;
        view.notice = Some("Last known file status.".into());
    }
    view
}
fn file_view(state: &FilesState, ids: &PathIds) -> Files {
    let (f, notice) = match state {
        FilesState::Pending => return file_notice(FileStatus::Loading, "Loading file status"),
        FilesState::TooMany => return file_notice(FileStatus::TooMany, "Too many changes to list"),
        FilesState::NotRepository => {
            return file_notice(FileStatus::NotRepository, "Not a Git checkout");
        }
        FilesState::Unavailable(reason) => return file_notice(FileStatus::Unavailable, reason),
        FilesState::Current(f) => (f, None),
        FilesState::Stale { files, error } => (
            files,
            Some(format!(
                "Last read at {} ms since Unix epoch: {error}",
                files.captured_ms
            )),
        ),
    };
    let stages = by_stage(&f.entries);
    let groups = [
        ("Conflicts", stages.conflicts),
        ("Staged", stages.staged),
        ("Unstaged", stages.unstaged),
        ("Untracked", stages.untracked),
    ]
    .into_iter()
    .filter(|(_, entries)| !entries.is_empty())
    .map(|(label, entries)| FileGroup {
        label: label.into(),
        rows: entries
            .into_iter()
            .map(|e| {
                let code = match &e.change {
                    Change::Conflict { code } => code.iter().collect(),
                    Change::Untracked => "?".into(),
                    Change::Ordinary { index, worktree }
                    | Change::Renamed {
                        index, worktree, ..
                    } => if label == "Staged" { index } else { worktree }.to_string(),
                };
                // Identity, not display text: Git permits two different paths with the same lossy name.
                let key = e
                    .path
                    .bytes
                    .as_ref()
                    .and_then(|b| ids.ids.get(b))
                    .map_or_else(
                        || format!("text:{}", e.path.text),
                        |id| format!("path:{id}"),
                    );
                FileRow {
                    key,
                    path: e.path.text.clone(),
                    code,
                    previous: match &e.change {
                        Change::Renamed { from, .. } => Some(format!("from {}", from.text)),
                        _ => None,
                    },
                }
            })
            .collect(),
    })
    .collect();
    Files {
        status: if notice.is_some() {
            FileStatus::Stale
        } else {
            FileStatus::Current
        },
        clean: f.entries.is_empty(),
        notice,
        groups: Arc::new(groups),
    }
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoSections {
    pub completed: Option<u64>,
    pub total: Option<u64>,
    pub sections: Vec<TodoSection>,
    pub notice: Option<String>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoSection {
    pub session: String,
    pub label: String,
    pub count: u64,
    pub rows: Vec<TodoRow>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoRow {
    pub line: TodoLine,
    pub children: Vec<TodoLine>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoLine {
    /// A unit ID when present; otherwise the row position in its source section.
    pub key: String,
    pub unit: Option<String>,
    pub text: String,
    pub status: String,
    pub description: Option<String>,
    pub worker: Option<String>,
}
fn status(s: Status) -> &'static str {
    match s {
        Status::Pending => "Pending",
        Status::InProgress => "In progress",
        Status::Abandoned => "Abandoned",
        Status::Completed => "Completed",
    }
}
pub(in crate::app) fn todo_counts(model: &Model, target: &AgentKey) -> Option<(u64, u64)> {
    model.live.publications.board()?;
    Some(super::todos(model, target).flat_map(|t| &t.sections).fold(
        (0, 0),
        |(completed, total), s| {
            (
                completed
                    + if s.status == Status::Completed {
                        s.count as u64
                    } else {
                        0
                    },
                total + s.count as u64,
            )
        },
    ))
}

pub(super) fn todos_view(
    model: &Model,
    target: &AgentKey,
    team: Option<&LeadTeam>,
) -> TodoSections {
    let line = |index: usize,
                s: Status,
                text: &str,
                description: &Option<String>,
                unit: &Option<String>| {
        let active = matches!(s, Status::InProgress | Status::Pending);
        TodoLine {
            key: unit
                .as_ref()
                .map_or_else(|| format!("row:{index}"), |id| format!("unit:{id}")),
            unit: unit.clone(),
            text: text.into(),
            status: status(s).into(),
            description: description.clone().filter(|_| active),
            worker: unit
                .as_ref()
                .filter(|_| active)
                .and_then(|id| {
                    team?
                        .members
                        .iter()
                        .find(|m| m.kind == TeamMemberKind::Agent && m.item_id == *id)
                })
                .map(|m| m.name.clone()),
        }
    };
    let mut sections = Vec::new();
    let counts = todo_counts(model, target);
    for t in super::todos(model, target) {
        for desired in [
            Status::InProgress,
            Status::Pending,
            Status::Completed,
            Status::Abandoned,
        ] {
            for s in t.sections.iter().filter(|s| s.status == desired) {
                if s.items.is_empty() {
                    continue;
                }
                let mut rows: Vec<_> = s
                    .items
                    .iter()
                    .enumerate()
                    .map(|(index, i)| TodoRow {
                        line: line(index, i.status, &i.text, &i.description, &i.unit),
                        children: i
                            .children
                            .iter()
                            .enumerate()
                            .map(|(index, c)| {
                                line(index, c.status, &c.text, &c.description, &c.unit)
                            })
                            .collect(),
                    })
                    .collect();
                if desired == Status::Completed {
                    rows.reverse();
                }
                sections.push(TodoSection {
                    session: t.session.clone(),
                    label: status(desired).into(),
                    count: s.count as u64,
                    rows,
                });
            }
        }
    }
    let current = thread::connected(model, target);
    TodoSections {
        total: counts.map(|(_, t)| t),
        completed: counts.map(|(c, _)| c),
        sections,
        notice: if !current {
            Some("Todos unavailable. Showing last known work.".into())
        } else if counts.is_some_and(|(_, total)| total == 0) {
            Some("No todos are recorded for this agent.".into())
        } else {
            None
        },
    }
}

#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Decisions {
    pub notice: Option<String>,
    /// The notice says that the first read is in progress.
    pub loading: bool,
    pub gaps: Vec<String>,
    pub error: Option<RequestError>,
    pub retry: Option<u64>,
    #[serde(with = "shared")]
    pub rows: Arc<Vec<DecisionRow>>,
}
/// A recorded decision by its host and ID.
#[derive(Facet, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DecisionKey {
    pub host: String,
    pub id: String,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionRow {
    pub key: DecisionKey,
    pub title: String,
    pub created_ms: u64,
    pub author: String,
    pub source: String,
    pub question: Option<String>,
    pub decision: Option<String>,
    pub why: Option<String>,
    pub alternatives: Option<String>,
    /// The ask that holds the plan of an autonomous approval.
    pub plan: Option<AskKey>,
}
#[derive(Clone, PartialEq, Eq)]
pub struct Read {
    id: u64,
    subject: Subject,
}
#[derive(Clone, PartialEq, Eq)]
struct Subject {
    target: AgentKey,
    selection: u64,
    session: String,
    identity: u64,
    mark: Option<DecisionMark>,
}
struct Records {
    rows: Arc<Vec<DecisionRow>>,
    gaps: Vec<String>,
}

pub(super) struct Window {
    stamp: Read,
    outcome: Option<Result<Records, RequestError>>,
}
fn subject(model: &Model) -> Option<Subject> {
    let (target, Panel::Decisions) = detail(model)? else {
        return None;
    };
    let key = model.thread.key()?;
    if key.target != *target || !thread::healthy(model, key) {
        return None;
    }
    Some(Subject {
        target: target.clone(),
        selection: model.live.selection.id,
        session: key.session.clone(),
        identity: model.session.identity(),
        mark: inventory(model, target)?.decisions,
    })
}
pub(super) fn sync(model: &mut Model) -> Cmd {
    let Some(subject) = subject(model) else {
        model.team.decisions = None;
        return Cmd::done();
    };
    if model
        .team
        .decisions
        .as_ref()
        .is_some_and(|w| w.stamp.subject == subject)
    {
        return Cmd::done();
    }
    let path = AgentPath {
        host: subject.target.host.clone(),
        pane: subject.target.pane.clone(),
    };
    let stamp = Read {
        id: model.team.next(),
        subject,
    };
    model.team.decisions = Some(Window {
        stamp: stamp.clone(),
        outcome: None,
    });
    api_request::portal_write::<GetAgentDecisions, _, _>(
        model.session.api_url(),
        model.session.token(),
        &path,
        &(),
        move |result| {
            AppEvent::Team(Event::DecisionsRead {
                stamp,
                result: Box::new(result),
            })
        },
    )
    .and(render())
}
pub(super) fn retry(model: &mut Model, id: u64) -> Cmd {
    if model
        .team
        .decisions
        .as_ref()
        .is_some_and(|r| r.stamp.id == id && matches!(r.outcome, Some(Err(_))))
    {
        model.team.decisions = None;
    }
    Cmd::done()
}
pub(super) fn read(model: &mut Model, stamp: &Read, result: Reply<DecisionList>) -> Cmd {
    let Some(window) = model
        .team
        .decisions
        .as_mut()
        .filter(|w| w.stamp == *stamp && w.outcome.is_none())
    else {
        return Cmd::done();
    };
    window.outcome = Some(match result {
        Ok(list) => Ok(Records {
            rows: Arc::new(
                list.decisions
                    .into_iter()
                    .map(|r| {
                        let key = DecisionKey {
                            host: r.host.clone(),
                            id: r.id,
                        };
                        let target = &stamp.subject.target;
                        let author = if r.host == target.host && r.pane == target.pane {
                            "lead".into()
                        } else {
                            format!(
                                "worker {}",
                                r.name
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or(&r.pane)
                            )
                        };
                        let source = match r.source {
                            DecisionSource::Plan => "plan",
                            DecisionSource::Agent => "agent",
                            DecisionSource::Question => "question",
                        };
                        let nonblank = |v: &String| !v.trim().is_empty();
                        DecisionRow {
                            key,
                            title: r.title,
                            created_ms: r.created_ms,
                            author,
                            source: source.into(),
                            question: r.question.filter(nonblank),
                            decision: Some(r.decision).filter(nonblank),
                            why: Some(r.why).filter(nonblank),
                            alternatives: r.alternatives.filter(nonblank),
                            plan: r
                                .review
                                .filter(|id| r.source == DecisionSource::Plan && nonblank(id))
                                .map(|id| AskKey { host: r.host, id }),
                        }
                    })
                    .collect(),
            ),
            gaps: list
                .gaps
                .into_iter()
                .map(|g| format!("Host {}: {}.", g.host, g.error))
                .collect(),
        }),
        Err(f @ (RequestFailure::SignedOut { .. } | RequestFailure::Denied { .. })) => {
            return session::refused(model, f);
        }
        Err(f) => Err(crate::app::owner_error(
            f,
            "Decisions are unavailable.",
            "The service refused the read.",
            "Try reading the decisions again.",
            |never| match never {},
        )),
    });
    render()
}
pub(super) fn decisions(model: &Model, target: &AgentKey) -> Decisions {
    let mut view = Decisions {
        rows: Arc::default(),
        notice: None,
        loading: false,
        gaps: vec![],
        error: None,
        retry: None,
    };
    let w = model.team.decisions.as_ref();
    view.notice = Some(match w.and_then(|w| w.outcome.as_ref()) {
        None if model.live.publications.lanes.portal != crate::live::Freshness::Current => {
            "Live updates paused.".into()
        }
        None if !crate::app::reachable(model, &target.host) => {
            format!("Waiting for {} to load decisions.", target.host)
        }
        None => {
            view.loading = true;
            "Loading decisions".into()
        }
        Some(Err(e)) => {
            view.error = Some(e.clone());
            view.retry = w.map(|w| w.stamp.id);
            "Decisions are unavailable.".into()
        }
        Some(Ok(Records { rows, gaps })) => {
            view.rows = rows.clone();
            view.gaps = gaps.clone();
            let message = if !gaps.is_empty() {
                if rows.is_empty() {
                    "Decisions are unavailable."
                } else {
                    "Some decisions are unavailable."
                }
            } else if !rows.is_empty() {
                "Newest first · Read only"
            } else if inventory(model, target).is_some_and(|a| a.autonomous.is_some()) {
                "No decisions yet. Autonomous is on. The agent records each open question it settles here."
            } else {
                "No decisions. This agent asks you when a question is open. Switch Autonomous on to let it decide and record each decision here."
            };
            message.into()
        }
    });
    view
}
