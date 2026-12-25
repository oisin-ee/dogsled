use super::*;
use dogsled_contract::{
    autonomy::AutonomyCause,
    endpoints::{SetAgentAutonomy, SetFleetAutonomy},
};
use std::collections::BTreeMap;
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum SwitchState {
    Idle,
    Applying,
    AwaitingPublication,
}
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Switch {
    pub generation: u64,
    pub target: Option<AgentKey>,
    pub label: String,
    pub on: Option<bool>,
    pub enabled: bool,
    pub state: SwitchState,
    pub lock_reason: Option<String>,
    pub unsupported: Vec<String>,
    pub failure: Option<Failure>,
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Scope {
    Fleet,
    Agent(draft::Key),
}
#[derive(Clone, PartialEq, Eq)]
struct Facts {
    scope: Option<Scope>,
    on: Option<bool>,
    cause: Option<AutonomyCause>,
    /// A worker follows its lead, so its switch is read only.
    worker: bool,
    locked: Option<&'static str>,
    unsupported: Vec<String>,
    credential: u64,
}
#[derive(Default)]
struct Control {
    facts: Option<Facts>,
    generation: u64,
}
struct Change {
    stamp: Stamp,
    on: bool,
    waiting: Option<(String, u64)>,
    pending: bool,
    failure: Option<Failure>,
}
#[derive(Default)]
pub(super) struct State {
    fleet: Control,
    agent: Control,
    changes: BTreeMap<Scope, Change>,
}
fn publication(m: &Model) -> Option<(String, u64)> {
    m.live
        .publications
        .snapshot
        .as_ref()
        .map(|s| (s.epoch.clone(), s.revision))
}
fn facts(m: &Model, agent: bool) -> Facts {
    let p = &m.live.publications;
    let fleet = p
        .autonomy
        .as_ref()
        .filter(|_| p.lanes.portal == Freshness::Current);
    let mut f = Facts {
        scope: None,
        on: None,
        cause: None,
        worker: false,
        locked: Some("Autonomy unavailable"),
        unsupported: Vec::new(),
        credential: m.session.identity(),
    };
    if !agent {
        if let Some(v) = fleet {
            f.on = Some(!v.fleet.is_empty());
            f.scope = Some(Scope::Fleet);
            f.unsupported = v.unsupported.clone();
            f.locked = None
        }
        return f;
    }
    let Some(key) = session_key(m) else { return f };
    let t = &key.target;
    let Some(a) = crate::app::inventory(m, t) else {
        return f;
    };
    let Some(v) = fleet else { return f };
    if v.unsupported.contains(&t.host) {
        f.locked = Some("This host does not support autonomy.");
        return f;
    }
    let owned = a.launch.is_some()
        || crate::app::team::team(m, t)
            .is_some_and(|team| team.host != t.host || team.pane.as_ref() != Some(&t.pane))
        || p.board()
            .iter()
            .flat_map(|b| &b.repos)
            .flat_map(|r| &r.rows)
            .any(|r| {
                r.kind == "agent"
                    && r.host == t.host
                    && r.pane.as_ref() == Some(&t.pane)
                    && (r.ownership_stale || r.owner_pane.is_some())
            });
    f.on = Some(a.autonomous.is_some());
    f.cause = a.autonomous;
    f.worker = owned;
    f.scope = Some(Scope::Agent(key));
    f.locked = match a.autonomous {
        Some(AutonomyCause::Fleet) => Some("The fleet switch controls this agent."),
        Some(AutonomyCause::Owner) => Some("This worker inherits autonomy from its lead."),
        _ if owned => Some("Workers inherit autonomy from their owner."),
        _ => None,
    };
    f
}
pub(super) fn sync(m: &mut Model) -> Cmd {
    let mut changed = false;
    for agent in [false, true] {
        let demand = if agent {
            m.lead.demand.agent.is_some()
        } else {
            m.lead.demand.fleet
        };
        let f = demand.then(|| facts(m, agent));
        if f.is_none()
            && if agent {
                m.lead.switches.agent.facts.is_none()
            } else {
                m.lead.switches.fleet.facts.is_none()
            }
        {
            continue;
        }
        let publication = publication(m);
        let s = &mut m.lead.switches;
        let c = if agent { &mut s.agent } else { &mut s.fleet };
        if let Some(f) = &f
            && let Some(scope) = &f.scope
            && let Some(op) = s.changes.get(scope)
            && !op.pending
            && op.waiting != publication
            && f.on.is_some()
        {
            s.changes.remove(scope);
            c.generation += 1;
            changed = true
        }
        if c.facts != f {
            c.facts = f;
            c.generation += 1;
            changed = true
        }
    }
    if changed { render() } else { Cmd::done() }
}
pub(super) fn view(m: &Model, agent: bool) -> Switch {
    let s = &m.lead.switches;
    let c = if agent { &s.agent } else { &s.fleet };
    let f = c.facts.as_ref();
    let op = f
        .and_then(|f| f.scope.as_ref())
        .and_then(|k| s.changes.get(k));
    let busy = op.is_some();
    // The label says why a switch is read only; the shells show no sentence beside it.
    let label = match f.map(|f| (f.cause, f.worker)) {
        Some((Some(AutonomyCause::Fleet), _)) => "Autonomous · fleet",
        Some((Some(AutonomyCause::Owner), _) | (_, true)) => "Autonomous · from lead",
        _ => "Autonomous",
    };
    Switch {
        generation: c.generation,
        target: agent.then(|| m.lead.demand.agent.clone()).flatten(),
        label: label.into(),
        on: f.and_then(|f| f.on),
        enabled: !busy && f.is_some_and(|f| f.on.is_some() && f.locked.is_none()),
        state: match op {
            None => SwitchState::Idle,
            Some(op) if op.pending => SwitchState::Applying,
            Some(_) => SwitchState::AwaitingPublication,
        },
        lock_reason: f.and_then(|f| f.locked.map(str::to_owned)),
        unsupported: f.map(|f| f.unsupported.clone()).unwrap_or_default(),
        failure: op.and_then(|op| op.failure.clone()),
    }
}
pub(super) fn set(m: &mut Model, target: Option<AgentKey>, generation: u64, on: bool) -> Cmd {
    let agent = target.is_some();
    let v = view(m, agent);
    if v.generation != generation || v.target != target || !v.enabled || v.on == Some(on) {
        return Cmd::done();
    }
    let f = facts(m, agent);
    if f.locked.is_some() || f.on != v.on {
        return Cmd::done();
    }
    let Some(scope) = f.scope else {
        return Cmd::done();
    };
    let control = if agent {
        &mut m.lead.switches.agent
    } else {
        &mut m.lead.switches.fleet
    };
    control.generation += 1;
    let stamp = stamp(m);
    let c = match target {
        None => api_request::portal_write::<SetFleetAutonomy, _, _>(
            m.session.api_url(),
            m.session.token(),
            &(),
            &SwitchBody { on },
            move |r| completed(stamp, Completion::Fleet(r)),
        ),
        Some(t) => api_request::portal_write::<SetAgentAutonomy, _, _>(
            m.session.api_url(),
            m.session.token(),
            &path(&t),
            &SwitchBody { on },
            move |r| completed(stamp, Completion::Agent(r)),
        ),
    };
    let waiting = publication(m);
    m.lead.switches.changes.insert(
        scope,
        Change {
            stamp,
            on,
            waiting,
            pending: true,
            failure: None,
        },
    );
    c.and(render())
}
fn finish<D>(
    m: &mut Model,
    s: Stamp,
    r: Reply<SwitchBody, D>,
    error: impl FnOnce(RequestFailure<D>) -> Failure,
) -> Cmd {
    let Some(scope) = m
        .lead
        .switches
        .changes
        .iter()
        .find_map(|(k, op)| (op.pending && op.stamp == s).then(|| k.clone()))
    else {
        return Cmd::done();
    };
    if (matches!(&scope, Scope::Fleet)
        || (m.live.selection.id == s.selection
            && session_key(m).is_some_and(|k| Scope::Agent(k) == scope)))
        && let Some(c) = refusal(m, s, &r)
    {
        return c;
    }
    let observed = facts(m, scope != Scope::Fleet);
    let published = publication(m);
    let changes = &mut m.lead.switches.changes;
    let Some(op) = changes.get_mut(&scope) else {
        return Cmd::done();
    };
    op.pending = false;
    if matches!(&r,Ok(v) if v.on==op.on)
        && observed.scope.as_ref() == Some(&scope)
        && observed.on == Some(op.on)
        && published != op.waiting
    {
        changes.remove(&scope);
    } else {
        op.waiting = published;
        op.failure = match r {
            Ok(v) if v.on != op.on => Some(Failure::Common(RequestError::InvalidReply {
                view: crate::messages::error(
                    "Switch not confirmed",
                    "Check the next published state.",
                    None,
                ),
            })),
            Err(f) => Some(error(f)),
            _ => None,
        }
    }
    render()
}
pub(super) fn fleet_done(m: &mut Model, s: Stamp, r: Reply<SwitchBody>) -> Cmd {
    finish(m, s, r, |f| common(f, "Fleet switch not confirmed"))
}
pub(super) fn agent_done(m: &mut Model, s: Stamp, r: Reply<SwitchBody, AgentSwitchError>) -> Cmd {
    finish(m, s, r, |f| {
        crate::app::owner_error(
            f,
            "Agent switch",
            "The service refused the change.",
            "Check the next published state.",
            |AgentSwitchError::AgentSwitchConflict(_)| {
                Failure::Refused(crate::messages::error(
                    "Agent switch refused",
                    "The agent is owned or its session changed.",
                    None,
                ))
            },
        )
    })
}
