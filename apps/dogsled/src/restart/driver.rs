//! Serve's restart worker moves each open operation on: it waits for Pi to quit, starts Pi
//! again in the same terminal, and tells the requester how the restart ended.

use super::{Operation, Phase, store, watch};
use crate::error::{Error, Result};
use crate::hosts::Fleet;
use crate::ledger::{Ledger, now_ms};
use crate::shell::Shell;
use std::collections::BTreeMap;

/// How often the worker looks while an operation or a watch is open.
pub(crate) const POLL: std::time::Duration = std::time::Duration::from_secs(1);
/// The requester asks Pi to quit itself. The worker asks only when the requester did not
/// record Pi's answer in this time, for example because it stopped.
const REQUEST_GRACE_MS: u64 = 15_000;
/// Pi agreed to quit when its turn ends. A Pi that Herdr reports idle this long after it
/// agreed did not quit, and the restart fails.
const IDLE_LIMIT_MS: u64 = 120_000;
/// How long the requester of a finished restart is offered its result.
const REPORT_MS: u64 = 10 * 60 * 1000;
/// Finished operations are kept this long, and the newest of each pane always.
const KEEP_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// Old operations are dropped at most this often.
const PRUNE_MS: u64 = 60 * 60 * 1000;
static PRUNED_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What a pass leaves open on this host.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Open {
    /// Each open operation's ID, phase and attempt. The host publishes these.
    pub(crate) operations: Vec<(String, Phase, u64)>,
    /// A watch on another host's restart for a requester here.
    pub(crate) watching: bool,
}

impl Open {
    pub(crate) fn any(&self) -> bool {
        !self.operations.is_empty() || self.watching
    }
}

/// One pass over this host's operations and watches.
pub(crate) fn pass(fleet: &Fleet<'_>) -> Result<Open> {
    let ledger = fleet.ledger;
    let open = crate::store::read(ledger, store::open)?;
    if !open.is_empty() {
        let (_, terminals) = crate::cleanup::pane_snapshot(fleet.shell)?;
        let agents = crate::probe::agent_list(fleet.shell)?;
        for op in open {
            let id = op.id.clone();
            if let Err(error) = advance(ledger, fleet.shell, op, &terminals, &agents) {
                eprintln!("dogsled restart {id}: {error}");
            }
        }
    }
    let now = now_ms();
    report(fleet, now)?;
    let watching = watch::pass(fleet, now)?;
    let pruned = PRUNED_MS.load(std::sync::atomic::Ordering::Relaxed);
    if now.saturating_sub(pruned) >= PRUNE_MS {
        crate::store::write(ledger, |tx| store::prune(tx, now.saturating_sub(KEEP_MS)))?;
        PRUNED_MS.store(now, std::sync::atomic::Ordering::Relaxed);
    }
    let operations = crate::store::read(ledger, store::open)?
        .into_iter()
        .map(|op| (op.id, op.phase, op.attempts))
        .collect();
    Ok(Open {
        operations,
        watching,
    })
}

fn advance(
    ledger: &Ledger,
    shell: &dyn Shell,
    op: Operation,
    terminals: &BTreeMap<String, String>,
    agents: &[crate::probe::Agent],
) -> Result<()> {
    let now = now_ms();
    match terminals.get(&op.pane) {
        None => return end(ledger, op, Phase::Abandoned, "its pane closed".into(), None),
        Some(terminal) if *terminal != op.terminal => {
            return end(
                ledger,
                op,
                Phase::Abandoned,
                "its pane runs another terminal".into(),
                None,
            );
        }
        Some(_) => (),
    }
    // Herdr lists a pane whose agent just exited with no agent, but still with its name,
    // for a moment. It refuses that name to a new agent until it drops the entry.
    let entry = agents.iter().find(|agent| agent.pane == op.pane);
    let agent = entry.filter(|agent| agent.agent.is_some());
    let exiting = entry.is_some_and(|entry| entry.agent.is_none() && entry.name.is_some());
    match (op.phase, agent) {
        // A pass that starts Pi records the result before it ends. This one was cut short.
        (Phase::Starting, agent) => {
            if agent.is_some_and(|agent| runs(agent, &op)) {
                end(ledger, op, Phase::Done, String::new(), None)
            } else {
                let output = crate::launch::startup_output(shell, &op.pane);
                end(
                    ledger,
                    op,
                    Phase::Failed,
                    "serve stopped while Pi was starting, so its start outcome is unknown".into(),
                    output,
                )
            }
        }
        (_, Some(agent)) if !runs(agent, &op) => end(
            ledger,
            op,
            Phase::Abandoned,
            "another session runs in its pane".into(),
            None,
        ),
        (Phase::Requested, Some(_)) => {
            if now.saturating_sub(op.created_ms) >= REQUEST_GRACE_MS {
                super::quit(ledger, op)?;
            }
            Ok(())
        }
        (_, Some(agent)) => {
            let idle = matches!(agent.state.as_str(), "idle" | "done");
            let since = agent
                .state_since_ms
                .unwrap_or(0)
                .max(op.quit_ms.unwrap_or(0));
            if idle && since > 0 && now.saturating_sub(since) >= IDLE_LIMIT_MS {
                return end(
                    ledger,
                    op,
                    Phase::Failed,
                    "Pi agreed to quit when its turn ended, but it is idle and still runs; Pi keeps running".into(),
                    None,
                );
            }
            Ok(())
        }
        (_, None) if exiting => Ok(()),
        (_, None) => start(ledger, shell, op),
    }
}

/// Why Pi did not start. Herdr's own reason replaces its command line, which the operation's
/// resume command already shows; Pi's output tells the rest.
fn not_started(error: &Error) -> String {
    let reason = match error.root() {
        Error::Command { stderr, .. } => serde_json::from_str::<serde_json::Value>(stderr)
            .ok()
            .and_then(|reply| reply.pointer("/error/message")?.as_str().map(str::to_owned)),
        _ => None,
    };
    format!(
        "Pi did not start: {}",
        reason.unwrap_or_else(|| error.to_string())
    )
}

/// Whether `agent` is the operation's Pi session. Herdr may not report the session yet.
fn runs(agent: &crate::probe::Agent, op: &Operation) -> bool {
    agent.agent.as_deref() == Some("pi")
        && agent
            .terminal_id
            .as_deref()
            .is_none_or(|id| id == op.terminal)
        && agent
            .agent_session
            .as_deref()
            .is_none_or(|session| session == op.session_file)
}

/// Start Pi again in the same terminal on the same session file.
fn start(ledger: &Ledger, shell: &dyn Shell, mut op: Operation) -> Result<()> {
    let from = op.phase;
    op.phase = Phase::Starting;
    op.updated_ms = now_ms();
    // The message waits in the inbox of the terminal. The new Pi claims it when it starts.
    let record = op.message.clone().map(|text| crate::inbox::Record {
        id: op.message_id(),
        terminal: op.terminal.clone(),
        pane: op.pane.clone(),
        from: op.requester.clone(),
        kind: "message".into(),
        text,
        ask: None,
        created_ms: op.updated_ms,
        state: crate::inbox::State::Pending,
        lease: crate::backoff::Backoff::default(),
        reason: None,
        done_ms: None,
    });
    let moved = crate::store::write(ledger, |tx| {
        if !store::transition(tx, &op, from)? {
            return Ok(false);
        }
        if let Some(record) = record {
            crate::inbox::put_in(tx, record)?;
        }
        Ok(true)
    })?;
    if !moved {
        return Ok(());
    }
    let mut args = [
        "agent",
        "start",
        op.name.as_str(),
        "--kind",
        "pi",
        "--pane",
        op.pane.as_str(),
        "--timeout",
        crate::launch::START_TIMEOUT_MS,
        "--",
    ]
    .map(str::to_owned)
    .to_vec();
    args.extend(op.argv.iter().cloned());
    let id = op.id.clone();
    let still_open = || -> Result<()> {
        match crate::store::read(ledger, |tx| store::get(tx, &id))? {
            Some(current) if current.phase == Phase::Starting => Ok(()),
            _ => Err(Error::Invalid(format!(
                "restart {id} is no longer starting"
            ))),
        }
    };
    let started =
        crate::launch::start_native(ledger, shell, &args, &op.pane, &op.terminal, &still_open);
    if let Err(error) = started {
        let output = crate::launch::startup_output(shell, &op.pane);
        return end(ledger, op, Phase::Failed, not_started(&error), output);
    }
    let agent = crate::probe::agent_list(shell)?
        .into_iter()
        .find(|agent| agent.pane == op.pane);
    match agent {
        Some(agent) if runs(&agent, &op) => end(ledger, op, Phase::Done, String::new(), None),
        Some(agent) => {
            let session = agent.agent_session.unwrap_or_default();
            end(
                ledger,
                op,
                Phase::Failed,
                format!("Pi started on another session {session}"),
                None,
            )
        }
        None => {
            let output = crate::launch::startup_output(shell, &op.pane);
            end(
                ledger,
                op,
                Phase::Failed,
                "Herdr reported Pi ready, but the pane runs no agent".into(),
                output,
            )
        }
    }
}

/// Finish `op`. A failed or abandoned operation takes back its message if no Pi claimed it.
fn end(
    ledger: &Ledger,
    mut op: Operation,
    phase: Phase,
    error: String,
    output: Option<String>,
) -> Result<()> {
    let from = op.phase;
    op.finish(phase, (!error.is_empty()).then_some(error), now_ms());
    op.output = output;
    let withdraw = phase != Phase::Done && op.message.is_some();
    let id = op.message_id();
    let moved = crate::store::write(ledger, |tx| {
        let moved = store::transition(tx, &op, from)?;
        if moved && withdraw {
            crate::inbox::withdraw_in(tx, &op.terminal, &id)?;
        }
        Ok(moved)
    })?;
    if moved && phase == Phase::Done && op.message.is_some() {
        crate::inbox::signal(ledger);
    }
    Ok(())
}

/// Tell a requesting agent on this host how its restart ended. The owner and an agent that
/// restarted itself have no report. A requester on another host watches the operation itself.
fn report(fleet: &Fleet<'_>, now: u64) -> Result<()> {
    let local = crate::inbox::hostname();
    for mut op in crate::store::read(fleet.ledger, store::unreported)? {
        let requester = &op.requester;
        let other = requester.pane.as_deref().filter(|pane| {
            requester.host == local && requester.terminal.is_some() && *pane != op.pane
        });
        let finished = op.finished_ms.unwrap_or(now);
        if other.is_some() {
            let id = format!("restarted-{}-{}", op.id, op.attempts);
            let text = op.view().report();
            match crate::inbox::note(fleet.ledger, fleet.shell, requester, &id, text, now) {
                Ok(true) => (),
                Ok(false) if now.saturating_sub(finished) < REPORT_MS => continue,
                Ok(false) => op.report_error = Some("the requester no longer runs".into()),
                Err(error) if now.saturating_sub(finished) < REPORT_MS => {
                    eprintln!("dogsled restart {}: report: {error}", op.id);
                    continue;
                }
                Err(error) => op.report_error = Some(error.to_string()),
            }
        }
        let phase = op.phase;
        op.reported_ms = Some(now);
        crate::store::write(fleet.ledger, |tx| store::transition(tx, &op, phase))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::Agent;

    #[test]
    fn pi_starts_again_only_after_herdr_frees_its_name() {
        let ledger = Ledger::temporary();
        let op = super::super::tests::open(&ledger, Phase::Quitting);
        let terminals = BTreeMap::from([("w1:p1".to_owned(), "term_1".to_owned())]);
        // Pi exited, but Herdr still holds its name for a moment.
        let exiting = [Agent {
            pane: "w1:p1".into(),
            name: Some("lead".into()),
            state: "idle".into(),
            ..Agent::default()
        }];
        let shell = crate::shell::Fake::new();
        advance(&ledger, &shell, op.clone(), &terminals, &exiting).unwrap();
        let stored = crate::store::read(&ledger, |tx| store::get(tx, &op.id))
            .unwrap()
            .unwrap();
        assert_eq!(stored.phase, Phase::Quitting);
        assert_eq!(*shell.calls.lock().unwrap(), Vec::<String>::new());
    }
}
