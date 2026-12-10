//! Qualify transient telemetry at receipt, using the shell clock, not the render time.
use super::{AgentKey, Model, actions};
use dogsled_contract::{
    agents::{
        ActivityDetail, ActivityView, LivePhase, LiveState, Role, TurnClock, UnavailableReason,
        current_turn,
    },
    inbox::InboxKind,
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct State {
    subscription: u64,
    epoch: Option<String>,
    revision: u64,
    generation: u64,
    producer: Option<String>,
    sequence: u64,
    expires: Option<u64>,
    gap: Option<&'static str>,
    detail: Option<(String, LiveState)>,
}
impl State {
    pub(super) fn invalidate(&mut self) {
        self.gap("Activity pending");
    }
    fn gap(&mut self, reason: &'static str) {
        self.expires = None;
        self.detail = None;
        self.gap = Some(reason)
    }
    pub(super) fn receive(
        &mut self,
        subscription: u64,
        view: Option<&ActivityView>,
        pane: &str,
        selected: Option<&dogsled_contract::agents::DetailSession>,
        now: Option<u64>,
    ) {
        if self.subscription != subscription {
            *self = Self {
                subscription,
                ..Self::default()
            };
        }
        let Some(v) = view else {
            self.gap("Activity unavailable");
            return;
        };
        if !valid(v)
            || v.pane != pane
            || self.epoch.as_ref().is_some_and(|e| e != &v.epoch)
            || self.revision > v.revision
            || self.generation > v.producer.generation
            || (self.generation != 0
                && self.generation == v.producer.generation
                && self.producer != v.producer.id)
        {
            self.gap("Invalid activity");
            return;
        }
        if selected.is_some_and(|s|!matches!(s,dogsled_contract::agents::DetailSession::Available(key) if v.session.as_ref()==Some(key))) {
            self.gap("Activity session mismatch"); return;
        }
        if self.revision == v.revision {
            return;
        }
        self.epoch = Some(v.epoch.clone());
        self.revision = v.revision;
        if self.generation != v.producer.generation {
            self.sequence = 0;
        }
        self.generation = v.producer.generation;
        self.producer.clone_from(&v.producer.id);
        match &v.detail {
            ActivityDetail::Unavailable { reason } => {
                self.gap(if *reason == UnavailableReason::UnsupportedHarness {
                    "Detailed activity unsupported"
                } else {
                    "Detailed activity unavailable"
                })
            }
            ActivityDetail::Available {
                sequence,
                valid_for_ms,
                state,
                ..
            } => {
                if *sequence < self.sequence {
                    self.gap("Invalid activity");
                    return;
                }
                self.sequence = *sequence;
                self.expires = now.and_then(|n| n.checked_add(*valid_for_ms));
                self.gap = None;
                self.detail = v.session.clone().map(|session| (session, state.clone()));
            }
        }
    }
}
fn bounded(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

fn valid(view: &ActivityView) -> bool {
    const SAFE: u64 = 9_007_199_254_740_991;
    if view.version != 1
        || !bounded(&view.pane, 128)
        || !bounded(&view.epoch, 256)
        || view.revision == 0
        || view.revision > SAFE
        || view.producer.generation > SAFE
        || view
            .session
            .as_ref()
            .is_some_and(|key| !bounded(key, 16 * 1024))
        || view
            .producer
            .id
            .as_ref()
            .is_some_and(|id| !bounded(id, 256))
    {
        return false;
    }
    let ActivityDetail::Available {
        sequence,
        received_at_ms,
        valid_for_ms,
        state,
    } = &view.detail
    else {
        return true;
    };
    let mut ids = BTreeSet::new();
    *sequence > 0
        && *sequence <= SAFE
        && *received_at_ms <= SAFE
        && *valid_for_ms <= 15_000
        && view.producer.generation > 0
        && view.producer.id.is_some()
        && view.session.is_some()
        && state.active_tools.len() <= 64
        && ((state.phase == LivePhase::ToolRunning) != state.active_tools.is_empty())
        && state.active_tools.iter().all(|tool| {
            bounded(&tool.call_id, 256)
                && bounded(&tool.name, 128)
                && ids.insert(&tool.call_id)
                && tool
                    .parent_call_id
                    .as_ref()
                    .is_none_or(|id| bounded(id, 256))
        })
}

fn live(model: &Model) -> Result<&LiveState, &'static str> {
    let state = &model.thread.activity;
    let key = model.thread.key().ok_or("Activity pending")?;
    if !super::healthy(model, key) {
        return Err("Agent state unavailable");
    }
    if state.subscription != model.live.selection.id {
        return Err("Activity pending");
    }
    if let Some(reason) = state.gap {
        return Err(reason);
    }
    let (session, detail) = state.detail.as_ref().ok_or("Activity pending")?;
    if session != &key.session {
        return Err("Activity session mismatch");
    }
    if !model
        .thread
        .now_ms
        .zip(state.expires)
        .is_some_and(|(n, e)| n < e)
    {
        return Err("Detailed activity expired");
    }
    Ok(detail)
}
pub(super) fn working(model: &Model, target: &AgentKey) -> bool {
    live(model).map_or_else(
        |_| super::coarse(model, target).is_some_and(|s| !matches!(s, "idle" | "done")),
        |s| s.phase != LivePhase::Idle,
    )
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningCall {
    pub id: String,
    pub name: String,
    pub call: Option<String>,
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveEdge {
    pub reasoning: Option<String>,
    pub calls: Vec<RunningCall>,
}
pub(super) fn edge(model: &Model) -> Option<LiveEdge> {
    let state = live(model).ok()?;
    let turns = model
        .live
        .selected_history()
        .map_or(&[][..], |h| current_turn(&h.turns));
    let reasoning = state
        .reasoning
        .as_ref()
        .filter(|s| {
            !s.is_empty()
                && !turns
                    .last()
                    .is_some_and(|t| t.role == Role::Thinking && &t.text == *s)
        })
        .cloned();
    let calls = state
        .active_tools
        .iter()
        .filter(|a| {
            !turns
                .iter()
                .any(|t| t.tool.as_ref().is_some_and(|t| t.call_id == a.call_id))
        })
        .map(|a| RunningCall {
            id: a.call_id.clone(),
            name: a.name.clone(),
            call: a.call.clone(),
        })
        .collect();
    Some(LiveEdge { reasoning, calls })
}
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Now {
    pub phase: Option<String>,
    pub detail: String,
    pub step: Option<String>,
    pub thoughts: Option<u64>,
    pub calls: Option<u64>,
    pub seconds: Option<u64>,
    pub running: Option<bool>,
    pub ask_age: Option<String>,
    pub running_workers: Option<u32>,
    pub last_turn_seconds: Option<u64>,
    pub last_turn: Option<String>,
    pub ending: Option<String>,
    pub pips: Vec<crate::app::home::Pip>,
}
pub(super) fn ask_age(model: &Model, target: &AgentKey) -> Option<String> {
    let age = model
        .live
        .publications
        .inbox
        .as_ref()?
        .items
        .iter()
        .filter(|i| i.host == target.host && i.pane == target.pane && i.kind == InboxKind::Ask)
        .map(|i| i.age_ms)
        .min()?;
    asked(model, age)
}

/// How long ago an ask with this published age was asked, for example "Asked 12m ago". None
/// while the inbox is not current.
pub(in crate::app) fn asked(model: &Model, age_ms: u64) -> Option<String> {
    if model.live.publications.lanes.inbox != crate::live::Freshness::Current {
        return None;
    }
    let seconds = age_ms.saturating_add(model.home.elapsed()) / 1000;
    Some(match seconds {
        0..=59 => "Asked just now".into(),
        60..=3599 => format!("Asked {}m ago", seconds / 60),
        3600..=86399 => format!("Asked {}h ago", seconds / 3600),
        _ => format!("Asked {}d ago", seconds / 86400),
    })
}

pub(in crate::app) fn now(model: &Model, target: &AgentKey) -> Now {
    let live = live(model);
    let data = live.ok();
    let a = crate::app::inventory(model, target);
    let pending = model.live.publications.lanes.inbox == crate::live::Freshness::Current
        && model
            .live
            .publications
            .inbox
            .iter()
            .flat_map(|i| &i.items)
            .any(|i| {
                i.host == target.host
                    && i.pane == target.pane
                    && matches!(i.kind, InboxKind::Ask | InboxKind::Prompt)
            });
    let (phase, detail) = if !super::connected(model, target) {
        (Some("Disconnected".into()), "Agent state unavailable")
    } else if pending || super::blocked(model, target) {
        (
            Some(if pending { "Needs you" } else { "Blocked" }.into()),
            "Needs you",
        )
    } else if let Some(s) = data {
        (
            Some(match s.phase {
                LivePhase::Idle => "Idle".into(),
                LivePhase::Working => "Working".into(),
                LivePhase::Thinking => "Thinking".into(),
                LivePhase::Responding => "Responding".into(),
                LivePhase::Compacting => "Auto-compacting".into(),
                LivePhase::ToolRunning => format!(
                    "Running tools: {}",
                    s.active_tools
                        .iter()
                        .map(|t| t.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            }),
            "Live",
        )
    } else {
        (
            super::coarse(model, target).map(|s| {
                match s {
                    "idle" => "Idle",
                    "working" => "Working",
                    s => s,
                }
                .into()
            }),
            live.err().unwrap_or("Activity pending"),
        )
    };
    let ending = a
        .and_then(|a| a.ending)
        .filter(|_| phase.as_deref() == Some("Idle"))
        .and_then(|k| k.label())
        .map(str::to_owned);
    let turns = model
        .live
        .selected_history()
        .map(|h| current_turn(&h.turns));
    let live_edge = edge(model);
    let counts = turns.zip(live_edge.as_ref()).filter(|_| detail == "Live");
    let clock = turns
        .zip(data)
        .filter(|_| detail == "Live")
        .and_then(|(ts, s)| TurnClock::from_history(ts, s.phase));
    let seconds = clock
        .zip(model.thread.now_ms)
        .and_then(|(c, n)| c.seconds(n));
    let pips = actions::team(model, target)
        .filter(|t| {
            ending.as_deref() == Some("Waiting") && t.address.as_ref() == model.live.selection()
        })
        .map_or_else(Vec::new, |t| model.waiting_pips(t));
    let finished_turns = model.live.selected_history().map(|h| {
        let current = current_turn(&h.turns);
        if data.map_or_else(
            || matches!(super::coarse(model, target), Some("idle" | "done")),
            |s| s.phase == LivePhase::Idle,
        ) {
            current
        } else {
            current_turn(&h.turns[..h.turns.len() - current.len()])
        }
    });
    let last_turn_seconds = finished_turns
        .and_then(|turns| TurnClock::from_history(turns, LivePhase::Idle))
        .and_then(|clock| clock.seconds(0));
    let running_workers = actions::team(model, target)
        .filter(|_| super::connected(model, target))
        .map(|team| {
            u32::try_from(
                team.members
                    .iter()
                    .filter(|m| {
                        use dogsled_contract::lead_work::{TeamMemberKind, TeamMemberState};
                        m.kind == TeamMemberKind::Agent
                            && m.state == TeamMemberState::Working
                            && m.address
                                .as_ref()
                                .and_then(|a| crate::app::inventory(model, &AgentKey::from(a)))
                                .is_some_and(|a| matches!(a.state.as_str(), "working" | "running"))
                    })
                    .count(),
            )
            .unwrap_or(u32::MAX)
        });
    Now {
        ask_age: ask_age(model, target),
        running_workers,
        last_turn_seconds,
        last_turn: last_turn_seconds.map(|s| format!("{}m {}s last turn", s / 60, s % 60)),
        phase,
        detail: detail.into(),
        ending,
        pips,
        step: actions::todos(model, target)
            .find_map(|t| (!t.current.trim().is_empty()).then(|| t.current.clone())),
        thoughts: counts.map(|(t, e)| {
            t.iter().filter(|t| t.role == Role::Thinking).count() as u64
                + u64::from(e.reasoning.is_some())
        }),
        calls: counts.map(|(t, e)| {
            t.iter().filter(|t| t.role == Role::Tool).count() as u64 + e.calls.len() as u64
        }),
        seconds,
        running: seconds
            .and(clock)
            .map(|c| matches!(c, TurnClock::Running { .. })),
    }
}
