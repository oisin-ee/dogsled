//! Durable terminal handoffs and turn signals owned by the child's host.
//! Idle without `done` is not consent.
//! Identity is launch/item + pane + harness session, never the restorable Herdr terminal.

use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::probe::Agent;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// One line because Herdr refuses newlines in an argument.
pub const CONTRACT: &str = "End every turn with the end_turn tool. Its kind says how the turn ends: done (whole task complete), ask (you need an answer from your owner), blocked (you cannot continue), waiting (for your own open children), or reply (anything else). With ask, give document (a plan file) or questions (a form). The outcome comes to your inbox. Your owner reads its message: put your whole final reply in it and write nothing after it. Complete any imported unit with todo and its acceptance evidence before done. Use done once, after you commit, when the whole task is complete; dogsled then closes you and keeps your branch. Do not use done if you need an answer, cannot continue, or own open children. If a check-in or reminder needs no action, do not call end_turn again.";

/// What `end_turn` recorded. The message itself is in the transcript, which is its record.
#[derive(Debug, Clone, Serialize)]
pub struct Ended {
    pub kind: dogsled_contract::agents::EndTurnKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal: Option<Signal>,
    /// The portal ask that this turn posted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    /// What the agent reads back. A harness that cannot stop the turn must still stop.
    pub note: &'static str,
}

/// End the caller's turn. `reply` needs no pane, so a session outside Herdr can use it;
/// every other kind refuses without one. A refusal records nothing, so the agent can fix
/// the cause and call again.
pub fn end_turn(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    pane: Result<String>,
    kind: dogsled_contract::agents::EndTurnKind,
    message: &str,
    input: Option<crate::asks::Input<'_>>,
    now: u64,
) -> Result<Ended> {
    use dogsled_contract::agents::EndTurnKind;
    let message = message.trim();
    if message.is_empty() {
        return Err(Error::Invalid(
            "end_turn needs a message: the reply your owner reads".into(),
        ));
    }
    if kind != EndTurnKind::Ask && input.is_some() {
        return Err(Error::Invalid(format!(
            "end_turn kind {} takes no document or questions; only ask posts them",
            kind.as_str()
        )));
    }
    let mut ended = Ended {
        kind,
        mark: None,
        signal: None,
        ask: None,
        note: "Turn ended. Write nothing more.",
    };
    match kind {
        EndTurnKind::Reply => {}
        EndTurnKind::Waiting => {
            let pane = pane?;
            if !owners(ledger)?.contains_key(&pane) {
                return Err(Error::Invalid(format!(
                    "{pane} owns no open children or queued work; end the turn with another kind"
                )));
            }
        }
        EndTurnKind::Done => {
            ended.mark = Some(mark_with(ledger, shell, &pane?, Some(message), now)?);
        }
        EndTurnKind::Ask => {
            let input = input.ok_or_else(|| {
                Error::Invalid("end_turn ask needs a document or questions".into())
            })?;
            let (signal, ask) = ask(ledger, shell, &pane?, message, input, now)?;
            ended.signal = signal;
            ended.ask = Some(ask.id);
            ended.note = if ask.outcome.is_some() {
                "Turn ended. Autonomous mode sent the outcome to your inbox. Write nothing more."
            } else {
                "Turn ended. Your owner sees the ask on the portal, and the outcome comes to your inbox. Write nothing more."
            };
        }
        EndTurnKind::Blocked => {
            let blocked = crate::lifecycle::Signal::Blocked;
            ended.signal = Some(signal(ledger, shell, &pane?, blocked, message, now)?);
        }
    }
    Ok(ended)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    pub repo: String,
    pub name: String,
    pub ahead: u64,
    /// Integrated into the default branch.
    pub landed: bool,
    /// Execution-host time of a positive local and origin absence check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<u64>,
}

impl Branch {
    /// Work that may still need landing: not merged, and not proven absent locally and on
    /// origin. Record retirement keeps its own fences; this answers only what to report.
    pub fn open(&self) -> bool {
        !self.landed && self.gone.is_none()
    }
}

/// A live working turn. Missing evidence remains missing across restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub state_change_seq: Option<u64>,
    pub state_since_ms: Option<u64>,
}

impl Turn {
    pub(crate) fn of_agent(agent: &Agent) -> Self {
        Self {
            state_change_seq: agent.state_change_seq,
            state_since_ms: agent.state_since_ms,
        }
    }

    pub(crate) fn same_as(&self, other: &Self) -> bool {
        let axes = [
            self.state_change_seq.zip(other.state_change_seq),
            self.state_since_ms.zip(other.state_since_ms),
        ];
        axes.iter().any(Option::is_some) && axes.iter().flatten().all(|(a, b)| a == b)
    }

    pub(crate) fn precedes(&self, agent: &Agent) -> bool {
        let later_seq = matches!(
            (self.state_change_seq, agent.state_change_seq),
            (Some(before), Some(after)) if after > before
        );
        let later_since = matches!(
            (self.state_since_ms, agent.state_since_ms),
            (Some(since), Some(now)) if now > since
        );
        agent.state == "working" && (later_seq || later_since)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signal {
    pub kind: crate::lifecycle::Signal,
    pub text: String,
    pub event_id: String,
    pub turn: Turn,
    pub session: String,
    pub recorded_ms: u64,
    pub cleared_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub pane: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// Legacy completion number, also used for reply deduplication. Zero means counters reset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<u64>,
    pub marked_ms: u64,
    /// New done calls retain their turn identity; legacy done marks have no turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_turn: Option<Turn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<Signal>,
    /// Superseded nonterminal events remain available to the originating owner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signal_history: Vec<Signal>,
    /// Input identities already claimed by this session, including lease replays.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub signal_inputs: BTreeSet<String>,
    /// New input releases only the current signal's conflict guard, not its visibility.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signal_delivered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<Branch>,
    /// The child's checkout is detached: it has no branch to land, and its commits must be
    /// held by the default branch or a remote. Recorded so the handoff checks it once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<crate::items::Reply>,
    /// The reply came from the native `done` handoff, so it proves the child finished. A
    /// sealed terminal receipt is a result, not a native `done`, so it never proves a
    /// handoff. Marks from before this field load with `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native_done: bool,
    /// The message of the `end_turn` call that marked this turn done. It is the final reply,
    /// also for a harness whose transcript does not show the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_turn_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped_ms: Option<u64>,
}

type Marks = BTreeMap<String, Mark>;

fn has_done(mark: &Mark) -> bool {
    // A legacy mark is a done call. A signal-only record always keeps its signal,
    // including after clearing, and has no done turn.
    mark.done_turn.is_some() || mark.signal.is_none()
}

fn conflict(pane: &str) -> Error {
    Error::Refused {
        code: crate::error::Refusal::SignalConflict,
        detail: format!("{pane}: the turn already has a conflicting signal or done handoff"),
    }
}

fn unproven(pane: &str) -> Error {
    Error::Refused {
        code: crate::error::Refusal::SignalUnproven,
        detail: format!("{pane}: turn signal identity is unproven; nothing was recorded"),
    }
}

fn waiting(agent: &Agent) -> bool {
    matches!(agent.state.as_str(), "idle" | "done")
}

pub(crate) fn identity(
    ledger: &Ledger,
    pane: &str,
    terminal: Option<&str>,
) -> Result<Option<String>> {
    if let Some(id) = crate::launch::identity(ledger, pane, terminal)? {
        return Ok(Some(id));
    }
    for item in crate::items::open_on(ledger, crate::hosts::LOCAL, pane)? {
        if crate::launch::item_owns_pane(ledger, &item.id, pane, terminal)? {
            return Ok(Some(item.id));
        }
    }
    Ok(None)
}

pub(crate) fn key(mark: &Mark) -> String {
    // Preserve the established in-memory iteration order. The database stores the
    // three identity columns, never this transient map index.
    serde_json::json!([mark.item, mark.pane, mark.session]).to_string()
}

fn matches(mark: &Mark, agent: &Agent) -> bool {
    mark.pane == agent.pane && mark.session == agent.agent_session
}

/// Whether `agent`'s pane holds a done mark. Input to such a pane must take the done lock,
/// which seals the mark and decides whether to refuse the input.
pub(crate) fn marked(tx: &rusqlite::Transaction<'_>, agent: &Agent) -> Result<bool> {
    Ok(crate::host_store::marks_rows(tx)?
        .values()
        .any(|mark| matches(mark, agent) && has_done(mark)))
}

fn owners(ledger: &Ledger) -> Result<BTreeMap<String, Vec<String>>> {
    let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for item in crate::items::open(ledger)? {
        owners
            .entry(item.owner_pane)
            .or_default()
            .push(item.name.unwrap_or(item.pane));
    }
    for ticket in crate::work::queue(ledger)?
        .into_iter()
        .filter(|t| matches!(t.state.as_str(), "pending" | "admitting"))
    {
        owners
            .entry(ticket.request.owner)
            .or_default()
            .push(format!("queued {}", ticket.id));
    }
    Ok(owners)
}

/// The owner's closed children whose branches are not merged, not gone and not dropped.
/// Closing a child keeps its branch, so only the owner can land or drop it.
fn unlanded(ledger: &Ledger, pane: &str) -> Result<Vec<String>> {
    Ok(crate::items::list(ledger)?
        .into_iter()
        .filter(|i| i.owner_pane == pane && i.closed_ms.is_some() && i.dropped_ms.is_none())
        .filter_map(|i| {
            let branch = i.branch.as_ref().filter(|b| b.open())?;
            Some(format!("{} (+{}, id {})", branch.name, branch.ahead, i.id))
        })
        .collect())
}

/// The pane's unit evidence. An error stays an error: it never reads as a plain pane.
type Evidence = std::result::Result<crate::launch::Execution, String>;

fn evidence(ledger: &Ledger, mark: &Mark, agent: &Agent) -> Evidence {
    crate::launch::execution(ledger, mark.item.as_deref(), agent).map_err(|e| e.to_string())
}

/// `done` can end a plain pane's work. A unit execution ends only when its worker
/// acknowledged the sealed terminal boundary; until then its owner can still continue it.
fn closable(evidence: &Evidence) -> bool {
    matches!(
        evidence,
        Ok(crate::launch::Execution::Plain | crate::launch::Execution::Returned)
    )
}

/// A successful mark was made while working. Its first idle/done observation ends that turn,
/// even after restore with no `completion_seq`. Working/blocked/unknown never authorize close.
/// Once sealed it is terminal: a later turn cannot revoke it, but busy panes still never close.
/// An unreturned unit is not sealed. A seal written before this rule stays, and `terminal`
/// decides.
fn seal(mark: &mut Mark, agent: &Agent, evidence: &Evidence) {
    if has_done(mark) && mark.sealed.is_none() && waiting(agent) && closable(evidence) {
        mark.sealed = Some(agent.completion_seq.unwrap_or(0));
    }
}

fn terminal(mark: &Mark, evidence: &Evidence) -> bool {
    mark.sealed.is_some() && closable(evidence)
}

/// Who offers input to a marked pane.
#[derive(Debug, Clone, Copy)]
pub enum Input<'a> {
    /// The pane's own inbox reader claims records.
    Claim,
    /// A sender puts a record; `from` is the whole sender, because a pane ID is unique only
    /// on its own host.
    Put {
        from: Option<&'a crate::inbox::Sender>,
    },
    /// The local owner continues a unit execution whose launch record predates the owner
    /// host. `continue_legacy` is the only caller: its acceptance proves the original
    /// admission and the owner's live session under the launch lock.
    Legacy { from: &'a crate::inbox::Sender },
}

// This lock also serializes inbox acceptance and process handoff; the transaction
// protects the mark rows without spanning those outside effects.
fn marks_transaction<T>(
    ledger: &Ledger,
    change: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T>,
) -> Result<T> {
    ledger.with_lock("done", || crate::store::write(ledger, change))
}

pub fn observe(ledger: &Ledger, agents: &mut [Agent]) -> Result<()> {
    marks_transaction(ledger, |tx| {
        let before: Marks = crate::host_store::marks_rows(tx)?;
        let mut marks = before.clone();
        let owners = owners(ledger)?;
        for agent in agents.iter() {
            crate::lead_store::follow_session(tx, agent)?;
        }
        let leads = crate::lead_store::list_in(tx)?;
        let now = crate::ledger::now_ms();
        for agent in agents {
            // A lead has no completion contract. It still publishes its lifecycle and work.
            if crate::leads::protected(&leads, &agent.pane, agent.terminal_id.as_deref()) {
                agent.signal = None;
                agent.done = false;
                agent.finishing = false;
                agent.handoff = Some("none".to_owned());
                agent.owns_open = owners.contains_key(&agent.pane);
                crate::lifecycle::publish(agent, crate::lifecycle::Host::Up);
                crate::web_store::asks::follow_session(tx, agent)?;
                continue;
            }
            crate::web_store::asks::withdraw_earlier(tx, agent, now)?;
            crate::web_store::asks::follow_session(tx, agent)?;
            let mut done = false;
            let mut recorded = false;
            let mut called = false;
            // The terminal evidence the unit return needs. It is one read per pane.
            let mut ready = false;
            let mut active_signal = None;
            for mark in marks.values_mut().filter(|m| matches(m, agent)) {
                if let Some(signal) = &mut mark.signal
                    && signal.session == agent.agent_session.as_deref().unwrap_or("")
                {
                    if signal.cleared_ms.is_none() && signal.turn.precedes(agent) {
                        signal.cleared_ms = Some(now);
                    }
                    if signal.cleared_ms.is_none() {
                        active_signal = Some(signal.kind.as_str().to_owned());
                    }
                }
                if !has_done(mark) {
                    continue;
                }
                let evidence = evidence(ledger, mark, agent);
                seal(mark, agent, &evidence);
                let closable = terminal(mark, &evidence)
                    && waiting(agent)
                    && !owners.contains_key(&agent.pane);
                done |= closable;
                // The handoff is recorded only with its saved final reply and the
                // launch evidence the unit return needs.
                if closable && mark.reply.is_some() {
                    if !ready {
                        ready = crate::launch::handoff_ready(
                            ledger,
                            &agent.pane,
                            agent.terminal_id.as_deref(),
                        )?;
                    }
                    recorded |= ready;
                }
                called = true;
            }
            // `done` stays the guard's turn-end fact: the handoff that records the reply
            // looks for it. The published handoff below is the stricter claim.
            agent.signal = active_signal;
            agent.done = done;
            // The native `done` was accepted, but the handoff is not complete.
            agent.finishing = called && !recorded;
            // The handoff is published from these fresh facts, so a second observation
            // never reads back its own previous value.
            agent.handoff = Some(
                match (recorded, agent.finishing) {
                    (true, _) => "recorded",
                    (false, true) => "accepted",
                    (false, false) => "none",
                }
                .to_owned(),
            );
            // The same scan the done guard uses: open items and pending or admitting
            // child tickets. A turn that ended while the agent owns work waits for it.
            agent.owns_open = owners.contains_key(&agent.pane);
            // The lifecycle owner publishes the state with the agent, so every reader of
            // the host snapshot sees the state this host observed.
            crate::lifecycle::publish(agent, crate::lifecycle::Host::Up);
        }
        if before != marks {
            crate::host_store::replace_marks(tx, &marks)?;
        }
        Ok(())
    })
}

pub fn finished(ledger: &Ledger, agents: &[Agent]) -> Result<BTreeSet<String>> {
    let mut agents = agents.to_vec();
    observe(ledger, &mut agents)?;
    Ok(agents
        .into_iter()
        .filter(|a| a.done)
        .map(|a| a.pane)
        .collect())
}

/// Validate while the caller can still repair its work. No mark is written on a refusal.
pub fn mark(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    pane: &str,
    now: u64,
) -> Result<Mark> {
    mark_with(ledger, shell, pane, None, now)
}

/// `mark`, with the final reply the agent gave through `end_turn`.
fn mark_with(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    pane: &str,
    message: Option<&str>,
    now: u64,
) -> Result<Mark> {
    let agent = crate::inbox::local_agent(shell, pane)?;
    if crate::leads::on_pane(ledger, pane, agent.terminal_id.as_deref())?.is_some() {
        return Err(crate::leads::refuse_signal(pane, "done"));
    }
    if agent.state != "working" {
        return Err(Error::Invalid(format!(
            "{pane} is {}; end the turn that completes your task with end_turn kind done",
            agent.state
        )));
    }
    if let Some(open) = owners(ledger)?.get(pane) {
        return Err(Error::Invalid(format!(
            "{pane} still owns open work: {}. Finish or close each child and cancel queued work before calling done",
            open.join(", ")
        )));
    }
    let unlanded = unlanded(ledger, pane)?;
    if !unlanded.is_empty() {
        return Err(Error::Invalid(format!(
            "{pane} still owns branches that are not merged: {}. Merge each one, or run `dogsled drop <id>` when its work is not needed, before calling done",
            unlanded.join(", ")
        )));
    }
    let session = agent.agent_session.clone().ok_or_else(|| {
        Error::Invalid(format!(
            "{pane}: Herdr reports no agent session; cannot record a durable done"
        ))
    })?;
    let item = identity(ledger, pane, agent.terminal_id.as_deref())?;
    let (branch, detached) = match preflight(shell, &agent)? {
        Preflight::None => (None, false),
        Preflight::Detached => (None, true),
        Preflight::Branch(branch) => (Some(branch), false),
    };
    let mut mark = Mark {
        pane: pane.into(),
        item,
        session: Some(session),
        name: agent.name.clone(),
        after: agent.state_change_seq,
        sealed: None,
        marked_ms: now,
        done_turn: Some(Turn::of_agent(&agent)),
        signal: None,
        signal_history: Vec::new(),
        signal_inputs: BTreeSet::new(),
        signal_delivered: false,
        branch,
        detached,
        reply: None,
        native_done: false,
        end_turn_message: message.map(str::to_owned),
        closed_ms: None,
        dropped_ms: None,
    };
    marks_transaction(ledger, |tx| {
        let mut marks: Marks = crate::host_store::marks_rows(tx)?;
        for existing in marks.values().filter(|m| matches(m, &agent)) {
            if let Some(signal) = &existing.signal
                && signal.cleared_ms.is_none()
                && !existing.signal_delivered
                && signal.turn.same_as(&Turn::of_agent(&agent))
            {
                return Err(conflict(pane));
            }
        }
        if let Some(existing) = marks.get(&key(&mark))
            && existing.sealed.is_some()
        {
            return Err(Error::Invalid(format!(
                "{pane} finished; start a new child for more work"
            )));
        }
        if let Some(existing) = marks.get(&key(&mark)) {
            mark.signal_history.clone_from(&existing.signal_history);
            mark.signal_history.extend(existing.signal.clone());
            mark.signal_inputs.clone_from(&existing.signal_inputs);
        }
        marks.insert(key(&mark), mark.clone());
        crate::host_store::replace_marks(tx, &marks)
    })?;
    Ok(mark)
}

/// Record a nonterminal turn signal without checkout or child-work preconditions.
pub fn signal(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    pane: &str,
    kind: crate::lifecycle::Signal,
    text: &str,
    now: u64,
) -> Result<Signal> {
    let agent = crate::inbox::local_agent(shell, pane)?;
    if crate::leads::on_pane(ledger, pane, agent.terminal_id.as_deref())?.is_some() {
        return Err(crate::leads::refuse_signal(pane, kind.as_str()));
    }
    let turn = working_turn(&agent, kind.as_str())?;
    let item = identity(ledger, pane, agent.terminal_id.as_deref())?;
    marks_transaction(ledger, |tx| {
        record_signal(tx, ledger, &agent, &turn, item, kind, text, now)
    })
}

/// The working turn of `agent`, with its harness session, for a call named `call`.
fn working_turn(agent: &Agent, call: &str) -> Result<(Turn, String)> {
    let pane = &agent.pane;
    if agent.state != "working" {
        return Err(Error::Invalid(format!(
            "{pane} is {}; call {call} during the working turn",
            agent.state
        )));
    }
    let session = agent
        .agent_session
        .clone()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| unproven(pane))?;
    Ok((Turn::of_agent(agent), session))
}

/// Record the signal in the caller's done transaction. A retry with the same signal in the
/// same turn returns the first one.
#[allow(clippy::too_many_arguments)]
fn record_signal(
    tx: &rusqlite::Transaction<'_>,
    ledger: &Ledger,
    agent: &Agent,
    (turn, session): &(Turn, String),
    item: Option<String>,
    kind: crate::lifecycle::Signal,
    text: &str,
    now: u64,
) -> Result<Signal> {
    let pane = agent.pane.as_str();
    let mut marks: Marks = crate::host_store::marks_rows(tx)?;
    for mark in marks.values().filter(|m| matches(m, agent)) {
        if has_done(mark) {
            return Err(conflict(pane));
        }
        if let Some(existing) = &mark.signal
            && existing.cleared_ms.is_none()
            && !mark.signal_delivered
            && existing.turn.same_as(turn)
            && existing.kind == kind
            && existing.text == text
        {
            return Ok(existing.clone());
        }
    }
    // Read the baseline under the same lock as claims. A first signal must not
    // miss a claim that completed while it waited for this lock.
    let claimed: BTreeSet<String> = if let Some(terminal) = &agent.terminal_id {
        crate::inbox::received(ledger, terminal)?
            .into_iter()
            .filter(|record| {
                matches!(record.kind.as_str(), "message" | "task" | "answer")
                    && matches!(
                        record.state,
                        crate::inbox::State::Claimed | crate::inbox::State::Delivered
                    )
            })
            .map(|record| record.id)
            .collect()
    } else {
        BTreeSet::new()
    };
    let session_hash = crate::unit_transport::digest_hex(session.as_bytes());
    let signal = Signal {
        kind,
        text: text.to_owned(),
        event_id: format!(
            "sig-{pane}-{session_hash}-{}-{}-{}",
            turn.state_change_seq
                .map_or_else(|| "unknown".into(), |s| s.to_string()),
            turn.state_since_ms
                .map_or_else(|| "unknown".into(), |s| s.to_string()),
            crate::ledger::new_id()
        ),
        turn: turn.clone(),
        session: session.clone(),
        recorded_ms: now,
        cleared_ms: None,
    };
    let mut mark = Mark {
        pane: pane.to_owned(),
        item,
        session: Some(session.clone()),
        name: agent.name.clone(),
        after: None,
        sealed: None,
        marked_ms: now,
        done_turn: None,
        signal: Some(signal.clone()),
        signal_history: Vec::new(),
        signal_inputs: claimed,
        signal_delivered: false,
        branch: None,
        detached: false,
        reply: None,
        native_done: false,
        end_turn_message: None,
        closed_ms: None,
        dropped_ms: None,
    };
    if let Some(previous) = marks.get(&key(&mark)) {
        mark.signal_history.clone_from(&previous.signal_history);
        mark.signal_history.extend(previous.signal.clone());
        mark.signal_inputs
            .extend(previous.signal_inputs.iter().cloned());
    }
    marks.insert(key(&mark), mark);
    crate::host_store::replace_marks(tx, &marks)?;
    Ok(signal)
}

/// Submit one ask and record its worker signal in the same transaction. Leads publish only
/// the pending ask. An autonomous outcome goes directly to the inbox without a waiting signal.
fn ask(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    pane: &str,
    text: &str,
    input: crate::asks::Input<'_>,
    now: u64,
) -> Result<(Option<Signal>, dogsled_contract::asks::Ask)> {
    let agent = crate::inbox::local_agent(shell, pane)?;
    let lead = crate::leads::on_pane(ledger, pane, agent.terminal_id.as_deref())?.is_some();
    let working = working_turn(&agent, "end_turn ask")?;
    let terminal = agent.terminal_id.clone().ok_or_else(|| no_reader(pane))?;
    let entry = crate::asks::prepare(&agent, &working, terminal.clone(), input, now)?;
    let item = if lead {
        None
    } else {
        identity(ledger, pane, Some(&terminal))?
    };
    let result = ledger.with_lock(crate::autonomy::REQUEST_LOCK, || {
        let autonomous = crate::autonomy::cause_of(ledger, pane)?.is_some();
        marks_transaction(ledger, |tx| {
            if crate::web_store::inbox::reader(tx, &terminal)?.is_none() {
                return Err(no_reader(pane));
            }
            let signal = if lead || autonomous {
                if crate::host_store::marks_rows(tx)?
                    .values()
                    .any(|mark| matches(mark, &agent) && has_done(mark))
                {
                    return Err(conflict(pane));
                }
                None
            } else {
                Some(record_signal(
                    tx,
                    ledger,
                    &agent,
                    &working,
                    item,
                    crate::lifecycle::Signal::Ask,
                    text,
                    now,
                )?)
            };
            let saved = crate::asks::submit(tx, ledger, entry, autonomous, &agent, now)?;
            Ok((signal, saved.ask))
        })
    })?;
    if result.1.outcome.is_some() {
        crate::inbox::signal(ledger);
    }
    Ok(result)
}

fn no_reader(pane: &str) -> Error {
    Error::Invalid(format!(
        "{pane} has no dogsled inbox reader, so the answer cannot get to it; nothing was recorded"
    ))
}

/// What the child's checkout is: no agent worktree, a detached one with no branch to land, or
/// a branch to land.
#[derive(Debug)]
enum Preflight {
    /// The pane works in no agent worktree.
    None,
    /// A detached checkout. It has no branch, and its commits are already held elsewhere.
    Detached,
    /// A branch to land.
    Branch(Branch),
}

fn preflight(shell: &dyn crate::shell::Shell, agent: &Agent) -> Result<Preflight> {
    let panes = if agent.cwd.is_none() {
        crate::cleanup::current_panes(shell)?
    } else {
        Vec::new()
    };
    let cwd = agent.cwd.as_deref().or_else(|| {
        panes
            .iter()
            .find(|p| p.pane_id == agent.pane)
            .and_then(|p| p.cwd.as_deref())
    });
    let Some(cwd) = cwd else {
        return Ok(Preflight::None);
    };
    let Some(tree) = crate::worktree::linked_or_detached(shell, cwd)? else {
        return Ok(Preflight::None);
    };
    // A removal's mark stands for the agent worktree that it replaced.
    let lock = crate::worktree::lock_reason(shell, &tree.checkout, &tree.path)?;
    if crate::worktree::unmarked(lock.as_deref()) != Some(crate::worktree::AGENT_LOCK) {
        return Ok(Preflight::None);
    }
    let dirty = crate::loss::dirty_paths(shell, &tree.path, false)?;
    if !dirty.is_empty() {
        return Err(Error::Invalid(format!(
            "{} has uncommitted or untracked changes: {}. Commit or preserve these changes before calling done",
            tree.path,
            dirty.join(", ")
        )));
    }
    let repo = tree.checkout.display().to_string();
    // A detached checkout has no branch. None is invented for it, so its commits must be
    // held by the default branch or a refreshed remote ref, exactly as for a branch.
    let detached = tree.branch.is_empty();
    let evidence = if detached {
        crate::loss::Evidence::fetch(shell, &repo)
    } else {
        crate::loss::Evidence::keeping_branch(&repo, &tree.branch)
    };
    if let Some(warning) = &evidence.warning {
        eprintln!("{warning}");
    }
    let head = crate::worktree::head_sha(shell, &tree.path)?;
    let loss = evidence.assess(shell, &head, Some(&tree.path))?;
    if !loss.loses_nothing() {
        return Err(Error::Invalid(format!(
            "{}: {}. Preserve the work before calling done",
            tree.path,
            loss.detail()
        )));
    }
    if detached {
        return Ok(Preflight::Detached);
    }
    let mut branch = Branch {
        repo,
        name: tree.branch,
        ahead: 0,
        landed: false,
        gone: None,
    };
    refresh_branch(shell, &mut branch)?;
    Ok(Preflight::Branch(branch))
}

pub fn refresh_branch(shell: &dyn crate::shell::Shell, branch: &mut Branch) -> Result<bool> {
    for reference in [
        format!("refs/heads/{}", branch.name),
        format!("refs/remotes/origin/{}", branch.name),
    ] {
        if branch_ref_exists(shell, branch, &reference)? {
            refresh_tip(shell, branch, &reference)?;
            return Ok(true);
        }
    }
    Ok(false)
}

fn branch_ref_exists(
    shell: &dyn crate::shell::Shell,
    branch: &Branch,
    reference: &str,
) -> Result<bool> {
    let out = crate::drop::git(
        shell,
        &branch.repo,
        &["show-ref", "--verify", "--quiet", reference],
    )?;
    match out.status {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(Error::Invalid(format!(
            "{}: cannot inspect branch {}: {}",
            branch.repo,
            branch.name,
            out.stderr.trim()
        ))),
    }
}

fn refresh_tip(shell: &dyn crate::shell::Shell, branch: &mut Branch, tip: &str) -> Result<()> {
    let landed = crate::loss::Evidence::default_only(&branch.repo)
        .assess(shell, tip, None)?
        .landed();
    let ahead = if landed {
        0
    } else {
        let base = crate::integration::base(shell, &branch.repo)?;
        shell
            .run_ok(
                "git",
                &[
                    "-C".into(),
                    branch.repo.clone(),
                    "rev-list".into(),
                    "--count".into(),
                    format!("{base}..{tip}"),
                ],
            )?
            .stdout
            .trim()
            .parse()
            .map_err(|_| Error::Invalid(format!("{}: invalid branch commit count", branch.repo)))?
    };
    branch.landed = landed;
    branch.ahead = ahead;
    Ok(())
}

const BRANCH_PROBE_INTERVAL_MS: u64 = 60 * 60 * 1000;

fn branch_common_dir(
    shell: &dyn crate::shell::Shell,
    branch: &Branch,
) -> Result<std::path::PathBuf> {
    Ok(crate::worktree::common_dir(shell, std::path::Path::new(&branch.repo))?.canonicalize()?)
}

/// Probe an absent local head at most once per hour, and apply the result only
/// while the repository, local head and origin URL still match the measurement.
fn with_origin_probe<T>(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    branch: &Branch,
    common: &std::path::Path,
    now: u64,
    apply: impl FnOnce(Result<crate::drop::OriginHead>) -> Result<T>,
) -> Result<Option<T>> {
    let reference = format!("refs/heads/{}", branch.name);
    let origin = || crate::drop::git(shell, &branch.repo, &["remote", "get-url", "origin"]);
    let invalid = |detail| Error::Invalid(format!("{}: {detail}", branch.repo));
    let prepare = || {
        if !crate::drop::git(shell, &branch.repo, &["check-ref-format", &reference])?.ok() {
            return Err(invalid("invalid branch ref"));
        }
        let out = origin()?;
        if out.status == 2 {
            // Git reports a missing named remote with status 2. There is no probe to run.
            return Ok(None);
        }
        if !out.ok() || out.stdout.trim().is_empty() {
            return Err(invalid("cannot read origin URL"));
        }
        common
            .to_str()
            .map(|dir| Some((dir, out.stdout)))
            .ok_or_else(|| invalid("invalid Git common directory"))
    };
    let (git_dir, url) = match prepare() {
        Ok(Some(value)) => value,
        Ok(None) => return Ok(None),
        Err(error) => return apply(Err(error)).map(Some),
    };
    if !crate::host_store::reserve_branch_probe(
        ledger,
        git_dir,
        &branch.name,
        now,
        BRANCH_PROBE_INTERVAL_MS,
    )? {
        return Ok(None);
    }
    let head = match crate::drop::origin_head(shell, &branch.repo, &reference) {
        Ok(crate::drop::OriginHead::Unknown(detail)) => {
            return apply(Err(Error::Invalid(format!(
                "{}: cannot read origin head: {detail}",
                branch.repo
            ))))
            .map(Some);
        }
        Err(error) => return apply(Err(error)).map(Some),
        Ok(head) => head,
    };
    let repo = std::path::Path::new(&branch.repo);
    crate::worktree::with_lifecycle(shell, ledger, repo, |guard| {
        let result = if guard.check_repository(shell, repo).is_ok()
            && branch_common_dir(shell, branch).is_ok_and(|path| path == common)
            && branch_ref_exists(shell, branch, &reference).is_ok_and(|present| !present)
            && origin().is_ok_and(|out| out.ok() && out.stdout == url)
        {
            Ok(head)
        } else {
            Err(invalid("branch probe identity changed"))
        };
        apply(result).map(Some)
    })
}

/// Cached refs support merge checks. Only a direct probe can prove origin absence.
pub(crate) fn observe_branch(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    mut branch: Branch,
    now: u64,
) -> Result<Option<Branch>> {
    branch.gone = None;
    if refresh_branch(shell, &mut branch)? {
        return Ok(Some(branch));
    }
    let common = branch_common_dir(shell, &branch)?;
    with_origin_probe(ledger, shell, &branch, &common, now, |head| {
        let mut observed = branch.clone();
        observed.landed = false;
        observed.gone = matches!(head?, crate::drop::OriginHead::Absent).then_some(now);
        Ok(observed)
    })
}

/// Group marks by repository so each retention pass samples a Git ref only once.
#[derive(Default)]
pub(crate) struct BranchProbes(BTreeMap<(std::path::PathBuf, String), u64>);

impl BranchProbes {
    pub(crate) fn run(
        &mut self,
        ledger: &Ledger,
        shell: &dyn crate::shell::Shell,
        now: u64,
    ) -> Result<()> {
        self.0
            .retain(|_, at| now.saturating_sub(*at) < BRANCH_PROBE_INTERVAL_MS);
        for ((common, name), marks) in branch_candidates(ledger, shell)? {
            let key = (common.clone(), name.clone());
            let Some(branch) = marks.first().and_then(|mark| mark.branch.as_ref()) else {
                continue;
            };
            let reference = format!("refs/heads/{name}");
            match branch_ref_exists(shell, branch, &reference) {
                Ok(true) => {
                    if marks
                        .iter()
                        .any(|mark| mark.branch.as_ref().is_some_and(|b| b.gone.is_some()))
                    {
                        let repo = std::path::Path::new(&branch.repo);
                        crate::worktree::with_lifecycle(shell, ledger, repo, |_| {
                            if branch_common_dir(shell, branch).is_ok_and(|path| path == common)
                                && branch_ref_exists(shell, branch, &reference)
                                    .is_ok_and(|present| present)
                            {
                                record_branch_probe(ledger, &marks, branch, None)?;
                            }
                            Ok(())
                        })?;
                    }
                }
                Ok(false) => {
                    if let std::collections::btree_map::Entry::Vacant(entry) = self.0.entry(key) {
                        entry.insert(now);
                        let probed =
                            with_origin_probe(ledger, shell, branch, &common, now, |head| {
                                let Ok(head) = head else { return Ok(()) };
                                let proof =
                                    matches!(head, crate::drop::OriginHead::Absent).then_some(now);
                                record_branch_probe(ledger, &marks, branch, proof)?;
                                if proof.is_some() {
                                    crate::items::retire_gone_branches(ledger, now, Some(branch))?;
                                }
                                Ok(())
                            })?;
                        if probed.is_some() {
                            continue;
                        }
                    }
                    // The observation lane may have spent the shared reservation and
                    // saved fresh proof on a mark. Retire local marked items under the Git lock.
                    if marks.iter().any(|mark| {
                        mark.branch
                            .as_ref()
                            .and_then(|b| b.gone)
                            .and_then(|gone| now.checked_sub(gone))
                            .is_some_and(|age| age <= crate::node::STALE_MS)
                    }) {
                        let repo = std::path::Path::new(&branch.repo);
                        crate::worktree::with_lifecycle(shell, ledger, repo, |_| {
                            if branch_common_dir(shell, branch).is_ok_and(|path| path == common)
                                && branch_ref_exists(shell, branch, &reference)
                                    .is_ok_and(|present| !present)
                            {
                                crate::items::retire_gone_branches(ledger, now, Some(branch))?;
                            }
                            Ok(())
                        })?;
                    }
                }
                Err(_) => (),
            }
        }
        Ok(())
    }
}

fn branch_candidates(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
) -> Result<BTreeMap<(std::path::PathBuf, String), Vec<Mark>>> {
    let mut candidates: BTreeMap<_, Vec<_>> = BTreeMap::new();
    // A mark saved before items carried IDs still retains its branch, so it is probed too.
    for mark in list(ledger)?.into_iter().filter(|mark| {
        mark.item.as_ref().is_none_or(|id| !id.is_empty())
            && mark
                .session
                .as_ref()
                .is_some_and(|session| !session.is_empty())
            && mark.closed_ms.is_some()
            && mark.dropped_ms.is_none()
    }) {
        let Some(branch) = &mark.branch else { continue };
        let Ok(common) = branch_common_dir(shell, branch) else {
            continue;
        };
        candidates
            .entry((common, branch.name.clone()))
            .or_default()
            .push(mark);
    }
    Ok(candidates)
}

fn record_branch_probe(
    ledger: &Ledger,
    marks: &[Mark],
    branch: &Branch,
    proof: Option<u64>,
) -> Result<()> {
    marks_transaction(ledger, |tx| {
        let mut stored = crate::host_store::marks_rows(tx)?;
        let mut changed = false;
        for saved in marks {
            if let Some(mark) = stored.get_mut(&self::key(saved))
                && mark == saved
                && let Some(retained) = &mut mark.branch
                && retained.repo == branch.repo
                && retained.gone != proof
            {
                retained.gone = proof;
                changed = true;
            }
        }
        if changed {
            crate::host_store::replace_marks(tx, &stored)?;
        }
        Ok(())
    })
}

/// Only a closed native handoff with released references is expendable, and a superseded
/// mark: see [`superseded`].
pub(crate) fn expire(ledger: &Ledger, now: u64) -> Result<()> {
    let marks: Marks = crate::host_store::marks(ledger)?;
    let old = |at: u64| now.saturating_sub(at) > crate::jobs::RECORD_KEEP_MS;
    if !marks
        .values()
        .any(|mark| mark.closed_ms.is_some_and(old) || unfinished(mark) && old(mark.marked_ms))
    {
        return Ok(());
    }
    let (panes, _) = crate::cleanup::pane_snapshot(&crate::shell::System::default())?;
    expire_with(ledger, &panes, now)
}

/// Expire the marks of panes that are not in `panes`.
fn expire_with(ledger: &Ledger, panes: &[crate::probe::Pane], now: u64) -> Result<()> {
    let old = |at: u64| now.saturating_sub(at) > crate::jobs::RECORD_KEEP_MS;
    // A pass never rewrites a removed mark (`save`) and skips closed marks, so expiry needs
    // no handoff serialization.
    ledger.with_lock("custody", || {
        marks_transaction(ledger, |tx| {
            let mut marks: Marks = crate::host_store::marks_rows(tx)?;
            let mut expired = Vec::new();
            for (key, mark) in &marks {
                if !panes.iter().any(|pane| pane.pane_id == mark.pane)
                    && old(mark.marked_ms)
                    && mark
                        .signal
                        .as_ref()
                        .is_none_or(|signal| old(signal.recorded_ms))
                    && superseded(ledger, mark)?
                {
                    expired.push(key.clone());
                    continue;
                }
                let Some(closed) = mark.closed_ms else {
                    continue;
                };
                // A done call from a pane without an item has no launch or item to keep.
                if !panes.iter().any(|pane| pane.pane_id == mark.pane)
                    && now.saturating_sub(closed) > crate::jobs::RECORD_KEEP_MS
                    && closed >= mark.marked_ms
                    && sealed_handoff(mark)
                    && (mark.dropped_ms.is_some()
                        || mark.branch.as_ref().is_none_or(|branch| branch.landed))
                    && match mark.item.as_deref() {
                        None => true,
                        Some(id) => {
                            launch_released(ledger, id)?
                                && !crate::items::retained(ledger, id, now)?
                        }
                    }
                {
                    expired.push(key.clone());
                }
            }
            if expired.is_empty() {
                return Ok(());
            }
            marks.retain(|key, _| !expired.contains(key));
            crate::host_store::replace_marks(tx, &marks)
        })
    })
}

/// A mark that no handoff can ever finish: a turn signal, a done call that never sealed, or
/// any mark whose branch the owner dropped, which a handoff pass skips.
fn unfinished(mark: &Mark) -> bool {
    mark.closed_ms.is_none()
        && (mark.dropped_ms.is_some()
            || mark.sealed.is_none() && mark.reply.is_none() && !mark.native_done)
}

/// A native done call with its sealed final reply: what a handoff closes and later expires.
fn sealed_handoff(mark: &Mark) -> bool {
    mark.sealed.is_some() && mark.native_done && mark.reply.as_ref().is_some_and(|r| r.done)
}

/// Nothing on this host still references the launch: its owner released it.
fn launch_released(ledger: &Ledger, id: &str) -> Result<bool> {
    Ok(crate::work::references_released(ledger, id)?
        && !crate::launch::retained_execution(ledger, id)?)
}

/// An unclosed sealed handoff whose child another close already settled: it keeps no open
/// branch, and it names no item, or its item is closed with a done reply, or kept only on
/// the owner's host, and its owner released the launch. Its pane is gone, so no handoff can
/// add to it; only its closure is missing. The caller checks that its pane is gone.
fn closed_elsewhere(ledger: &Ledger, mark: &Mark) -> Result<bool> {
    if mark.closed_ms.is_some()
        || mark.dropped_ms.is_some()
        || !sealed_handoff(mark)
        || mark.branch.as_ref().is_some_and(Branch::open)
    {
        return Ok(false);
    }
    let Some(id) = mark.item.as_deref() else {
        return Ok(true);
    };
    if crate::items::get(ledger, id)?.is_some_and(|item| {
        item.closed_ms.is_none()
            || !item
                .reply
                .as_ref()
                .is_some_and(|reply| reply.done || reply.result_id.is_some())
    }) {
        return Ok(false);
    }
    launch_released(ledger, id)
}

/// An unfinished mark whose child is settled without it: the mark names no item, or its item
/// was closed by another path or already expired, and it keeps no open branch. The caller
/// checks that its pane is gone. Removing such a mark releases nothing.
fn superseded(ledger: &Ledger, mark: &Mark) -> Result<bool> {
    if !unfinished(mark) || mark.branch.as_ref().is_some_and(Branch::open) {
        return Ok(false);
    }
    let Some(id) = mark.item.as_deref() else {
        return Ok(true);
    };
    Ok(crate::items::get(ledger, id)?.is_none_or(|item| item.closed_ms.is_some()))
}

pub fn list(ledger: &Ledger) -> Result<Vec<Mark>> {
    Ok(crate::host_store::marks(ledger)?.into_values().collect())
}

/// Whether a mark names `item`, without reading the other marks.
pub(crate) fn names_item(ledger: &Ledger, item: &str) -> Result<bool> {
    crate::store::read(ledger, |tx| crate::host_store::mark_names_item(tx, item))
}

/// Keep explicit branch disposal even when the origin is on another host.
pub fn dropped(ledger: &Ledger, item: &crate::items::Item, now: u64) -> Result<()> {
    marks_transaction(ledger, |tx| {
        let mut marks: Marks = crate::host_store::marks_rows(tx)?;
        for mark in marks.values_mut().filter(|m| {
            m.pane == item.pane
                && m.item.as_deref().is_none_or(|id| id == item.id)
                && m.branch
                    .as_ref()
                    .zip(item.branch.as_ref())
                    .is_some_and(|(a, b)| {
                        crate::worktree::same(&a.repo, &b.repo) && a.name == b.name
                    })
        }) {
            mark.dropped_ms.get_or_insert(now);
            if let Some(branch) = &mut mark.branch {
                branch.landed = true;
                branch.ahead = 0;
            }
        }
        crate::host_store::replace_marks(tx, &marks)
    })
}

/// Save an observation only for the matching closed mark and branch. Destructive
/// handoff still measures and validates its current checkout independently.
pub(crate) fn observed_branch(
    ledger: &Ledger,
    checked: &crate::drop::Checked,
    measured_ms: u64,
) -> Result<()> {
    marks_transaction(ledger, |tx| {
        let mut marks = crate::host_store::marks_rows(tx)?;
        for mark in marks.values_mut() {
            if mark.item.as_deref() == Some(&checked.item)
                && mark.closed_ms.is_some_and(|closed| closed <= measured_ms)
                && mark.dropped_ms.is_none()
                && let Some(branch) = &mut mark.branch
                && branch.repo == checked.branch.repo
                && branch.name == checked.branch.name
                && !branch.landed
                && branch.gone.is_none_or(|gone| gone <= measured_ms)
            {
                branch.ahead = checked.branch.ahead;
                branch.landed = checked.branch.landed;
                branch.gone = checked.branch.gone;
            }
        }
        crate::host_store::replace_marks(tx, &marks)
    })
}

/// Record the refreshed branch of `mark`. Every other field keeps its stored value, because
/// inbox input, signals and seals can change while the refresh runs Git.
fn save_branch(ledger: &Ledger, mark: &Mark) -> Result<()> {
    marks_transaction(ledger, |tx| {
        let mut marks: Marks = crate::host_store::marks_rows(tx)?;
        if let Some(stored) = marks.get_mut(&key(mark))
            && stored.dropped_ms.is_none()
            && stored.branch != mark.branch
        {
            stored.branch.clone_from(&mark.branch);
            crate::host_store::replace_marks(tx, &marks)?;
        }
        Ok(())
    })
}

fn save(ledger: &Ledger, mark: &Mark) -> Result<()> {
    marks_transaction(ledger, |tx| {
        let mut marks: Marks = crate::host_store::marks_rows(tx)?;
        // A message during the same turn may have removed it. Never resurrect it.
        if let std::collections::btree_map::Entry::Occupied(mut entry) = marks.entry(key(mark)) {
            let mut updated = mark.clone();
            // Branch refresh can overlap a live inbox check. Never replace its terminal seal
            // with an older unsealed observation from the start of this handoff pass.
            updated.sealed = entry.get().sealed.or(updated.sealed);
            updated.closed_ms = entry.get().closed_ms.or(updated.closed_ms);
            updated.dropped_ms = entry.get().dropped_ms.or(updated.dropped_ms);
            if updated.dropped_ms.is_some() {
                updated.branch.clone_from(&entry.get().branch);
            }
            entry.insert(updated);
            crate::host_store::replace_marks(tx, &marks)?;
        }
        Ok(())
    })
}

/// Serialize inbox acceptance with sealing. Only new work accepted while the marked turn is
/// still working cancels a plain pane's mark. After idle/done (or an earlier seal), reject all
/// messages, even if Herdr subsequently reports working. No post-turn claim can reopen a
/// finished child.
///
/// A unit execution that has not returned is not finished. Only its execution owner may
/// continue or cancel its mark, by putting a record. Every check runs before `accept`, so a
/// refusal leaves the mark and the inbox unchanged.
pub fn input<T>(
    ledger: &Ledger,
    agent: &Agent,
    input: Input<'_>,
    accept: impl FnOnce() -> Result<(T, bool, Vec<String>)>,
) -> Result<T> {
    if matches!(input, Input::Legacy { .. }) {
        return Err(Error::Invalid(
            "legacy continuation needs its own guarded acceptance".into(),
        ));
    }
    guarded(ledger, agent, input, |_| accept())
}

/// Continue the one done mark of a legacy unit execution in `agent`'s pane. A mark must
/// belong to an unreturned launch with no owner host, and `from` must be its owner pane on
/// this host. `accept` gets that exact mark, or `None` when the pane has no mark, while the
/// done lock is held. It must prove the original admission and decide from its durable
/// receipt. It returns whether its acceptance consumed the mark: only then is that mark, and
/// no other, removed, and only if it is unchanged.
pub fn continue_legacy<T>(
    ledger: &Ledger,
    agent: &Agent,
    from: &crate::inbox::Sender,
    accept: impl FnOnce(Option<&Mark>) -> Result<(T, bool)>,
) -> Result<T> {
    guarded(ledger, agent, Input::Legacy { from }, |mark| {
        accept(mark).map(|(result, received)| (result, received, Vec::new()))
    })
}

fn guarded<T>(
    ledger: &Ledger,
    agent: &Agent,
    input: Input<'_>,
    accept: impl FnOnce(Option<&Mark>) -> Result<(T, bool, Vec<String>)>,
) -> Result<T> {
    ledger.with_lock("done", || {
        let before: Marks = crate::host_store::marks(ledger)?;
        let mut marks = before.clone();
        let mut refusal = None;
        let mut continued = false;
        let mut legacy = None;
        let matched = marks.values().filter(|m| matches(m, agent) && has_done(m)).count();
        if matches!(input, Input::Legacy { .. }) && matched > 1 {
            return Err(Error::Invalid(format!(
                "{}: competing done marks; nothing was accepted",
                agent.pane
            )));
        }
        for (key, mark) in marks.iter_mut().filter(|(_, m)| matches(m, agent) && has_done(m)) {
            let evidence = evidence(ledger, mark, agent);
            seal(mark, agent, &evidence);
            let name = mark
                .name
                .as_deref()
                .or(agent.name.as_deref())
                .unwrap_or(&agent.pane)
                .to_owned();
            refusal = if terminal(mark, &evidence) {
                Some(format!("{name} finished; start a new child for more work"))
            } else {
                match (evidence, input) {
                    // Legacy continuation exists only for a launch record that predates the
                    // owner host. Every other execution keeps the ordinary rules.
                    (
                        Ok(crate::launch::Execution::Unreturned {
                            owner,
                            host: None,
                        }),
                        Input::Legacy { from },
                    ) if from.pane.as_deref() == Some(owner.as_str())
                        && from.host == crate::inbox::hostname()
                        && mark.closed_ms.is_none() =>
                    {
                        legacy = Some((key.clone(), mark.clone()));
                        None
                    }
                    (Ok(crate::launch::Execution::Unreturned { host: Some(_), .. }), Input::Legacy { .. }) => Some(format!(
                        "{name}'s launch record names its owner host; continue it with dogsled send; nothing was accepted"
                    )),
                    (Ok(crate::launch::Execution::Plain), Input::Legacy { .. }) => Some(format!(
                        "{name} has no unit execution; continue it with dogsled send; nothing was accepted"
                    )),
                    (Ok(crate::launch::Execution::Plain), _) => None,
                    (Ok(crate::launch::Execution::Returned), _) => Some(format!(
                        "{name} returned its unit; start a new child for more work"
                    )),
                    (Err(error), _) => Some(format!(
                        "{name} called done, and its unit evidence is unavailable: {error}; nothing was accepted"
                    )),
                    // Pane and host must both match the stored originating owner. A launch
                    // record with no owner host proves nobody, so it refuses every sender.
                    (
                        Ok(crate::launch::Execution::Unreturned {
                            owner,
                            host: Some(host),
                        }),
                        Input::Put { from: Some(from) },
                    ) if from.pane.as_deref() == Some(owner.as_str()) && from.host == host => {
                        continued = true;
                        None
                    }
                    (Ok(crate::launch::Execution::Unreturned { owner, .. }), _) => Some(format!(
                        "{name} called done before its unit returned; only its owner {owner} can continue it; nothing was accepted"
                    )),
                }
            };
            if refusal.is_some() {
                break;
            }
        }
        if let Some(refusal) = refusal {
            if marks != before {
                crate::host_store::put_marks(ledger, &marks)?;
            }
            return Err(Error::Invalid(refusal));
        }
        // Legacy input without a refusal reaches here with its one mark, or with no matching
        // mark at all: its receipt decides whether that is a finished retry.
        let (result, received, delivered) = accept(legacy.as_ref().map(|(_, mark)| mark))?;
        if matches!(input, Input::Claim) {
            for mark in marks.values_mut().filter(|mark| matches(mark, agent)) {
                for id in &delivered {
                    if mark.signal_inputs.insert(id.clone()) && mark.signal.is_some() {
                        mark.signal_delivered = true;
                    }
                }
            }
        }
        if let Some((key, mark)) = &legacy {
            // The acceptance consumed this mark. Remove exactly it, and only if unchanged.
            if received && marks.get(key) == Some(mark) {
                marks.remove(key);
            }
        } else if received && (agent.state == "working" || continued) {
            marks.retain(|_, m| !matches(m, agent) || !has_done(m));
        }
        if marks != before {
            crate::host_store::put_marks(ledger, &marks)?;
        }
        Ok(result)
    })
}

/// One diagnostic per pane and kind; a complete pass also reports cleared warnings.
#[derive(Default)]
struct HandoffWarnings(BTreeMap<(String, &'static str), String>);

impl HandoffWarnings {
    fn add(&mut self, pane: &str, kind: &'static str, message: String) {
        self.0.insert((pane.to_owned(), kind), message);
    }

    fn error(&mut self, pane: &str, kind: &'static str, error: impl std::fmt::Display) {
        self.add(pane, kind, format!("dogsled handoff: {pane}: {error}"));
    }

    fn report(self, ledger: &Ledger, complete: bool) -> Result<()> {
        static PREVIOUS: std::sync::Mutex<BTreeMap<std::path::PathBuf, HandoffWarnings>> =
            std::sync::Mutex::new(BTreeMap::new());
        let mut hosts = PREVIOUS
            .lock()
            .map_err(|_| Error::Invalid("handoff diagnostic memo poisoned".into()))?;
        let previous = hosts.entry(ledger.dir.clone()).or_default();
        for (source, message) in &self.0 {
            if previous.0.get(source) != Some(message) {
                eprintln!("{message}");
            }
        }
        if complete {
            for (pane, kind) in previous.0.keys().filter(|key| !self.0.contains_key(key)) {
                eprintln!("dogsled handoff: {pane}: {kind} recovered");
            }
            *previous = self;
        } else {
            // An interrupted pass cannot prove an unvisited warning cleared.
            previous.0.extend(self.0);
        }
        Ok(())
    }
}

/// Child-host action lane, independent of fleet discovery, owner availability and sweeps.
/// Keep the result durably before closing; the owner's children lane imports it afterwards.
pub fn handoff(ledger: &Ledger, shell: &dyn crate::shell::Shell, now: u64) -> Result<()> {
    let _pass = PASS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    handoff_pass(ledger, shell, now)
}

/// One handoff pass at a time in this process. Only `serve` runs passes, and `service.lock`
/// makes it the only `serve` on the host, so no file lock is needed. Mark rows change in
/// their own `state.db` transactions; pane and checkout removal take the close locks.
static PASS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Run a handoff pass only when no other pass is running. A running pass is the handoff
/// lane doing this work, possibly through a long close; waiting for it adds nothing.
pub fn handoff_if_free(ledger: &Ledger, shell: &dyn crate::shell::Shell, now: u64) -> Result<bool> {
    let _pass = match PASS.try_lock() {
        Ok(pass) => pass,
        Err(std::sync::TryLockError::Poisoned(pass)) => pass.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return Ok(false),
    };
    handoff_pass(ledger, shell, now)?;
    Ok(true)
}

fn handoff_pass(ledger: &Ledger, shell: &dyn crate::shell::Shell, now: u64) -> Result<()> {
    let mut warnings = HandoffWarnings::default();
    let result = handoff_locked(ledger, shell, now, &mut warnings);
    warnings.report(ledger, result.is_ok())?;
    result
}

/// Checkout absence alone never establishes completion. Reconciliation needs the saved
/// native-done boundary, sealed reply, and original checkout and terminal identities.
fn removed_handoff(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    mark: &Mark,
    warnings: &mut HandoffWarnings,
) -> Result<bool> {
    if !mark.native_done || mark.item.is_none() {
        // The child settled without this done call, so there is no handoff to prove.
        if superseded(ledger, mark)? {
            return Ok(false);
        }
        warnings.add(
            &mark.pane,
            "removed checkout",
            format!(
                "dogsled handoff: {}: removed checkout handoff is unproven",
                mark.pane
            ),
        );
        return Ok(false);
    }
    let (panes, terminals) = crate::cleanup::pane_snapshot(shell)?;
    let terminal = if panes.iter().any(|pane| pane.pane_id == mark.pane) {
        let Some(terminal) = terminals.get(&mark.pane).filter(|id| !id.is_empty()) else {
            warnings.add(
                &mark.pane,
                "terminal identity",
                format!(
                    "dogsled handoff: {}: current terminal identity is unknown; nothing was closed",
                    mark.pane
                ),
            );
            return Ok(false);
        };
        Some(terminal.as_str())
    } else {
        // This is not proof of checkout absence. Only close_mark's guarded close may
        // reconcile a missing pane, after verifying checkout absence under its lock.
        None
    };
    match crate::launch::validate_checkout_owner(ledger, &mark.pane, mark.item.as_deref(), terminal)
    {
        Ok(()) => (),
        Err(error @ crate::launch::CheckoutOwnerError::Refused(_)) => {
            warnings.error(&mark.pane, "checkout owner", error);
            return Ok(false);
        }
        Err(crate::launch::CheckoutOwnerError::Evidence(error)) => return Err(error),
    }
    let proven = mark.sealed.is_some()
        && mark.reply.as_ref().is_some_and(|reply| reply.done)
        && crate::launch::checkout_for_pane(ledger, &mark.pane, terminal)?.is_some();
    if !proven {
        warnings.add(
            &mark.pane,
            "removed checkout",
            format!(
                "dogsled handoff: {}: removed checkout handoff is unproven",
                mark.pane
            ),
        );
    }
    Ok(proven)
}

/// Record the missing closure of a handoff whose child another close settled, once its pane
/// is gone. Nothing is closed: see [`closed_elsewhere`].
fn close_settled(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    mark: &mut Mark,
    now: u64,
) -> Result<bool> {
    if !closed_elsewhere(ledger, mark)?
        || crate::cleanup::pane_snapshot(shell)?
            .0
            .iter()
            .any(|pane| pane.pane_id == mark.pane)
    {
        return Ok(false);
    }
    mark.closed_ms = Some(now);
    save(ledger, mark)?;
    eprintln!("dogsled handoff: {}: another close settled it", mark.pane);
    Ok(true)
}

fn close_mark(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    mark: &mut Mark,
    now: u64,
) -> Result<()> {
    let pane = mark.pane.clone();
    crate::close::with_local(
        shell,
        ledger,
        &pane,
        &crate::close::Caller::from_env(),
        crate::close::Guard::Writer,
        |mut closed| {
            if closed.retained_branch.is_none() {
                closed.retained_branch.clone_from(&mark.branch);
            }
            mark.closed_ms = Some(now);
            save(ledger, mark)?;
            crate::items::close_result(ledger, crate::hosts::LOCAL, &closed, now)?;
            Ok(())
        },
    )
}

/// A mark left on a lead's pane is never a handoff: no branch, reply, or closure.
fn on_lead(leads: &[crate::leads::Record], agents: &[Agent], pane: &str) -> bool {
    let terminal = agents
        .iter()
        .find(|agent| agent.pane == pane)
        .and_then(|agent| agent.terminal_id.as_deref());
    crate::leads::protected(leads, pane, terminal)
}

/// The final reply of a handoff: the sealed unit receipt, then what the agent said with
/// `end_turn`, then the transcript.
fn final_reply(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    mark: &Mark,
    terminal: Option<&str>,
) -> Result<Option<crate::sweep::Final>> {
    if let Some(text) = crate::launch::handoff_reply(ledger, &mark.pane, terminal)?
        .or_else(|| mark.end_turn_message.clone())
    {
        return Ok(Some(crate::sweep::Final {
            seq: mark.sealed.unwrap_or(0),
            text,
        }));
    }
    crate::sweep::local_reply(shell, ledger, &mark.pane)
}

fn handoff_locked(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    now: u64,
    warnings: &mut HandoffWarnings,
) -> Result<()> {
    if list(ledger)?.is_empty() {
        return Ok(());
    }
    let mut agents = crate::probe::agent_list(shell)?;
    observe(ledger, &mut agents)?;
    let leads = crate::lead_store::list(ledger)?;
    for mut mark in list(ledger)? {
        if mark.dropped_ms.is_some() {
            continue;
        }
        if on_lead(&leads, &agents, &mark.pane) {
            continue;
        }
        if let Some(branch) = &mut mark.branch
            && mark.closed_ms.is_none()
        {
            let observed = branch.clone();
            if let Err(error) = refresh_branch(shell, branch) {
                warnings.add(
                    &mark.pane,
                    "branch",
                    format!("dogsled handoff: branch {}: {error}", branch.name),
                );
            }
            if *branch != observed {
                save_branch(ledger, &mark)?;
            }
        }
        // A turn signal is not a done call, so it is never a handoff.
        if mark.closed_ms.is_some() || !has_done(&mark) {
            continue;
        }
        let agent = agents.iter().find(|a| matches(&mark, a) && a.done);
        // A removal can retire the pane before host-local reconciliation. Only an already
        // sealed native reply plus saved checkout identity permits finishing that handoff.
        if agent.is_none()
            && (agents.iter().any(|agent| agent.pane == mark.pane)
                || close_settled(ledger, shell, &mut mark, now)?
                || !removed_handoff(ledger, shell, &mark, warnings)?)
        {
            continue;
        }
        let terminal = agent.and_then(|agent| agent.terminal_id.as_deref());
        if !crate::launch::handoff_ready(ledger, &mark.pane, terminal)? {
            continue;
        }
        if mark.reply.is_none() {
            let Some(reply) = final_reply(ledger, shell, &mark, terminal)? else {
                continue;
            };
            mark.reply = Some(crate::items::Reply {
                seq: reply.seq,
                result_id: None,
                text: reply.text,
                captured_ms: now,
                reported_ms: None,
                done: true,
            });
            // The native `done` handoff produced this reply. It is the only provenance
            // that proves the child finished.
            mark.native_done = true;
            save(ledger, &mark)?;
        }
        if let (Some(id), Some(reply)) = (&mark.item, &mark.reply)
            && !crate::items::get(ledger, id)?.is_some_and(|i| {
                i.reply
                    .as_ref()
                    .is_some_and(|r| r.result_id.is_some() || (r.seq == reply.seq && r.done))
            })
        {
            crate::items::set_reply_with(ledger, id, reply.clone(), mark.native_done)?;
        }
        if mark.branch.is_none()
            && !mark.detached
            && let Some(agent) = agent
        {
            match preflight(shell, agent) {
                Ok(Preflight::None) => {
                    save(ledger, &mark)?;
                }
                Ok(Preflight::Detached) => {
                    mark.detached = true;
                    save(ledger, &mark)?;
                }
                Ok(Preflight::Branch(branch)) => {
                    mark.branch = Some(branch);
                    save(ledger, &mark)?;
                }
                Err(error) => {
                    warnings.error(&mark.pane, "preflight", error);
                    continue;
                }
            }
        }
        match close_mark(ledger, shell, &mut mark, now) {
            Ok(()) => {
                eprintln!("dogsled handoff: closed {}", mark.pane);
            }
            Err(error) => warnings.error(&mark.pane, "close", error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
