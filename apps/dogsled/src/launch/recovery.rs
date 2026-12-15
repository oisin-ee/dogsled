//! Final launch shells share recovery and cleanup ownership checks. Receipts stay unchanged.

use super::{Progress, Receipt, idle, terminal, with_pane};
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::shell::Shell;

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;

pub(super) fn candidates(ledger: &Ledger, pane: Option<&str>) -> Result<Vec<(String, Progress)>> {
    crate::launch_store::candidates(ledger, pane)
}

/// Launch history identifies child panes even after terminal ownership changes.
/// Board placement needs this ledger-only fact, not cleanup eligibility.
pub fn launched(ledger: &Ledger, pane: &str) -> Result<bool> {
    Ok(!candidates(ledger, Some(pane))?.is_empty())
}

/// Every recorded launch request on this host. Each names the pane that asked for it and the
/// directory it started in, so a prepared worktree's launch names the agent that created it.
pub fn requests(ledger: &Ledger) -> Result<Vec<crate::work::Launch>> {
    Ok(candidates(ledger, None)?
        .into_iter()
        .map(|(_, progress)| progress.request)
        .collect())
}

fn recoverable(progress: &Progress, receipt: Option<&Receipt>) -> bool {
    matches!(receipt, Some(Receipt::Refused { .. }))
        || (receipt.is_none() && !progress.confirmed && progress.terminal_receipt.is_none())
}

/// Automatic cleanup must retain a receiptless launch that has not issued a start. The same
/// request can still retry it. Explicit recovery may close that shell through `recoverable`.
fn finalizable(progress: &Progress, receipt: Option<&Receipt>) -> bool {
    recoverable(progress, receipt) && (receipt.is_some() || progress.attempted)
}

/// Only a proven terminal mismatch releases ownership; missing identities remain unresolved.
/// A started receipt proves the launch ran, not that it still owns this pane.
pub(super) fn owns_pane(progress: &Progress, current: Option<&str>) -> bool {
    match (
        progress.terminal.as_deref().filter(|t| !t.is_empty()),
        current.filter(|t| !t.is_empty()),
    ) {
        (Some(saved), Some(current)) => saved == current,
        _ => true,
    }
}

/// A closed launch gives up a reused pane, and so does a launch that a later launch replaced
/// (see `unreplaced`). An open launch whose terminal changed still claims the pane, so a
/// lookup refuses the changed ownership or keeps the pane.
pub(super) fn claims_pane(progress: &Progress, current: Option<&str>) -> bool {
    progress.closed_ms.is_none() || owns_pane(progress, current)
}

/// Whether launch `id` still holds `pane`: no later launch in another terminal replaced it.
pub fn holds_pane(ledger: &Ledger, pane: &str, id: &str) -> Result<bool> {
    Ok(unreplaced(ledger, pane)?
        .iter()
        .any(|(found, _)| found == id))
}

/// The record of launch `id` in `pane`, also when a later launch replaced it there.
pub(super) fn requested(ledger: &Ledger, pane: &str, id: &str) -> Result<Option<Progress>> {
    Ok(candidates(ledger, Some(pane))?
        .into_iter()
        .find(|(found, _)| found == id)
        .map(|(_, progress)| progress))
}

/// The launch records that claim `pane` while `terminal` runs in it.
pub(super) fn owned_candidates(
    ledger: &Ledger,
    pane: &str,
    terminal: Option<&str>,
) -> Result<Vec<(String, Progress)>> {
    let mut found = unreplaced(ledger, pane)?;
    found.retain(|(_, progress)| claims_pane(progress, terminal));
    Ok(found)
}

/// The launch records of `pane`, without those that a later launch replaced.
///
/// Herdr reuses pane IDs, for example after its server restarts. A launch whose host later
/// confirmed another launch in a different terminal of the same pane has lost that pane:
/// the later start proved that another terminal ran there. Such a record never claims the
/// pane again, also when its own close was never recorded or the current terminal is
/// unknown. Without both terminals and both confirmation times, nothing is proven and the
/// record stays.
fn unreplaced(ledger: &Ledger, pane: &str) -> Result<Vec<(String, Progress)>> {
    let found = candidates(ledger, Some(pane))?;
    let replaced: Vec<bool> = found
        .iter()
        .map(|(_, progress)| {
            let (Some(terminal), Some(confirmed)) =
                (known_terminal(progress), confirmed_ms(progress))
            else {
                return false;
            };
            found.iter().any(|(_, later)| {
                known_terminal(later).is_some_and(|other| other != terminal)
                    && confirmed_ms(later).is_some_and(|other| other > confirmed)
            })
        })
        .collect();
    Ok(found
        .into_iter()
        .zip(replaced)
        .filter_map(|(found, replaced)| (!replaced).then_some(found))
        .collect())
}

/// Herdr restores a pane after its server restarts: the pane keeps its ID, gets a new
/// terminal, and Pi resumes its session in it. A unit launch gives Pi a fresh
/// `launches/<id>.sessions` directory, so an agent whose session lies there is that launch's
/// own agent. The open launch then names the restored terminal, so its owner can close it
/// and its signals find it again. Any other changed terminal still releases the launch.
pub fn rebind_restored(ledger: &Ledger, agents: &[crate::probe::Agent]) -> Result<()> {
    let launches = ledger.child("launches").dir;
    for agent in agents {
        let (Some(live), Some(session)) = (
            agent.terminal_id.as_deref().filter(|id| !id.is_empty()),
            agent.agent_session.as_deref(),
        ) else {
            continue;
        };
        let restored = |id: &str, progress: &Progress| {
            progress.closed_ms.is_none()
                && progress.pane.as_deref() == Some(agent.pane.as_str())
                && known_terminal(progress).is_some_and(|saved| saved != live)
                && std::path::Path::new(session)
                    .starts_with(launches.join(format!("{id}.sessions")))
        };
        for (id, progress) in candidates(ledger, Some(&agent.pane))? {
            if restored(&id, &progress) {
                crate::launch_store::update_progress(ledger, &id, |progress| {
                    let rebind = restored(&id, progress);
                    if rebind {
                        progress.terminal = Some(live.to_owned());
                    }
                    Ok(rebind)
                })?;
            }
        }
    }
    Ok(())
}

fn known_terminal(progress: &Progress) -> Option<&str> {
    progress
        .terminal
        .as_deref()
        .filter(|terminal| !terminal.is_empty())
}

/// When the pane's host confirmed the start, by its own clock: one clock orders every
/// launch of a pane.
fn confirmed_ms(progress: &Progress) -> Option<u64> {
    progress
        .confirmed
        .then(|| {
            progress
                .result
                .get("launch_confirmed_ms")
                .and_then(serde_json::Value::as_u64)
        })
        .flatten()
}

fn observed_candidates(
    ledger: &Ledger,
    shell: &dyn Shell,
    pane: &str,
    keep: fn(&Progress, Option<&str>) -> bool,
) -> Result<Vec<(String, Progress)>> {
    let mut found = unreplaced(ledger, pane)?;
    if !found.is_empty() {
        let current = terminal(shell, pane).ok();
        found.retain(|(_, progress)| keep(progress, current.as_deref()));
    }
    Ok(found)
}

/// The launch's recorded terminal no longer runs in its pane: the pane is gone or another
/// terminal replaced it. Start and recovery refuse such a pane, so the launch can never start
/// or use its checkout. A missing saved identity proves nothing.
pub(super) fn lost_pane(
    progress: &Progress,
    panes: &[crate::probe::Pane],
    terminals: &std::collections::BTreeMap<String, String>,
) -> bool {
    let (Some(pane), Some(saved)) = (
        progress.pane.as_deref(),
        progress.terminal.as_deref().filter(|t| !t.is_empty()),
    ) else {
        return false;
    };
    !panes.iter().any(|p| p.pane_id == pane)
        || terminals.get(pane).is_some_and(|current| current != saved)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneLaunch {
    Unrecorded,
    Started,
    Final,
    Unresolved,
}

/// One read-only survey of launch ownership. Destructive recovery still re-reads under locks.
pub struct Survey {
    states: std::collections::BTreeMap<String, PaneLaunch>,
    pub pending_paths: Vec<String>,
}

impl Survey {
    pub fn load(
        ledger: &Ledger,
        panes: &[crate::probe::Pane],
        terminals: &std::collections::BTreeMap<String, String>,
        agents: &[crate::probe::Agent],
    ) -> Result<Self> {
        let items = crate::items::list(ledger)?;
        let mut survey = Self {
            states: std::collections::BTreeMap::new(),
            pending_paths: Vec::new(),
        };
        for (id, progress) in candidates(ledger, None)? {
            let receipt = crate::launch_store::receipt_as::<Receipt>(ledger, &id)?;
            if receipt.is_none() && super::pending(&progress, agents) {
                survey.pending_paths.push(progress.request.cwd.clone());
            }
            let Some(pane) = progress.pane.as_ref() else {
                continue;
            };
            if !owns_pane(&progress, terminals.get(pane).map(String::as_str)) {
                continue;
            }
            let state = if matches!(receipt, Some(Receipt::Started(_))) {
                PaneLaunch::Started
            } else if finalizable(&progress, receipt.as_ref())
                && progress.request.id == id
                && progress
                    .terminal
                    .as_ref()
                    .is_some_and(|t| !t.is_empty() && terminals.get(pane) == Some(t))
                && panes.iter().any(|p| {
                    p.pane_id == *pane
                        && p.agent.is_none()
                        && p.cwd
                            .as_deref()
                            .is_some_and(|cwd| crate::worktree::same(cwd, &progress.request.cwd))
                })
                && !agents.iter().any(|a| a.pane == *pane)
                && !items.iter().any(|i| {
                    i.host == crate::hosts::LOCAL
                        && i.pane == *pane
                        && i.closed_ms.is_none()
                        && i.id != id
                })
            {
                PaneLaunch::Final
            } else {
                PaneLaunch::Unresolved
            };
            survey
                .states
                .entry(pane.clone())
                .and_modify(|s| *s = PaneLaunch::Unresolved)
                .or_insert(state);
        }
        Ok(survey)
    }

    pub fn pane(&self, pane: &str) -> PaneLaunch {
        self.states
            .get(pane)
            .copied()
            .unwrap_or(PaneLaunch::Unrecorded)
    }
}

/// Final launches must still own the idle shell. Successful records prevent recordless
/// age-based cleanup; unresolved ownership also prevents closing by another shell rule.
pub fn final_pane(ledger: &Ledger, shell: &dyn Shell, pane: &str) -> Result<PaneLaunch> {
    let found = observed_candidates(ledger, shell, pane, owns_pane)?;
    if found.is_empty() {
        return Ok(PaneLaunch::Unrecorded);
    }
    let [(id, progress)] = found.as_slice() else {
        return Ok(PaneLaunch::Unresolved);
    };
    let receipt = crate::launch_store::receipt_as::<Receipt>(ledger, id)?;
    if matches!(receipt, Some(Receipt::Started(_))) {
        return Ok(PaneLaunch::Started);
    }
    Ok(
        if finalizable(progress, receipt.as_ref())
            && progress.request.id == *id
            && verify_items(ledger, pane, progress).is_ok()
            && verify_shell(shell, pane, progress).is_ok()
        {
            PaneLaunch::Final
        } else {
            PaneLaunch::Unresolved
        },
    )
}

/// Same-request work is serialized by its receipt lock; different Dogsled requests that
/// target this pane share the launch-panes lock. Never acquire another request lock inside
/// either lock. External terminal mutations still require fresh identity and busy checks.
/// No receipt, preparation, branch or checkout is changed by this operation.
pub fn close_unfinished(ledger: &Ledger, shell: &dyn Shell, pane: &str) -> Result<bool> {
    close(ledger, shell, pane, recoverable)
}

/// Automatic cleanup rechecks finality under both locks; a busy start may have become
/// retryable after the survey. Explicit recovery still permits retiring an unattempted shell.
pub fn close_final(ledger: &Ledger, shell: &dyn Shell, pane: &str) -> Result<bool> {
    close(ledger, shell, pane, finalizable)
}

fn close(
    ledger: &Ledger,
    shell: &dyn Shell,
    pane: &str,
    eligible: fn(&Progress, Option<&Receipt>) -> bool,
) -> Result<bool> {
    // Classification ignores a changed terminal, but recovery still refuses a competing
    // open record.
    let found = observed_candidates(ledger, shell, pane, claims_pane)?;
    let mut selected = None;
    for (id, progress) in &found {
        if eligible(
            progress,
            crate::launch_store::receipt_as::<Receipt>(ledger, id)?.as_ref(),
        ) {
            selected = Some((id, progress));
        }
    }
    let Some((id, original)) = selected else {
        for (id, _) in &found {
            if crate::launch_store::receipt_as::<Receipt>(ledger, id)?.is_none() {
                return Err(Error::Invalid(format!(
                    "{pane}: unresolved launch is not eligible for recovery; nothing was closed"
                )));
            }
        }
        return Ok(false);
    };
    if found.len() != 1 {
        return Err(Error::Invalid(format!(
            "{pane}: competing launch records; nothing was closed"
        )));
    }
    close_selected(ledger, shell, pane, id, original, eligible)
}

fn close_selected(
    ledger: &Ledger,
    shell: &dyn Shell,
    pane: &str,
    id: &str,
    original: &Progress,
    eligible: fn(&Progress, Option<&Receipt>) -> bool,
) -> Result<bool> {
    let receipts = ledger.child("launches");
    receipts.with_lock(id, || {
        with_pane(ledger, pane, || {
            let current = terminal(shell, pane)?;
            let found = owned_candidates(ledger, pane, Some(&current))?;
            let [(current_id, progress)] = found.as_slice() else {
                return Err(Error::Invalid(format!("{pane}: launch ownership changed; nothing was closed")));
            };
            if current_id != id
                || progress.request != original.request
                || progress.request.id != id
                || progress.terminal != original.terminal
                || !eligible(progress, crate::launch_store::receipt_as::<Receipt>(ledger, id)?.as_ref())
            {
                return Err(Error::Invalid(format!("{pane}: launch changed; nothing was closed")));
            }
            verify_items(ledger, pane, progress)?;
            verify_shell(shell, pane, progress)?;
            shell.run_ok("herdr", &["pane".into(), "close".into(), pane.into()])?;
            eprintln!("{pane}: closed final launch pane; checkout retained at {}; launch evidence unchanged", progress.request.cwd);
            Ok(true)
        })
    })
}

fn verify_items(ledger: &Ledger, pane: &str, progress: &Progress) -> Result<()> {
    if crate::items::list(ledger)?.iter().any(|item| {
        item.closed_ms.is_none()
            && item.host == crate::hosts::LOCAL
            && item.pane == pane
            && item.id != progress.request.id
    }) {
        return Err(Error::Invalid(format!(
            "{pane}: another item owns the pane; nothing was closed"
        )));
    }
    Ok(())
}

fn verify_shell(shell: &dyn Shell, pane: &str, progress: &Progress) -> Result<()> {
    let expected = progress
        .terminal
        .as_deref()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| Error::Invalid(format!("{pane}: no saved terminal identity")))?;
    if terminal(shell, pane)? != expected {
        return Err(Error::Invalid(format!("{pane}: launch terminal changed")));
    }
    let panes = crate::cleanup::current_panes(shell)?;
    let current = panes
        .iter()
        .find(|p| p.pane_id == pane)
        .ok_or_else(|| Error::Invalid(format!("{pane}: pane disappeared")))?;
    if current.focused
        || std::env::var("HERDR_PANE_ID").ok().as_deref() == Some(pane)
        || current.agent.is_some()
        || !current
            .cwd
            .as_deref()
            .is_some_and(|cwd| crate::worktree::same(cwd, &progress.request.cwd))
        || crate::probe::agent_list(shell)?
            .iter()
            .any(|agent| agent.pane == pane)
    {
        return Err(Error::Invalid(format!(
            "{pane}: no longer the launch's shell"
        )));
    }
    idle(shell, pane)?;
    let info = crate::probe::process_info(shell, pane)?
        .ok_or_else(|| Error::Invalid(format!("{pane}: shell evidence disappeared")))?;
    let shell_pid = info["shell_pid"].as_u64();
    if shell_pid.is_none()
        || info["foreground_process_group_id"].as_u64() != shell_pid
        || info["foreground_processes"]
            .as_array()
            .is_none_or(|processes| {
                processes.len() != 1 || processes[0]["pid"].as_u64() != shell_pid
            })
    {
        return Err(Error::Invalid(format!(
            "{pane}: cannot prove an idle shell foreground"
        )));
    }
    if terminal(shell, pane)? != expected {
        return Err(Error::Invalid(format!("{pane}: launch terminal changed")));
    }
    Ok(())
}
