//! Team history belongs to the resolved lead. Files and decisions belong to the selected
//! native session. A leftover branch's drop belongs to its observed toolbar row, not to a pane.
mod leftovers;
mod members;
mod panels;
mod pulls;
#[cfg(test)]
mod tests;

pub use TeamEvent as Event;
pub use TeamRegion as Region;

use super::{
    AgentKey, Effect, Entrance, Event as AppEvent, Model, home, inbox, lead_start, render, thread,
};
use crate::request_failure::RequestFailure;
use crux_core::Command;
use dogsled_contract::{NoError, autonomy::DecisionList, endpoints::RecordedDropError};
use facet::Facet;
use serde::{Deserialize, Serialize};

pub use lead_start::{StartFailure, StartPhase, StartProxy, StartView};
pub(super) use leftovers::view as leftovers;
pub use leftovers::{DropFailure, Leftover, LeftoverLand, Leftovers};
pub use members::{MemberGroup, MemberRole, MemberRow, Members, Owner};
pub(super) use members::{status_only, team, todos};
pub use panels::{
    DecisionKey, DecisionRow, Decisions, FileGroup, FileRow, FileStatus, Files, TodoLine, TodoRow,
    TodoSection, TodoSections,
};
pub(super) use panels::{FileCapture, todo_counts};
pub(super) use pulls::count as pull_count;
pub use pulls::{PullRow, Pulls};
type Cmd = Command<Effect, AppEvent>;
type Reply<T> = Result<T, RequestFailure<NoError>>;

#[derive(Facet, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Panel {
    Chat,
    Team,
    Pulls,
    Files,
    Todos,
    Decisions,
}

#[derive(Facet, Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
/// Report the visible region, not a mounted tab or the presence of the desktop sidebar.
pub enum TeamRegion {
    #[default]
    Hidden,
    Home,
    Detail {
        target: AgentKey,
        panel: Panel,
    },
    Start(u64),
    /// Detail body plus the visible wide side panel for the same target.
    WideDetail {
        target: AgentKey,
        panel: Panel,
    },
}

#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum TeamEvent {
    Observe {
        region: Region,
    },
    RetryDecisions {
        read_instance: u64,
    },
    /// Drop the leftover branch of the displayed toolbar row.
    DropLeftover {
        instance: u64,
    },
    LandLeftover {
        instance: u64,
        request_nonce: Vec<u8>,
    },
    #[serde(skip)]
    #[facet(skip)]
    DecisionsRead {
        #[facet(opaque)]
        stamp: panels::Read,
        #[facet(opaque)]
        result: Box<Reply<DecisionList>>,
    },
    #[serde(skip)]
    #[facet(skip)]
    DropFinished {
        #[facet(opaque)]
        stamp: leftovers::Write,
        #[facet(opaque)]
        result: Box<
            Result<dogsled_contract::lead_work::DropBranchReply, RequestFailure<RecordedDropError>>,
        >,
    },
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum TeamView {
    Detail {
        owner: Option<Owner>,
        status_only: Option<String>,
        body: Body,
    },
    Home {
        starts: Vec<StartProxy>,
    },
    Start(StartView),
}
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum Body {
    Chat,
    Team(Members),
    Pulls(Pulls),
    Files(Files),
    Todos(TodoSections),
    Decisions(Decisions),
}

#[derive(Default)]
pub(super) struct State {
    region: Region,
    sequence: u64,
    decisions: Option<panels::Window>,
    leftovers: leftovers::State,
}
impl State {
    fn next(&mut self) -> u64 {
        self.sequence = self.sequence.wrapping_add(1);
        self.sequence
    }
}
fn detail(model: &Model) -> Option<(&AgentKey, Panel)> {
    let (Region::Detail { target, panel } | Region::WideDetail { target, panel }) =
        &model.team.region
    else {
        return None;
    };
    // An opened Ask page replaces the thread. A lead's own pending ask shows as a card in the
    // thread, so its panels stay as the shell reports them.
    if !super::selected(model, target) || matches!(model.inbox.demand, inbox::Demand::Ask { .. }) {
        return None;
    }
    Some((target, *panel))
}
pub(super) fn clock(model: &Model, now: u64) -> Cmd {
    if (matches!(detail(model), Some((_, Panel::Team | Panel::Pulls)))
        || side_panel_requested(model))
        && model.home.now_ms.is_none_or(|last| last < now)
    {
        render()
    } else {
        Cmd::done()
    }
}
pub(super) fn wants_files(model: &Model, target: &AgentKey) -> bool {
    detail(model) == Some((target, Panel::Files))
}
pub(super) fn clear(model: &mut Model) {
    model.team = State {
        sequence: model.team.sequence,
        ..State::default()
    };
    model.starts.clear();
}
pub(super) fn update(model: &mut Model, event: Event) -> Cmd {
    match event {
        Event::Observe { region } => {
            if model.team.region == region
                || matches!(&region, Region::Detail{target,..} | Region::WideDetail{target,..} if !super::selected(model,target))
            {
                return Cmd::done();
            }
            model.team.region = region;
            render()
        }
        Event::RetryDecisions { read_instance } => panels::retry(model, read_instance),
        Event::DropLeftover { instance } => leftovers::drop(model, instance),
        Event::LandLeftover {
            instance,
            request_nonce,
        } => leftovers::land(model, instance, &request_nonce),
        Event::DecisionsRead { stamp, result } => panels::read(model, &stamp, *result),
        Event::DropFinished { stamp, result } => leftovers::finished(model, stamp, *result),
    }
}
pub(super) fn sync(model: &mut Model) -> Cmd {
    if matches!(&model.team.region, Region::Detail { target, .. } | Region::WideDetail { target, .. } if !super::selected(model,target))
    {
        model.team.region = Region::Hidden;
    }
    lead_start::sync(model);
    leftovers::sync(model);
    panels::sync(model)
}
pub(super) fn view(model: &Model) -> Option<TeamView> {
    if model.session.entrance != Entrance::Portal {
        return None;
    }
    match &model.team.region {
        Region::Hidden => None,
        Region::Home => on_home(model).then(|| TeamView::Home {
            starts: lead_start::proxies(model),
        }),
        Region::Start(handle) => super::lead::opening(model, *handle).map(TeamView::Start),
        Region::Detail { .. } | Region::WideDetail { .. } => {
            let (target, panel) = detail(model)?;
            let lead = team(model, target);
            let owner = lead.map(|t| members::owner(model, t, target));
            let body = match panel {
                Panel::Chat => Body::Chat,
                Panel::Team => Body::Team(members::view(model, lead)),
                Panel::Pulls => Body::Pulls(pulls::view(model, target, lead)),
                Panel::Files => Body::Files(panels::files(model, target)),
                Panel::Todos => Body::Todos(panels::todos_view(model, target, lead)),
                Panel::Decisions => Body::Decisions(panels::decisions(model, target)),
            };
            Some(TeamView::Detail {
                owner,
                status_only: status_only(model, target).map(str::to_owned),
                body,
            })
        }
    }
}
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamSidePanel {
    pub target: AgentKey,
    pub now: thread::Now,
    pub todos: TodoSections,
    pub members: Members,
}
fn side_panel_requested(model: &Model) -> bool {
    matches!(&model.team.region, Region::WideDetail { .. })
}
pub(super) fn side_panel(model: &Model) -> Option<TeamSidePanel> {
    if !side_panel_requested(model) || model.session.entrance != Entrance::Portal {
        return None;
    }
    let (target, _) = detail(model)?;
    let lead = team(model, target);
    Some(TeamSidePanel {
        target: target.clone(),
        now: thread::now_view(model, target),
        todos: panels::todos_view(model, target, lead),
        members: members::view(model, lead),
    })
}
fn on_home(model: &Model) -> bool {
    model.team.region == Region::Home && model.home.list_visible && model.live.selection().is_none()
}
fn gap(model: &Model, domain: &str) -> Option<String> {
    let parts: Vec<_> = model
        .live
        .publications
        .snapshot
        .as_ref()?
        .gaps
        .iter()
        .filter(|g| g.domain == domain)
        .map(|g| g.detail.as_str())
        .collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}
