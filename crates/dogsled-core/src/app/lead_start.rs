//! One explicit start POST. An accepted service ID (never the local handle or request key)
//! joins later publications. Once bound, a start's destination cannot change.
use super::{AgentKey, Effect, Event, Model, render, session};
use crate::{
    api_request::{self, Body},
    request_failure::RequestFailure,
};
use crux_core::Command;
use dogsled_contract::{
    agents::{CreateLeadBody, LeadStartState, LeadStartView},
    endpoints::{CreateLead, LeadStartError},
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

type Cmd = Command<Effect, Event>;
pub type Result = std::result::Result<LeadStartView, RequestFailure<LeadStartError>>;
#[derive(Facet, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum StartPhase {
    Saving,
    NotConfirmed,
    Refused,
    Accepted,
    Dispatching,
    Ready,
    Failed,
    Uncertain,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum StartFailure {
    Common(crate::region::RequestError),
    KeyConflict(crate::region::ViewError),
}
impl From<crate::region::RequestError> for StartFailure {
    fn from(error: crate::region::RequestError) -> Self {
        Self::Common(error)
    }
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartView {
    pub handle: u64,
    pub prompt: String,
    pub title: String,
    pub repo: String,
    pub phase: StartPhase,
    pub status: String,
    pub launch_phase: Option<String>,
    pub pane: Option<String>,
    pub error: Option<String>,
    pub failure: Option<StartFailure>,
    pub bound: Option<AgentKey>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    handle: u64,
    identity: u64,
    credential: u64,
}
struct Opening {
    key: String,
    listed: bool,
    body: CreateLeadBody,
    stamp: Stamp,
    receipt: Option<LeadStartView>,
    phase: StartPhase,
    failure: Option<StartFailure>,
    bound: Option<AgentKey>,
}
#[derive(Default)]
pub(super) struct State {
    sequence: u64,
    openings: BTreeMap<u64, Opening>,
}
impl State {
    pub(super) fn clear(&mut self) {
        self.openings.clear();
    }
    pub(super) fn phase(&self, handle: u64) -> Option<StartPhase> {
        Some(self.openings.get(&handle)?.phase)
    }
    pub(super) fn view(&self, handle: u64) -> Option<StartView> {
        let o = self.openings.get(&handle)?;
        let r = o.receipt.as_ref();
        Some(StartView {
            handle,
            prompt: o.body.prompt.clone(),
            repo: o.body.repo.clone(),
            title: o.title(),
            phase: o.phase,
            failure: o.failure.clone(),
            status: o.phase.status().into(),
            launch_phase: r.and_then(|r| safe(r.phase.as_deref())),
            pane: r.and_then(|r| r.address.as_ref()).map(|a| a.pane.clone()),
            error: r.and_then(|r| safe(r.error.as_deref())),
            bound: o.bound.clone(),
        })
    }
}
impl StartPhase {
    pub(super) const fn status(self) -> &'static str {
        match self {
            Self::Saving => "Saving the lead request.",
            Self::NotConfirmed => {
                "Start not confirmed. Inspect the fleet before starting another lead."
            }
            Self::Refused => "The service refused the lead request.",
            Self::Accepted | Self::Dispatching => "The service will start the lead.",
            Self::Ready => "Opening the lead's transcript.",
            Self::Failed => "The service could not start the lead.",
            Self::Uncertain => "The lead may have started. Dogsled did not retry it.",
        }
    }
}
fn safe(value: Option<&str>) -> Option<String> {
    Some(value?.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().filter(|c| !c.is_control()).take(200).collect())
}
/// A caller owns its admission and latch. This boundary owns key validation and reuse.
pub(super) fn submit(model: &mut Model, nonce: &[u8], body: CreateLeadBody) -> Option<(u64, Cmd)> {
    let bytes: [u8; 16] = nonce.try_into().ok()?;
    let key = format!("{:032x}", u128::from_be_bytes(bytes));
    let state = &mut model.starts;
    if state.openings.values().any(|o| o.key == key) {
        return None;
    }
    state.sequence = state.sequence.wrapping_add(1);
    let handle = state.sequence;
    let stamp = Stamp {
        handle,
        identity: model.session.identity(),
        credential: model.session.credential(),
    };
    let command = api_request::portal_request::<CreateLead, _, _>(
        model.session.api_url(),
        model.session.token(),
        &(),
        &(),
        Body::Keyed(&body, &key),
        move |result| Event::LeadAccepted {
            stamp,
            result: Box::new(result),
        },
    );
    state.openings.insert(
        handle,
        Opening {
            stamp,
            key,
            listed: false,
            body,
            receipt: None,
            phase: StartPhase::Saving,
            failure: None,
            bound: None,
        },
    );
    Some((handle, command.and(render())))
}
/// An opening remains navigable if its repository card goes away before inventory arrives.
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartProxy {
    pub handle: u64,
    pub title: String,
    pub phase: StartPhase,
}
pub(super) fn proxies(model: &Model) -> Vec<StartProxy> {
    model
        .starts
        .openings
        .values()
        .filter(|o| !o.listed)
        .map(|o| StartProxy {
            handle: o.stamp.handle,
            title: o.title(),
            phase: o.phase,
        })
        .collect()
}
impl Opening {
    fn title(&self) -> String {
        self.receipt
            .as_ref()
            .and_then(|r| r.name.clone())
            .unwrap_or_else(|| {
                self.body
                    .prompt
                    .split_whitespace()
                    .take(8)
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(72)
                    .collect()
            })
    }
    fn accept(&mut self, r: LeadStartView) {
        self.phase = match r.state {
            LeadStartState::Accepted => StartPhase::Accepted,
            LeadStartState::Dispatching => StartPhase::Dispatching,
            LeadStartState::Ready => StartPhase::Ready,
            LeadStartState::Failed => StartPhase::Failed,
            LeadStartState::Uncertain => StartPhase::Uncertain,
        };
        if r.state == LeadStartState::Ready && self.bound.is_none() {
            self.bound = r
                .address
                .as_ref()
                .filter(|a| !a.host.trim().is_empty() && !a.pane.trim().is_empty())
                .map(AgentKey::from);
        }
        self.receipt = Some(r);
    }
}
pub(super) fn accepted(model: &mut Model, stamp: Stamp, result: Result) -> Cmd {
    let Some(o) = model
        .starts
        .openings
        .get_mut(&stamp.handle)
        .filter(|o| o.stamp == stamp && o.phase == StartPhase::Saving)
    else {
        return Cmd::done();
    };
    match result {
        Ok(r) if !r.id.trim().is_empty() && r.revision > 0 => o.accept(r),
        Ok(_) => {
            o.phase = StartPhase::NotConfirmed;
            o.failure = Some(StartFailure::Common(
                crate::region::RequestError::InvalidReply {
                    view: crate::messages::error("Start not confirmed", o.phase.status(), None),
                },
            ));
        }
        Err(f) => {
            let phase = match &f {
                RequestFailure::Unavailable { .. }
                | RequestFailure::Malformed { .. }
                | RequestFailure::Transport { .. } => StartPhase::NotConfirmed,
                _ => StartPhase::Refused,
            };
            o.phase = phase;
            if let Some(auth) = session::auth_refusal(&model.session, stamp.credential, &f) {
                return session::refused(model, auth);
            }
            let failure = super::owner_error(
                f,
                "Lead request",
                StartPhase::Refused.status(),
                StartPhase::NotConfirmed.status(),
                |LeadStartError::LeadKeyConflict(_)| {
                    StartFailure::KeyConflict(crate::messages::error(
                        "Lead request refused",
                        "This key already belongs to a different request.",
                        None,
                    ))
                },
            );
            o.failure = Some(failure);
        }
    };
    render()
}
pub(super) fn sync(model: &mut Model) {
    let publications = &model.live.publications;
    let snapshot = publications.snapshot.as_deref();
    let starts = snapshot
        .and_then(|s| s.lead_starts.as_deref())
        .unwrap_or_default();
    let teams = snapshot
        .and_then(|s| s.lead_teams.as_deref())
        .unwrap_or_default();
    let current = super::admitted(model);
    for o in model.starts.openings.values_mut() {
        let Some(saved) = &o.receipt else { continue };
        if let Some(latest) = starts
            .iter()
            .filter(|r| r.id == saved.id && r.revision >= saved.revision)
            .max_by_key(|r| r.revision)
            && latest != saved
        {
            o.accept(latest.clone());
        }
        if !current || o.listed {
            continue;
        }
        let Some(target) = &o.bound else { continue };
        let listed = publications.agents.iter().flatten().any(|a| {
            a.host == target.host
                && a.pane == target.pane
                && a.state != "closed"
                && a.launch.is_none()
        });
        let root = teams.iter().find(|t| {
            t.address
                .as_ref()
                .is_some_and(|a| a.host == target.host && a.pane == target.pane)
        });
        o.listed =
            listed && root.is_none_or(|t| o.receipt.as_ref().is_some_and(|r| r.id == t.lead_id));
    }
}
