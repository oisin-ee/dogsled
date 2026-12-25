//! Close a finished child: the panes and Herdr workspace that hold its worktree, the worktree
//! (after the repository's `teardown`), its branch when integrated, and its pane.

use crate::error::{Error, Refusal, Result};
use crate::ledger::Ledger;
use crate::worktree::{self, AGENT_LOCK, refuse};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub path: String,
    pub branch: String,
    /// The Herdr workspace that showed the worktree, closed before removal.
    pub workspace: Option<String>,
    /// The branch is deleted under the shared loss rule.
    pub branch_deleted: bool,
    /// The main checkout's anchor workspace, closed after its last child.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_closed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closed {
    pub pane: String,
    /// The linked worktree that was removed, if the pane was in one.
    pub worktree: Option<Worktree>,
    /// True when dogsled closed the pane itself, because no workspace close covered it.
    pub pane_closed: bool,
    /// An owner item already records this child as closed; this call did no teardown.
    #[serde(default)]
    pub already_closed: bool,
    /// Retained stopped-orphan work, measured before the checkout is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retained_branch: Option<crate::done::Branch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<crate::preservation::Recovery>,
}

/// The caller's own pane, workspace, and directory. Over SSH all are empty.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caller {
    pub pane: Option<String>,
    pub workspace: Option<String>,
    pub cwd: Option<String>,
}

impl Caller {
    pub fn from_env() -> Self {
        Self {
            pane: std::env::var("HERDR_PANE_ID").ok(),
            workspace: std::env::var("HERDR_WORKSPACE_ID").ok(),
            cwd: std::env::current_dir()
                .ok()
                .map(|d| d.display().to_string()),
        }
    }

    /// The owner closes from outside every agent: with no pane, as the portal and SSH do,
    /// or from a pane that runs no agent, such as a plain terminal or the sidebar. A pane
    /// that this host does not list proves nothing, so it is never the owner.
    pub(crate) fn is_owner(&self, panes: &[crate::probe::Pane]) -> bool {
        self.pane.as_deref().is_none_or(|own| {
            panes
                .iter()
                .any(|pane| pane.pane_id == own && pane.agent.is_none())
        })
    }
}

/// Close context carried over host transport. Every variant uses the same loss rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guard<'a> {
    /// Explicit close; inspect local item ownership.
    Clean,
    /// An orphan handoff; retain its branch.
    Pushed,
    /// Host-verified stopped-orphan permission for this target pane only.
    StoppedOrphan { episode: &'a StoppedOrphan },
    /// A finished reader handoff; retain its branch.
    Reader,
    /// A finished writer handoff; retain its branch.
    Writer,
}

impl Guard<'_> {
    fn preservation(self) -> Option<crate::preservation::CloseMode> {
        match self {
            Self::Clean => Some(crate::preservation::CloseMode::Owner),
            Self::StoppedOrphan { episode } => {
                Some(crate::preservation::CloseMode::StoppedOrphan {
                    episode: episode.clone(),
                })
            }
            Self::Pushed | Self::Reader | Self::Writer => None,
        }
    }

    /// The flags of `host close` for this guard.
    pub fn flags(self) -> &'static [&'static str] {
        match self {
            Self::Clean => &[],
            Self::Pushed | Self::StoppedOrphan { .. } => &["--pushed"],
            Self::Reader => &["--landed"],
            Self::Writer => &["--landed", "--writer"],
        }
    }

    pub fn from_flags(pushed: bool, landed: bool, writer: bool) -> Self {
        match (pushed, landed, writer) {
            (_, true, true) => Self::Writer,
            (_, true, false) => Self::Reader,
            (true, false, _) => Self::Pushed,
            _ => Self::Clean,
        }
    }
}

/// Session and turn evidence for the stopped-orphan-only close permission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoppedOrphan {
    pane: String,
    agent_session: String,
    turn: crate::done::Turn,
}

impl StoppedOrphan {
    pub fn pane(&self) -> &str {
        &self.pane
    }

    pub fn recorded(ledger: &Ledger, item: &str, agent: &crate::probe::Agent) -> Result<Self> {
        let mut episodes = crate::host_store::watchdog(ledger)?.unwrap_or_default();
        let episode = episodes
            .stopped
            .remove(item)
            .ok_or_else(|| refuse("stopped orphan has no recorded episode"))?;
        let episode = Self {
            pane: episode.pane,
            agent_session: episode.agent_session,
            turn: episode.turn,
        };
        episode.validate(agent)?;
        Ok(episode)
    }

    fn verify_live(
        &self,
        shell: &dyn crate::shell::Shell,
        ledger: &Ledger,
        pane: &str,
    ) -> Result<()> {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        let probe = crate::node::observed_probe(ledger, shell, &home)?;
        let agent = probe
            .agent_panes
            .iter()
            .find(|agent| agent.pane == pane)
            .ok_or_else(|| refuse("stopped orphan agent disappeared"))?;
        self.validate(agent)
    }

    fn validate(&self, agent: &crate::probe::Agent) -> Result<()> {
        let turn = crate::done::Turn::of_agent(agent);
        let axes = [
            self.turn.state_change_seq.zip(turn.state_change_seq),
            self.turn.state_since_ms.zip(turn.state_since_ms),
        ];
        if self.pane != agent.pane
            || agent.agent_session.as_deref() != Some(self.agent_session.as_str())
            || !axes.iter().any(Option::is_some)
            || !axes.iter().flatten().all(|(old, now)| old == now)
            || crate::lifecycle::of_agent(agent, crate::lifecycle::Host::Up).state
                != crate::lifecycle::State::Stopped
        {
            return Err(refuse("stopped orphan session or turn changed"));
        }
        Ok(())
    }
}

/// Every refusal happens before anything changes. A child tab in the caller's workspace is
/// closed; the caller's own pane, and a worktree the caller works in or shows, are refused.
/// Only an agent worktree (locked `agent:worktree`) is removed; a child in any other checkout
/// loses only its pane.
/// `guard` adds the checks that make an automatic close lose nothing.
pub fn local(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
    caller: &Caller,
    guard: Guard,
) -> Result<Closed> {
    with_local(shell, ledger, pane, caller, guard, Ok)
}

/// Keep repository protection through the caller's matching-record reconciliation.
pub fn with_local<T>(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
    caller: &Caller,
    mode: Guard,
    reconcile: impl FnOnce(Closed) -> Result<T>,
) -> Result<T> {
    with_request(
        shell,
        ledger,
        pane,
        caller,
        Options {
            guard: mode,
            request: None,
            rerun_teardown: false,
        },
        reconcile,
    )
}

#[derive(Debug, Clone, Copy)]
pub struct Options<'a> {
    pub guard: Guard<'a>,
    pub request: Option<&'a crate::preservation::CloseRequest>,
    /// The owner inspected the checkout and asks to run an interrupted teardown again.
    pub rerun_teardown: bool,
}

#[derive(Clone, Copy)]
struct CloseContext<'a> {
    mode: Guard<'a>,
    request: Option<&'a crate::preservation::CloseRequest>,
    existing: Option<&'a crate::preservation::Operation>,
    terminal: Option<&'a str>,
    directory: Option<&'a worktree::Pin>,
}

/// A stable origin item identity makes host result replay independent of the old path.
pub fn with_request<T>(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
    caller: &Caller,
    options: Options<'_>,
    reconcile: impl FnOnce(Closed) -> Result<T>,
) -> Result<T> {
    let Options {
        guard: mode,
        request,
        ..
    } = options;
    if caller.pane.as_deref() == Some(pane) {
        return Err(refuse("cannot close the caller pane"));
    }
    // A lead is never child work: route it before preservation, teardown, or removal.
    if let Some(found) = lead_on(shell, ledger, pane)? {
        if mode != Guard::Clean {
            return Err(refuse(&format!(
                "{pane} is lead {}; a lead closes only explicitly",
                found.name
            )));
        }
        return reconcile(lead(shell, ledger, &found, caller)?);
    }
    let existing = if let Some(mode) = mode.preservation() {
        let existing = crate::preservation::operation(ledger, pane, request)?;
        if let Some(operation) = &existing {
            let removed = matches!(
                operation.stage,
                crate::preservation::Stage::Removed | crate::preservation::Stage::Finished
            );
            // A gone pane ends every unfinished operation, whichever close began it.
            if !removed && options.guard == Guard::Clean && pane_gone(shell, pane)? {
                return close_stale(shell, ledger, pane, caller, options, reconcile);
            }
            if operation.expectation.mode != mode {
                return Err(operation.refusal("close mode or stopped episode changed"));
            }
            if removed {
                validate_replay(shell, ledger, operation)?;
                let closed = operation
                    .result
                    .clone()
                    .ok_or_else(|| operation.refusal("removed checkout has no saved result"))?;
                let repo = &operation.expectation.tree.repo;
                return worktree::with_lifecycle(shell, ledger, Path::new(repo), |_| {
                    let mut operation = crate::preservation::operation(ledger, pane, request)?
                        .ok_or_else(|| refuse("preservation operation disappeared"))?;
                    validate_replay(shell, ledger, &operation)?;
                    operation.finish(ledger, &closed)?;
                    save_branch_facts(ledger, &closed, Some(&operation), false)?;
                    reconcile(closed)
                });
            }
        }
        existing
    } else {
        None
    };
    with_expected(
        shell,
        ledger,
        pane,
        caller,
        options,
        existing.as_ref(),
        reconcile,
    )
}

/// Settle every unfinished close on this host whose pane is gone, and return each pane with
/// its outcome. Every preservation step rechecks the original pane, so such a close can never
/// resume. A close of its closed item replays the saved result, and a close of the bare pane on
/// a peer carries no item request, so only an operator's bare-pane close on the item's own host
/// reached it. The sweep therefore withdraws it with its saved request, as the owner's close
/// of the gone pane does, under the ordinary loss rule. Its recovery refs stay pinned. An
/// interrupted teardown still waits for the owner's inspection.
pub fn settle_stale(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
) -> Result<Vec<(String, Result<Closed>)>> {
    let pending: Vec<_> = crate::preservation::operations(ledger)?
        .into_iter()
        .filter(|operation| {
            !matches!(
                operation.stage,
                crate::preservation::Stage::Removed | crate::preservation::Stage::Finished
            ) && operation.check_teardown().is_ok()
        })
        .collect();
    if pending.is_empty() {
        return Ok(Vec::new());
    }
    let (panes, _) = crate::cleanup::pane_snapshot(shell)?;
    Ok(pending
        .into_iter()
        .filter(|operation| {
            panes
                .iter()
                .all(|pane| pane.pane_id != operation.expectation.pane)
        })
        .map(|operation| {
            let pane = operation.expectation.pane.clone();
            let options = Options {
                guard: Guard::Clean,
                request: operation.expectation.request.as_ref(),
                rerun_teardown: false,
            };
            let closed = with_request(shell, ledger, &pane, &Caller::default(), options, Ok);
            (pane, closed)
        })
        .collect())
}

fn pane_gone(shell: &dyn crate::shell::Shell, pane: &str) -> Result<bool> {
    let (panes, _) = crate::cleanup::pane_snapshot(shell)?;
    Ok(panes.iter().all(|target| target.pane_id != pane))
}

/// Every preservation step rechecks the original pane, so an unfinished owner or stopped-orphan
/// close whose pane is gone can never resume. Withdraw it and close the checkout under the
/// ordinary loss rule, which removes only work that refs already hold. Its recovery refs stay
/// pinned, so content that an interrupted normalization cleared stays restorable.
fn close_stale<T>(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
    caller: &Caller,
    options: Options<'_>,
    reconcile: impl FnOnce(Closed) -> Result<T>,
) -> Result<T> {
    let found = crate::preservation::operation(ledger, pane, options.request)?
        .ok_or_else(|| refuse("preservation operation disappeared"))?;
    let repo = found.expectation.tree.repo.clone();
    worktree::with_lifecycle(shell, ledger, Path::new(&repo), |lifecycle| {
        let mut operation = crate::preservation::operation(ledger, pane, options.request)?
            .filter(|saved| saved.id == found.id)
            .ok_or_else(|| found.refusal("preservation operation changed"))?;
        if options.rerun_teardown {
            operation.request_teardown_rerun(ledger)?;
        }
        // An unknown teardown outcome still needs the owner's inspection first.
        operation.check_teardown()?;
        if !pane_gone(shell, pane)? {
            return Err(operation.refusal("pane reappeared"));
        }
        if local_owners(ledger, pane)?.iter().any(|item| {
            !operation
                .expectation
                .owners
                .contains(&crate::preservation::CloseRequest::of(item))
        }) {
            return Err(operation.refusal("checkout item ownership changed"));
        }
        let planned = operation.expectation.tree.clone();
        let closed = if worktree::verified_absent(lifecycle, shell, &planned) {
            operation.withdraw(ledger)?;
            crate::cleanup::forget_matching(ledger, &planned)?;
            Closed {
                pane: pane.into(),
                worktree: Some(Worktree {
                    path: planned.path,
                    branch: planned.branch,
                    workspace: None,
                    branch_deleted: false,
                    anchor_closed: None,
                }),
                pane_closed: false,
                already_closed: false,
                retained_branch: None,
                recovery: None,
            }
        } else {
            remove_stale(shell, ledger, lifecycle, &operation, caller)?
        };
        reconcile(closed)
    })
}

fn remove_stale(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    lifecycle: &worktree::Guard,
    operation: &crate::preservation::Operation,
    caller: &Caller,
) -> Result<Closed> {
    let planned = &operation.expectation.tree;
    let tree = worktree::linked_or_detached(shell, &planned.path)?
        .ok_or_else(|| operation.refusal("checkout identity is unreadable"))?;
    // HEAD may have moved, even to another branch, since the close began; the loss rule
    // judges the current content.
    if planned.identity.is_none()
        || tree.identity != planned.identity
        || !worktree::same(&tree.path, &planned.path)
    {
        return Err(operation.refusal("worktree identity changed"));
    }
    if lifecycle
        .lock_reason(shell, &tree.checkout, &tree.path)?
        .as_deref()
        != Some(AGENT_LOCK)
    {
        return Err(operation.refusal("checkout is not a locked agent worktree"));
    }
    outside(&tree, caller)?;
    let evidence = unsaved(shell, ledger, &tree, caller, Guard::Clean)?;
    let retained_branch = retained_branch(shell, &tree, Guard::Clean)?;
    let workspace = worktree::workspace(shell, &tree.checkout, &tree.path)?;
    let panes = crate::cleanup::current_panes(shell)?;
    let holders = worktree::holders(&panes, &tree.path, workspace.as_deref());
    let pane = operation.expectation.pane.as_str();
    if shared(shell, ledger, pane, &holders)? {
        return Err(refuse("shared checkout ownership; checkout remains"));
    }
    operation.withdraw(ledger)?;
    let removed = worktree::remove(
        shell,
        ledger,
        &tree,
        worktree::Removal {
            guard: lifecycle,
            workspace: workspace.as_deref(),
            holders: &holders,
            caller_workspace: caller.workspace.as_deref(),
            evidence: &evidence,
        },
    )?;
    let closed = Closed {
        pane: pane.into(),
        worktree: Some(Worktree {
            path: tree.path,
            branch: tree.branch,
            workspace,
            branch_deleted: removed.branch_deleted,
            anchor_closed: removed.anchor_closed,
        }),
        pane_closed: false,
        already_closed: false,
        retained_branch,
        recovery: None,
    };
    save_branch_facts(ledger, &closed, None, true)?;
    Ok(closed)
}

struct CapturedClose {
    panes: Vec<crate::probe::Pane>,
    terminals: std::collections::BTreeMap<String, String>,
    owners: Vec<crate::items::Item>,
    saved: Option<crate::cleanup::Tree>,
    observation: Option<worktree::CloseObservation>,
    planned: Option<crate::cleanup::Tree>,
}

fn capture_expected(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
    request: Option<&crate::preservation::CloseRequest>,
    existing: Option<&crate::preservation::Operation>,
) -> Result<CapturedClose> {
    let (panes, terminals) = crate::cleanup::pane_snapshot(shell)?;
    let owners = local_owners(ledger, pane)?;
    let target = panes.iter().find(|p| p.pane_id == pane);
    let terminal = terminals.get(pane).map(String::as_str);
    let requested = request.map(|request| request.item.as_str());
    for id in owners
        .iter()
        .map(|owner| owner.id.as_str())
        .chain(requested)
    {
        if !crate::launch::item_owns_pane(ledger, id, pane, terminal)? {
            return Err(refuse("pane terminal does not match the saved item owner"));
        }
    }
    let saved = crate::launch::checkout_for_close(ledger, pane, terminal, requested)?;
    let cwd = target
        .and_then(|p| p.cwd.as_deref())
        .or_else(|| saved.as_ref().map(|tree| tree.path.as_str()));
    let capture = cwd
        .map(|cwd| worktree::capture_close(shell, cwd))
        .transpose()?
        .flatten();
    let observation = capture
        .map(|capture| capture.bind_saved(saved.as_ref()))
        .transpose()?;
    let live = match &observation {
        Some(worktree::CloseObservation::Live { tree, .. }) => Some(tree),
        Some(worktree::CloseObservation::Missing) | None => None,
    };
    let planned = if let Some(operation) = existing {
        if operation.expectation.terminal != terminals.get(pane).cloned()
            || operation.expectation.owners
                != owners
                    .iter()
                    .map(crate::preservation::CloseRequest::of)
                    .collect::<Vec<_>>()
        {
            return Err(operation.refusal("pane terminal or item changed"));
        }
        let mut planned = operation.expectation.tree.clone();
        match operation.stage {
            crate::preservation::Stage::TeardownComplete => {
                // The completed hook may have committed. Capture its final state next.
                if let Some(live) = live {
                    planned.head.clone_from(&live.head);
                }
            }
            crate::preservation::Stage::FinalCaptured
            | crate::preservation::Stage::Normalizing
            | crate::preservation::Stage::Normalized => {
                planned.head = operation
                    .latest
                    .as_ref()
                    .and_then(|saved| saved.head.commit())
                    .ok_or_else(|| operation.refusal("missing final HEAD"))?
                    .into();
            }
            _ => (),
        }
        Some(planned)
    } else {
        close_expectation(saved.as_ref(), live)
    };
    Ok(CapturedClose {
        panes,
        terminals,
        owners,
        saved,
        observation,
        planned,
    })
}

fn with_expected<T>(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
    caller: &Caller,
    options: Options<'_>,
    existing: Option<&crate::preservation::Operation>,
    reconcile: impl FnOnce(Closed) -> Result<T>,
) -> Result<T> {
    let Options {
        guard: mode,
        request,
        ..
    } = options;
    let CapturedClose {
        panes,
        terminals,
        owners,
        saved,
        observation,
        planned,
    } = capture_expected(shell, ledger, pane, request, existing)?;
    let pane_absent = panes.iter().all(|target| target.pane_id != pane);
    let (live, directory) = match &observation {
        Some(worktree::CloseObservation::Live { tree, pin }) => (Some(tree), pin.as_ref()),
        Some(worktree::CloseObservation::Missing) | None => (None, None),
    };
    let context = CloseContext {
        mode,
        request,
        existing,
        terminal: terminals.get(pane).map(String::as_str),
        directory,
    };
    let Some(planned) = planned else {
        let target = validate_target(shell, &panes, pane, caller)?;
        return reconcile(remove_target(
            shell, ledger, target, &panes, caller, None, context,
        )?);
    };
    let repo = planned.repo.clone();
    worktree::with_lifecycle(shell, ledger, Path::new(&repo), |lifecycle| {
        // Another close or a prune can be running this checkout's teardown without the
        // lifecycle lock. Its outcome is not unknown: wait for it, then read what it left.
        lifecycle.await_teardown(&planned, ledger.budget)?;
        if let Some(closed) = locked_replay(shell, ledger, pane, options)? {
            return reconcile(closed);
        }
        let current_owners = local_owners(ledger, pane)?;
        if owner_identities(&current_owners) != owner_identities(&owners) {
            return Err(refuse("checkout item ownership changed"));
        }
        if let (Some(saved), Some(live)) = (&saved, live)
            && !live.matches_checkout(saved)
        {
            return Err(refuse("pane moved to another checkout"));
        }
        let (planned, absent) = observed_expectation(
            lifecycle,
            shell,
            planned,
            observation.as_ref(),
            saved.is_some(),
        )?;
        let close = AbsentClose {
            pane,
            caller,
            planned,
            terminal: context.terminal,
            owners: &owners,
            saved: saved.is_some(),
            requested: context.request.map(|request| request.item.as_str()),
        };
        if absent {
            return reconcile(close_absent(shell, ledger, close)?);
        }
        // Every removal needs an observation and its original directory handles.
        let live = live.ok_or_else(|| refuse("checkout identity is unreadable"))?;
        let directory = directory.ok_or_else(|| refuse("checkout identity is unreadable"))?;
        directory.validate(live)?;
        let panes = crate::cleanup::current_panes(shell)?;
        if pane_absent
            && panes.iter().all(|target| target.pane_id != pane)
            && saved.is_some()
            && mode == Guard::Clean
            && existing.is_none()
        {
            return reconcile(remove_without_pane(
                shell, ledger, lifecycle, live, close, directory,
            )?);
        }
        let target = validate_target(shell, &panes, pane, caller)?;
        directory.validate(live)?;
        reconcile(remove_target(
            shell,
            ledger,
            target,
            &panes,
            caller,
            Some((lifecycle, &close.planned)),
            context,
        )?)
    })
}

fn observed_expectation(
    lifecycle: &worktree::Guard,
    shell: &dyn crate::shell::Shell,
    planned: crate::cleanup::Tree,
    observation: Option<&worktree::CloseObservation>,
    saved: bool,
) -> Result<(crate::cleanup::Tree, bool)> {
    let (live, directory) = match observation {
        Some(worktree::CloseObservation::Live { tree, pin }) => (Some(tree), pin.as_ref()),
        Some(worktree::CloseObservation::Missing) | None => (None, None),
    };
    let absent = worktree::verified_absent(lifecycle, shell, &planned)
        || (!saved
            && live.is_some_and(|tree| worktree::verified_absent_unmarked(lifecycle, shell, tree)));
    if !absent && matches!(observation, Some(worktree::CloseObservation::Missing)) {
        return Err(refuse("checkout reappeared"));
    }
    let planned = if absent {
        planned
    } else {
        establish_close_identity(lifecycle, shell, planned, live, directory, !saved)?
    };
    let absent = absent || worktree::verified_absent(lifecycle, shell, &planned);
    Ok((planned, absent))
}

fn owner_identities(owners: &[crate::items::Item]) -> Vec<crate::preservation::CloseRequest> {
    owners
        .iter()
        .map(crate::preservation::CloseRequest::of)
        .collect()
}

fn locked_replay(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
    options: Options<'_>,
) -> Result<Option<Closed>> {
    let Some(mode) = options.guard.preservation() else {
        return Ok(None);
    };
    let Some(mut operation) = crate::preservation::operation(ledger, pane, options.request)? else {
        return Ok(None);
    };
    if options.rerun_teardown {
        operation.request_teardown_rerun(ledger)?;
    }
    operation.check_retry(&mode)?;
    if !matches!(
        operation.stage,
        crate::preservation::Stage::Removed | crate::preservation::Stage::Finished
    ) {
        return Ok(None);
    }
    validate_replay(shell, ledger, &operation)?;
    let closed = operation
        .result
        .clone()
        .ok_or_else(|| operation.refusal("missing saved close result"))?;
    operation.finish(ledger, &closed)?;
    // A replay may carry the placeholder `false` from before branch cleanup.
    save_branch_facts(ledger, &closed, Some(&operation), false)?;
    Ok(Some(closed))
}

struct AbsentClose<'a> {
    pane: &'a str,
    caller: &'a Caller,
    planned: crate::cleanup::Tree,
    terminal: Option<&'a str>,
    owners: &'a [crate::items::Item],
    saved: bool,
    /// The item a close request names. Its own launch record decides the checkout.
    requested: Option<&'a str>,
}

fn close_absent(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    close: AbsentClose<'_>,
) -> Result<Closed> {
    let AbsentClose {
        pane,
        caller,
        planned,
        terminal,
        owners,
        saved,
        requested,
    } = close;
    validate_absent_target(shell, ledger, pane, caller, &planned, terminal, owners)?;
    if saved && crate::launch::requested_launch(ledger, pane, requested)?.is_none() {
        crate::launch::validate_checkout_owner(ledger, pane, None, terminal)?;
    }
    crate::cleanup::forget_matching(ledger, &planned)?;
    Ok(Closed {
        pane: pane.into(),
        worktree: Some(Worktree {
            path: planned.path,
            branch: planned.branch,
            workspace: None,
            branch_deleted: false,
            anchor_closed: None,
        }),
        pane_closed: false,
        already_closed: false,
        retained_branch: None,
        recovery: None,
    })
}

/// A vanished pane cannot authorize preservation. Remove only work already held by refs,
/// using the saved launch owner and the ordinary loss and checkout safety checks.
fn remove_without_pane(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    lifecycle: &worktree::Guard,
    live: &worktree::Linked,
    close: AbsentClose<'_>,
    directory: &worktree::Pin,
) -> Result<Closed> {
    let AbsentClose {
        pane,
        caller,
        planned,
        owners,
        requested,
        ..
    } = close;
    validate_absent_target(shell, ledger, pane, caller, &planned, None, owners)?;
    // A request's own launch record decides, also after a later launch took the pane.
    let saved = if let Some(launch) = crate::launch::requested_launch(ledger, pane, requested)? {
        crate::launch::linked_checkout(&launch)?
    } else {
        crate::launch::validate_checkout_owner(ledger, pane, None, None)?;
        crate::launch::checkout_for_pane(ledger, pane, None)?
    }
    .ok_or_else(|| refuse("saved checkout disappeared"))?;
    if close_expectation(Some(&saved), Some(live)).as_ref() != Some(&planned) {
        return Err(refuse("worktree identity changed"));
    }
    let tree = validate_checkout(shell, None, &planned)?;
    directory.validate(&tree)?;
    if lifecycle
        .lock_reason(shell, &tree.checkout, &tree.path)?
        .as_deref()
        != Some(AGENT_LOCK)
    {
        return Err(refuse("checkout is not a locked agent worktree"));
    }
    outside(&tree, caller)?;
    let evidence = unsaved(shell, ledger, &tree, caller, Guard::Clean)?;
    let retained_branch = retained_branch(shell, &tree, Guard::Clean)?;
    let workspace = worktree::workspace(shell, &tree.checkout, &tree.path)?;
    let panes = crate::cleanup::current_panes(shell)?;
    let holders = worktree::holders(&panes, &tree.path, workspace.as_deref());
    if shared(shell, ledger, pane, &holders)? {
        return Err(refuse("shared checkout ownership; checkout remains"));
    }
    validate_absent_target(shell, ledger, pane, caller, &planned, None, owners)?;
    crate::launch::validate_checkout_owner(ledger, pane, None, None)?;
    validate_checkout(shell, None, &planned)?;
    directory.validate(&tree)?;
    let removed = worktree::remove(
        shell,
        ledger,
        &tree,
        worktree::Removal {
            guard: lifecycle,
            workspace: workspace.as_deref(),
            holders: &holders,
            caller_workspace: caller.workspace.as_deref(),
            evidence: &evidence,
        },
    )?;
    let closed = Closed {
        pane: pane.into(),
        worktree: Some(Worktree {
            path: tree.path,
            branch: tree.branch,
            workspace,
            branch_deleted: removed.branch_deleted,
            anchor_closed: removed.anchor_closed,
        }),
        pane_closed: false,
        already_closed: false,
        retained_branch,
        recovery: None,
    };
    save_branch_facts(ledger, &closed, None, true)?;
    Ok(closed)
}

/// Recheck the original terminal, ownership, lifecycle, and all external holds before clearing content.
pub(crate) fn validate_preservation(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    operation: &crate::preservation::Operation,
    tree: &worktree::Linked,
) -> Result<()> {
    validate_replay(shell, ledger, operation)?;
    let expected = &operation.expectation;
    let (panes, _) = crate::cleanup::pane_snapshot(shell)?;
    let target = validate_target(shell, &panes, &expected.pane, &expected.caller)?;
    let mode = match &expected.mode {
        crate::preservation::CloseMode::Owner => Guard::Clean,
        crate::preservation::CloseMode::StoppedOrphan { episode } => {
            Guard::StoppedOrphan { episode }
        }
    };
    validate_completion(shell, ledger, target, mode)?;
    let evidence = crate::loss::Evidence::default_only(&expected.tree.repo);
    let loss = evidence.assess(shell, &tree.head, None)?;
    crate::cleanup::close_holds(shell, ledger, tree, &expected.caller, mode, &loss)
}

fn validate_replay(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    operation: &crate::preservation::Operation,
) -> Result<()> {
    let expected = &operation.expectation;
    let (panes, terminals) = crate::cleanup::pane_snapshot(shell)?;
    if panes.iter().any(|p| p.pane_id == expected.pane)
        && (expected.terminal.is_none()
            || terminals.get(&expected.pane) != expected.terminal.as_ref())
    {
        return Err(operation.refusal("pane terminal changed; saved result only"));
    }
    if local_owners(ledger, &expected.pane)?.iter().any(|item| {
        !expected
            .owners
            .contains(&crate::preservation::CloseRequest::of(item))
    }) {
        return Err(operation.refusal("item ownership changed; saved result only"));
    }
    let recovery = operation.recovery()?;
    let saved = crate::preservation::show(shell, Path::new(&recovery.repository), &recovery.id)
        .map_err(|e| operation.refusal(e))?;
    if saved.commit != recovery.pinned_oid {
        return Err(operation.refusal("pinned recovery changed"));
    }
    Ok(())
}

/// Add only an unmarked checkout's generation; never replace the request's HEAD.
fn establish_close_identity(
    lifecycle: &worktree::Guard,
    shell: &dyn crate::shell::Shell,
    planned: crate::cleanup::Tree,
    live: Option<&worktree::Linked>,
    pin: Option<&worktree::Pin>,
    unsaved: bool,
) -> Result<crate::cleanup::Tree> {
    if unsaved && planned.identity.is_none() {
        return Ok(lifecycle
            .discover_unmarked(
                shell,
                live.ok_or_else(|| refuse("checkout identity is unreadable"))?,
                pin.ok_or_else(|| refuse("checkout identity is unreadable"))?,
            )?
            .tree());
    }
    // Saved identity stays launch-bound; HEAD is the close request's observation.
    if let Some(now) = lifecycle.observe(shell, &planned.path)? {
        validate_close_tree(&planned, &now.tree())?;
    }
    Ok(planned)
}

/// Retain launch identity, but capture HEAD at the start of this close request.
fn close_expectation(
    saved: Option<&crate::cleanup::Tree>,
    live: Option<&worktree::Linked>,
) -> Option<crate::cleanup::Tree> {
    let mut planned = saved
        .cloned()
        .or_else(|| live.map(worktree::Linked::tree))?;
    if let Some(live) = live {
        planned.head.clone_from(&live.head);
    }
    Some(planned)
}

fn local_owners(ledger: &Ledger, pane: &str) -> Result<Vec<crate::items::Item>> {
    Ok(crate::items::list(ledger)?
        .into_iter()
        .filter(|item| {
            item.host == crate::hosts::LOCAL && item.pane == pane && item.closed_ms.is_none()
        })
        .collect())
}

/// Absence never authorizes reconciliation of a replacement pane or another item.
fn validate_absent_target(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
    caller: &Caller,
    tree: &crate::cleanup::Tree,
    terminal: Option<&str>,
    owners: &[crate::items::Item],
) -> Result<()> {
    let (panes, terminals) = crate::cleanup::pane_snapshot(shell)?;
    let items = crate::items::list(ledger)?;
    let new_owner = items.iter().any(|item| {
        item.host == crate::hosts::LOCAL
            && item.pane == pane
            && item.closed_ms.is_none()
            && !owners.iter().any(|owner| owner.id == item.id)
    });
    let lost_owner = owners.iter().any(|owner| {
        items
            .iter()
            .find(|item| item.id == owner.id)
            .is_none_or(|item| {
                item.host != owner.host
                    || item.pane != owner.pane
                    || item.owner_pane != owner.owner_pane
                    || item.owner_session != owner.owner_session
                    || item.created_ms != owner.created_ms
            })
    });
    // Only the same captured item becoming closed may leave the open owner set.
    if new_owner || lost_owner {
        return Err(refuse("checkout item ownership changed"));
    }
    if panes.iter().any(|target| target.pane_id == pane) {
        let target = validate_target(shell, &panes, pane, caller)?;
        if terminal.is_none()
            || terminal != terminals.get(pane).map(String::as_str)
            || target.cwd.as_deref().is_none_or(|cwd| {
                !worktree::resolved(Path::new(cwd))
                    .starts_with(worktree::resolved(Path::new(&tree.path)))
            })
        {
            return Err(refuse("removed checkout no longer owns the pane"));
        }
    }
    Ok(())
}

fn validate_close_tree(expected: &crate::cleanup::Tree, now: &crate::cleanup::Tree) -> Result<()> {
    if !expected.same_worktree(now) {
        return Err(refuse("worktree identity changed"));
    }
    if now.branch != expected.branch {
        if expected.branch.is_empty() {
            return Err(refuse(&format!(
                "checkout left detached HEAD for branch {}; detach HEAD again, then close",
                now.branch
            )));
        }
        let current = if now.branch.is_empty() {
            format!("HEAD is detached at {:.7}", now.head)
        } else {
            format!("HEAD is on branch {}", now.branch)
        };
        return Err(refuse(&format!(
            "checkout left branch {branch} ({current}); switch it back to {branch}, then close",
            branch = expected.branch
        )));
    }
    if now.head != expected.head {
        return Err(refuse("HEAD moved before close"));
    }
    Ok(())
}

/// Repeat the captured-resource check before entering any close effect.
fn validate_checkout(
    shell: &dyn crate::shell::Shell,
    target: Option<&crate::probe::Pane>,
    expected: &crate::cleanup::Tree,
) -> Result<worktree::Linked> {
    let now = worktree::linked_or_detached(shell, &expected.path)?
        .ok_or_else(|| refuse("checkout identity is unreadable"))?;
    if expected.identity.is_none() {
        return Err(refuse("worktree identity changed"));
    }
    validate_close_tree(expected, &now.tree())?;
    if let Some(target) = target {
        worktree::validate_pane_checkout(shell, target, &now)?;
    }
    Ok(now)
}

/// Validate pane safety before selecting checkout removal or pane-only closure.
fn validate_target<'a>(
    shell: &dyn crate::shell::Shell,
    panes: &'a [crate::probe::Pane],
    pane: &str,
    caller: &Caller,
) -> Result<&'a crate::probe::Pane> {
    let target = panes
        .iter()
        .find(|p| p.pane_id == pane)
        .ok_or_else(|| Error::Refused {
            code: Refusal::ClosePaneMissing,
            detail: format!("pane {pane} does not exist on this host"),
        })?;
    if caller.pane.as_deref() == Some(pane) {
        return Err(refuse(&format!("{pane} is the caller's own pane")));
    }
    if let Some(reason) = worktree::busy(shell, target)? {
        return Err(worktree::refuse_as(
            Refusal::CloseBusy,
            &format!("{pane} is busy ({reason}); close only an idle or done child"),
        )
        .with_diagnostic(crate::diagnostic::Diagnostic::close(
            crate::diagnostic::Cause::PaneBusy,
            vec![crate::diagnostic::Holder::pane(
                crate::diagnostic::HolderKind::Pane,
                pane,
            )],
        )));
    }
    refuse_group_hold(shell, panes, pane)?;
    Ok(target)
}

/// Closing this pane would close a checkout group that Herdr asks to confirm.
fn refuse_group_hold(
    shell: &dyn crate::shell::Shell,
    panes: &[crate::probe::Pane],
    pane: &str,
) -> Result<()> {
    if let Some(reason) = crate::cleanup::close_group_hold(shell, panes, pane)? {
        return Err(
            worktree::refuse_as(Refusal::CloseHeld, &reason).with_diagnostic(
                crate::diagnostic::Diagnostic::close(
                    crate::diagnostic::Cause::CheckoutHeld,
                    vec![crate::diagnostic::Holder::new(
                        crate::diagnostic::HolderKind::Other,
                    )],
                ),
            ),
        );
    }
    Ok(())
}

/// The open lead on `pane`. Only an observed terminal that positively differs from the
/// stored one proves the pane now runs something else.
pub(crate) fn lead_on(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
) -> Result<Option<crate::leads::Record>> {
    if crate::leads::on_pane(ledger, pane, None)?.is_none() {
        return Ok(None);
    }
    let (_, terminals) = crate::cleanup::pane_snapshot(shell)?;
    crate::leads::on_pane(ledger, pane, terminals.get(pane).map(String::as_str))
}

/// Who closes a lead pane.
#[derive(Clone, Copy)]
enum LeadCloser<'a> {
    /// An agent closes only an idle lead.
    Agent(&'a Caller),
    /// The owner closes a busy lead too. The prune is recorded once every check passes and
    /// before the pane closes, so a refused close records nothing.
    Owner(&'a dyn Fn() -> Result<()>),
}

/// Close only the lead's pane: never its repository, teardown, branch, or child work.
/// The stored terminal identity authorizes it; a name or pane ID alone does not.
pub(crate) fn lead(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    lead: &crate::leads::Record,
    caller: &Caller,
) -> Result<Closed> {
    close_lead(shell, ledger, lead, LeadCloser::Agent(caller))
}

/// The owner's close of the lead's pane, which [`crate::lead_prune`] follows with the
/// prune of its work. `prune` records that prune.
pub(crate) fn owner_lead(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    lead: &crate::leads::Record,
    prune: impl Fn() -> Result<()>,
) -> Result<Closed> {
    close_lead(shell, ledger, lead, LeadCloser::Owner(&prune))
}

fn close_lead(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    lead: &crate::leads::Record,
    by: LeadCloser<'_>,
) -> Result<Closed> {
    let pane = lead
        .pane
        .as_deref()
        .ok_or_else(|| refuse(&format!("lead {} has no pane yet", lead.name)))?;
    let (panes, terminals) = crate::cleanup::pane_snapshot(shell)?;
    // The lead's pane is gone. For the owner, the lead is also gone when another terminal
    // reuses its pane ID; that pane is not the lead's, so it stays open.
    if panes.iter().all(|p| p.pane_id != pane)
        || (matches!(by, LeadCloser::Owner(_)) && terminal_gone(lead, pane, &terminals))
    {
        if let LeadCloser::Owner(prune) = by {
            prune()?;
        }
        crate::lead_store::update(ledger, &lead.id, |record| {
            let now = crate::ledger::now_ms();
            record.close_requested_ms.get_or_insert(now);
            record.closed_ms = Some(now);
            record.updated_ms = now;
            Ok(())
        })?;
        return Ok(Closed {
            pane: pane.into(),
            worktree: None,
            pane_closed: false,
            already_closed: false,
            retained_branch: None,
            recovery: None,
        });
    }
    match (lead.terminal.as_deref(), terminals.get(pane)) {
        (Some(saved), Some(observed)) if !saved.is_empty() && saved == observed => (),
        _ => {
            return Err(refuse(&format!(
                "{pane} terminal identity does not prove lead {}",
                lead.name
            )));
        }
    }
    match by {
        LeadCloser::Agent(caller) => {
            validate_target(shell, &panes, pane, caller)?;
        }
        LeadCloser::Owner(prune) => {
            refuse_group_hold(shell, &panes, pane)?;
            prune()?;
        }
    }
    crate::lead_store::update(ledger, &lead.id, |record| {
        let now = crate::ledger::now_ms();
        record.close_requested_ms = Some(now);
        record.updated_ms = now;
        Ok(())
    })?;
    let closed = pane_only(shell, pane)?;
    crate::lead_store::update(ledger, &lead.id, |record| {
        let now = crate::ledger::now_ms();
        record.closed_ms = Some(now);
        record.updated_ms = now;
        Ok(())
    })?;
    Ok(closed)
}

/// Whether another terminal reuses the lead's pane ID and the lead's saved terminal is in no
/// pane of this host. A terminal ID names one terminal, so the lead no longer runs.
fn terminal_gone(
    lead: &crate::leads::Record,
    pane: &str,
    terminals: &std::collections::BTreeMap<String, String>,
) -> bool {
    lead.terminal
        .as_deref()
        .filter(|saved| !saved.is_empty())
        .is_some_and(|saved| {
            terminals
                .get(pane)
                .is_some_and(|observed| observed != saved)
                && terminals.values().all(|observed| observed != saved)
        })
}

fn pane_only(shell: &dyn crate::shell::Shell, pane: &str) -> Result<Closed> {
    shell.run_ok("herdr", &["pane".into(), "close".into(), pane.into()])?;
    Ok(Closed {
        pane: pane.into(),
        worktree: None,
        pane_closed: true,
        already_closed: false,
        retained_branch: None,
        recovery: None,
    })
}

fn remove_target(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    target: &crate::probe::Pane,
    panes: &[crate::probe::Pane],
    caller: &Caller,
    lifecycle: Option<(&worktree::Guard, &crate::cleanup::Tree)>,
    context: CloseContext<'_>,
) -> Result<Closed> {
    let guard = context.mode;
    let pane = target.pane_id.as_str();
    let validated = lifecycle
        .map(|(_, expected)| validate_checkout(shell, Some(target), expected))
        .transpose()?;
    // An explicit recovery may end a stranded shell without removing its checkout or
    // assigning an outcome to the interrupted launch. Automatic cleanup cannot do this.
    if guard == Guard::Clean && crate::launch::close_unfinished(ledger, shell, pane)? {
        return Ok(Closed {
            pane: pane.into(),
            worktree: None,
            pane_closed: true,
            already_closed: false,
            retained_branch: None,
            recovery: None,
        });
    }
    validate_completion(shell, ledger, target, guard)?;
    let tree = match validated {
        Some(tree) => Some(tree),
        None => target
            .cwd
            .as_deref()
            .map(|cwd| worktree::linked_or_detached(shell, cwd))
            .transpose()?
            .flatten(),
    };
    // Dogsled locks every worktree it makes. An unlocked one is someone's own checkout that
    // the child only ran in, such as its owner's: closing the child closes its pane alone.
    let lock = match (&tree, lifecycle) {
        (Some(tree), Some((guard, _))) => guard.lock_reason(shell, &tree.checkout, &tree.path)?,
        (Some(tree), None) => worktree::lock_reason(shell, &tree.checkout, &tree.path)?,
        (None, _) => None,
    };
    let automatic = guard != Guard::Clean;
    let Some(tree) =
        tree.filter(|_| lock.is_some() && (!automatic || lock.as_deref() == Some(AGENT_LOCK)))
    else {
        return pane_only(shell, pane);
    };
    if lock.as_deref() == Some(AGENT_LOCK) {
        crate::cleanup::remember(ledger, tree.tree())?;
    }
    let workspace = worktree::workspace(shell, &tree.checkout, &tree.path)?;
    let holders = worktree::holders(panes, &tree.path, workspace.as_deref());
    // Another agent, open item, or busy pane still uses the checkout. Even an explicit close
    // releases only its own pane: closing the others would close agents nobody asked to close.
    if shared(shell, ledger, pane, &holders)? {
        if guard.preservation().is_some()
            && !crate::loss::dirty_paths(shell, &tree.path, false)?.is_empty()
        {
            return Err(refuse(
                "shared checkout ownership; preservation cannot release another holder",
            ));
        }
        return pane_only(shell, pane);
    }
    outside(&tree, caller)?;
    let evidence = close_evidence(shell, ledger, &tree, caller, guard)?;
    let retained_branch = retained_branch(shell, &tree, guard)?;
    if let Some(lock) = lock
        && lock != AGENT_LOCK
    {
        return Err(refuse(&format!(
            "{} is locked ({lock}); it is not an agent worktree",
            tree.path
        )));
    }
    if workspace.is_some() && workspace == caller.workspace {
        return Err(refuse(&format!(
            "workspace {} is the caller's own",
            workspace.as_deref().unwrap_or_default()
        )));
    }
    for other in holders.iter().filter(|p| p.pane_id != pane) {
        if caller.pane.as_deref() == Some(other.pane_id.as_str()) {
            return Err(refuse(&format!("the caller works in {}", tree.path)));
        }
        if let Some(reason) = worktree::busy(shell, other)? {
            return Err(refuse(&format!(
                "{} also uses {} and is busy ({reason})",
                other.pane_id, tree.path
            )));
        }
    }
    // The target is a holder through its cwd, so removal closes it unless its workspace does.
    let pane_closed = workspace.is_none() || target.workspace_id != workspace;
    let plan = RemovalPlan {
        tree,
        workspace,
        holders,
        pane: pane.into(),
        pane_closed,
        retained_branch,
        evidence,
        lifecycle: lifecycle
            .ok_or_else(|| refuse("repository protection missing"))?
            .0,
    };
    execute_removal(shell, ledger, caller, context, plan)
}

fn close_evidence(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    tree: &worktree::Linked,
    caller: &Caller,
    guard: Guard<'_>,
) -> Result<crate::loss::Evidence> {
    if guard.preservation().is_none() {
        return unsaved(shell, ledger, tree, caller, guard);
    }
    let evidence = if guard == Guard::Clean || tree.branch.is_empty() {
        crate::loss::Evidence::fetch(shell, &tree.checkout.display().to_string())
    } else {
        crate::loss::Evidence::keeping_branch(&tree.checkout.display().to_string(), &tree.branch)
    };
    let loss = evidence.assess(shell, &tree.head, None)?;
    crate::cleanup::close_holds(shell, ledger, tree, caller, guard, &loss)?;
    Ok(evidence)
}

struct RemovalPlan<'a> {
    tree: worktree::Linked,
    workspace: Option<String>,
    holders: Vec<&'a crate::probe::Pane>,
    pane: String,
    pane_closed: bool,
    retained_branch: Option<crate::done::Branch>,
    evidence: crate::loss::Evidence,
    lifecycle: &'a worktree::Guard,
}

fn execute_removal(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    caller: &Caller,
    context: CloseContext<'_>,
    plan: RemovalPlan<'_>,
) -> Result<Closed> {
    let RemovalPlan {
        tree,
        workspace,
        holders,
        pane,
        pane_closed,
        retained_branch,
        evidence,
        lifecycle,
    } = plan;
    let pane = pane.as_str();
    let mut operation = begin_preservation(shell, ledger, &tree, pane, caller, context)?;
    if let Some(operation) = &mut operation {
        operation
            .capture_initial(shell, ledger)
            .map_err(|error| withdraw_untouched(ledger, operation, error))?;
        operation.result = Some(Closed {
            pane: pane.into(),
            worktree: Some(Worktree {
                path: tree.path.clone(),
                branch: tree.branch.clone(),
                workspace: workspace.clone(),
                branch_deleted: false,
                anchor_closed: None,
            }),
            pane_closed,
            already_closed: false,
            retained_branch: retained_branch.clone(),
            recovery: Some(operation.recovery()?),
        });
        operation.save(ledger)?;
        crate::work::launch_test_barrier("PRESERVATION_CAPTURED")?;
    }
    let evidence = if tree.branch.is_empty() {
        operation
            .as_ref()
            .and_then(|o| o.initial.as_ref())
            .map_or(evidence, |s| {
                crate::loss::Evidence::keeping_recovery(&tree.checkout.display().to_string(), s)
            })
    } else {
        evidence
    };
    let removal = worktree::Removal {
        guard: lifecycle,
        workspace: workspace.as_deref(),
        holders: &holders,
        caller_workspace: caller.workspace.as_deref(),
        evidence: &evidence,
    };
    let removed = if let Some(operation) = &mut operation {
        worktree::remove_preserved(
            shell,
            ledger,
            &tree,
            removal,
            operation,
            context
                .directory
                .ok_or_else(|| refuse("original directory protection missing"))?,
        )
        .map_err(|error| preservation_failed(ledger, operation, error))?
    } else {
        worktree::remove(shell, ledger, &tree, removal)?
    };
    let closed = Closed {
        pane: pane.into(),
        worktree: Some(Worktree {
            path: tree.path,
            branch: tree.branch,
            workspace,
            branch_deleted: removed.branch_deleted,
            anchor_closed: removed.anchor_closed,
        }),
        pane_closed,
        already_closed: false,
        retained_branch: operation.as_ref().map_or(retained_branch, |o| {
            o.result.as_ref().and_then(|r| r.retained_branch.clone())
        }),
        recovery: operation
            .as_ref()
            .map(crate::preservation::Operation::recovery)
            .transpose()?,
    };
    if let Some(operation) = &mut operation {
        operation.finish(ledger, &closed)?;
    }
    save_branch_facts(ledger, &closed, operation.as_ref(), true)?;
    Ok(closed)
}

/// A refusal before teardown changed nothing, so its operation must not hold the checkout.
/// Withdraw it and keep its pinned recovery; the next close begins a new operation. After
/// teardown is entered, the record stays so that close can resume it.
/// A failed preserved removal: the operation keeps the failure for the close that resumes
/// it, and the error names the operation once.
fn preservation_failed(
    ledger: &Ledger,
    operation: &mut crate::preservation::Operation,
    error: Error,
) -> Error {
    let error = if error
        .diagnostic()
        .is_some_and(|d| d.operation == crate::diagnostic::Operation::Close)
    {
        error
    } else {
        if let Err(recording) = operation.record_failure(ledger, &error) {
            return Error::CloseRecording {
                source: Box::new(operation.refusal(error)),
                recording: Box::new(recording),
            };
        }
        operation.refusal(error)
    };
    withdraw_untouched(ledger, operation, error)
}

fn withdraw_untouched(
    ledger: &Ledger,
    operation: &crate::preservation::Operation,
    error: Error,
) -> Error {
    if !operation.untouched() {
        return error;
    }
    match operation.withdraw(ledger) {
        Ok(()) => error,
        Err(recording) => Error::CloseRecording {
            source: Box::new(error),
            recording: Box::new(recording),
        },
    }
}

fn save_branch_facts(
    ledger: &Ledger,
    closed: &Closed,
    operation: Option<&crate::preservation::Operation>,
    complete: bool,
) -> Result<()> {
    // Ordinary teardown can change HEAD even when removal succeeds. Only a final
    // preservation snapshot has the post-teardown OID here.
    let head = operation
        .and_then(|operation| operation.latest.as_ref())
        .and_then(|snapshot| snapshot.head.commit());
    crate::items::saved_close_with(ledger, crate::hosts::LOCAL, closed, complete, head)
}

fn begin_preservation(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    tree: &worktree::Linked,
    pane: &str,
    caller: &Caller,
    context: CloseContext<'_>,
) -> Result<Option<crate::preservation::Operation>> {
    let CloseContext {
        mode: guard,
        request,
        existing,
        terminal,
        ..
    } = context;
    Ok(if let Some(mode) = guard.preservation() {
        let (_, terminals) = crate::cleanup::pane_snapshot(shell)?;
        if terminal.is_none() || terminal != terminals.get(pane).map(String::as_str) {
            return Err(refuse(
                "pane terminal is unreadable or changed before preservation",
            ));
        }
        let owners = local_owners(ledger, pane)?
            .iter()
            .map(crate::preservation::CloseRequest::of)
            .collect();
        let mut observed = tree.tree();
        if let Some(existing) = existing
            && matches!(
                existing.stage,
                crate::preservation::Stage::TeardownComplete
                    | crate::preservation::Stage::FinalCaptured
                    | crate::preservation::Stage::Normalizing
                    | crate::preservation::Stage::Normalized
            )
        {
            // The live HEAD was checked against the resumed stage above. The
            // operation and its recovery context retain the original close HEAD.
            observed.head.clone_from(&existing.expectation.tree.head);
        }
        let expectation = crate::preservation::CloseExpectation {
            pane: pane.into(),
            terminal: terminals.get(pane).cloned(),
            request: request.cloned(),
            launch: crate::launch::identity(ledger, pane, terminal)?,
            owners,
            tree: observed,
            mode,
            caller: caller.clone(),
        };
        if let Some(existing) = existing
            && !existing.matches_expectation(&expectation)
        {
            return Err(existing.refusal("preservation close expectation changed"));
        }
        Some(crate::preservation::Operation::begin(ledger, expectation)?)
    } else {
        None
    })
}

/// Only the explicit orphan path can replace native done with correlated stopped evidence.
fn validate_completion(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    target: &crate::probe::Pane,
    guard: Guard,
) -> Result<()> {
    let pane = target.pane_id.as_str();
    if let Guard::StoppedOrphan { episode } = guard {
        episode.verify_live(shell, ledger, pane)?;
    } else if guard != Guard::Clean
        && target.agent.is_some()
        && !crate::done::finished(ledger, &crate::probe::agent_list(shell)?)?.contains(pane)
    {
        return Err(worktree::refuse_as(
            Refusal::CloseNotDone,
            &format!("{pane} has not called done; it waits for input"),
        ));
    }
    Ok(())
}

/// Snapshot the branch while its checkout and repository protection still exist.
fn retained_branch(
    shell: &dyn crate::shell::Shell,
    tree: &worktree::Linked,
    guard: Guard,
) -> Result<Option<crate::done::Branch>> {
    if !matches!(guard, Guard::Clean | Guard::StoppedOrphan { .. }) || tree.branch.is_empty() {
        return Ok(None);
    }
    let mut branch = crate::done::Branch {
        repo: tree.checkout.display().to_string(),
        name: tree.branch.clone(),
        ahead: 0,
        landed: false,
        gone: None,
    };
    crate::done::refresh_branch(shell, &mut branch)?;
    Ok((!branch.landed).then_some(branch))
}

/// A shared checkout stays, but its finished child can release its own pane.
fn shared(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
    holders: &[&crate::probe::Pane],
) -> Result<bool> {
    let items = crate::items::list(ledger)?;
    for other in holders.iter().filter(|p| p.pane_id != pane) {
        if other.agent.is_some()
            || items
                .iter()
                .any(|i| i.closed_ms.is_none() && i.pane == other.pane_id)
            || worktree::busy(shell, other)?.is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The same loss rule, with the local branch retained for automatic handoff.
fn unsaved(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    tree: &worktree::Linked,
    caller: &Caller,
    guard: Guard,
) -> Result<crate::loss::Evidence> {
    let repo = tree.checkout.display().to_string();
    // A detached checkout has no branch. No branch is invented for it, so its commits must
    // be held by the default branch or a refreshed remote ref, exactly as for a branch.
    let detached = tree.branch.is_empty();
    let evidence = if guard == Guard::Clean {
        crate::loss::Evidence::fetch(shell, &repo)
    } else {
        let dirty = crate::loss::dirty_paths(shell, &tree.path, false)?;
        if !dirty.is_empty() {
            return Err(worktree::refuse_as(
                Refusal::CloseUnsaved,
                &format!("{}: uncommitted changes: {}", tree.path, dirty.join(", ")),
            ));
        }
        if detached {
            crate::loss::Evidence::fetch(shell, &repo)
        } else {
            crate::loss::Evidence::keeping_branch(&repo, &tree.branch)
        }
    };
    if let Some(warning) = &evidence.warning {
        eprintln!("{warning}");
    }
    let tip = if detached {
        worktree::head_sha(shell, &tree.path)?
    } else {
        format!("refs/heads/{}", tree.branch)
    };
    let loss = evidence.assess(shell, &tip, Some(&tree.path))?;
    if !loss.loses_nothing() {
        return Err(worktree::refuse_as(
            Refusal::CloseUnsaved,
            &format!("{}: {}", tree.path, loss.detail()),
        ));
    }
    crate::cleanup::close_holds(shell, ledger, tree, caller, guard, &loss)?;
    Ok(evidence)
}

/// Refuse a worktree outside the repository's worktree directory, or one the caller is in.
fn outside(tree: &worktree::Linked, caller: &Caller) -> Result<()> {
    let settings = crate::repository::load(&tree.checkout)?;
    let home = tree.checkout.join(&settings.worktree.dir);
    let path = worktree::resolved(Path::new(&tree.path));
    if !path.starts_with(worktree::resolved(&home)) {
        return Err(refuse(&format!(
            "{} is not under {}",
            tree.path,
            home.display()
        )));
    }
    if caller
        .cwd
        .as_deref()
        .is_some_and(|cwd| worktree::resolved(Path::new(cwd)).starts_with(&path))
    {
        return Err(refuse(&format!(
            "the caller is inside {}; run from the main checkout",
            tree.path
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_blocker_recording_retains_both_errors_and_original_classification() {
        let path = std::env::temp_dir().join(crate::ledger::new_id());
        std::fs::write(&path, b"not a directory").unwrap();
        let ledger = Ledger::new(path.clone());
        let request = crate::preservation::CloseRequest {
            item: "child".into(),
            created_ms: 1,
            owner_pane: "w1:p1".into(),
            owner_session: None,
            host: "local".into(),
        };
        let error =
            crate::runtime::close_failed(&ledger, Some(&request), Error::Deadline("ssh".into()));
        assert!(matches!(error.root(), Error::Deadline(step) if step == "ssh"));
        assert!(
            error
                .to_string()
                .contains("recording the blocker also failed:"),
            "{error}"
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn spent_close_budget_records_the_original_failure() {
        let mut ledger = Ledger::temporary();
        let item = crate::items::Item {
            id: "child".into(),
            host: "local".into(),
            pane: "w2:p1".into(),
            owner_pane: "w1:p1".into(),
            ..Default::default()
        };
        crate::store::put_items(&ledger, &vec![item.clone()]).unwrap();
        let request = crate::preservation::CloseRequest::of(&item);
        // Inject the boundary after a slow step has consumed the whole command budget.
        // No wall-clock wait is needed to reach the same error-recording path as MCP close.
        ledger.budget = crate::budget::Budget::until(crate::budget::Moment::now());
        let error =
            crate::runtime::close_failed(&ledger, Some(&request), Error::Deadline("git".into()));
        assert!(
            matches!(error.root(), Error::Deadline(step) if step == "git"),
            "{error}"
        );
        ledger.budget = crate::budget::Budget::default();
        assert_eq!(
            crate::items::list(&ledger).unwrap()[0]
                .resource_close_reason
                .as_deref(),
            Some("deadline reached: git")
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}
