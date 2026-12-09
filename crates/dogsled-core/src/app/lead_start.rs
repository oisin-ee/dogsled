//! One explicit start POST. An accepted service ID (never the local handle or request key)
//! joins later publications. Once bound, a start's destination cannot change.
use super::{AgentKey, Effect, Event, Model, render, session};
use crate::{
    api_request::{self, Body},
    region::{RequestError, ViewError},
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
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum StartPhase {
    Saving,
    NotConfirmed,
    Refused,
    Accepted,
    Dispatching,
    Ready,
    Failed(RequestError),
    Uncertain(Option<RequestError>),
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum StartFailure {
    Common(crate::region::RequestError),
    KeyConflict(ViewError),
    NotAccepted(ViewError),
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
    pub failure: Option<StartFailure>,
    pub bound: Option<AgentKey>,
    pub can_restore: bool,
}
/// A local start has a confirmed conversation address. This notice survives sidebar row replacement.
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadyLead {
    pub handle: u64,
    pub title: String,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    handle: u64,
    identity: u64,
}
struct Opening {
    key: String,
    listed: bool,
    seeded: bool,
    notified: bool,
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
    pub(in crate::app) fn take_sent(&mut self, target: &AgentKey) -> Option<String> {
        let o = self
            .openings
            .values_mut()
            .find(|o| !o.seeded && o.bound.as_ref() == Some(target))?;
        o.seeded = true;
        // With images, only the execution host knows the delivered prompt. A text-only
        // approximation cannot match that transcript turn and would appear as a duplicate.
        o.body.attachments.is_empty().then(|| o.body.prompt.clone())
    }
    pub(super) fn clear(&mut self) {
        self.openings.clear();
    }
    pub(in crate::app) fn represents(&self, h: u64, row: &super::home::LeadRow) -> bool {
        let Some(o) = self.openings.get(&h) else {
            return false;
        };
        if matches!(o.phase, StartPhase::Failed(_) | StartPhase::Uncertain(_)) {
            return false;
        }
        o.receipt.as_ref().is_some_and(|r| {
            row.lead_id.as_ref().map_or_else(
                || {
                    r.address
                        .as_ref()
                        .is_some_and(|a| row.key.host == a.host && row.key.pane == a.pane)
                },
                |id| *id == r.id,
            )
        })
    }
    pub(super) fn phase(&self, handle: u64) -> Option<&StartPhase> {
        Some(&self.openings.get(&handle)?.phase)
    }
    /// A lost reply must not turn a second click on the same opening into a new lead.
    /// A different opening can still use Home, even if the first reply never arrives.
    pub(super) fn unresolved_opening(
        &self,
        repo: &str,
        text: &str,
        images: &[super::draft::Image],
    ) -> bool {
        self.openings.values().any(|o| {
            matches!(o.phase, StartPhase::NotConfirmed | StartPhase::Uncertain(_))
                && o.body.repo == repo
                && o.body.prompt.trim() == text.trim()
                && o.body
                    .attachments
                    .iter()
                    .map(String::as_str)
                    .eq(images.iter().map(|i| i.name.as_str()))
        })
    }
    pub(super) fn ready_notices(&self) -> Vec<ReadyLead> {
        self.openings
            .values()
            .filter(|o| o.bound.is_some() && !o.notified)
            .map(|o| ReadyLead {
                handle: o.stamp.handle,
                title: o.title(),
            })
            .collect()
    }
    pub(super) fn notified(&mut self, handles: &[u64]) {
        for handle in handles {
            if let Some(o) = self.openings.get_mut(handle).filter(|o| o.bound.is_some()) {
                o.notified = true;
            }
        }
    }
    pub(super) fn refused_body(&self, handle: u64) -> Option<&CreateLeadBody> {
        let o = self.openings.get(&handle)?;
        matches!(o.phase, StartPhase::Failed(_) | StartPhase::Refused).then_some(&o.body)
    }
    pub(super) fn view(&self, handle: u64, empty_draft: bool) -> Option<StartView> {
        let o = self.openings.get(&handle)?;
        let r = o.receipt.as_ref();
        Some(StartView {
            handle,
            prompt: o.body.prompt.clone(),
            repo: o.body.repo.clone(),
            title: o.title(),
            phase: o.phase.clone(),
            failure: o.failure.clone(),
            status: o.phase.status().into(),
            launch_phase: r.and_then(|r| safe(r.phase.as_deref())),
            pane: r.and_then(|r| r.address.as_ref()).map(|a| a.pane.clone()),
            bound: o.bound.clone(),
            can_restore: empty_draft && self.refused_body(handle).is_some(),
        })
    }
}
impl StartPhase {
    /// The start has not settled: Dogsled is saving it, the service is starting it, or
    /// the shell is opening its transcript.
    #[must_use]
    pub const fn in_progress(&self) -> bool {
        matches!(
            self,
            Self::Saving | Self::Accepted | Self::Dispatching | Self::Ready
        )
    }
    pub(super) const fn status(&self) -> &'static str {
        match self {
            Self::Saving => "Saving the lead request.",
            Self::NotConfirmed => {
                "Start not confirmed. Inspect the fleet before starting another lead."
            }
            Self::Refused => "The service refused the lead request.",
            Self::Accepted | Self::Dispatching => "The service will start the lead.",
            Self::Ready => "Opening the lead's transcript.",
            Self::Failed(_) => "The service could not start the lead.",
            Self::Uncertain(_) => "The lead may have started. Dogsled did not retry it.",
        }
    }
}
fn safe(value: Option<&str>) -> Option<String> {
    let text: String = value?
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    (!text.trim().is_empty()).then_some(text)
}
fn launch_error(title: &str, description: Option<String>) -> RequestError {
    RequestError::Unavailable {
        view: ViewError {
            title: title.into(),
            description,
            actions: Vec::new(),
        },
        message: String::new(),
    }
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
            seeded: false,
            notified: false,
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
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartProxy {
    pub repo: String,
    pub handle: u64,
    pub title: String,
    pub phase: StartPhase,
}
pub(super) fn proxies(model: &Model) -> Vec<StartProxy> {
    model
        .starts
        .openings
        .values()
        .rev()
        .filter(|o| !o.listed)
        .map(|o| StartProxy {
            repo: o.body.repo.clone(),
            handle: o.stamp.handle,
            title: o.title(),
            phase: o.phase.clone(),
        })
        .collect()
}
impl Opening {
    fn title(&self) -> String {
        self.receipt
            .as_ref()
            .and_then(|r| r.name.clone())
            .unwrap_or_else(|| {
                if self.body.prompt.trim().is_empty() {
                    "New lead".into()
                } else {
                    self.body
                        .prompt
                        .split_whitespace()
                        .take(8)
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(72)
                        .collect()
                }
            })
    }
    fn accept(&mut self, r: LeadStartView) {
        self.phase = match r.state {
            LeadStartState::Accepted => StartPhase::Accepted,
            LeadStartState::Dispatching => StartPhase::Dispatching,
            LeadStartState::Ready => StartPhase::Ready,
            LeadStartState::Failed => {
                StartPhase::Failed(launch_error("Start failed", safe(r.error.as_deref())))
            }
            LeadStartState::Uncertain => StartPhase::Uncertain(
                safe(r.error.as_deref())
                    .map(|detail| launch_error("Start uncertain", Some(detail))),
            ),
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
                | RequestFailure::Transport { .. }
                | RequestFailure::Declared(LeadStartError::LeadKeyConflict(_)) => {
                    StartPhase::NotConfirmed
                }
                _ => StartPhase::Refused,
            };
            o.phase = phase;
            if let Some(auth) = session::auth_refusal(&model.session, stamp.identity, &f) {
                return session::refused(model, auth);
            }
            let failure = super::owner_error(
                f,
                "Lead request",
                StartPhase::Refused.status(),
                StartPhase::NotConfirmed.status(),
                |error| match error {
                    LeadStartError::LeadKeyConflict(_) => {
                        StartFailure::KeyConflict(crate::messages::error(
                            "Start not confirmed",
                            "This key already belongs to a different request. Check the fleet before starting another lead.",
                            None,
                        ))
                    }
                    LeadStartError::LeadNotAccepted(_) => {
                        StartFailure::NotAccepted(crate::messages::error(
                            "Lead request refused",
                            "Check host availability, then send the draft again.",
                            None,
                        ))
                    }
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

    let current = super::admitted(model);
    for o in model.starts.openings.values_mut() {
        let Some(saved) = &o.receipt else { continue };
        if let Some(latest) = starts
            .iter()
            .filter(|r| r.id == saved.id && r.revision >= saved.revision)
            .max_by_key(|r| r.revision)
            && latest != saved
        {
            let mut receipt = latest.clone();
            if receipt.revision == saved.revision {
                if receipt.state != saved.state {
                    continue;
                }
                receipt.name = receipt.name.or_else(|| saved.name.clone());
                receipt.phase = receipt.phase.or_else(|| saved.phase.clone());
                receipt.address = receipt.address.or_else(|| saved.address.clone());
            }
            o.accept(receipt);
        }
        if !current || o.listed {
            continue;
        }
        let Some(target) = &o.bound else { continue };
        o.listed = model.home.listed_lead(target).is_some_and(|row| {
            row.lead_id
                .as_ref()
                .is_none_or(|id| o.receipt.as_ref().is_some_and(|r| r.id == *id))
        });
    }
    model.consume_lead_opening();
}
