//! Owner intents and demand for the lead composer, Pi controls and Metrics. Observation can
//! schedule reads. Only a displayed control can issue a write.
//!
//! Echo the composer revision or control generation from the displayed view. Generate a
//! 16-byte nonce only on explicit Start. Keep composing after submission. Only replace
//! an explicitly opened start when `opening.bound` has an address.
//! Home owns the ordered start proxies and exact unread replies; observing Home marks
//! nothing read. An absent region or measurement supplies no evidence.
mod autonomy;
mod commands;
mod launch;
mod metrics;
mod picker;
#[cfg(test)]
mod tests;

pub use LeadDemand as Demand;
pub use LeadEvent as Event;

use super::{
    AgentKey, Effect, Entrance, Event as AppEvent, Model, draft, lead_start, render, session,
};
use crate::{
    api_request::{self, Body},
    live::Freshness,
    region::{RequestError, ViewError},
    request_failure::RequestFailure,
};
pub use autonomy::{Switch, SwitchState};
use crux_core::Command;
use dogsled_contract::{
    NoError,
    autonomy::SwitchBody,
    endpoints::{AgentPath, AgentSwitchError, SettingsRefusal},
    metrics::MetricsReport,
    models::{AgentSettings, ModelCatalogue},
};
use facet::Facet;
pub use launch::{
    Composer, DraftIntent, Location, RepositoryOption, RepositoryStatus, RunningLead,
};
pub(super) use lead_start::submit;
pub use lead_start::{ReadyLead, StartPhase, StartProxy, StartView};
pub use metrics::{
    Column, Coverage, ErrorRate, Injection, MetricsIntent, MetricsView, Percentiles, Query,
    ReportState, Run, RunGroup, Tables, Tool, ToolGroup, Wait, Window,
};
pub(super) use picker::view as session_settings;
pub use picker::{
    Choice, ModelId, Picker, PickerWindow, Selection, SessionSettings, SettingsState,
};
use serde::{Deserialize, Serialize};

type Cmd = Command<Effect, AppEvent>;
type Reply<T, D = NoError> = Result<T, RequestFailure<D>>;
#[derive(Facet, Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadDemand {
    pub composer: bool,
    pub opening: Option<u64>,
    pub agent: Option<AgentKey>,
    pub fleet: bool,
    pub metrics: bool,
}
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum LeadEvent {
    Observe(Demand),
    Draft {
        identity: u64,
        revision: u64,
        intent: DraftIntent,
    },
    Settings {
        identity: u64,
        target: AgentKey,
        generation: u64,
        change: Selection,
    },
    BrowseSettings {
        target: AgentKey,
        generation: u64,
        window: Option<PickerWindow>,
    },
    #[facet(rename = "SetAutonomy")] // `switch` is a Swift keyword.
    Switch {
        identity: u64,
        target: Option<AgentKey>,
        generation: u64,
        on: bool,
    },
    Metrics(MetricsIntent),
    ReadyNotified {
        identity: u64,
        handles: Vec<u64>,
    },
    RestoreDraft {
        identity: u64,
        handle: u64,
    },
    #[serde(skip)]
    #[facet(skip)]
    Completed {
        #[facet(opaque)]
        stamp: Stamp,
        #[facet(opaque)]
        result: Box<Completion>,
    },
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    selection: u64,
    identity: u64,
    id: u64,
}
#[derive(Clone)]
pub enum Completion {
    Models(Reply<ModelCatalogue>),
    Upload(Reply<String>),
    Preview(super::media::Fetched),
    Settings(Reply<AgentSettings, SettingsRefusal>),
    DraftCommands(Reply<AgentSettings, SettingsRefusal>),
    Fleet(Reply<SwitchBody>),
    Agent(Reply<SwitchBody, AgentSwitchError>),
    Report(Query, Reply<MetricsReport>),
}
fn completed(stamp: Stamp, result: Completion) -> AppEvent {
    AppEvent::Lead(Event::Completed {
        stamp,
        result: Box::new(result),
    })
}
fn stamp(model: &mut Model) -> Stamp {
    model.lead.serial += 1;
    Stamp {
        identity: model.session.identity(),
        id: model.lead.serial,
        selection: model.live.selection.id,
    }
}
fn path(t: &AgentKey) -> AgentPath {
    AgentPath {
        host: t.host.clone(),
        pane: t.pane.clone(),
    }
}
fn refusal<D>(model: &mut Model, stamp: Stamp, result: &Reply<impl Sized, D>) -> Option<Cmd> {
    let f = result.as_ref().err()?;
    session::auth_refusal(&model.session, stamp.identity, f).map(|a| session::refused(model, a))
}
fn available(m: &Model) -> bool {
    m.session.entrance == Entrance::Portal
}
fn settings_target(m: &Model) -> Option<&AgentKey> {
    m.lead
        .demand
        .agent
        .as_ref()
        .filter(|target| super::selected(m, target))
        .or_else(|| super::thread::settings_target(m))
}
fn session_key(m: &Model) -> Option<draft::Key> {
    let target = settings_target(m)?;
    let key = draft::Key {
        target: target.clone(),
        session: super::detail_session(m, target)?.into(),
    };
    (available(m) && m.live.selection.confirmed && super::thread::healthy(m, &key)).then_some(key)
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum Failure {
    Common(RequestError),
    Unpublished(ViewError),
    Refused(ViewError),
    Busy(ViewError),
    Timeout(ViewError),
}
impl From<RequestError> for Failure {
    fn from(v: RequestError) -> Self {
        Self::Common(v)
    }
}
fn common<F: From<RequestError>>(f: RequestFailure<NoError>, title: &str) -> F {
    super::owner_error(
        f,
        title,
        "The service refused the request.",
        "The result is unavailable.",
        |never| match never {},
    )
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub identity: u64,
    pub composer: Option<Composer>,
    pub opening: Option<StartView>,
    pub ready: Vec<ReadyLead>,
    pub settings: Option<SessionSettings>,
    pub agent_switch: Option<Switch>,
    pub fleet_switch: Option<Switch>,
    pub metrics: Option<MetricsView>,
}
#[derive(Default)]
pub(super) struct State {
    demand: Demand,
    serial: u64,
    draft: launch::Draft,
    picker: picker::State,
    commands: commands::State,
    switches: autonomy::State,
    metrics: metrics::State,
}
impl State {
    pub(super) fn home_visible(&self) -> bool {
        self.demand.composer
    }
}
pub(super) fn update(m: &mut Model, e: Event) -> Cmd {
    if !available(m) {
        return Cmd::done();
    }
    match e {
        Event::Observe(d) if m.lead.demand != d => {
            if m.lead.demand.composer != d.composer {
                m.lead.draft.revision += 1;
            }
            m.lead.demand = d;
            render()
        }
        Event::ReadyNotified { identity, handles } if identity == m.session.identity() => {
            m.starts.notified(&handles);
            render()
        }
        Event::RestoreDraft { identity, handle }
            if identity == m.session.identity() && m.lead.demand.opening == Some(handle) =>
        {
            launch::restore(m, handle)
        }
        Event::Draft {
            identity,
            revision,
            intent,
        } if m.lead.demand.composer
            && identity == m.session.identity()
            && revision == m.lead.draft.revision =>
        {
            launch::act(m, intent)
        }
        Event::Settings {
            identity,
            target,
            generation,
            change,
        } if identity == m.session.identity() => picker::change(m, &target, generation, change),
        Event::BrowseSettings {
            target,
            generation,
            window,
        } => picker::browse(m, &target, generation, window),
        Event::Switch {
            identity,
            target,
            generation,
            on,
        } if identity == m.session.identity() => autonomy::set(m, target, generation, on),
        Event::Metrics(i) if m.lead.demand.metrics => metrics::act(m, i),
        Event::Completed { stamp, result } if stamp.identity == m.session.identity() => {
            match *result {
                Completion::Models(r) => launch::models(m, stamp, r),
                Completion::Preview(r) => launch::previewed(m, stamp, r),
                Completion::Upload(r) => launch::uploaded(m, stamp, r),
                Completion::Settings(r) => picker::received(m, stamp, r),
                Completion::DraftCommands(r) => commands::received(m, stamp, r),
                Completion::Fleet(r) => autonomy::fleet_done(m, stamp, r),
                Completion::Agent(r) => autonomy::agent_done(m, stamp, r),
                Completion::Report(q, r) => metrics::received(m, stamp, q, r),
            }
        }
        _ => Cmd::done(),
    }
}
pub(super) fn sync(m: &mut Model) -> Cmd {
    if !available(m) {
        return Cmd::done();
    }
    launch::sync(m)
        .and(commands::sync(m))
        .and(picker::sync(m))
        .and(autonomy::sync(m))
        .and(metrics::sync(m))
}
pub(super) fn opening(m: &Model, handle: u64) -> Option<StartView> {
    m.starts.view(handle, m.lead.draft.vacant())
}
pub(super) fn view(m: &Model) -> Option<View> {
    let d = &m.lead.demand;
    if !available(m) {
        return None;
    }
    let ready = m.starts.ready_notices();
    (d != &Demand::default() || !ready.is_empty()).then(|| View {
        ready,
        identity: m.session.identity(),
        composer: d.composer.then(|| launch::view(m)),
        opening: d.opening.and_then(|h| opening(m, h)),
        settings: picker::view(m),
        agent_switch: d.agent.as_ref().map(|_| autonomy::view(m, true)),
        fleet_switch: d.fleet.then(|| autonomy::view(m, false)),
        metrics: d.metrics.then(|| metrics::view(m)),
    })
}
