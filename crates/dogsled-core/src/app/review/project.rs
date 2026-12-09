//! The shell sees the latest visible revision, never the producer session or the host list.
pub use ReviewImage as Image;

use super::{
    AgentKey, Control, Entrance, Model, Tab, Target,
    media::AttachmentState,
    permit,
    reads::{self, Phase},
    resolve, summary,
};
use crate::region::{RequestError, Submission};
use dogsled_contract::reviews::{Annotation, ChangeKind, Decision, DiffView, Review, plan_title};
use facet::Facet;
use serde::{Deserialize, Serialize};

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Status {
    Loading,
    Waiting,
    ReadFailed,
    Closed,
    Stale,
    Editable,
    RecordedHere,
    Recorded,
}
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Feedback {
    Refused,
    Unconfirmed,
    InvalidImage,
}
impl Feedback {
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Refused => {
                "The host refused this change. Check this review before submitting again."
            }
            Self::Unconfirmed => "Change not confirmed. Check this review before submitting again.",
            Self::InvalidImage => "Choose a PNG, JPEG or WebP image no larger than 10 MiB.",
        }
    }
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Outcome {
    Approved(Option<String>),
    ChangesRequested(String),
    NotRecorded,
}
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Actions {
    Annotate,
    EditGeneral,
    Approve,
    RequestChanges,
    Save,
    Cancel,
    Quote,
    Upload,
    Retry,
}
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Change {
    Same,
    Added,
    Removed,
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub change: Change,
    pub old: Option<u64>,
    pub new: Option<u64>,
    pub text: String,
}
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum Diff {
    Waiting,
    Loading,
    Failed(RequestError),
    Ready {
        from: u32,
        to: u32,
        lines: Vec<Line>,
    },
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub start_line: u64,
    pub end_line: u64,
    pub quote: String,
    pub comment: String,
    pub images: Vec<String>,
}
impl From<&Annotation> for Note {
    fn from(a: &Annotation) -> Self {
        Self {
            id: a.id.clone(),
            start_line: a.start_line as u64,
            end_line: a.end_line as u64,
            quote: a.quote.clone(),
            comment: a.comment.clone(),
            images: a.images.clone(),
        }
    }
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Editor {
    pub instance: u64,
    pub note: Note,
}
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewImage {
    pub name: String,
    pub state: AttachmentState,
}
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewView {
    pub control: Control,
    pub pane: Option<String>,
    pub recorded: bool,
    pub status: Status,
    pub read_error: Option<RequestError>,
    pub notice: Option<String>,
    pub title: Option<String>,
    pub lead: Option<String>,
    pub role: Option<String>,
    pub repository: Option<String>,
    pub path: Option<String>,
    pub revision: Option<u32>,
    pub has_previous: bool,
    pub source: Option<String>,
    pub tab: Tab,
    pub diff: Option<Diff>,
    pub notes: Vec<Note>,
    pub editor: Option<Editor>,
    pub general: Option<String>,
    pub outcome: Option<Outcome>,
    pub images: Vec<Image>,
    pub write: Submission,
    pub upload_remaining: Option<u32>,
    pub dismiss: Option<crate::app::inbox::DismissControl>,
    pub feedback: Option<Feedback>,
    /// The core's words for `feedback`. Native shells show this text and never write their own.
    pub feedback_message: Option<String>,
    pub actions: Vec<Actions>,
}
/// List reads can fail before the resolver has an ID for a review.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListError {
    pub host: String,
    pub request: u64,
    pub error: RequestError,
}
pub(in crate::app) fn list_error(model: &Model) -> Option<ListError> {
    let list = &model.review.list;
    if model.session.entrance != Entrance::Portal || model.review.target.is_some() {
        return None;
    }
    Some(ListError {
        host: list.key.as_ref()?.host.clone(),
        request: list.serial()?,
        error: list.phase.error()?.clone(),
    })
}
fn read_error<'a>(model: &'a Model, t: &Target) -> Option<&'a RequestError> {
    if !t.recorded
        && let Some(error) = model.review.list.phase.error()
    {
        return Some(error);
    }
    model
        .review
        .doc
        .phase
        .error()
        .filter(|e| !matches!(e, RequestError::NotFound { .. }))
}
pub(super) fn closed(model: &Model, t: &Target) -> bool {
    let state = &model.review;
    matches!(
        state.doc.phase,
        Phase::Failed(RequestError::NotFound { .. })
    ) || (!t.recorded
        && (state.settled.contains(&t.key)
            || state.list.confirmed_for(&t.key.host)
                && summary(model, &t.key).is_none_or(|r| {
                    r.decision.is_some()
                        || r.dismissed_ms.is_some()
                        || t.pane.as_ref().is_some_and(|p| p != &r.pane)
                })))
}
fn status(model: &Model, t: &Target, doc: Option<&Review>) -> Status {
    let state = &model.review;
    if !t.recorded && state.recorded_here.as_ref() == Some(&t.key) {
        Status::RecordedHere
    } else if closed(model, t) {
        Status::Closed
    } else if t.recorded && doc.is_some() {
        Status::Recorded
    } else if permit(model) {
        Status::Editable
    } else if doc.is_some() {
        Status::Stale
    } else if read_error(model, t).is_some() {
        Status::ReadFailed
    } else if !reads::readable(model, &t.key.host, t.recorded) {
        Status::Waiting
    } else {
        Status::Loading
    }
}
impl From<&DiffView> for Diff {
    fn from(value: &DiffView) -> Self {
        Self::Ready {
            from: value.from,
            to: value.to,
            lines: value
                .changes
                .iter()
                .map(|l| Line {
                    change: match l.kind {
                        ChangeKind::Same => Change::Same,
                        ChangeKind::Added => Change::Added,
                        ChangeKind::Removed => Change::Removed,
                    },
                    old: l.old.map(|n| n as u64),
                    new: l.new.map(|n| n as u64),
                    text: l.text.clone(),
                })
                .collect(),
        }
    }
}

fn diff(model: &Model) -> Diff {
    let diff = &model.review.diff;
    if let Some(value) = diff.value.as_ref().filter(|_| diff.current()) {
        return Diff::from(value);
    }
    match diff.phase {
        Phase::Waiting => Diff::Waiting,
        Phase::Failed(ref error) => Diff::Failed(error.clone()),
        _ => Diff::Loading,
    }
}
pub(super) fn can_retry(model: &Model, t: &Target) -> bool {
    let state = &model.review;
    !state.writes.contains_key(&t.key)
        && (read_error(model, t).is_some()
            || state.diff.phase.error().is_some()
            || matches!(
                state.feedback,
                Some(Feedback::Refused | Feedback::Unconfirmed)
            ))
}
fn actions(model: &Model, t: &Target, status: Status) -> Vec<Actions> {
    let state = &model.review;
    let mut result = Vec::new();
    let busy = state.writes.get(&t.key);
    if can_retry(model, t) {
        result.push(Actions::Retry);
    }
    if !matches!(status, Status::Closed | Status::RecordedHere)
        && state.editor.is_some()
        && busy.is_none()
    {
        result.push(Actions::Cancel);
    }
    if status != Status::Editable || super::dismiss_pending(model, &t.key) {
        return result;
    }
    if busy.is_some_and(|p| !p.accepts_decision()) {
        return result;
    }
    if state.editor.is_some() {
        result.extend([Actions::Save, Actions::Upload]);
        if t.agent()
            .is_some_and(|agent| super::draft::writable_key(model, &agent).is_some())
        {
            result.push(Actions::Quote);
        }
    } else {
        if busy.is_none() {
            result.extend([Actions::Annotate, Actions::EditGeneral]);
        }
        result.push(Actions::Approve);
        if !state.general.trim().is_empty()
            || state
                .doc
                .value
                .as_ref()
                .is_some_and(|d| !d.annotations.is_empty())
        {
            result.push(Actions::RequestChanges);
        }
    }
    result
}
fn metadata(model: &Model, t: &Target) -> (Option<String>, Option<String>, Option<String>) {
    let Some(pane) = &t.pane else {
        return (None, None, None);
    };
    let agent = resolve::inventory(
        model,
        &AgentKey {
            host: t.key.host.clone(),
            pane: pane.clone(),
        },
    );
    let row = model
        .live
        .publications
        .board()
        .into_iter()
        .flat_map(|b| &b.repos)
        .find_map(|repo| {
            repo.rows
                .iter()
                .find(|r| r.host == t.key.host && r.pane.as_ref() == Some(pane))
                .map(|r| (repo, r))
        });
    let teams = model
        .live
        .publications
        .snapshot
        .as_ref()
        .and_then(|s| s.lead_teams.as_deref());
    let at = |a: &dogsled_contract::agents::AgentAddress| a.host == t.key.host && &a.pane == pane;
    let root = teams.is_some_and(|teams| {
        teams
            .iter()
            .any(|team| team.address.as_ref().is_some_and(at))
    });
    let worker = teams.is_some_and(|teams| {
        teams
            .iter()
            .flat_map(|team| &team.members)
            .any(|member| member.address.as_ref().is_some_and(at))
    }) || row.is_some_and(|(_, r)| matches!(r.kind.as_str(), "agent" | "job"))
        || agent.is_some_and(|a| a.launch.is_some());
    let role = if root {
        Some("lead")
    } else if worker {
        Some("worker")
    } else if agent.is_some() || row.is_some_and(|(_, r)| r.kind == "lead") {
        Some("lead")
    } else {
        None
    };
    let title = agent
        .filter(|a| a.launch.is_none())
        .and_then(|a| a.name.as_ref())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            row.and_then(|(_, r)| {
                r.title
                    .as_ref()
                    .filter(|s| !s.trim().is_empty())
                    .or(Some(&r.name))
            })
        })
        .or_else(|| agent.and_then(|a| a.title.as_ref().or(a.name.as_ref())))
        .filter(|s| !s.trim().is_empty())
        .cloned();
    let repository = agent
        .and_then(|a| a.repository.as_deref())
        .or_else(|| {
            row.and_then(|(repo, r)| r.repository.as_deref().or(repo.repository.as_deref()))
        })
        .and_then(|s| s.rsplit('/').next())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    (title, role.map(str::to_owned), repository)
}
pub(in crate::app) fn view(model: &Model) -> Option<ReviewView> {
    if model.session.entrance != Entrance::Portal {
        return None;
    }
    let s = &model.review;
    let t = s.target.as_ref()?;
    let doc = s.doc.value.as_ref();
    let status = status(model, t, doc);
    let latest = doc.and_then(|d| d.revisions.last());
    let path = doc.map(|d| d.path.clone());
    let (lead, role, repository) = metadata(model, t);
    let draft = (!t.recorded && !matches!(status, Status::Closed | Status::RecordedHere))
        .then_some(doc)
        .flatten();
    let write = s.writes.get(&t.key);
    let dismiss = (!t.recorded)
        .then(|| {
            super::dismiss::detail(
                model,
                dogsled_contract::inbox::InboxKind::Review,
                &t.key.host,
                t.pane.as_deref()?,
                &t.key.id,
            )
        })
        .flatten();
    Some(ReviewView {
        dismiss,
        control: Control {
            key: t.key.clone(),
            generation: s.generation,
        },
        pane: t.pane.clone(),
        recorded: t.recorded,
        status,
        read_error: read_error(model, t).cloned(),
        notice: match status {
            Status::Loading => Some("Loading plan".into()),
            Status::Waiting => Some(format!("Waiting for {} to load this plan.", t.key.host)),
            Status::Closed => Some("This review is closed.".into()),
            Status::Stale => {
                Some("Last known plan. Review actions are disabled until it is confirmed.".into())
            }
            Status::RecordedHere => Some("The host recorded your decision.".into()),
            Status::Editable | Status::Recorded | Status::ReadFailed => None,
        },
        title: if t.recorded {
            path.clone()
        } else {
            latest
                .and_then(|r| plan_title(&r.content))
                .or_else(|| path.clone())
        },
        lead,
        role,
        repository,
        path,
        revision: latest.map(|r| r.n),
        has_previous: !t.recorded && doc.is_some_and(|d| d.revisions.len() > 1),
        source: latest
            .filter(|_| {
                s.tab == Tab::Plan && !matches!(status, Status::Closed | Status::RecordedHere)
            })
            .map(|r| r.content.clone()),
        tab: s.tab,
        diff: (s.tab == Tab::Changes && draft.is_some()).then(|| diff(model)),
        notes: draft
            .into_iter()
            .flat_map(|d| &d.annotations)
            .map(Note::from)
            .collect(),
        editor: s
            .editor
            .as_ref()
            .filter(|_| draft.is_some())
            .map(|e| Editor {
                instance: e.instance,
                note: Note::from(&e.note),
            }),
        general: draft.map(|_| s.general.clone()),
        outcome: doc
            .filter(|_| t.recorded || status == Status::RecordedHere)
            .map(|d| match &d.decision {
                Some(Decision::Approved { notes }) => Outcome::Approved(notes.clone()),
                Some(Decision::ChangesRequested { message }) => {
                    Outcome::ChangesRequested(message.clone())
                }
                None => Outcome::NotRecorded,
            }),
        images: s
            .images
            .iter()
            .map(|(name, r)| Image {
                name: name.clone(),
                state: r.state.clone(),
            })
            .collect(),
        write: if write.is_some() {
            Submission::Pending
        } else {
            Submission::Idle
        },
        upload_remaining: write.and_then(super::writes::Pending::uploads),
        feedback: s.feedback,
        feedback_message: s.feedback.map(|f| f.message().to_owned()),
        actions: actions(model, t, status),
    })
}
