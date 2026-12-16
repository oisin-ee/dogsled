//! Host-owned agent launches. Persist the pane before starting, and reconcile that
//! exact terminal after an interrupted response; never allocate a second writer.

use crate::diagnostic::Cause;
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::shell::Shell;
use crate::work::{self, Action, Launch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::borrow::Cow;

mod recovery;
pub use recovery::{
    PaneLaunch, Survey, close_final, close_unfinished, final_pane, holds_pane, launched,
    rebind_restored, requests,
};
#[cfg(test)]
mod diagnostic_tests;
#[cfg(test)]
mod pane_tests;

fn with_pane<T>(ledger: &Ledger, pane: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let key = crate::unit_transport::digest_hex(pane.as_bytes());
    ledger.child("launch-panes").with_lock(&key, f)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Progress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) finished_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) closed_ms: Option<u64>,
    pub(crate) request: Launch,
    pub(crate) pane: Option<String>,
    pub(crate) terminal: Option<String>,
    pub(crate) attempted: bool,
    pub(crate) confirmed: bool,
    pub(crate) result: Value,
    pub(crate) error: Option<String>,
    /// Definitive local rejection, persisted before allocation or any dispatch attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) preflight_refusal: Option<PreflightRefusal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) terminal_receipt: Option<crate::unit_reply::Receipt>,
    /// The host's proof that the confirmed worker ended without a sealed reply. Written once
    /// by `unit_receipt` under the launch lock; `terminal_ack` refuses after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) stopped: Option<crate::unit_reply::Stopped>,
    /// Explicit origin proof, independent of terminal/settlement delivery. No deletion yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) origin_release: Option<ReferenceReleaseAck>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum PreflightRefusal {
    LineBudget { bytes: usize },
    Validity { detail: String },
    Job { detail: String },
}

impl Progress {
    fn preflight_failure(&self) -> Result<Option<&str>> {
        if let Some(PreflightRefusal::Job { detail }) = &self.preflight_refusal {
            if !matches!(self.request.action, Action::Job { .. })
                || self.request.unit.is_some()
                || self.attempted
                || self.confirmed
                || self.pane.is_some()
                || self.terminal.is_some()
                || self.terminal_receipt.is_some()
                || self.stopped.is_some()
                || self.error.as_ref() != Some(detail)
            {
                return Err(crate::worktree::refuse(
                    "inconsistent job refusal provenance",
                ));
            }
            return Ok(Some(detail));
        }
        if let Some(PreflightRefusal::Validity { detail }) = &self.preflight_refusal {
            if self.attempted
                || self.confirmed
                || self.terminal_receipt.is_some()
                || self.stopped.is_some()
                || self.error.as_ref() != Some(detail)
            {
                return Err(
                    crate::worktree::refuse("inconsistent validity refusal provenance")
                        .because(Cause::LaunchReceiptMismatch),
                );
            }
            return Ok(Some(detail));
        }
        let Some(PreflightRefusal::LineBudget { bytes }) = self.preflight_refusal else {
            return Ok(None);
        };
        let Action::Agent { kind, .. } = &self.request.action else {
            return Err(
                crate::worktree::refuse("preflight refusal is not an agent launch")
                    .because(Cause::LaunchReceiptMismatch),
            );
        };
        let expected = work::line_budget_error(kind, bytes).to_string();
        if bytes <= work::LINE_BUDGET
            || self.attempted
            || self.confirmed
            || self.terminal_receipt.is_some()
            || self.stopped.is_some()
            || self.pane != self.request.pane
            || self.terminal != self.request.terminal
            || self.error.as_deref() != Some(expected.as_str())
        {
            return Err(
                crate::worktree::refuse("inconsistent preflight refusal provenance")
                    .because(Cause::LaunchReceiptMismatch),
            );
        }
        Ok(self.error.as_deref())
    }
}

/// R1 asks the launch owner, never startup confirmation, for completion evidence.
pub(crate) fn retention_completion(ledger: &Ledger, id: &str) -> Result<Option<u64>> {
    crate::jobs::validate_id(id)?;
    let Some(progress) = crate::launch_store::progress(ledger, id)? else {
        return Ok(None);
    };
    progress_completion(ledger, id, &progress)
}

fn progress_completion(ledger: &Ledger, id: &str, progress: &Progress) -> Result<Option<u64>> {
    progress_completion_from(RetentionEvidence::live(ledger), id, progress)
}

fn progress_completion_from(
    evidence: RetentionEvidence<'_>,
    id: &str,
    progress: &Progress,
) -> Result<Option<u64>> {
    if progress.request.id != id {
        return Err(
            crate::worktree::refuse("launch completion identity changed")
                .because(Cause::LaunchReceiptMismatch),
        );
    }
    if let Some(stopped) = &progress.stopped
        && (stopped.launch != progress.request
            || !progress.confirmed
            || !progress.attempted
            || progress.terminal_receipt.is_some())
    {
        return Err(
            crate::worktree::refuse("stopped completion provenance changed")
                .because(Cause::LaunchReceiptMismatch),
        );
    }
    if let Some(receipt) = &progress.terminal_receipt {
        let seed = progress.request.unit.as_ref().ok_or_else(|| {
            crate::worktree::refuse("terminal seed missing").because(Cause::LaunchReceiptMissing)
        })?;
        crate::unit_transport::validate_seed(seed, id, &progress.request.owner)?;
        if !progress.confirmed
            || !progress.attempted
            || receipt.ack.execution != seed.execution
            || receipt.ack.unit_ref != seed.binding.contract
            || receipt.ack.digest != seed.exported.digest
        {
            return Err(
                crate::worktree::refuse("terminal completion provenance changed")
                    .because(Cause::LaunchReceiptMismatch),
            );
        }
    }
    let terminal = progress.preflight_failure()?.is_some()
        || progress.stopped.is_some()
        || progress.terminal_receipt.is_some()
        || (progress.confirmed && progress.closed_ms.is_some())
        || evidence.refused(&progress.request)?;
    evidence.completion(
        progress.finished_ms,
        progress.request.validity.map(|v| v.created_ms),
        terminal,
    )
}

pub(crate) fn execution_closed(ledger: &Ledger, item: &crate::items::Item) -> Result<()> {
    let Some(closed) = item.closed_ms.filter(|_| item.resource_closed_ms.is_none()) else {
        return Ok(());
    };
    // Serialize with terminal acknowledgement of this worker, not just row writes.
    ledger.child("launches").with_lock(&item.id, || {
        crate::launch_store::update_progress(ledger, &item.id, |progress| {
            if progress.request.id != item.id
                || progress.request.host != item.host
                || progress.pane.as_ref() != Some(&item.pane)
                || !progress.confirmed
            {
                return Ok(false);
            }
            if progress.closed_ms.is_some_and(|saved| saved != closed) {
                return Err(crate::worktree::refuse(
                    "closed execution provenance changed",
                ));
            }
            if progress.closed_ms.is_none() {
                progress.closed_ms = Some(closed);
                if progress.finished_ms.is_none() {
                    progress.finished_ms = Some(closed);
                }
                return Ok(true);
            }
            Ok(false)
        })
    })
}

/// Version two releases ordinary execution references without inventing a task binding.
/// Version-one seeded certificates retain their original contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrdinaryRelease {
    pub version: u32,
    pub origin_host: String,
    pub execution: crate::unit_transport::ExecutionRef,
    pub launch: Launch,
    pub binding: OrdinaryBinding,
    pub terminal_evidence: OrdinaryTerminal,
    pub custody_revision: u64,
    pub released_references: std::collections::BTreeSet<ReleasedReference>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OrdinaryBinding {
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OrdinaryTerminal {
    Job {
        job: Box<crate::jobs::Job>,
    },
    Refused {
        failed: String,
        finished_ms: u64,
    },
    Agent {
        pane: String,
        terminal: String,
        closed_ms: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrdinaryReleaseAck {
    pub certificate: OrdinaryRelease,
    pub accepted_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrdinaryReleaseIntent {
    pub certificate: OrdinaryRelease,
    pub acknowledgement: Option<OrdinaryReleaseAck>,
    /// Saved at the origin before reference release, independently of owner reads.
    pub result: String,
}

impl OrdinaryRelease {
    pub fn validate(&self) -> Result<()> {
        use ReleasedReference::{Custody, Execution, Recovery};
        crate::jobs::validate_id(&self.launch.id)?;
        if self.version != 2
            || self.launch.unit.is_some()
            || self.origin_host.is_empty()
            || self.launch.owner_host.as_deref() != Some(self.origin_host.as_str())
            || self.execution.executor != "dogsled"
            || self.execution.request_id != self.launch.id
            || self.execution.owner_id != self.launch.owner
            || self.released_references != [Execution, Recovery, Custody].into_iter().collect()
        {
            return Err(crate::unit_transport::conflict(
                "ordinary reference release identity mismatch",
            ));
        }
        match (&self.launch.action, &self.terminal_evidence) {
            (
                Action::Job {
                    cmd,
                    timeout_ms,
                    idle_timeout_ms,
                    ..
                },
                OrdinaryTerminal::Job { job },
            ) if crate::jobs::terminal(job)
                && job.id == self.launch.id
                && job.host == self.launch.host
                && job.cwd == self.launch.cwd
                && job.owner == self.launch.owner
                && &job.cmd == cmd
                && &job.timeout_ms == timeout_ms
                && &job.idle_timeout_ms == idle_timeout_ms =>
            {
                Ok(())
            }
            (Action::Job { .. }, OrdinaryTerminal::Refused { failed, .. })
                if !failed.is_empty() =>
            {
                Ok(())
            }
            (Action::Agent { .. }, OrdinaryTerminal::Agent { pane, terminal, .. })
                if !pane.is_empty() && !terminal.is_empty() =>
            {
                Ok(())
            }
            _ => Err(crate::unit_transport::conflict(
                "ordinary terminal evidence mismatch",
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrdinaryEvidence {
    pub launch: Launch,
    pub terminal_evidence: OrdinaryTerminal,
}

/// Retained immutable job references preserve precise expiry without permanent tombstones.
pub(crate) fn retained_job(ledger: &Ledger, id: &str) -> Result<Option<crate::jobs::Job>> {
    if let Some(release) = crate::launch_store::release(ledger, id)? {
        release.certificate.validate()?;
        if release.certificate.launch.id != id {
            return Err(crate::unit_transport::conflict(
                "retained job identity changed",
            ));
        }
        if let OrdinaryTerminal::Job { job } = release.certificate.terminal_evidence {
            return Ok(Some(*job));
        }
    }
    if let Some(receipt) = crate::launch_store::receipt(ledger, id)?
        && let Some(value) = receipt.get("terminal_job")
    {
        let job: crate::jobs::Job = serde_json::from_value(value.clone())?;
        if job.id == id
            && receipt["id"] == job.id
            && receipt["host"] == job.host
            && crate::jobs::terminal(&job)
        {
            return Ok(Some(job));
        }
    }
    if let Some(attempt) = crate::admissions::get_as::<work::Attempt>(ledger, id)?
        && let Some(release) = attempt.ordinary_release
    {
        release.certificate.validate()?;
        if release.certificate.launch.id != id {
            return Err(crate::unit_transport::conflict(
                "retained job identity changed",
            ));
        }
        if let OrdinaryTerminal::Job { job } = release.certificate.terminal_evidence {
            return Ok(Some(*job));
        }
    }
    Ok(None)
}

/// The preparation gate excludes dispatch while a no-start refusal is published.
/// Only an unclaimed request or its producer-settled non-executable intent qualifies;
/// an uncertain or executable claim never becomes a refusal by inspection.
pub(crate) fn job_refused(ledger: &Ledger, launch: &Launch, error: &Error) -> Result<()> {
    if !matches!(launch.action, Action::Job { .. }) || matches!(error, Error::Deadline(_)) {
        return Ok(());
    }
    ledger.child("launches").with_lock(&launch.id, || {
        if crate::jobs::record(ledger, &launch.id)?
            .is_some_and(|job| !refused_intent_matches(&job, launch, &error.to_string()))
            || crate::launch_store::receipt(ledger, &launch.id)?.is_some()
            || crate::launch_store::progress(ledger, &launch.id)?.is_some()
        {
            return Ok(());
        }
        let mut finished_ms = None;
        crate::jobs::finish_once(
            ledger,
            &mut finished_ms,
            launch.validity.map(|v| v.created_ms),
        )?;
        crate::launch_store::put_progress(
            ledger,
            &launch.id,
            &Progress {
                request: launch.clone(),
                finished_ms,
                closed_ms: None,
                pane: None,
                terminal: None,
                attempted: false,
                confirmed: false,
                result: Value::Null,
                error: Some(error.to_string()),
                preflight_refusal: Some(PreflightRefusal::Job {
                    detail: error.to_string(),
                }),
                terminal_receipt: None,
                stopped: None,
                origin_release: None,
            },
        )
    })
}

fn refused_intent_matches(job: &crate::jobs::Job, launch: &Launch, failed: &str) -> bool {
    let Action::Job {
        cmd,
        timeout_ms,
        idle_timeout_ms,
        validity,
    } = &launch.action
    else {
        return false;
    };
    crate::jobs::terminal(job)
        && job.started_ms.is_none()
        && job.pane.is_empty()
        && job.exit.is_none()
        && job.signal.is_none()
        && job.id == launch.id
        && job.host == launch.host
        && job.owner == launch.owner
        && job.cwd == launch.cwd
        && job.cmd == *cmd
        && job.timeout_ms == *timeout_ms
        && job.idle_timeout_ms == *idle_timeout_ms
        && job.validity == *validity
        && job.reason.as_deref() == Some(failed)
}

pub(crate) fn job_refusal(ledger: &Ledger, launch: &Launch) -> Result<Option<String>> {
    let Some(progress) = crate::launch_store::progress(ledger, &launch.id)? else {
        return Ok(None);
    };
    if !matches!(
        progress.preflight_refusal,
        Some(PreflightRefusal::Job { .. })
    ) {
        return Ok(None);
    }
    if progress.request != *launch {
        return Err(crate::unit_transport::conflict(
            "job refusal request changed",
        ));
    }
    Ok(progress.preflight_failure()?.map(str::to_owned))
}

/// The request lock owns terminal evidence and release acceptance.
fn ordinary_evidence_locked(ledger: &Ledger, id: &str) -> Result<OrdinaryEvidence> {
    ordinary_evidence_from(RetentionEvidence::live(ledger), id)
}

fn matching_done_mark<'a>(
    progress: &Progress,
    id: &str,
    marks: impl IntoIterator<Item = &'a crate::done::Mark>,
) -> Option<&'a crate::done::Mark> {
    if progress.request.id != id || !progress.confirmed || !progress.attempted {
        return None;
    }
    marks.into_iter().find(|mark| {
        mark.item.as_deref() == Some(id)
            && progress.pane.as_ref() == Some(&mark.pane)
            && mark.closed_ms.is_some()
            && mark.sealed.is_some()
            && mark.native_done
            && mark.reply.is_some()
    })
}

fn backfill_progress(progress: &mut Progress, mark: &crate::done::Mark) {
    progress.closed_ms = mark.closed_ms;
    progress.finished_ms = progress.finished_ms.or(mark.closed_ms);
}

/// Ordinary evidence can still hydrate a saved close before validating it.
fn ordinary_progress_with_closure(
    evidence: RetentionEvidence<'_>,
    id: &str,
    mut progress: Progress,
) -> Result<Progress> {
    if progress.closed_ms.is_some()
        || progress.request.unit.is_some()
        || !matches!(progress.request.action, Action::Agent { .. })
    {
        return Ok(progress);
    }
    let marks;
    let rows = if let Some(snapshot) = evidence.snapshot {
        snapshot
            .done
            .as_ref()
            .map_err(work::retained_error)?
            .as_slice()
    } else {
        marks = crate::done::list(evidence.ledger)?;
        &marks
    };
    let Some(mark) = matching_done_mark(&progress, id, rows) else {
        return Ok(progress);
    };
    let Some(snapshot) = evidence.snapshot else {
        backfill_progress(&mut progress, mark);
        crate::launch_store::put_progress(evidence.ledger, id, &progress)?;
        return Ok(progress);
    };
    // Recheck progress under the launch lock, inside the one backfill transaction.
    evidence.ledger.child("launches").with_lock(id, || {
        let mut written = None;
        crate::launch_store::update_progress(evidence.ledger, id, |current| {
            let fill = current.closed_ms.is_none()
                && current.request.unit.is_none()
                && matches!(current.request.action, Action::Agent { .. })
                && matching_done_mark(current, id, [mark]).is_some();
            if fill {
                crate::jobs::validate_id(id)?;
                backfill_progress(current, mark);
            }
            written = Some(current.clone());
            Ok(fill)
        })?;
        let progress = written
            .ok_or_else(|| crate::unit_transport::conflict("ordinary launch progress missing"))?;
        snapshot
            .backfilled
            .borrow_mut()
            .insert(id.to_owned(), progress.finished_ms);
        Ok(progress)
    })
}

fn ordinary_evidence_from(evidence: RetentionEvidence<'_>, id: &str) -> Result<OrdinaryEvidence> {
    if let Some(progress) = evidence.progress(id)? {
        let mut progress = progress.into_owned();
        if matches!(
            progress.preflight_refusal,
            Some(PreflightRefusal::Job { .. })
        ) {
            let failed = progress
                .preflight_failure()?
                .ok_or_else(|| crate::unit_transport::conflict("job refusal evidence missing"))?
                .to_owned();
            let finished_ms = evidence
                .progress_completion(id, &progress)?
                .ok_or_else(|| crate::unit_transport::conflict("job refusal completion missing"))?;
            if evidence
                .job(id)?
                .is_some_and(|job| !refused_intent_matches(&job, &progress.request, &failed))
                || evidence.receipt(id)?.is_some()
            {
                return Err(crate::unit_transport::conflict(
                    "job refusal has execution evidence",
                ));
            }
            return Ok(OrdinaryEvidence {
                launch: progress.request,
                terminal_evidence: OrdinaryTerminal::Refused {
                    failed,
                    finished_ms,
                },
            });
        }
        progress = ordinary_progress_with_closure(evidence, id, progress)?;
        if progress.request.unit.is_some() || evidence.progress_completion(id, &progress)?.is_none()
        {
            return Err(crate::unit_transport::conflict(
                "ordinary execution is not terminal",
            ));
        }
        let closed_ms = progress
            .closed_ms
            .ok_or_else(|| crate::unit_transport::conflict("ordinary agent closure missing"))?;
        return Ok(OrdinaryEvidence {
            launch: progress.request,
            terminal_evidence: OrdinaryTerminal::Agent {
                pane: progress
                    .pane
                    .ok_or_else(|| crate::unit_transport::conflict("ordinary pane missing"))?,
                terminal: progress
                    .terminal
                    .ok_or_else(|| crate::unit_transport::conflict("ordinary terminal missing"))?,
                closed_ms,
            },
        });
    }
    let receipt = evidence
        .receipt(id)?
        .ok_or_else(|| crate::unit_transport::conflict("ordinary launch receipt missing"))?;
    let launch = Launch::deserialize(&receipt["launch"])?;
    let mut job = match evidence.job(id)? {
        Some(job) => job.into_owned(),
        None => crate::jobs::Job::deserialize(&receipt["terminal_job"])?,
    };
    if !crate::jobs::terminal(&job) || job.id != id || receipt["pane"] != job.pane {
        return Err(crate::unit_transport::conflict(
            "ordinary job terminal proof missing",
        ));
    }
    // Output expiry is not an execution transition. It must not change release identity.
    job.output_expired = false;
    Ok(OrdinaryEvidence {
        launch,
        terminal_evidence: OrdinaryTerminal::Job { job: Box::new(job) },
    })
}

/// The origin's saved launch lets this host first record a job receipt that its stopped
/// dispatch did not save, see `work::recover_job_receipt`, or the end of an agent that left
/// no done mark, see `recover_agent_closure`.
pub fn ordinary_evidence(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    id: &str,
    launch: Option<&Launch>,
) -> Result<OrdinaryEvidence> {
    crate::jobs::validate_id(id)?;
    if let Some(launch) = launch {
        if launch.id != id {
            return Err(crate::unit_transport::conflict(
                "execution evidence request changed",
            ));
        }
        work::recover_job_receipt(ledger, launch)?;
        recover_agent_closure(ledger, shell, launch)?;
    }
    ledger
        .child("launches")
        .with_lock(id, || ordinary_evidence_locked(ledger, id))
}

/// An agent that ended without a done mark leaves no closure on this host. Its origin has no
/// item for it when the dispatch saved no result, and a closed item there is not this host's
/// record. This host's own pane list stands in: when no pane shows the agent's terminal, the
/// agent has ended, and the host records that closure. A done mark with the agent's reply
/// supplies the closure instead.
fn recover_agent_closure(
    ledger: &Ledger,
    shell: &dyn crate::shell::Shell,
    launch: &Launch,
) -> Result<()> {
    if !matches!(launch.action, Action::Agent { .. }) || launch.unit.is_some() {
        return Ok(());
    }
    let open = |progress: &Progress| {
        progress.request == *launch
            && progress.attempted
            && progress.confirmed
            && progress.closed_ms.is_none()
    };
    let Some(progress) = crate::launch_store::progress(ledger, &launch.id)?.filter(open) else {
        return Ok(());
    };
    let (Some(pane), Some(terminal)) = (&progress.pane, &progress.terminal) else {
        return Ok(());
    };
    if matching_done_mark(&progress, &launch.id, &crate::done::list(ledger)?).is_some() {
        return Ok(());
    }
    let (panes, terminals) = crate::cleanup::pane_snapshot(shell)?;
    // A pane with the agent's pane ID and no reported terminal may still be the agent.
    if terminals.values().any(|live| live == terminal)
        || panes
            .iter()
            .any(|live| live.pane_id == *pane && !terminals.contains_key(pane))
    {
        return Ok(());
    }
    let closed = crate::ledger::now_ms();
    ledger.child("launches").with_lock(&launch.id, || {
        crate::launch_store::update_progress(ledger, &launch.id, |progress| {
            if !open(progress) {
                return Ok(false);
            }
            progress.closed_ms = Some(closed);
            progress.finished_ms = progress.finished_ms.or(Some(closed));
            Ok(true)
        })
    })
}

pub fn release_ordinary(
    ledger: &Ledger,
    certificate: &OrdinaryRelease,
) -> Result<OrdinaryReleaseAck> {
    certificate.validate()?;
    let id = &certificate.launch.id;
    let launches = ledger.child("launches");
    let ack = launches.with_lock(id, || {
        let file = id.to_owned();
        if let Some(saved) = crate::launch_store::release(ledger, &file)? {
            return if saved.certificate == *certificate {
                Ok(saved)
            } else {
                Err(crate::unit_transport::conflict(
                    "ordinary reference release changed",
                ))
            };
        }
        let evidence = ordinary_evidence_locked(ledger, id)?;
        if evidence.launch != certificate.launch
            || evidence.terminal_evidence != certificate.terminal_evidence
        {
            return Err(crate::unit_transport::conflict(
                "ordinary release does not match host evidence",
            ));
        }
        let ack = OrdinaryReleaseAck {
            certificate: certificate.clone(),
            accepted_ms: crate::jobs::advance_clock(ledger, crate::ledger::now_ms())?,
        };
        crate::launch_store::put_release(ledger, &file, &ack)?;
        Ok(ack)
    })?;
    crate::job_store::release_reservation(ledger, id)?;
    Ok(ack)
}

fn ordinary_certificate(
    launch: &Launch,
    terminal_evidence: OrdinaryTerminal,
    custody_revision: u64,
) -> Result<OrdinaryRelease> {
    let certificate = OrdinaryRelease {
        version: 2,
        origin_host: crate::inbox::hostname(),
        execution: crate::unit_transport::ExecutionRef {
            executor: "dogsled".into(),
            owner_id: launch.owner.clone(),
            request_id: launch.id.clone(),
        },
        launch: launch.clone(),
        binding: OrdinaryBinding::None,
        terminal_evidence,
        custody_revision,
        released_references: [
            ReleasedReference::Execution,
            ReleasedReference::Recovery,
            ReleasedReference::Custody,
        ]
        .into_iter()
        .collect(),
    };
    certificate.validate()?;
    Ok(certificate)
}

/// One serve-owned schedule shared by admission and retention. Restarting allows a retry.
#[derive(Default)]
pub(crate) struct ReleaseRetries {
    failures: std::sync::Mutex<std::collections::BTreeMap<String, ReleaseFailure>>,
    /// Unstarted releases of the validities that hosts which never ran a request still hold,
    /// by host and request.
    strays: std::sync::Mutex<std::collections::BTreeMap<String, ReleaseFailure>>,
}

#[derive(Default)]
struct ReleaseFailure {
    backoff: crate::backoff::Backoff,
    logged_error: String,
}

enum ReleaseCandidate<'a> {
    /// A job launch without a result or an item: its host's refusal, its host's terminal
    /// record, or its host's no-start proof settles it.
    RefusedJob(&'a Launch),
    /// An agent launch without a result or an item: its host's terminal record of the agent,
    /// or its host's no-start proof, settles it.
    LostAgent(&'a Launch),
    OwnedItem(&'a crate::items::Item, &'a work::Attempt),
    UnconfirmedUnit(&'a work::Attempt),
}

impl ReleaseRetries {
    fn release(
        &self,
        fleet: &crate::hosts::Fleet,
        now: u64,
        mut log: impl FnMut(String),
    ) -> Result<()> {
        // Keep selection and attempts under one lock: the two lanes cannot both retry
        // a ready launch, or prune a failure using an older admission snapshot.
        let mut failures = self
            .failures
            .lock()
            .map_err(|_| Error::Invalid("ordinary release retries lock poisoned".into()))?;
        let attempts = crate::admissions::releasable(fleet.ledger)?;
        // Only the items of ordinary launches can be candidates; the others are not read.
        let items = crate::store::read(fleet.ledger, |tx| {
            let mut items = std::collections::BTreeMap::new();
            for attempt in attempts.iter().filter(|attempt| attempt.unit.is_none()) {
                if let Some(launch) = &attempt.launch
                    && let Some(item) = crate::tables::item(tx, &launch.id)?
                {
                    items.insert(launch.id.clone(), item);
                }
            }
            Ok(items)
        })?;
        let mut candidates: std::collections::BTreeMap<_, _> = attempts
            .iter()
            .filter_map(|attempt| {
                let launch = attempt.launch.as_ref()?;
                if attempt.unit.is_some() {
                    return None;
                }
                let id = launch.id.clone();
                match items.get(&id) {
                    Some(item) if ordinary_item_ready(item) => {
                        Some((id, ReleaseCandidate::OwnedItem(item, attempt)))
                    }
                    // A launch completed by its host's no-start proof has nothing to release.
                    None if attempt.result.is_some()
                        || (attempt.finished_ms.is_some()
                            && attempt.ordinary_release.is_none()) =>
                    {
                        None
                    }
                    None => match launch.action {
                        Action::Job { .. } => Some((id, ReleaseCandidate::RefusedJob(launch))),
                        Action::Agent { .. } => Some((id, ReleaseCandidate::LostAgent(launch))),
                        Action::Place => None,
                    },
                    Some(_) => None,
                }
            })
            .collect();
        for attempt in crate::unit_request::unconfirmed_units(fleet.ledger, &attempts)? {
            if let Some(launch) = &attempt.launch {
                candidates.insert(
                    launch.id.clone(),
                    ReleaseCandidate::UnconfirmedUnit(attempt),
                );
            }
        }
        failures.retain(|id, _| candidates.contains_key(id));
        for (id, candidate) in candidates {
            if failures
                .get(&id)
                .is_some_and(|failure| !failure.backoff.ready(now))
            {
                continue;
            }
            if in_flight(fleet, &id, &candidate)? {
                continue;
            }
            let (operation, result) = match candidate {
                ReleaseCandidate::RefusedJob(launch) => {
                    ("job refusal", release_refused_job(fleet, launch))
                }
                ReleaseCandidate::LostAgent(launch) => {
                    ("lost agent launch", release_lost_agent(fleet, launch))
                }
                ReleaseCandidate::OwnedItem(item, attempt) => (
                    "ordinary reference release",
                    release_owned_item(fleet, item, attempt),
                ),
                ReleaseCandidate::UnconfirmedUnit(attempt) => (
                    "unit no-start confirmation",
                    crate::unit_request::confirm_unstarted(fleet, attempt),
                ),
            };
            match result {
                Ok(()) => {
                    if failures.remove(&id).is_some() {
                        log(format!("dogsled {operation} {id}: recovered"));
                    }
                }
                Err(error) => {
                    let text = error.to_string();
                    let changed = failures
                        .get(&id)
                        .is_none_or(|failure| failure.logged_error != text);
                    let failure = failures.entry(id.clone()).or_default();
                    failure.backoff.fail(now, &id);
                    if changed {
                        log(format!("dogsled {operation} {id}: {text}"));
                        failure.logged_error = text;
                    }
                }
            }
        }
        Ok(())
    }
}

impl ReleaseRetries {
    /// Release each stray validity that a host reports, at most once per backoff step.
    pub(crate) fn release_strays(
        &self,
        fleet: &crate::hosts::ActionFleet,
        now: u64,
        mut log: impl FnMut(String),
    ) -> Result<()> {
        let mut failures = self
            .strays
            .lock()
            .map_err(|_| Error::Invalid("stray validity retries lock poisoned".into()))?;
        let strays = crate::work::stray_validities(fleet)?;
        let keys: std::collections::BTreeSet<String> = strays
            .iter()
            .map(|(host, id)| format!("{}/{id}", host.id))
            .collect();
        failures.retain(|key, _| keys.contains(key));
        for (host, id) in strays {
            let key = format!("{}/{id}", host.id);
            if failures
                .get(&key)
                .is_some_and(|failure| !failure.backoff.ready(now))
            {
                continue;
            }
            match crate::work::release_stray_validity(fleet, &host, &id) {
                Ok(()) => {
                    if failures.remove(&key).is_some() {
                        log(format!(
                            "dogsled stray validity {id} on {}: recovered",
                            host.label
                        ));
                    }
                }
                Err(error) => {
                    let text = error.to_string();
                    let changed = failures
                        .get(&key)
                        .is_none_or(|failure| failure.logged_error != text);
                    let failure = failures.entry(key.clone()).or_default();
                    failure.backoff.fail(now, &key);
                    if changed {
                        log(format!(
                            "dogsled stray validity {id} on {}: {text}",
                            host.label
                        ));
                        failure.logged_error = text;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Capture intent and result at the origin before the RPC. Retry the identical
/// certificate after a lost reply; no custody/items lock crosses transport.
pub(crate) fn release_owned(
    fleet: &crate::hosts::Fleet,
    retries: &ReleaseRetries,
    now: u64,
) -> Result<()> {
    crate::work::settle_failed_dispatches(fleet.ledger)?;
    crate::work::release_unstarted_requests(fleet)?;
    refresh_job_ends(fleet.ledger, now)?;
    retries.release(fleet, now, |line| eprintln!("{line}"))
}

fn refresh_job_ends(ledger: &Ledger, now: u64) -> Result<()> {
    use crate::items::{job_needs_completion, jobs_finished};

    let items = crate::items::list(ledger)?;
    let hosts: std::collections::BTreeSet<_> = items
        .iter()
        .filter(|item| job_needs_completion(item))
        .map(|item| item.host.as_str())
        .collect();
    let mut jobs = Vec::new();
    for host in hosts {
        if host == crate::hosts::LOCAL {
            jobs.extend(
                crate::jobs::list(ledger)?
                    .into_iter()
                    .filter(|job| job.host == host),
            );
        } else if let Some(peer) = crate::host_store::peer(ledger, host)?
            && crate::observation::peers::cached_fresh(&peer, now)
            && let Some(snapshot) = peer.snapshot
        {
            jobs.extend(snapshot.jobs.into_iter().filter(|job| job.host == host));
        }
    }
    jobs_finished(ledger, &jobs)
}

/// A dispatch holds the admission lock until it saves its result or fails. A launch with no
/// item and no result whose lock is held is still in flight, not refused or lost.
fn in_flight(
    fleet: &crate::hosts::Fleet,
    id: &str,
    candidate: &ReleaseCandidate<'_>,
) -> Result<bool> {
    Ok(matches!(
        candidate,
        ReleaseCandidate::RefusedJob(_) | ReleaseCandidate::LostAgent(_)
    ) && fleet.ledger.child("admissions").try_lock(id)?.is_none())
}

/// The execution host's own terminal record proves that an agent ended, as it does for a
/// lost agent. An agent closed without its done reply, or whose close saved its work as a
/// pinned recovery, has ended all the same. The pinned Git recovery ref is not one of the
/// released references, so it stays. The branch must have nothing left to land: it landed,
/// was dropped, or is gone locally and on origin. A gone branch record retires only after
/// this release, so the release cannot wait for that retirement.
fn ordinary_item_ready(item: &crate::items::Item) -> bool {
    item.closed_ms.is_some()
        && item.resource_closed_ms.is_none()
        && (item.dropped_ms.is_some() || item.branch.as_ref().is_none_or(|branch| !branch.open()))
        && (item.kind != "job" || item.job_ended_ms.is_some())
}

fn release_owned_item(
    fleet: &crate::hosts::Fleet,
    item: &crate::items::Item,
    attempt: &work::Attempt,
) -> Result<()> {
    let Some(launch) = &attempt.launch else {
        return Ok(());
    };
    if launch.host != item.host {
        return Err(crate::unit_transport::conflict("origin item host changed"));
    }
    let verify_terminal = |terminal: &OrdinaryTerminal| {
        if item.kind == "job"
            && !matches!(terminal, OrdinaryTerminal::Job { job }
                if crate::items::job_matches(item, job)
                    && crate::jobs::terminal(job)
                    && job.ended_ms == item.job_ended_ms)
        {
            return Err(crate::unit_transport::conflict(
                "origin job terminal evidence changed",
            ));
        }
        Ok(())
    };
    let intent = if let Some(intent) = &attempt.ordinary_release {
        if &intent.certificate.launch != launch {
            return Err(crate::unit_transport::conflict("origin launch changed"));
        }
        verify_terminal(&intent.certificate.terminal_evidence)?;
        (**intent).clone()
    } else {
        let host = crate::hosts::command_host(fleet, &item.host)?;
        // The saved launch lets the host record the end of an agent that left no done mark.
        // A job item already has its host's receipt, so its evidence stays as recorded.
        let saved = (item.kind != "job").then_some(launch);
        let evidence = fleet.ordinary_evidence(&host, &item.id, saved)?;
        if &evidence.launch != launch {
            return Err(crate::unit_transport::conflict(
                "origin execution evidence changed",
            ));
        }
        verify_terminal(&evidence.terminal_evidence)?;
        let retained = if item.kind == "job" {
            crate::watchdog::item_tail(fleet, item, &host)?
        } else {
            item.reply
                .as_ref()
                .map_or(String::new(), |reply| reply.text.clone())
        };
        save_ordinary_intent(fleet.ledger, launch, evidence.terminal_evidence, retained)?
    };
    acknowledge_ordinary_release(fleet, &intent, item.closed_ms)
}

fn save_ordinary_intent(
    ledger: &Ledger,
    launch: &Launch,
    terminal: OrdinaryTerminal,
    result: String,
) -> Result<OrdinaryReleaseIntent> {
    crate::admissions::lock(ledger, &launch.id, || {
        save_ordinary_intent_locked(ledger, launch, terminal, result)
    })
}

/// The caller holds the admission lock.
fn save_ordinary_intent_locked(
    ledger: &Ledger,
    launch: &Launch,
    terminal: OrdinaryTerminal,
    result: String,
) -> Result<OrdinaryReleaseIntent> {
    crate::custody::locked(ledger, &launch.id, |custody| {
        let mut attempt = crate::admissions::get(ledger, &launch.id)?
            .ok_or_else(|| crate::unit_transport::conflict("origin admission disappeared"))?;
        if attempt.launch.as_ref() != Some(launch) {
            return Err(crate::unit_transport::conflict("origin launch changed"));
        }
        if let Some(saved) = attempt.ordinary_release {
            return Ok(*saved);
        }
        let certificate = ordinary_certificate(
            launch,
            terminal,
            custody.map_or(0, |custody| custody.revision),
        )?;
        let intent = OrdinaryReleaseIntent {
            certificate,
            acknowledgement: None,
            result,
        };
        attempt.ordinary_release = Some(Box::new(intent.clone()));
        crate::admissions::put(ledger, &launch.id, &attempt)?;
        Ok(intent)
    })
}

fn release_refused_job(fleet: &crate::hosts::Fleet, launch: &Launch) -> Result<()> {
    let attempt = crate::admissions::get(fleet.ledger, &launch.id)?
        .ok_or_else(|| crate::unit_transport::conflict("origin admission disappeared"))?;
    let intent = if let Some(intent) = attempt.ordinary_release {
        *intent
    } else {
        let evidence = match fleet.ordinary_evidence(
            &crate::hosts::command_host(fleet, &launch.host)?,
            &launch.id,
            Some(launch),
        ) {
            Ok(evidence) => evidence,
            // A host without execution evidence may still prove that the launch never
            // started, as when a failed dispatch left a claim that its owner then stopped.
            Err(error) => {
                return confirm_lost_launch(fleet, launch)?
                    .then_some(())
                    .ok_or(error);
            }
        };
        if evidence.launch != *launch {
            return Err(crate::unit_transport::conflict(
                "origin execution evidence changed",
            ));
        }
        let OrdinaryTerminal::Refused { ref failed, .. } = evidence.terminal_evidence else {
            return release_lost(fleet, launch, evidence.terminal_evidence);
        };
        let result = failed.clone();
        save_ordinary_intent(fleet.ledger, launch, evidence.terminal_evidence, result)?
    };
    acknowledge_ordinary_release(fleet, &intent, None)
}

/// An agent launch whose dispatch ended without a result, as when the host started the
/// agent and the reply was lost. With the origin's saved launch, its host's terminal record
/// of the agent settles it. Without execution evidence, only its host's no-start proof does.
fn release_lost_agent(fleet: &crate::hosts::Fleet, launch: &Launch) -> Result<()> {
    let host = crate::hosts::command_host(fleet, &launch.host)?;
    let evidence = match fleet.ordinary_evidence(&host, &launch.id, Some(launch)) {
        Ok(evidence) => evidence,
        Err(error) => {
            return confirm_lost_launch(fleet, launch)?
                .then_some(())
                .ok_or(error);
        }
    };
    if evidence.launch != *launch {
        return Err(crate::unit_transport::conflict(
            "origin execution evidence changed",
        ));
    }
    release_lost(fleet, launch, evidence.terminal_evidence)
}

/// A launch that its host dispatched while its origin saved no result, as when the dispatcher
/// stopped after the host saved its receipt. No item exists to release it. Once nothing at
/// the origin resumes it, the host's terminal record completes the admission through the
/// reference release of an owned launch. A job's newest output is its result. An agent's
/// reply would reach its owner through the item that the lost dispatch never recorded.
fn release_lost(
    fleet: &crate::hosts::Fleet,
    launch: &Launch,
    terminal: OrdinaryTerminal,
) -> Result<()> {
    let id = &launch.id;
    let intent = {
        // A dispatch holds the admission lock until it saves its result or fails.
        let Some(_admission) = fleet.ledger.child("admissions").try_lock(id)? else {
            return Ok(());
        };
        if lost_attempt(fleet.ledger, launch)?.is_none() {
            return Ok(());
        }
        let retained = if matches!(terminal, OrdinaryTerminal::Job { .. }) {
            let host = crate::hosts::command_host(fleet, &launch.host)?;
            crate::watchdog::job_tail_on(fleet, &host, id)?
        } else {
            String::new()
        };
        save_ordinary_intent_locked(fleet.ledger, launch, terminal, retained)?
    };
    acknowledge_ordinary_release(fleet, &intent, None)
}

/// The origin attempt of a launch whose dispatch ended without a result, read under its
/// admission lock. Nothing at the origin resumes it: no dispatch holds the admission, and
/// its ticket ended or it had none.
fn lost_attempt(ledger: &Ledger, launch: &Launch) -> Result<Option<work::Attempt>> {
    let id = &launch.id;
    let Some(attempt) = crate::admissions::get(ledger, id)? else {
        return Ok(None);
    };
    if attempt.launch.as_ref() != Some(launch)
        || attempt.result.is_some()
        || attempt.finished_ms.is_some()
        || attempt.ordinary_release.is_some()
        || attempt.unit.is_some()
        || attempt.placement.is_some()
    {
        return Ok(None);
    }
    // Admission resumes a saved launch while its ticket is pending or admitting.
    let ticket = crate::store::read(ledger, |tx| crate::tables::ticket_by_request(tx, id))?;
    if ticket.is_some_and(|ticket| !matches!(ticket.state.as_str(), "failed" | "cancelled")) {
        return Ok(None);
    }
    Ok(Some(attempt))
}

/// An ordinary launch whose dispatch ended without a result. No dispatch holds its admission,
/// and its ticket ended or it had none, so nothing at the origin resumes it. Its host
/// confirms that nothing started there and prohibits every future dispatch. The origin then
/// saves that no-start completion as the admission's own. Returns whether it settled.
fn confirm_lost_launch(fleet: &crate::hosts::Fleet, launch: &Launch) -> Result<bool> {
    let id = &launch.id;
    // A dispatch holds the admission lock until it saves its result or fails.
    let Some(_admission) = fleet.ledger.child("admissions").try_lock(id)? else {
        return Ok(false);
    };
    let Some(mut attempt) = lost_attempt(fleet.ledger, launch)? else {
        return Ok(false);
    };
    let proof = crate::jobs::UnstartedRelease {
        id: id.clone(),
        validity: crate::jobs::request_validity(fleet.ledger, id)?.ok_or_else(|| {
            crate::unit_transport::conflict("lost launch has no request validity")
        })?,
        owner: launch.owner.clone(),
        owner_host: launch
            .owner_host
            .clone()
            .ok_or_else(|| crate::unit_transport::conflict("lost launch has no origin host"))?,
    };
    let host = crate::hosts::request_host(fleet, id, &launch.host)?;
    if fleet.confirm_unstarted(&host, &proof)?.request != proof {
        return Err(crate::unit_transport::conflict(
            "unstarted confirmation changed",
        ));
    }
    // A local host already saved its completion in this ledger.
    if crate::job_store::unstarted_finished(fleet.ledger, id)?.is_none() {
        let mut finished = None;
        crate::jobs::finish_once(fleet.ledger, &mut finished, Some(proof.validity.created_ms))?;
        let finished = finished
            .ok_or_else(|| crate::unit_transport::conflict("unstarted completion missing"))?;
        crate::job_store::finish_unstarted(fleet.ledger, id, finished)?;
    }
    attempt.finished_ms = crate::job_store::unstarted_finished(fleet.ledger, id)?;
    if attempt.finished_ms.is_none() {
        return Err(crate::unit_transport::conflict(
            "unstarted completion missing",
        ));
    }
    crate::admissions::put(fleet.ledger, id, &attempt)?;
    Ok(true)
}

fn acknowledge_ordinary_release(
    fleet: &crate::hosts::Fleet,
    intent: &OrdinaryReleaseIntent,
    finished: Option<u64>,
) -> Result<()> {
    let id = &intent.certificate.launch.id;
    if intent.acknowledgement.is_some()
        && crate::admissions::get(fleet.ledger, id)?
            .is_some_and(|attempt| attempt.finished_ms.is_some())
    {
        return Ok(());
    }
    let acknowledgement = if let Some(ack) = &intent.acknowledgement {
        ack.clone()
    } else {
        let host = crate::hosts::command_host(fleet, &intent.certificate.launch.host)?;
        fleet.release_ordinary(&host, &intent.certificate)?
    };
    crate::admissions::lock(fleet.ledger, id, || {
        let mut attempt = crate::admissions::get(fleet.ledger, id)?
            .ok_or_else(|| crate::unit_transport::conflict("origin admission disappeared"))?;
        let saved = attempt
            .ordinary_release
            .as_mut()
            .ok_or_else(|| crate::unit_transport::conflict("origin release intent disappeared"))?;
        if saved.certificate != intent.certificate
            || acknowledgement.certificate != intent.certificate
        {
            return Err(crate::unit_transport::conflict(
                "ordinary release acknowledgement changed",
            ));
        }
        saved.acknowledgement = Some(acknowledgement);
        let earlier = attempt.finished_ms.or(finished);
        attempt.finished_ms = match &intent.certificate.terminal_evidence {
            // Legacy jobs may already have copied a pane-based closure to the admission.
            OrdinaryTerminal::Job { job } => job.ended_ms,
            OrdinaryTerminal::Refused { finished_ms, .. } => earlier.or(Some(*finished_ms)),
            OrdinaryTerminal::Agent { closed_ms, .. } => earlier.or(Some(*closed_ms)),
        };
        crate::admissions::put(fleet.ledger, id, &attempt)
    })
}

/// Retained launch identity remains an ownership fence until explicit release.
pub(crate) fn retained_execution(ledger: &Ledger, id: &str) -> Result<bool> {
    let Some(progress) = crate::launch_store::progress(ledger, id)? else {
        return Ok(false);
    };
    Ok(
        (progress.origin_release.is_none() && crate::launch_store::release(ledger, id)?.is_none())
            || retention_completion(ledger, id)?.is_none(),
    )
}

pub(crate) struct RetentionSnapshot {
    pub launch: crate::launch_store::SettlementRows,
    pub jobs: work::SettlementRows<crate::jobs::Job>,
    pub done: Result<Vec<crate::done::Mark>>,
    pub clock: work::SettlementClock,
    pub backfilled: std::cell::RefCell<std::collections::BTreeMap<String, Option<u64>>>,
}

#[derive(Clone, Copy)]
pub(crate) struct RetentionEvidence<'a> {
    ledger: &'a Ledger,
    snapshot: Option<&'a RetentionSnapshot>,
}

impl<'a> RetentionEvidence<'a> {
    fn live(ledger: &'a Ledger) -> Self {
        Self {
            ledger,
            snapshot: None,
        }
    }

    pub(crate) fn captured(ledger: &'a Ledger, snapshot: &'a RetentionSnapshot) -> Self {
        Self {
            ledger,
            snapshot: Some(snapshot),
        }
    }

    // A captured row is lent from the snapshot; a live read is owned.
    fn progress(self, id: &str) -> Result<Option<Cow<'a, Progress>>> {
        self.snapshot.map_or_else(
            || Ok(crate::launch_store::progress(self.ledger, id)?.map(Cow::Owned)),
            |rows| Ok(work::retained_row(&rows.launch.progress, id)?.map(Cow::Borrowed)),
        )
    }

    fn receipt(self, id: &str) -> Result<Option<Cow<'a, Value>>> {
        self.snapshot.map_or_else(
            || Ok(crate::launch_store::receipt(self.ledger, id)?.map(Cow::Owned)),
            |rows| Ok(work::retained_row(&rows.launch.receipts, id)?.map(Cow::Borrowed)),
        )
    }

    pub(crate) fn ordinary(self, id: &str) -> Result<Option<Cow<'a, OrdinaryReleaseAck>>> {
        self.snapshot.map_or_else(
            || Ok(crate::launch_store::release(self.ledger, id)?.map(Cow::Owned)),
            |rows| Ok(work::retained_row(&rows.launch.ordinary, id)?.map(Cow::Borrowed)),
        )
    }

    pub(crate) fn seeded(self, id: &str) -> Result<Option<Cow<'a, ReferenceReleaseAck>>> {
        self.snapshot.map_or_else(
            || Ok(crate::launch_store::reference_release(self.ledger, id)?.map(Cow::Owned)),
            |rows| Ok(work::retained_row(&rows.launch.seeded, id)?.map(Cow::Borrowed)),
        )
    }

    fn job(self, id: &str) -> Result<Option<Cow<'a, crate::jobs::Job>>> {
        self.snapshot.map_or_else(
            || Ok(crate::jobs::record(self.ledger, id)?.map(Cow::Owned)),
            |rows| {
                crate::jobs::validate_id(id)?;
                Ok(work::retained_row(&rows.jobs, id)?.map(Cow::Borrowed))
            },
        )
    }

    fn progress_completion(self, id: &str, progress: &Progress) -> Result<Option<u64>> {
        if self.snapshot.is_some() {
            crate::jobs::validate_id(id)?;
            progress_completion_from(self, id, progress)
        } else {
            retention_completion(self.ledger, id)
        }
    }

    fn refused(self, request: &Launch) -> Result<bool> {
        if self.snapshot.is_some() {
            let receipt = self
                .receipt(&request.id)?
                .map(|receipt| Receipt::deserialize(&*receipt))
                .transpose()?;
            let progress = self.progress(&request.id)?;
            refused_with(request, receipt.as_ref(), progress.as_deref())
        } else {
            refused_before_start(self.ledger, request)
        }
    }

    pub(crate) fn completion(
        self,
        finished: Option<u64>,
        created: Option<u64>,
        terminal: bool,
    ) -> Result<Option<u64>> {
        if let Some(snapshot) = self.snapshot {
            work::completion_from_clock(&snapshot.clock, finished, created, terminal)
        } else {
            crate::jobs::completion_time(self.ledger, finished, created, terminal)
        }
    }
}

pub(crate) fn ordinary_released(source: RetentionEvidence<'_>, id: &str, now: u64) -> Result<bool> {
    let Some(release) = source.ordinary(id)? else {
        // A sealed native close can prove completion even while references remain held.
        if let Some(progress) = source.progress(id)? {
            ordinary_progress_with_closure(source, id, progress.into_owned())?;
        }
        return Ok(false);
    };
    release.certificate.validate()?;
    if release.certificate.launch.id != id {
        return Err(crate::unit_transport::conflict(
            "ordinary release identity changed",
        ));
    }
    Ok(ordinary_retention_completion_from(source, id, &release, now)?.is_some())
}

fn ordinary_retention_completion(
    ledger: &Ledger,
    id: &str,
    release: &OrdinaryReleaseAck,
    now: u64,
) -> Result<Option<u64>> {
    ordinary_retention_completion_from(RetentionEvidence::live(ledger), id, release, now)
}

fn ordinary_retention_completion_from(
    source: RetentionEvidence<'_>,
    id: &str,
    release: &OrdinaryReleaseAck,
    now: u64,
) -> Result<Option<u64>> {
    if release.accepted_ms > now {
        return Ok(None);
    }
    if source.receipt(id)?.is_some() || source.progress(id)?.is_some() {
        let evidence = ordinary_evidence_from(source, id)?;
        if evidence.launch != release.certificate.launch
            || evidence.terminal_evidence != release.certificate.terminal_evidence
        {
            return Err(crate::unit_transport::conflict(
                "ordinary retention evidence changed",
            ));
        }
    }
    let ended = match &release.certificate.terminal_evidence {
        OrdinaryTerminal::Job { job } => job.ended_ms,
        OrdinaryTerminal::Refused { finished_ms, .. } => Some(*finished_ms),
        OrdinaryTerminal::Agent { closed_ms, .. } => Some(*closed_ms),
    };
    source.completion(
        ended,
        release.certificate.launch.validity.map(|v| v.created_ms),
        true,
    )
}

/// The execution host need not wait for the origin to record its copy of the
/// acknowledgement. The host persisted it with the matching launch progress.
///
/// A host that never started the launch accepted the release with its unstarted fence, and
/// keeps no launch progress (`release_unstarted`). That release is no seeded completion: the
/// fence settles the request, as for any unstarted request.
pub(crate) fn seeded_release_completion(
    source: RetentionEvidence<'_>,
    id: &str,
    now: u64,
) -> Result<Option<work::Settlement>> {
    let release = source.seeded(id)?;
    let Some(progress) = source.progress(id)? else {
        return Ok(release
            .filter(|release| !release.certificate.refuses_launch())
            .map(|_| work::Settlement::Pending("missing seeded launch progress")));
    };
    if progress.request.unit.is_none() {
        return Ok(release.map(|_| work::Settlement::Pending("missing seeded launch progress")));
    }
    if let Some(release) = release
        && progress.origin_release.as_ref() != Some(&*release)
    {
        return Err(crate::unit_transport::conflict(
            "seeded release acknowledgement contradicts launch progress",
        ));
    }
    Ok(Some(
        match seeded_retention_completion_from(source, id, &progress, now)? {
            Ok(_) => work::Settlement::Settled,
            Err(reason) => work::Settlement::Pending(reason),
        },
    ))
}

fn seeded_retention_completion(
    ledger: &Ledger,
    id: &str,
    progress: &Progress,
    now: u64,
) -> Result<std::result::Result<u64, &'static str>> {
    seeded_retention_completion_from(RetentionEvidence::live(ledger), id, progress, now)
}

fn seeded_retention_completion_from(
    source: RetentionEvidence<'_>,
    id: &str,
    progress: &Progress,
    now: u64,
) -> Result<std::result::Result<u64, &'static str>> {
    let Some(release) = &progress.origin_release else {
        return Ok(Err(work::PROVIDER_RELEASE_MISSING));
    };
    release.certificate.validate()?;
    if release.certificate.launch != progress.request {
        return Err(crate::unit_transport::conflict(
            "seeded release does not match launch progress",
        ));
    }
    if release.accepted_ms > now {
        return Ok(Err("seeded release acknowledgement is in the future"));
    }
    let receipt = source.receipt(id)?;
    let failed = receipt
        .as_ref()
        .and_then(|receipt| receipt["failed"].as_str());
    if usize::from(progress.terminal_receipt.is_some())
        + usize::from(progress.stopped.is_some())
        + usize::from(failed.is_some())
        != 1
    {
        return Ok(Err("missing or contradictory seeded terminal evidence"));
    }
    let matches = match &release.certificate.terminal_evidence {
        crate::unit_reply::HostEvidence::Returned(receipt) => {
            progress.terminal_receipt.as_ref() == Some(receipt.as_ref())
        }
        crate::unit_reply::HostEvidence::Stopped(stopped) => {
            progress.stopped.as_ref() == Some(stopped.as_ref())
        }
        crate::unit_reply::HostEvidence::Refused(refusal) => {
            failed == Some(refusal.failed.as_str()) && source.refused(&progress.request)?
        }
    };
    if !matches {
        return Ok(Err("seeded release does not match terminal evidence"));
    }
    Ok(progress_completion_from(source, id, progress)?
        .ok_or("missing seeded execution completion time"))
}

/// The preparation gate is held outside this request lock, matching dispatch.
/// Payloads go first; durable seed and progress go last. Locks are never unlinked.
pub(crate) fn expire_request(ledger: &Ledger, id: &str, now: u64) -> Result<bool> {
    let launches = ledger.child("launches");
    ledger.with_lock("custody", || {
        ledger.with_lock("done", || {
            launches.with_lock(id, || {
                let progress = crate::launch_store::progress(ledger, id)?;
                let ordinary = crate::launch_store::release(ledger, id)?;
                let finished = if let Some(release) = &ordinary {
                    release.certificate.validate()?;
                    if progress.is_none() && crate::launch_store::receipt(ledger, id)?.is_none() {
                        if now.saturating_sub(release.accepted_ms) > crate::jobs::RECORD_KEEP_MS
                            && work::references_released(ledger, id)?
                        {
                            if !remove_files(ledger, id)? {
                                return Ok(false);
                            }
                            crate::launch_store::remove(
                                ledger,
                                crate::launch_store::Record::Release,
                                id,
                            )?;
                        }
                        return Ok(true);
                    }
                    ordinary_retention_completion(ledger, id, release, now)?
                } else if let Some(progress) = &progress {
                    seeded_retention_completion(ledger, id, progress, now)?.ok()
                } else {
                    if crate::launch_store::receipt(ledger, id)?.is_some() {
                        return Ok(false);
                    }
                    return remove_files(ledger, id);
                };
                if finished.is_none_or(|finished| {
                    now.saturating_sub(finished) <= crate::jobs::RECORD_KEEP_MS
                }) || !work::references_released(ledger, id)?
                {
                    return Ok(false);
                }
                if let Some(progress) = &progress {
                    let (panes, terminals) =
                        crate::cleanup::pane_snapshot(&crate::shell::System::default())?;
                    if let Some(pane) = &progress.pane
                        && panes.iter().any(|current| current.pane_id == *pane)
                        && (progress.terminal.is_none()
                            || terminals.get(pane) == progress.terminal.as_ref())
                    {
                        return Ok(false);
                    }
                }
                if let Some(item) = crate::store::read(ledger, |tx| crate::tables::item(tx, id))?
                    && !crate::items::retention_ready(ledger, &item, now)?
                {
                    return Ok(false);
                }
                if crate::done::names_item(ledger, id)? {
                    return Ok(false);
                }
                if !work::references_released(ledger, id)? {
                    return Ok(false);
                }
                remove_family(ledger, id)
            })
        })
    })
}

fn remove_family(ledger: &Ledger, id: &str) -> Result<bool> {
    let launches = ledger.child("launches");
    let sessions = launches.dir.join(format!("{id}.sessions"));
    let mut transcripts = Vec::new();
    match std::fs::symlink_metadata(&sessions) {
        Ok(metadata) => {
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Ok(false);
            }
            for entry in std::fs::read_dir(&sessions)? {
                let entry = entry?;
                if !entry.file_type()?.is_file()
                    || entry.path().extension().is_none_or(|ext| ext != "jsonl")
                {
                    return Ok(false);
                }
                transcripts.push(entry.path());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    let payloads = ["task.md", "contract.md", "unit.json"];
    for extension in payloads {
        match std::fs::symlink_metadata(launches.dir.join(format!("{id}.{extension}"))) {
            Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
                return Ok(false);
            }
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
    }
    if !remove_files(ledger, id)? {
        return Ok(false);
    }
    for transcript in transcripts {
        crate::jobs::remove(&transcript)?;
    }
    if sessions.is_dir() {
        std::fs::remove_dir(&sessions)?;
    }
    for extension in payloads {
        crate::jobs::remove(&launches.dir.join(format!("{id}.{extension}")))?;
    }
    crate::launch_store::remove_family(ledger, id)?;
    Ok(true)
}

/// Refuse the whole directory before removing anything if it contains unexpected entries.
pub(crate) fn remove_files(ledger: &Ledger, id: &str) -> Result<bool> {
    let files = crate::launch_files::path(ledger, id);
    match std::fs::symlink_metadata(&files) {
        Ok(metadata) if metadata.is_dir() => (),
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error.into()),
    }
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&files)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            return Ok(false);
        }
        entries.push(entry.path());
    }
    for entry in entries {
        crate::jobs::remove(&entry)?;
    }
    std::fs::remove_dir(&files)?;
    Ok(true)
}

/// Host-only families need no origin admission on this machine. Each launch keeps
/// its original request lock and uses the same deletion operation as admissions.
pub(crate) fn expire(ledger: &Ledger, now: u64) -> Result<()> {
    for id in crate::launch_store::ids(ledger)? {
        let result = crate::admissions::lock(ledger, &id, || {
            ledger.child("preparation-receipts").with_lock(&id, || {
                if !crate::prepare::retention_ready(ledger, &id, now)? {
                    return Ok(());
                }
                if expire_request(ledger, &id, now)? {
                    crate::prepare::expire_record(ledger, &id, now)?;
                    let file = id.clone();
                    if let Some(release) = crate::launch_store::reference_release(ledger, &file)? {
                        release.certificate.validate()?;
                        if now.saturating_sub(release.accepted_ms) > crate::jobs::RECORD_KEEP_MS
                            && crate::launch_store::progress(ledger, &id)?.is_none()
                            && work::references_released(ledger, &id)?
                        {
                            crate::launch_store::remove(
                                ledger,
                                crate::launch_store::Record::ReferenceRelease,
                                &id,
                            )?;
                        }
                    }
                }
                crate::custody::locked(ledger, &id, |custody| {
                    // Most launches never had a custody, so there is nothing to forget.
                    if custody.is_none() {
                        return Ok(());
                    }
                    crate::custody::forget_released(ledger, &id)
                })
            })
        });
        if let Err(error) = result {
            eprintln!("dogsled launch expiry: {id}: {error}");
        }
    }
    Ok(())
}

/// The versioned assertion made by the origin after its provider explicitly releases
/// this exact binding. Full immutable identities avoid interpreting delivery as release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceRelease {
    pub version: u32,
    pub origin_host: String,
    pub execution: crate::unit_transport::ExecutionRef,
    pub binding: crate::unit_transport::Binding,
    pub launch: Launch,
    pub terminal_evidence: crate::unit_reply::HostEvidence,
    pub custody_revision: u64,
    pub released_references: std::collections::BTreeSet<ReleasedReference>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleasedReference {
    Execution,
    Recovery,
    TaskBinding,
    Custody,
}

impl ReferenceRelease {
    /// The origin's own refusal of the certified launch is the whole terminal evidence.
    fn refuses_launch(&self) -> bool {
        matches!(
            &self.terminal_evidence,
            crate::unit_reply::HostEvidence::Refused(refusal) if refusal.launch == self.launch
        )
    }

    pub fn validate(&self) -> Result<()> {
        use ReleasedReference::{Custody, Execution, Recovery, TaskBinding};
        let seed = self
            .launch
            .unit
            .as_ref()
            .ok_or_else(|| crate::unit_transport::conflict("release has no launch seed"))?;
        crate::unit_transport::validate_seed(seed, &self.launch.id, &self.launch.owner)?;
        if self.version != 1
            || self.origin_host.is_empty()
            || self.launch.owner_host.as_deref() != Some(self.origin_host.as_str())
            || self.execution != seed.execution
            || self.binding != seed.binding
            || self.released_references
                != [Execution, Recovery, TaskBinding, Custody]
                    .into_iter()
                    .collect()
        {
            return Err(crate::unit_transport::conflict(
                "origin reference release identity mismatch",
            ));
        }
        let terminal_matches = match &self.terminal_evidence {
            crate::unit_reply::HostEvidence::Returned(receipt) => {
                receipt.ack.execution == self.execution
                    && receipt.ack.unit_ref == self.binding.contract
                    && receipt.ack.digest == self.binding.export_digest
                    && receipt.session_id == self.launch.id
                    && !receipt.ack.seal_entry_id.is_empty()
                    && !receipt.ack.session_leaf_id.is_empty()
                    && !receipt.reply_entry_id.is_empty()
            }
            crate::unit_reply::HostEvidence::Stopped(stopped) => {
                stopped.launch == self.launch && !stopped.reason.is_empty()
            }
            crate::unit_reply::HostEvidence::Refused(refusal) => {
                refusal.launch == self.launch && !refusal.failed.is_empty()
            }
        };
        if !terminal_matches {
            return Err(crate::unit_transport::conflict(
                "release terminal identity does not match execution",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceReleaseAck {
    pub certificate: ReferenceRelease,
    pub accepted_ms: u64,
}

/// Accept under the launch lock, before any dependent evidence can be removed. The
/// origin's task/settlement acknowledgement is deliberately not read here.
pub fn release_references(
    ledger: &Ledger,
    shell: &dyn Shell,
    certificate: &ReferenceRelease,
) -> Result<ReferenceReleaseAck> {
    certificate.validate()?;
    crate::jobs::validate_id(&certificate.execution.request_id)?;
    let launches = ledger.child("launches");
    launches.with_lock(&certificate.execution.request_id, || {
        let release_file = certificate.execution.request_id.clone();
        if let Some(saved) = crate::launch_store::reference_release(ledger, &release_file)? {
            return if saved.certificate == *certificate {
                Ok(saved)
            } else {
                Err(crate::unit_transport::conflict(
                    "origin reference release changed",
                ))
            };
        }
        let file = certificate.execution.request_id.clone();
        let Some(mut progress) = crate::launch_store::progress(ledger, &file)? else {
            return release_unstarted(ledger, certificate);
        };
        if progress.request != certificate.launch {
            return Err(crate::unit_transport::conflict(
                "release does not match retained launch",
            ));
        }
        if let Some(saved) = &progress.origin_release {
            if saved.certificate != *certificate {
                return Err(crate::unit_transport::conflict(
                    "origin reference release changed",
                ));
            }
            crate::launch_store::put_reference_release(ledger, &release_file, saved)?;
            return Ok(saved.clone());
        }
        let final_receipt: Option<Value> =
            crate::launch_store::receipt(ledger, &certificate.execution.request_id)?;
        let refused = final_receipt
            .as_ref()
            .is_some_and(|value| value.get("failed").is_some());
        if usize::from(progress.terminal_receipt.is_some())
            + usize::from(progress.stopped.is_some())
            + usize::from(refused)
            != 1
        {
            return Err(crate::unit_transport::conflict(
                "missing or contradictory terminal evidence",
            ));
        }
        let evidence = if let Some(receipt) = &progress.terminal_receipt {
            if !progress.attempted || progress.preflight_refusal.is_some() {
                return Err(crate::unit_transport::conflict(
                    "inconsistent returned launch",
                ));
            }
            crate::unit_reply::HostEvidence::Returned(Box::new(receipt.clone()))
        } else if let Some(stopped) = &progress.stopped {
            if !progress.attempted || !progress.confirmed || stopped.launch != progress.request {
                return Err(crate::unit_transport::conflict(
                    "inconsistent stopped launch",
                ));
            }
            crate::unit_reply::HostEvidence::Stopped(Box::new(stopped.clone()))
        } else {
            // A retained refusal answers without probing or creating a new terminal fact.
            unit_receipt_locked(ledger, shell, &certificate.execution)?
                .ok_or_else(|| crate::unit_transport::conflict("awaiting terminal evidence"))?
        };
        if evidence != certificate.terminal_evidence {
            return Err(crate::unit_transport::conflict(
                "release terminal evidence mismatch",
            ));
        }
        let acknowledgement = ReferenceReleaseAck {
            certificate: certificate.clone(),
            accepted_ms: crate::jobs::advance_clock(ledger, crate::ledger::now_ms())?,
        };
        progress.origin_release = Some(acknowledgement.clone());
        crate::launch_store::put_progress(ledger, &file, &progress)?;
        crate::launch_store::put_reference_release(ledger, &release_file, &acknowledgement)?;
        Ok(acknowledgement)
    })
}

/// A launch this host confirmed never started left no launch record to release. Its
/// unstarted fence prohibits every later dispatch of the request, so the origin's refusal
/// is the whole terminal evidence here. The fence must belong to the certified launch.
fn release_unstarted(
    ledger: &Ledger,
    certificate: &ReferenceRelease,
) -> Result<ReferenceReleaseAck> {
    let id = &certificate.execution.request_id;
    if !certificate.refuses_launch() || crate::job_store::unstarted_finished(ledger, id)?.is_none()
    {
        return Err(crate::unit_transport::conflict("unknown host launch"));
    }
    let validity = crate::store::read(ledger, |tx| crate::job_store::validity(tx, id))?;
    let (owner, owner_host) = crate::job_store::owner(ledger, id)?;
    if validity.is_none()
        || validity != certificate.launch.validity
        || owner != certificate.launch.owner
        || owner_host != certificate.origin_host
    {
        return Err(crate::unit_transport::conflict(
            "release does not match the unstarted request",
        ));
    }
    let acknowledgement = ReferenceReleaseAck {
        certificate: certificate.clone(),
        accepted_ms: crate::jobs::advance_clock(ledger, crate::ledger::now_ms())?,
    };
    crate::launch_store::put_reference_release(ledger, id, &acknowledgement)?;
    Ok(acknowledgement)
}

/// A read-only synchronization status. Absence is never treated as origin release.
pub fn reference_release_status(
    ledger: &Ledger,
    execution: &crate::unit_transport::ExecutionRef,
) -> Result<Value> {
    crate::jobs::validate_id(&execution.request_id)?;
    let (release, progress) = crate::launch_store::reference_state(ledger, &execution.request_id)?;
    if let Some(release) = release {
        if release.certificate.execution != *execution {
            return Err(crate::unit_transport::conflict("host execution mismatch"));
        }
        return Ok(json!({"acknowledgement":release,"retryable":false}));
    }
    let progress =
        progress.ok_or_else(|| crate::unit_transport::conflict("unknown host launch"))?;
    if progress.request.unit.as_ref().map(|seed| &seed.execution) != Some(execution) {
        return Err(crate::unit_transport::conflict("host execution mismatch"));
    }
    Ok(match progress.origin_release {
        Some(acknowledgement) => json!({"acknowledgement":acknowledgement}),
        None => {
            json!({"reason":"awaiting origin reference release", "retryable":true, "action":"retry unit release-references at the origin"})
        }
    })
}

/// The reason a unit settles `stopped`.
const STOPPED_REASON: &str = "worker pane closed without a final reply";

/// Herdr's codes for an `agent start` it refused before typing into the pane. Any other
/// failure may come after the agent began, so its outcome stays unknown. `agent_pane_busy` is
/// not final: the shell may still be starting, so the start is retried on the same pane.
const REFUSALS: [&str; 6] = [
    "invalid_agent_name",
    "unsupported_agent_kind",
    "invalid_agent_argument",
    "invalid_agent_timeout",
    "agent_pane_not_found",
    "agent_name_taken",
];

/// How long a busy pane may keep its shell initializing before the launch gives up.
const BUSY_WINDOW: std::time::Duration = std::time::Duration::from_secs(20);
const BUSY_FIRST_PAUSE: std::time::Duration = std::time::Duration::from_millis(250);
const BUSY_MAX_PAUSE: std::time::Duration = std::time::Duration::from_secs(2);

fn adopt_window() -> std::time::Duration {
    // Test rigs only. Production always looks for `ADOPT_WINDOW`.
    std::env::var("DOGSLED_TEST_ADOPT_WINDOW_MS")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(ADOPT_WINDOW, std::time::Duration::from_millis)
}

fn busy_window() -> std::time::Duration {
    // Test rigs only. Production always waits `BUSY_WINDOW`.
    std::env::var("DOGSLED_TEST_BUSY_WINDOW_MS")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(BUSY_WINDOW, std::time::Duration::from_millis)
}

/// How long Herdr waits for a started agent to be ready, in milliseconds. Herdr's default of
/// 30 seconds is shorter than a Pi start with its extensions on a loaded host.
pub(crate) const START_TIMEOUT_MS: &str = "120000";
/// How long a launch looks for its agent after Herdr gave up waiting for it.
const ADOPT_WINDOW: std::time::Duration = std::time::Duration::from_secs(60);
const ADOPT_PAUSE: std::time::Duration = std::time::Duration::from_secs(2);

/// The code of a Herdr error reply.
fn herdr_code(error: &Error) -> Option<String> {
    let Error::Command { stderr, .. } = error.root() else {
        return None;
    };
    serde_json::from_str::<Value>(stderr)
        .ok()?
        .pointer("/error/code")?
        .as_str()
        .map(str::to_owned)
}

fn is_busy(error: &Error) -> bool {
    herdr_code(error).as_deref() == Some("agent_pane_busy")
}

/// Run `agent start`, repeating it on the same pane while Herdr reports the shell busy. Herdr
/// typed nothing into a busy pane, so a repeat cannot start the agent twice. A pane id can be
/// reused by another terminal during a pause, so every repeat first proves that the pane still
/// runs the launch's saved `terminal`.
fn start_while_busy(
    ledger: &Ledger,
    shell: &dyn Shell,
    args: &[String],
    pane: &str,
    terminal: &str,
    window: std::time::Duration,
    request: &Launch,
) -> Result<()> {
    let began = std::time::Instant::now();
    start_with_busy_wait(
        ledger,
        shell,
        args,
        pane,
        terminal,
        &BusyWait {
            window,
            elapsed: &|| began.elapsed(),
            pause: &std::thread::sleep,
        },
        &|| work::check_launch_validity(ledger, request),
    )
}

/// Run a native `agent start` in `pane` for a caller without a child launch, such as a lead.
/// Only Herdr's busy refusal repeats, after the pane proves it still runs `terminal`;
/// `valid` runs before every attempt.
pub(crate) fn start_native(
    ledger: &Ledger,
    shell: &dyn Shell,
    args: &[String],
    pane: &str,
    terminal: &str,
    valid: &dyn Fn() -> Result<()>,
) -> Result<()> {
    let began = std::time::Instant::now();
    start_with_busy_wait(
        ledger,
        shell,
        args,
        pane,
        terminal,
        &BusyWait {
            window: busy_window(),
            elapsed: &|| began.elapsed(),
            pause: &std::thread::sleep,
        },
        valid,
    )
}

/// Keep the monotonic clock and pause together so tests can drive retry events.
struct BusyWait<'a> {
    window: std::time::Duration,
    elapsed: &'a dyn Fn() -> std::time::Duration,
    pause: &'a dyn Fn(std::time::Duration),
}

fn start_with_busy_wait(
    ledger: &Ledger,
    shell: &dyn Shell,
    args: &[String],
    pane: &str,
    terminal: &str,
    wait: &BusyWait<'_>,
    valid: &dyn Fn() -> Result<()>,
) -> Result<()> {
    let mut pause = BUSY_FIRST_PAUSE;
    let mut retry = false;
    loop {
        // Before invocation, expiry proves no start was issued. A deadline returned by the
        // invocation itself is different: the agent may already have begun.
        let remaining = ledger
            .budget
            .with_limit("agent start", crate::budget::SETUP_LIMIT)
            .and_then(|left| shell.budget().with_limit("agent start", left))
            .map_err(|_| {
                Error::Launch(format!(
                    "{pane} was still not an available shell when the command deadline passed after {:.1}s; the pane stays open",
                    (wait.elapsed)().as_secs_f32()
                ))
            })?;
        if retry {
            // Every earlier start was refused as busy, so nothing was issued yet.
            same_terminal(shell, pane, terminal).map_err(|error| {
                Error::Launch(format!(
                    "{pane} was busy and its launch terminal could not be revalidated before a retry; refusing to take it over: {error}"
                ))
            })?;
        }
        valid()?;
        retry = true;
        match shell.run_setup_ok("herdr", args) {
            Err(error) if is_busy(&error) => {
                let elapsed = (wait.elapsed)();
                let Some(left) = wait.window.checked_sub(elapsed).filter(|d| !d.is_zero()) else {
                    return Err(Error::Launch(format!(
                        "{pane} was still not an available shell after {:.1}s; the pane stays open: {error}",
                        elapsed.as_secs_f32()
                    )));
                };
                // Include time spent in the refused command in the shared deadline.
                let remaining = ledger
                    .budget
                    .with_limit("agent start", remaining)
                    .and_then(|left| shell.budget().with_limit("agent start", left))
                    .unwrap_or_default();
                (wait.pause)(pause.min(left).min(remaining));
                pause = (pause * 2).min(BUSY_MAX_PAUSE);
            }
            other => return other.map(drop),
        }
    }
}

/// A finished launch: its result, or the refusal that ended it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Receipt {
    Refused { failed: String },
    Started(Value),
}

/// Hold only an allocating launch or an attempted start with its matching live agent.
/// A stranded empty shell cannot finish startup and does not hold the checkout.
/// A launch that a preflight refused never starts, so it holds no checkout.
fn pending(progress: &Progress, agents: &[crate::probe::Agent]) -> bool {
    progress.preflight_refusal.is_none()
        && progress.pane.as_ref().is_none_or(|pane| {
            progress.attempted
                && agents.iter().any(|agent| {
                    let Action::Agent { name, kind, .. } = &progress.request.action else {
                        return false;
                    };
                    agent.pane == *pane
                        && agent.name.as_ref() == Some(name)
                        && agent.agent.as_ref() == Some(kind)
                        && progress.terminal.is_some()
                        && agent.terminal_id == progress.terminal
                })
        })
}

/// Read only the current launch for this observed terminal. An ambiguous pane does
/// not identify a request, even if one of its competing records happens to match.
pub(crate) fn observed_agent_launch(
    ledger: &Ledger,
    agent: &crate::probe::Agent,
) -> Result<Option<work::Launch>> {
    let Some(terminal) = agent.terminal_id.as_deref().filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    let mut candidates = recovery::owned_candidates(ledger, &agent.pane, Some(terminal))?
        .into_iter()
        .filter(|(_, progress)| progress.closed_ms.is_none());
    let Some((id, progress)) = candidates.next() else {
        return Ok(None);
    };
    let request = progress.request;
    let Action::Agent { kind, name, .. } = &request.action else {
        return Ok(None);
    };
    Ok((candidates.next().is_none()
        && request.id == id
        && progress.terminal.as_deref() == Some(terminal)
        && agent.agent.as_deref() == Some(kind.as_str())
        && agent.name.as_deref() == Some(name.as_str()))
    .then_some(request))
}

/// An active launch on the live terminal can still name an owner on older records that
/// do not include the owner's hostname. An unproven terminal match cannot disprove ownership.
pub(crate) fn has_owned_launch(ledger: &Ledger, agent: &crate::probe::Agent) -> Result<bool> {
    Ok(recovery::candidates(ledger, Some(&agent.pane))?
        .into_iter()
        .any(|(_, progress)| {
            progress.closed_ms.is_none()
                && !progress.request.owner.is_empty()
                && recovery::owns_pane(&progress, agent.terminal_id.as_deref())
        }))
}

/// A saved launch can disprove an item's claim to the live pane. Without a mismatch the
/// item still needs the ordinary close or handoff checks.
pub fn item_owns_pane(
    ledger: &Ledger,
    id: &str,
    pane: &str,
    terminal: Option<&str>,
) -> Result<bool> {
    if terminal.is_none_or(str::is_empty) {
        return Ok(true);
    }
    Ok(
        crate::launch_store::progress(ledger, id)?.is_none_or(|progress| {
            progress.pane.as_deref() != Some(pane) || recovery::owns_pane(&progress, terminal)
        }),
    )
}

/// Find the durable launch identity for the observed pane terminal.
pub fn identity(ledger: &Ledger, pane: &str, terminal: Option<&str>) -> Result<Option<String>> {
    let found = recovery::owned_candidates(ledger, pane, terminal)?;
    match found.as_slice() {
        [] => Ok(None),
        [(id, _)] => Ok(Some(id.clone())),
        _ => Err(Error::Invalid(format!("{pane}: competing launch records"))),
    }
}

/// How far this host's launch for `pane` has progressed. The lifecycle owner reads this to
/// tell startup in progress from a launch that never reached its pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchProgress {
    /// No launch record names this pane.
    None,
    /// The launch is recorded, and its pane is not allocated yet.
    Allocating,
    /// The pane is allocated, and no start has been attempted yet.
    Allocated,
    /// A start was attempted. The outcome may still be unknown.
    Attempted,
    /// The start is confirmed: the pane runs the launched agent.
    Confirmed,
    /// More than one launch record names this pane. The records contradict each other, so
    /// nothing is proved: not a launch, and not the absence of one.
    Ambiguous,
}

impl LaunchProgress {
    /// The name the launch result and the owner's item publish.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Allocating => "allocating",
            Self::Allocated => "allocated",
            Self::Attempted => "attempted",
            Self::Confirmed => "confirmed",
            Self::Ambiguous => "ambiguous",
        }
    }
}

/// The launch progress this host recorded for `pane`.
pub fn progress(ledger: &Ledger, pane: &str, terminal: Option<&str>) -> Result<LaunchProgress> {
    let found = recovery::owned_candidates(ledger, pane, terminal)?;
    Ok(match found.as_slice() {
        [(_, progress)] => {
            if progress.confirmed {
                LaunchProgress::Confirmed
            } else if progress.attempted {
                LaunchProgress::Attempted
            } else if progress.pane.is_some() {
                LaunchProgress::Allocated
            } else {
                LaunchProgress::Allocating
            }
        }
        // No record names this pane: no launch is proved.
        [] => LaunchProgress::None,
        // Competing records contradict each other. That is not the absence of a launch, so
        // it gets its own name and never reads as "nothing was launched".
        [_, _, ..] => LaunchProgress::Ambiguous,
    })
}

/// A seeded worker's end-of-turn hook must persist its immutable terminal evidence before
/// its process closes. This is host-local and does not wait for the owner's acknowledgement.
pub fn handoff_ready(ledger: &Ledger, pane: &str, terminal: Option<&str>) -> Result<bool> {
    Ok(recovery::owned_candidates(ledger, pane, terminal)?
        .iter()
        .all(|(_, progress)| {
            progress.request.unit.is_none() || progress.terminal_receipt.is_some()
        }))
}

/// What this host's launch evidence says about the unit execution in a pane that called `done`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Execution {
    /// No unit execution was launched in the pane.
    Plain,
    /// The unit has not returned. Only `owner` may continue it. `host` is the originating
    /// owner's hostname; a launch record without one cannot prove any sender is its owner.
    Unreturned { owner: String, host: Option<String> },
    /// The worker acknowledged its sealed terminal boundary.
    Returned,
}

/// Bind `agent` and its done mark's launch `item` to exactly one seeded launch, or to none.
/// Missing, unreadable, competing, or mismatched evidence is an error, never `Plain`.
pub fn execution(
    ledger: &Ledger,
    item: Option<&str>,
    agent: &crate::probe::Agent,
) -> Result<Execution> {
    let seeded: Vec<_> =
        recovery::owned_candidates(ledger, &agent.pane, agent.terminal_id.as_deref())?
            .into_iter()
            .filter(|(_, progress)| progress.request.unit.is_some())
            .collect();
    let [(id, progress)] = seeded.as_slice() else {
        if !seeded.is_empty() {
            return Err(crate::unit_transport::conflict(&format!(
                "{}: competing unit launches",
                agent.pane
            )));
        }
        if let Some(item) = item {
            crate::jobs::validate_id(item)?;
            if crate::launch_store::seed(ledger, item)?.is_some() {
                return Err(crate::unit_transport::conflict(&format!(
                    "unit launch {item} has a seed but no launch record for {}",
                    agent.pane
                )));
            }
        }
        // Closure is not evidence of a unit launch: ordinary handoffs close items too.
        if let Some(id) = item
            && crate::admissions::get_as::<work::Attempt>(ledger, id)?
                .is_some_and(|attempt| attempt.unit.is_some())
        {
            return Err(crate::unit_transport::conflict(
                "result unavailable: expired or unknown",
            ));
        }
        return Ok(Execution::Plain);
    };
    let seed = progress
        .request
        .unit
        .as_ref()
        .ok_or_else(|| crate::unit_transport::conflict("host seed missing"))?;
    crate::unit_transport::validate_seed(seed, id, &progress.request.owner)?;
    let Action::Agent { name, .. } = &progress.request.action else {
        return Err(crate::unit_transport::conflict("not an agent launch"));
    };
    if item != Some(id.as_str())
        || progress.terminal.is_none()
        || agent.terminal_id != progress.terminal
        || agent.agent.as_deref() != Some("pi")
        || agent.name.as_deref() != Some(name.as_str())
    {
        return Err(crate::unit_transport::conflict(&format!(
            "{}: done mark, terminal, or agent does not match unit launch {id}",
            agent.pane
        )));
    }
    if crate::launch_store::seed(ledger, id)?.as_ref() != Some(seed) {
        return Err(crate::unit_transport::conflict(&format!(
            "unit launch {id}: durable seed is missing or changed"
        )));
    }
    match &progress.terminal_receipt {
        None => Ok(Execution::Unreturned {
            owner: seed.execution.owner_id.clone(),
            host: progress.request.owner_host.clone(),
        }),
        Some(receipt) if receipt.ack.execution == seed.execution => Ok(Execution::Returned),
        Some(_) => Err(crate::unit_transport::conflict(&format!(
            "unit launch {id}: terminal receipt names another execution"
        ))),
    }
}

/// Hold launch `id`'s lock while `f` decides on input to its legacy unreturned execution in
/// `agent`'s pane. `f` gets the exact saved launch request, as stored. Under the lock the launch
/// must still bind the pane, be started and confirmed, have no owner host, and have no
/// terminal receipt, so a terminal acknowledgement cannot pass between check and input.
pub fn with_legacy_unreturned<T>(
    ledger: &Ledger,
    id: &str,
    agent: &crate::probe::Agent,
    f: impl FnOnce(&Value) -> Result<T>,
) -> Result<T> {
    crate::jobs::validate_id(id)?;
    let receipts = ledger.child("launches");
    receipts.with_lock(id, || {
        if !matches!(
            execution(ledger, Some(id), agent)?,
            Execution::Unreturned { host: None, .. }
        ) {
            return Err(crate::unit_transport::conflict(&format!(
                "unit launch {id} is not an unreturned launch without an owner host"
            )));
        }
        let saved = crate::launch_store::progress_value(ledger, id)?
            .ok_or_else(|| crate::unit_transport::conflict("host launch record missing"))?;
        let progress: Progress = serde_json::from_value(saved.clone())?;
        let started = match crate::launch_store::receipt_as::<Receipt>(ledger, id)? {
            Some(Receipt::Started(result)) => result == progress.result,
            _ => false,
        };
        if !started
            || !progress.attempted
            || !progress.confirmed
            || progress.terminal_receipt.is_some()
            || progress.request.id != id
            || progress.pane.as_deref() != Some(agent.pane.as_str())
            || progress
                .request
                .pane
                .as_deref()
                .is_some_and(|p| p != agent.pane)
            || saved["request"].get("owner_host").is_some()
        {
            return Err(crate::unit_transport::conflict(&format!(
                "unit launch {id} is not a started, confirmed, unreturned legacy launch"
            )));
        }
        f(&saved["request"])
    })
}

/// A seeded result uses the acknowledged transcript branch, not its newest message.
pub fn handoff_reply(
    ledger: &Ledger,
    pane: &str,
    terminal: Option<&str>,
) -> Result<Option<String>> {
    Ok(recovery::owned_candidates(ledger, pane, terminal)?
        .into_iter()
        .find_map(|(_, progress)| progress.terminal_receipt.map(|receipt| receipt.text)))
}

/// Replay a final outcome without acquiring repository protection or changing host state.
pub fn replay(ledger: &Ledger, request: &Launch) -> Result<Option<Value>> {
    let saved = crate::launch_store::progress(ledger, &request.id)?;
    if saved.as_ref().is_some_and(|p| p.request != *request) {
        return Err(Error::Invalid(format!(
            "launch {} changed after it was recorded",
            request.id
        ))
        .because(Cause::RequestChanged));
    }
    match crate::launch_store::receipt_as::<Receipt>(ledger, &request.id)? {
        Some(Receipt::Started(result)) => Ok(Some(result)),
        Some(Receipt::Refused { failed }) => {
            Err(Error::Invalid(failed).because(Cause::LaunchRefused))
        }
        None => {
            if let Some(progress) = saved
                && let Some(failed) = progress.preflight_failure()?
            {
                return Err(Error::Invalid(failed.into()).because(Cause::LaunchRefused));
            }
            Ok(None)
        }
    }
}

/// Whether a launch record exists, and the checkout identity that record captured.
pub fn checkout_for_request(
    ledger: &Ledger,
    request: &Launch,
) -> Result<(bool, Option<crate::cleanup::Tree>)> {
    let saved = crate::launch_store::progress(ledger, &request.id)?;
    let Some(saved) = saved else {
        return Ok((false, None));
    };
    if saved.request != *request {
        return Err(
            crate::worktree::refuse("launch request changed").because(Cause::RequestChanged)
        );
    }
    Ok((
        true,
        saved
            .result
            .get("checkout")
            .map(|tree| serde_json::from_value(tree.clone()).map_err(crate::error::Error::from))
            .transpose()?,
    ))
}

/// Ownership refusal is local to one checkout; evidence I/O failures remain pass-wide.
#[derive(Debug, thiserror::Error)]
pub enum CheckoutOwnerError {
    #[error("refuse: {0}; nothing was closed")]
    Refused(String),
    #[error(transparent)]
    Evidence(#[from] Error),
}

impl From<CheckoutOwnerError> for Error {
    fn from(error: CheckoutOwnerError) -> Self {
        match error {
            CheckoutOwnerError::Refused(reason) => crate::worktree::refuse(&reason),
            CheckoutOwnerError::Evidence(error) => error,
        }
    }
}

/// A reused pane or a replacement item cannot inherit a removed launch's checkout.
pub fn validate_checkout_owner(
    ledger: &Ledger,
    pane: &str,
    request: Option<&str>,
    terminal: Option<&str>,
) -> std::result::Result<(), CheckoutOwnerError> {
    let captured: Vec<_> = recovery::owned_candidates(ledger, pane, terminal)?
        .into_iter()
        .filter(|(_, progress)| progress.result.get("checkout").is_some())
        .collect();
    let [(id, progress)] = captured.as_slice() else {
        let ids: Vec<&str> = captured.iter().map(|(id, _)| id.as_str()).collect();
        return Err(CheckoutOwnerError::Refused(if ids.is_empty() {
            format!("pane {pane} has no saved launch with a checkout")
        } else {
            format!(
                "pane {pane} has {} saved launches with a checkout ({}), so its checkout has no unique owner",
                ids.len(),
                ids.join(", ")
            )
        }));
    };
    if request.is_some_and(|request| request != id)
        || terminal.is_some_and(|terminal| progress.terminal.as_deref() != Some(terminal))
        || crate::items::open_on(ledger, crate::hosts::LOCAL, pane)?
            .iter()
            .any(|item| item.id != *id)
    {
        return Err(CheckoutOwnerError::Refused(format!(
            "pane {pane} or its item belongs to another checkout owner than launch {id}"
        )));
    }
    Ok(())
}

/// Saved administrative identity survives checkout and preparation retirement.
pub fn checkout_for_pane(
    ledger: &Ledger,
    pane: &str,
    terminal: Option<&str>,
) -> Result<Option<crate::cleanup::Tree>> {
    let candidates = recovery::owned_candidates(ledger, pane, terminal)?;
    let mut captured: Option<(String, crate::cleanup::Tree)> = None;
    for (id, progress) in candidates {
        if let Some(tree) = linked_checkout(&progress)? {
            if let Some((other, old)) = captured.as_ref().filter(|(_, old)| *old != tree) {
                // Name both launches: the reader can tell which one still runs in the pane.
                return Err(crate::worktree::refuse(&format!(
                    "pane {pane} has conflicting checkout identities: launch {other} saved {} and launch {id} saved {}, and no later launch in another terminal replaced either",
                    old.path, tree.path
                )));
            }
            captured = Some((id, tree));
        }
    }
    Ok(captured.map(|(_, tree)| tree))
}

/// The checkout a close of `pane` acts on. A close request names its item, so when this host
/// recorded that launch in `pane`, the checkout is that launch's own: a later launch that
/// reused the pane never lends its checkout to it. Otherwise the pane's launches decide.
pub fn checkout_for_close(
    ledger: &Ledger,
    pane: &str,
    terminal: Option<&str>,
    requested: Option<&str>,
) -> Result<Option<crate::cleanup::Tree>> {
    match requested_launch(ledger, pane, requested)? {
        Some(launch) => linked_checkout(&launch),
        None => checkout_for_pane(ledger, pane, terminal),
    }
}

/// The record of the launch a close request names in `pane`, also when a later launch
/// replaced it there.
pub(crate) fn requested_launch(
    ledger: &Ledger,
    pane: &str,
    requested: Option<&str>,
) -> Result<Option<Progress>> {
    Ok(requested
        .map(|id| recovery::requested(ledger, pane, id))
        .transpose()?
        .flatten())
}

/// A launch's saved linked checkout. A launch in a repository's main checkout has none.
pub(crate) fn linked_checkout(progress: &Progress) -> Result<Option<crate::cleanup::Tree>> {
    let Some(value) = progress.result.get("checkout") else {
        return Ok(None);
    };
    let tree: crate::cleanup::Tree = serde_json::from_value(value.clone())?;
    Ok(tree
        .identity
        .as_ref()
        .is_none_or(|identity| identity.common != identity.gitdir)
        .then_some(tree))
}

#[cfg(test)]
fn agent(ledger: &Ledger, shell: &dyn Shell, request: &Launch) -> Result<Value> {
    agent_guarded(ledger, shell, request, None)
}

pub fn agent_guarded(
    ledger: &Ledger,
    shell: &dyn Shell,
    request: &Launch,
    checkout: Option<&crate::cleanup::Tree>,
) -> Result<Value> {
    let receipts = ledger.child("launches");
    receipts.with_lock(&request.id, || {
        retention_completion(ledger, &request.id)?;
        let file = request.id.clone();
        let progress_file = request.id.clone();
        let saved = crate::launch_store::progress(ledger, &progress_file)?;
        if saved.as_ref().is_some_and(|p| p.request != *request) {
            return Err(Error::Invalid(format!(
                "launch {} changed after it was recorded",
                request.id
            ))
            .because(Cause::RequestChanged));
        }
        match crate::launch_store::receipt_as::<Receipt>(ledger, &file)? {
            Some(Receipt::Started(result)) => return Ok(result),
            Some(Receipt::Refused { failed }) => {
                return Err(Error::Invalid(failed).because(Cause::LaunchRefused));
            }
            None => (),
        }
        if let Some(progress) = &saved
            && let Some(failed) = progress.preflight_failure()?
        {
            crate::launch_store::put_receipt(
                ledger,
                &file,
                &Receipt::Refused {
                    failed: failed.into(),
                },
            )?;
            return Err(Error::Invalid(failed.into()).because(Cause::LaunchRefused));
        }
        let mut progress = if let Some(progress) = saved {
            progress
        } else {
            work::check_launch_validity(ledger, request)?;
            allocate(ledger, shell, request, &progress_file, checkout)?
        };
        let pane = progress.pane.clone().ok_or_else(|| {
            Error::Invalid(format!(
                "launch {} stopped while creating its pane; inspect the host before resubmitting",
                request.id
            ))
            .because(Cause::StartupUncertain)
        })?;
        // A confirmed start must not run again, even if the agent finished and exited.
        if !progress.confirmed {
            with_pane(ledger, &pane, || {
                if let Err(error) =
                    start_or_reconcile(ledger, shell, &mut progress, &pane, &progress_file)
                {
                    let owned = progress
                        .terminal
                        .as_deref()
                        .map(|terminal| (pane.as_str(), terminal));
                    return Err(refused(ledger, shell, &file, owned, error)?);
                }
                Ok(())
            })?;
            progress.confirmed = true;
            // Stamp after native start (or matching-agent recovery), on the pane's host.
            // Persist with confirmation so retries return the same evidence to the owner.
            progress.result["launch_confirmed_ms"] = json!(crate::ledger::now_ms());
            crate::launch_store::put_progress(ledger, &progress_file, &progress)?;
        }
        // Parent registration can fail after startup; the confirmed result survives it.
        crate::watchdog::register_parent(ledger, shell, &pane)?;
        crate::launch_store::put_receipt(ledger, &file, &progress.result)?;
        Ok(progress.result)
    })
}

/// A start that Herdr refused is final: no agent ran, so record the refusal as the receipt and
/// close only its still-owned idle shell, whether allocated or prepared. Unknown or occupied panes
/// survive the final refusal. Any other error passes through unchanged.
fn refused(
    ledger: &Ledger,
    shell: &dyn Shell,
    file: &str,
    pane: Option<(&str, &str)>,
    error: Error,
) -> Result<Error> {
    let Error::Command { stderr, .. } = error.root() else {
        return Ok(error);
    };
    let code = serde_json::from_str::<Value>(stderr)
        .ok()
        .and_then(|v| v.pointer("/error/code")?.as_str().map(str::to_owned));
    if !code.is_some_and(|code| REFUSALS.contains(&code.as_str())) {
        return Ok(error);
    }
    let failed = error.to_string();
    let progress_file = file.to_owned();
    if let Some(mut progress) = crate::launch_store::progress(ledger, &progress_file)? {
        crate::jobs::finish_once(
            ledger,
            &mut progress.finished_ms,
            progress.request.validity.map(|v| v.created_ms),
        )?;
        crate::launch_store::put_progress(ledger, &progress_file, &progress)?;
    }
    crate::launch_store::put_receipt(
        ledger,
        file,
        &Receipt::Refused {
            failed: failed.clone(),
        },
    )?;
    let closed = pane.map_or(Ok(()), |(pane, expected)| {
        close_refused_pane(shell, pane, expected)
    });
    Ok(Error::Invalid(match closed {
        Ok(()) => failed,
        Err(close) => format!("{failed}; its pane stays open: {close}"),
    })
    .because(Cause::LaunchRefused))
}

/// Typed local preflight and final native refusals prove that no agent was started.
/// The caller holds preparation protection, and the final check holds the launch lock.
pub(crate) fn refused_before_start(ledger: &Ledger, request: &Launch) -> Result<bool> {
    let receipt = crate::launch_store::receipt_as::<Receipt>(ledger, &request.id)?;
    let progress = crate::launch_store::progress(ledger, &request.id)?;
    refused_with(request, receipt.as_ref(), progress.as_ref())
}

fn refused_with(
    request: &Launch,
    receipt: Option<&Receipt>,
    progress: Option<&Progress>,
) -> Result<bool> {
    let Some(progress) = progress else {
        return if matches!(receipt, Some(Receipt::Refused { .. })) {
            Err(crate::worktree::refuse("refusal has no launch provenance")
                .because(Cause::LaunchReceiptMissing))
        } else {
            Ok(false)
        };
    };
    let preflight = progress.preflight_failure()?;
    let failed = match receipt {
        Some(Receipt::Refused { failed }) => failed.as_str(),
        None if preflight.is_some() => preflight.unwrap_or_default(),
        _ => return Ok(false),
    };
    let preflight = preflight.is_some();
    if progress.request != *request
        || (!preflight && !progress.attempted)
        || progress.confirmed
        || progress.terminal_receipt.is_some()
        || progress.error.as_deref() != Some(failed)
        || (!preflight && progress.pane.as_deref().is_none_or(str::is_empty))
        || (!preflight && progress.terminal.as_deref().is_none_or(str::is_empty))
    {
        return Err(
            crate::worktree::refuse("refusal has inconsistent launch provenance")
                .because(Cause::LaunchReceiptMismatch),
        );
    }
    Ok(true)
}

fn close_refused_pane(shell: &dyn Shell, pane: &str, expected: &str) -> Result<()> {
    if std::env::var("HERDR_PANE_ID").ok().as_deref() == Some(pane)
        || crate::cleanup::current_panes(shell)?
            .iter()
            .any(|p| p.pane_id == pane && p.focused)
    {
        return Err(
            Error::Invalid(format!("{pane}: caller or focused pane")).because(Cause::PaneBusy)
        );
    }
    if terminal(shell, pane)? != expected {
        return Err(Error::Invalid(format!("{pane}: launch terminal changed"))
            .because(Cause::PaneIdentityMismatch));
    }
    if crate::probe::agent_list(shell)?
        .iter()
        .any(|agent| agent.pane == pane)
    {
        return Err(
            Error::Invalid(format!("{pane}: an agent now owns the pane")).because(Cause::PaneBusy),
        );
    }
    idle(shell, pane)?;
    // Inspection must not authorize closing a replacement terminal.
    if terminal(shell, pane)? != expected {
        return Err(Error::Invalid(format!("{pane}: launch terminal changed"))
            .because(Cause::PaneIdentityMismatch));
    }
    shell.run_ok("herdr", &["pane".into(), "close".into(), pane.into()])?;
    Ok(())
}

/// Profile lookup errors belong to the selected launch profile, not command output.
fn launch_profile(selected: Option<&str>) -> Result<Option<crate::profiles::Profile>> {
    selected
        .map(crate::profiles::load)
        .transpose()
        .map_err(|error| error.because(Cause::ProfileInvalid))
}

fn allocate(
    ledger: &Ledger,
    shell: &dyn Shell,
    request: &Launch,
    file: &str,
    checkout: Option<&crate::cleanup::Tree>,
) -> Result<Progress> {
    let receipts = ledger.child("launches");
    let Action::Agent {
        kind,
        name,
        profile,
        ..
    } = &request.action
    else {
        return Err(Error::Invalid("not an agent launch".into()).because(Cause::InvalidRequest));
    };
    if request.pane.is_some() && request.terminal.as_deref().is_none_or(str::is_empty) {
        return Err(Error::Invalid(format!(
            "launch {}: prepared pane has no terminal identity; refusing to take it over",
            request.id
        ))
        .because(Cause::PaneUnavailable));
    }
    // Validate profile/argv before creating a pane. An allocating state without a
    // pane is deliberately not retried after a crash: its ownership is uncertain.
    let profile = launch_profile(profile.as_deref())?;
    // Encode first so a budget refusal has typed, durable proof of no dispatch.
    let argv = work::agent_argv(
        kind,
        name,
        &seed_args(request, &receipts),
        &work::Files::at(&receipts.dir, &request.id),
        profile.as_ref(),
    )?;
    if let Some(seed) = &request.unit {
        validate_seed(request, seed, profile.as_ref())?;
        let sessions = receipts.dir.join(format!("{}.sessions", request.id));
        if sessions.exists() {
            return Err(crate::unit_transport::conflict(
                "fresh unit session directory already exists",
            ));
        }
    }
    let mut result = json!({"host":request.host,"name":name});
    if let Some(checkout) = checkout {
        result["checkout"] = serde_json::to_value(checkout)?;
    }
    if let Some(profile) = &profile {
        result["profile"] = json!(profile.name);
        for (key, value) in [("model", &profile.model), ("role", &profile.role)] {
            if let Some(value) = value {
                result[key] = json!(value);
            }
        }
    }
    let mut progress = Progress {
        finished_ms: None,
        closed_ms: None,
        request: request.clone(),
        pane: None,
        terminal: request.terminal.clone(),
        attempted: false,
        confirmed: false,
        result,
        error: None,
        preflight_refusal: None,
        terminal_receipt: None,
        stopped: None,
        origin_release: None,
    };
    let bytes = work::line_len(kind, &argv);
    if bytes > work::LINE_BUDGET {
        let error = work::line_budget_error(kind, bytes);
        progress.pane.clone_from(&request.pane);
        progress.error = Some(error.to_string());
        progress.preflight_refusal = Some(PreflightRefusal::LineBudget { bytes });
        crate::jobs::finish_once(
            ledger,
            &mut progress.finished_ms,
            request.validity.map(|v| v.created_ms),
        )?;
        crate::launch_store::put_progress(ledger, file, &progress)?;
        crate::unit_request::crash_point("preflight-refusal-persisted");
        crate::launch_store::put_receipt(
            ledger,
            &request.id,
            &Receipt::Refused {
                failed: error.to_string(),
            },
        )?;
        return Err(error);
    }
    work::check_launch_validity(ledger, request)?;
    crate::launch_store::put_progress(ledger, file, &progress)?;
    let (pane, terminal) = work::pane(shell, request)?;
    progress.pane = Some(pane.clone());
    progress.result["pane"] = json!(pane);
    progress.terminal = terminal;
    crate::launch_store::put_progress(ledger, file, &progress)?;
    Ok(progress)
}

fn validity_refused(
    ledger: &Ledger,
    progress: &mut Progress,
    file: &str,
    error: &Error,
) -> Result<()> {
    progress.attempted = false;
    progress.error = Some(error.to_string());
    progress.preflight_refusal = Some(PreflightRefusal::Validity {
        detail: error.to_string(),
    });
    crate::jobs::finish_once(
        ledger,
        &mut progress.finished_ms,
        progress.request.validity.map(|v| v.created_ms),
    )?;
    crate::launch_store::put_progress(ledger, file, progress)?;
    crate::launch_store::put_receipt(
        ledger,
        &progress.request.id,
        &Receipt::Refused {
            failed: error.to_string(),
        },
    )
}

fn finish_progress(ledger: &Ledger, progress: &mut Progress) -> Result<()> {
    crate::jobs::finish_once(
        ledger,
        &mut progress.finished_ms,
        progress.request.validity.map(|v| v.created_ms),
    )?;
    crate::launch_store::put_progress(ledger, &progress.request.id, progress)
}

fn start_or_reconcile(
    ledger: &Ledger,
    shell: &dyn Shell,
    progress: &mut Progress,
    pane: &str,
    file: &str,
) -> Result<()> {
    let request = &progress.request;
    let Action::Agent {
        kind,
        name,
        message,
        profile,
    } = &request.action
    else {
        return Err(Error::Invalid("not an agent launch".into()).because(Cause::InvalidRequest));
    };
    let current = terminal(shell, pane)?;
    if progress.terminal.as_deref() != Some(current.as_str()) {
        return Err(Error::Invalid(format!(
            "launch {}: terminal for {pane} changed or was not recorded; refusing to take it over",
            request.id
        ))
        .because(Cause::PaneIdentityMismatch));
    }
    let existing = crate::probe::agent_list(shell)?
        .into_iter()
        .find(|a| a.pane == pane);
    if let Some(existing) = existing {
        return reconcile(ledger, shell, progress, &current, &existing);
    }
    if progress.attempted {
        // An idle shell could mean the task ran and exited, not that it never ran.
        let previous = progress
            .error
            .as_deref()
            .unwrap_or("startup response was interrupted");
        // A replay may find diagnostics that were unavailable at the original deadline.
        let detail = match startup_output(shell, pane) {
            Some(output) if !previous.contains(&output) => {
                format!("{previous}; startup output from {pane}:\n{output}")
            }
            _ => previous.to_owned(),
        };
        let error = Error::Launch(format!(
            "launch {}: no matching agent in {pane}; startup outcome is unknown; inspect before resubmitting; {detail}",
            request.id,
        ));
        progress.error = Some(detail);
        crate::launch_store::put_progress(ledger, file, progress)?;
        return Err(error);
    }
    work::check_launch_validity(ledger, request)?;
    // Native agent.start owns shell readiness and its atomic busy refusal. An eager
    // process snapshot here rejects startup before that supported boundary can run.
    let profile = launch_profile(profile.as_deref())?;
    let receipts = ledger.child("launches");
    let files = work::Files::write(&receipts.dir, &request.id, message)?;
    let seed_flags = seed_flags(ledger, request, profile.as_ref())?;
    let mut args = vec![
        "agent".into(),
        "start".into(),
        name.clone(),
        "--kind".into(),
        kind.clone(),
        "--pane".into(),
        pane.into(),
        "--timeout".into(),
        START_TIMEOUT_MS.into(),
        "--".into(),
    ];
    args.extend(work::agent_args(
        kind,
        name,
        &seed_flags,
        &files,
        profile.as_ref(),
    )?);
    progress.attempted = true;
    crate::launch_store::put_progress(ledger, file, progress)?;
    if let Err(error) =
        start_while_busy(ledger, shell, &args, pane, &current, busy_window(), request)
    {
        if matches!(error.root(), Error::Refused { .. }) {
            validity_refused(ledger, progress, file, &error)?;
            return Err(error);
        }
        if matches!(error, Error::Launch(_)) {
            // Herdr never typed into the pane, so the launch may be tried again.
            progress.attempted = false;
            progress.error = Some(error.to_string());
            crate::launch_store::put_progress(ledger, file, progress)?;
            return Err(error);
        }
        if herdr_code(&error).as_deref() == Some("timeout") {
            let began = std::time::Instant::now();
            let wait = Adoption {
                window: adopt_window(),
                elapsed: &|| began.elapsed(),
                pause: &std::thread::sleep,
            };
            if adopt(ledger, shell, request, pane, &current, &wait)? {
                return Ok(());
            }
        }
        let error = startup_error(shell, pane, error);
        progress.error = Some(error.to_string());
        crate::launch_store::put_progress(ledger, file, progress)?;
        return Err(error);
    }
    Ok(())
}

/// A replayed launch finds an agent in its pane. It is the launch's own agent only in the
/// launch's terminal, after the launch attempted its start; Herdr may not have named it yet.
fn reconcile(
    ledger: &Ledger,
    shell: &dyn Shell,
    progress: &Progress,
    terminal: &str,
    existing: &crate::probe::Agent,
) -> Result<()> {
    let request = &progress.request;
    let Action::Agent { kind, name, .. } = &request.action else {
        return Err(Error::Invalid("not an agent launch".into()).because(Cause::InvalidRequest));
    };
    let ours = progress.attempted
        && existing.agent.as_deref() == Some(kind)
        && existing.terminal_id.as_deref() == Some(terminal);
    if ours && existing.name.as_deref() == Some(name) {
        return Ok(());
    }
    if ours && unnamed_start(existing, unit_sessions(ledger, request).as_deref()) {
        return name_agent(shell, &existing.pane, name);
    }
    Err(Error::Invalid(format!(
        "launch {}: {} has another agent; refusing to take it over",
        request.id, existing.pane
    ))
    .because(Cause::PaneBusy))
}

/// Herdr names an agent only once it reports it ready. When that wait times out, the agent the
/// launch typed can still come up, unnamed, in the launch's own terminal. A unit launch must
/// also show its session: Pi writes it inside the launch's fresh `sessions` directory.
fn unnamed_start(agent: &crate::probe::Agent, sessions: Option<&std::path::Path>) -> bool {
    agent.name.is_none()
        && sessions.is_none_or(|sessions| {
            agent
                .agent_session
                .as_deref()
                .is_some_and(|session| std::path::Path::new(session).starts_with(sessions))
        })
}

/// The fresh session directory of a unit launch, which `seed_args` passes to Pi.
fn unit_sessions(ledger: &Ledger, request: &Launch) -> Option<std::path::PathBuf> {
    request.unit.as_ref().map(|_| {
        ledger
            .child("launches")
            .dir
            .join(format!("{}.sessions", request.id))
    })
}

/// Give the launch's unnamed agent its name, so that its owner, its board row, and its close
/// find it as this launch's worker.
fn name_agent(shell: &dyn Shell, pane: &str, name: &str) -> Result<()> {
    shell
        .run_ok(
            "herdr",
            &["agent".into(), "rename".into(), pane.into(), name.into()],
        )
        .map(drop)
}

/// The clock and pause of [`adopt`], so that tests can drive its polls.
struct Adoption<'a> {
    window: std::time::Duration,
    elapsed: &'a dyn Fn() -> std::time::Duration,
    pause: &'a dyn Fn(std::time::Duration),
}

/// After Herdr timed out waiting for a started agent, look for it for a bounded time and name
/// it. `false` means it did not come up in the launch's terminal, so the outcome stays unknown.
fn adopt(
    ledger: &Ledger,
    shell: &dyn Shell,
    request: &Launch,
    pane: &str,
    terminal: &str,
    wait: &Adoption<'_>,
) -> Result<bool> {
    let Action::Agent { kind, name, .. } = &request.action else {
        return Ok(false);
    };
    let sessions = unit_sessions(ledger, request);
    let began = (wait.elapsed)();
    loop {
        let found = crate::probe::agent_list(shell)?.into_iter().find(|agent| {
            agent.pane == pane
                && agent.agent.as_deref() == Some(kind)
                && agent.terminal_id.as_deref() == Some(terminal)
        });
        match found {
            Some(agent) if agent.name.as_deref() == Some(name) => return Ok(true),
            Some(agent) if unnamed_start(&agent, sessions.as_deref()) => {
                name_agent(shell, pane, name)?;
                return Ok(true);
            }
            // Another agent took the terminal's name.
            Some(agent) if agent.name.is_some() => return Ok(false),
            // Not detected yet, or its session is not reported yet.
            _ => (),
        }
        let spent = (wait.elapsed)().saturating_sub(began);
        let left = ledger
            .budget
            .with_limit("agent start", wait.window.saturating_sub(spent))
            .and_then(|left| shell.budget().with_limit("agent start", left))
            .unwrap_or_default();
        if left.is_zero() {
            return Ok(false);
        }
        (wait.pause)(ADOPT_PAUSE.min(left));
    }
}

pub(crate) fn startup_error(shell: &dyn Shell, pane: &str, error: Error) -> Error {
    match startup_output(shell, pane) {
        Some(output) => Error::Startup {
            source: Box::new(error),
            pane: pane.into(),
            output,
        },
        None => error,
    }
}

/// Read startup diagnostics from the terminal even when no agent was recognized.
/// A missing pane or failed read must not replace the original launch failure.
pub(crate) fn startup_output(shell: &dyn Shell, pane: &str) -> Option<String> {
    let output = shell
        .run_ok(
            "herdr",
            &[
                "pane".into(),
                "read".into(),
                pane.into(),
                "--source".into(),
                "recent-unwrapped".into(),
                "--lines".into(),
                "120".into(),
                "--format".into(),
                "text".into(),
            ],
        )
        .ok()?;
    let text = crate::activity::plain(&output.stdout);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn validate_seed<'a>(
    request: &Launch,
    seed: &'a crate::unit_transport::Seed,
    profile: Option<&crate::profiles::Profile>,
) -> Result<&'a str> {
    let expected = crate::unit_transport::validate_seed(seed, &request.id, &request.owner)?;
    let Action::Agent {
        kind,
        profile: selected,
        name,
        message,
    } = &request.action
    else {
        return Err(crate::unit_transport::conflict("seed requires an agent"));
    };
    if kind != "pi"
        || selected.as_deref() != Some(expected)
        || *message != seed.exported.brief
        || *name != crate::unit_transport::agent_name(&seed.binding.contract, &seed.execution)?
    {
        return Err(crate::unit_transport::conflict(
            "seed requires its assigned Pi profile",
        ));
    }
    if profile.is_none_or(|p| {
        p.pi_args.iter().any(|arg| {
            matches!(
                arg.split('=').next().unwrap_or(arg),
                "-c" | "--continue"
                    | "-r"
                    | "--resume"
                    | "--session"
                    | "--session-id"
                    | "--session-dir"
                    | "--fork"
                    | "--no-session"
                    | "--todo-unit-file"
                    | "--"
            )
        })
    }) {
        return Err(Error::Invalid("PROFILE_INVALID: managed units require fresh persisted sessions; profile session/seed flags are incompatible".into()).because(Cause::ProfileInvalid));
    }
    Ok(expected)
}

fn seed_flags(
    ledger: &Ledger,
    request: &Launch,
    profile: Option<&crate::profiles::Profile>,
) -> Result<Vec<String>> {
    let Some(seed) = &request.unit else {
        return Ok(Vec::new());
    };
    validate_seed(request, seed, profile)?;
    let receipts = ledger.child("launches");
    let file = format!("{}.unit.json", request.id);
    match crate::launch_store::seed(ledger, &request.id)? {
        Some(saved) if saved != *seed => {
            return Err(crate::unit_transport::conflict("durable seed changed"));
        }
        Some(_) => (),
        None => crate::launch_store::put_seed(ledger, &request.id, seed)?,
    }
    // Outbound Pi transport, not authority: Dogsled never reads this artifact back.
    std::fs::create_dir_all(&receipts.dir)?;
    let tmp = receipts
        .dir
        .join(format!(".{file}.{}.tmp", crate::ledger::new_id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(seed)?)?;
    std::fs::rename(&tmp, receipts.dir.join(&file))?;
    let sessions = receipts.dir.join(format!("{}.sessions", request.id));
    std::fs::create_dir_all(&sessions)?;
    if std::fs::read_dir(&sessions)?.next().is_some() {
        return Err(crate::unit_transport::conflict(
            "fresh unit session directory is not empty",
        ));
    }
    Ok(seed_args(request, &receipts))
}

/// The Pi flags that bind a unit launch to its seed and fresh session directory. Pure: the
/// files and directory they name are made by `seed_flags`.
fn seed_args(request: &Launch, receipts: &Ledger) -> Vec<String> {
    if request.unit.is_none() {
        return Vec::new();
    }
    vec![
        "--todo-unit-file".into(),
        receipts
            .dir
            .join(format!("{}.unit.json", request.id))
            .display()
            .to_string(),
        "--session-dir".into(),
        receipts
            .dir
            .join(format!("{}.sessions", request.id))
            .display()
            .to_string(),
        "--session-id".into(),
        request.id.clone(),
    ]
}

/// Worker acknowledgement is host-owned, serialized with launch and kept with its receipt.
pub fn terminal_ack(
    ledger: &Ledger,
    shell: &dyn Shell,
    ack: &crate::unit_transport::TerminalAck,
) -> Result<crate::unit_reply::Receipt> {
    crate::jobs::validate_id(&ack.execution.request_id)?;
    let receipts = ledger.child("launches");
    receipts.with_lock(&ack.execution.request_id, || {
        let file = ack.execution.request_id.clone();
        let mut progress = crate::launch_store::progress(ledger, &file)?
            .ok_or_else(|| crate::unit_transport::conflict("unknown host launch"))?;
        if crate::launch_store::receipt(ledger, &ack.execution.request_id)?
            .is_some_and(|value| value.get("failed").is_some())
        {
            return Err(crate::unit_transport::conflict(
                "refused launch cannot acknowledge a return",
            ));
        }
        if progress.stopped.is_some() {
            return Err(crate::unit_transport::conflict(
                "stopped launch cannot acknowledge a return",
            ));
        }
        let pane = progress
            .pane
            .as_deref()
            .ok_or_else(|| crate::unit_transport::conflict("launch has no pane"))?;
        if std::env::var("HERDR_PANE_ID").ok().as_deref() != Some(pane) {
            return Err(crate::unit_transport::conflict(
                "terminal acknowledgement requires the worker pane",
            ));
        }
        if terminal(shell, pane)?.as_str() != progress.terminal.as_deref().unwrap_or_default() {
            return Err(crate::unit_transport::conflict("launch terminal changed"));
        }
        if let Some(saved) = &progress.terminal_receipt {
            if saved.ack != *ack {
                return Err(crate::unit_transport::conflict(
                    "terminal acknowledgement changed",
                ));
            }
            return Ok(saved.clone());
        }
        if !progress.attempted {
            return Err(crate::unit_transport::conflict("worker was not launched"));
        }
        let seed = progress
            .request
            .unit
            .as_ref()
            .ok_or_else(|| crate::unit_transport::conflict("not a seeded launch"))?;
        let agent = crate::probe::agent_list(shell)?
            .into_iter()
            .find(|a| a.pane == pane)
            .ok_or_else(|| crate::unit_transport::conflict("worker session unavailable"))?;
        let Action::Agent { name, .. } = &progress.request.action else {
            return Err(crate::unit_transport::conflict("not an agent launch"));
        };
        if agent.agent.as_deref() != Some("pi")
            || agent.terminal_id != progress.terminal
            || agent.name.as_deref() != Some(name.as_str())
        {
            return Err(crate::unit_transport::conflict(
                "worker session identity changed",
            ));
        }
        let path = agent
            .transcript
            .as_deref()
            .ok_or_else(|| crate::unit_transport::conflict("worker transcript unavailable"))?;
        let receipt = crate::unit_reply::capture(ledger, &progress.request, seed, ack, path)?;
        progress.terminal_receipt = Some(receipt.clone());
        finish_progress(ledger, &mut progress)?;
        Ok(receipt)
    })
}

/// One execution's answer in a batched host read. Exactly one of `evidence`, `invalid`
/// and `failed` describes the outcome; all empty means the host has no evidence yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReceiptEntry {
    pub request_id: String,
    pub evidence: Option<crate::unit_reply::HostEvidence>,
    /// The host rejected this request's evidence; the text is dogsled's own rejection.
    pub invalid: Option<String>,
    /// The host could not read this request's evidence, such as a storage failure.
    pub failed: Option<String>,
}

/// The input of `host unit-receipts`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionsInput {
    pub executions: Vec<crate::unit_transport::ExecutionRef>,
}

/// Peer refresh reads every execution on this host in one call. Each execution is
/// read alone: one bad entry never fails its neighbours.
pub fn unit_receipts(
    ledger: &Ledger,
    shell: &dyn Shell,
    executions: &[crate::unit_transport::ExecutionRef],
) -> Vec<ReceiptEntry> {
    executions
        .iter()
        .map(|execution| {
            let mut entry = ReceiptEntry {
                request_id: execution.request_id.clone(),
                evidence: None,
                invalid: None,
                failed: None,
            };
            match unit_receipt(ledger, shell, execution) {
                Ok(evidence) => entry.evidence = evidence,
                Err(error) => match error.root() {
                    Error::Invalid(reason) => entry.invalid = Some(reason.clone()),
                    _ => entry.failed = Some(error.to_string()),
                },
            }
            entry
        })
        .collect()
}

/// Peer refresh reads immutable execution evidence, even after its pane closes.
/// A final native refusal repairs only this request's preparation, never its pane.
///
/// This host owns the proof that a confirmed worker stopped without a sealed reply. Panes
/// leave by `dogsled close`, by a crash, or by a tab closed by hand, so the proof is taken
/// here, on the next read after the pane left, under the launch lock that also orders
/// `terminal_ack`. One successful pane snapshot must show the saved pane missing or running
/// another terminal. A failed or unparsable snapshot is an error, never a stop.
pub fn unit_receipt(
    ledger: &Ledger,
    shell: &dyn Shell,
    execution: &crate::unit_transport::ExecutionRef,
) -> Result<Option<crate::unit_reply::HostEvidence>> {
    crate::jobs::validate_id(&execution.request_id)?;
    let evidence = ledger
        .child("launches")
        .with_lock(&execution.request_id, || {
            unit_receipt_locked(ledger, shell, execution)
        })?;
    if let Some(crate::unit_reply::HostEvidence::Refused(refusal)) = &evidence {
        crate::prepare::disposition::refused(ledger, shell, execution, &refusal.launch)?;
    }
    Ok(evidence)
}

pub(crate) fn unit_receipt_locked(
    ledger: &Ledger,
    shell: &dyn Shell,
    execution: &crate::unit_transport::ExecutionRef,
) -> Result<Option<crate::unit_reply::HostEvidence>> {
    use crate::unit_reply::{HostEvidence, Refusal, RefusalKind, Stopped, StoppedKind};
    (|| {
        let Some(progress) = crate::launch_store::progress(ledger, &execution.request_id)? else {
            if crate::launch_store::receipt(ledger, &execution.request_id)?
                .is_some_and(|value| value.get("failed").is_some())
            {
                return Err(crate::unit_transport::conflict(
                    "host refusal has no launch provenance",
                ));
            }
            return Ok(None);
        };
        let seed = progress
            .request
            .unit
            .as_ref()
            .ok_or_else(|| crate::unit_transport::conflict("host seed missing"))?;
        crate::unit_transport::validate_seed(seed, &progress.request.id, &progress.request.owner)?;
        if seed.execution != *execution {
            return Err(crate::unit_transport::conflict("host execution mismatch"));
        }
        let preflight = progress.preflight_failure()?;
        let receipt_file = execution.request_id.clone();
        let mut final_receipt = crate::launch_store::receipt(ledger, &receipt_file)?;
        if final_receipt.is_none()
            && let Some(failed) = preflight
        {
            let value = json!({"failed": failed});
            crate::launch_store::put_receipt(ledger, &receipt_file, &value)?;
            final_receipt = Some(value);
        }
        if let Some(value) = final_receipt
            .as_ref()
            .filter(|value| value.get("failed").is_some())
        {
            let failed = value
                .get("failed")
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| crate::unit_transport::conflict("malformed host refusal"))?;
            if value.as_object().is_none_or(|object| object.len() != 1)
                || (preflight.is_none() && !progress.attempted)
                || progress.confirmed
                || progress.terminal_receipt.is_some()
                || progress.error.as_deref() != Some(failed)
                || (preflight.is_none() && progress.pane.as_deref().is_none_or(str::is_empty))
                || (preflight.is_none() && progress.terminal.as_deref().is_none_or(str::is_empty))
                || (preflight.is_none()
                    && crate::launch_store::seed(ledger, &execution.request_id)?.as_ref()
                        != Some(seed))
            {
                return Err(crate::unit_transport::conflict(
                    "host refusal lacks consistent launch provenance",
                ));
            }
            // Do not validate the label against today's naming algorithm: old committed
            // actions and their refusal remain immutable evidence, not a new launch.
            let evidence = Refusal {
                kind: RefusalKind::Refused,
                launch: progress.request.clone(),
                failed: failed.to_owned(),
            };
            return Ok(Some(HostEvidence::Refused(Box::new(evidence))));
        }
        if let Some(receipt) = &progress.terminal_receipt {
            return Ok(Some(HostEvidence::Returned(Box::new(receipt.clone()))));
        }
        // Idempotent: a saved stop is returned again without another probe.
        if let Some(stopped) = &progress.stopped {
            return Ok(Some(HostEvidence::Stopped(Box::new(stopped.clone()))));
        }
        if final_receipt.is_some_and(|value| value.get("failed").is_some())
            || !progress.attempted
            || !progress.confirmed
        {
            return Ok(None);
        }
        let (panes, terminals) = pane_proof(shell)?;
        if !recovery::lost_pane(&progress, &panes, &terminals) {
            return Ok(None);
        }
        let stopped = Stopped {
            kind: StoppedKind::Stopped,
            launch: progress.request.clone(),
            reason: STOPPED_REASON.into(),
        };
        let mut progress = progress;
        progress.stopped = Some(stopped.clone());
        finish_progress(ledger, &mut progress)?;
        Ok(Some(HostEvidence::Stopped(Box::new(stopped))))
    })()
}

/// One pane snapshot for the stop proof. Output that does not parse is a parse error from
/// Herdr, kept apart from local storage errors; a failed or timed-out command passes through.
fn pane_proof(
    shell: &dyn Shell,
) -> Result<(
    Vec<crate::probe::Pane>,
    std::collections::BTreeMap<String, String>,
)> {
    crate::cleanup::pane_snapshot(shell).map_err(|error| match error {
        Error::Json(_) | Error::Invalid(_) => Error::Parse {
            origin: "herdr pane list".into(),
            detail: error.to_string(),
        },
        other => other,
    })
}

fn idle(shell: &dyn Shell, pane: &str) -> Result<()> {
    let info = crate::probe::process_info(shell, pane)?.ok_or_else(|| {
        Error::Invalid(format!("pane {pane} disappeared before startup"))
            .because(Cause::PaneUnavailable)
    })?;
    let shell_pid = info["shell_pid"].as_u64().ok_or_else(|| {
        Error::Invalid(format!("{pane}: no shell process identity")).because(Cause::PaneUnavailable)
    })?;
    let foreground = info["foreground_processes"].as_array().ok_or_else(|| {
        Error::Invalid(format!("{pane}: no foreground process information"))
            .because(Cause::PaneUnavailable)
    })?;
    if foreground.is_empty()
        || foreground
            .iter()
            .any(|p| p["pid"].as_u64() != Some(shell_pid))
    {
        return Err(
            Error::Invalid(format!("{pane} is busy; refusing to start another process"))
                .because(Cause::PaneBusy),
        );
    }
    Ok(())
}

fn same_terminal(shell: &dyn Shell, pane: &str, expected: &str) -> Result<()> {
    let current = terminal(shell, pane)?;
    if current != expected {
        return Err(Error::Invalid(format!("{pane}: launch terminal changed"))
            .because(Cause::PaneIdentityMismatch));
    }
    Ok(())
}

pub(crate) fn terminal(shell: &dyn Shell, pane: &str) -> Result<String> {
    let out = shell.run_ok("herdr", &["pane".into(), "list".into()])?;
    let value: Value = serde_json::from_str(&out.stdout)?;
    value
        .pointer("/result/panes")
        .and_then(Value::as_array)
        .and_then(|panes| panes.iter().find(|p| p["pane_id"] == pane))
        .and_then(|p| p["terminal_id"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            Error::Invalid(format!("{pane}: cannot establish launch terminal identity"))
                .because(Cause::PaneUnavailable)
        })
}

#[cfg(test)]
mod release_retry_tests {
    use super::*;
    use crate::hosts::{Fleet, Host};
    use crate::shell::{Fake, Output};

    struct Rig {
        ledger: Ledger,
        shell: Fake,
        policy: crate::config::Policy,
        peer: Host,
        certificate: OrdinaryRelease,
        command: String,
    }

    impl Rig {
        fn new() -> Self {
            let ledger = Ledger::temporary();
            let shell = Fake::new();
            let policy = crate::config::Policy::default();
            let peer = Host {
                id: "peer".into(),
                label: "peer".into(),
                target: Some("peer-ssh".into()),
            };
            let launch: Launch = serde_json::from_value(json!({
                "id":"refused", "action":{"type":"job", "cmd":["true"]},
                "host":"peer", "cwd":"/", "owner":"owner",
                "owner_host":crate::inbox::hostname()
            }))
            .unwrap();
            crate::admissions::put_value(
                &ledger,
                &launch.id,
                &json!({
                    "request":{"id":launch.id, "action":launch.action, "cwd":"/",
                        "owner":"owner", "owner_host":launch.owner_host},
                    "host":peer, "launch":launch, "error":"refused"
                }),
            )
            .unwrap();
            let evidence = OrdinaryEvidence {
                launch: launch.clone(),
                terminal_evidence: OrdinaryTerminal::Refused {
                    failed: "job refused".into(),
                    finished_ms: 50,
                },
            };
            let certificate =
                ordinary_certificate(&launch, evidence.terminal_evidence.clone(), 0).unwrap();
            let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![peer.clone()]);
            let remote =
                |args: &[String]| format!("ssh {}", fleet.remote_argv(&peer, args).join(" "));
            shell.on(
                &remote(&[
                    "execution-evidence".into(),
                    launch.id.clone(),
                    "--launch".into(),
                    serde_json::to_string(&launch).unwrap(),
                ]),
                &serde_json::to_string(&evidence).unwrap(),
            );
            let command = remote(&[
                "release-references".into(),
                "--input".into(),
                serde_json::to_string(&certificate).unwrap(),
            ]);
            let rig = Self {
                ledger,
                shell,
                policy,
                peer,
                certificate,
                command,
            };
            rig.fail(1, "remote command failed");
            rig
        }

        fn fleet(&self) -> Fleet<'_> {
            Fleet::cold(
                &self.shell,
                &self.ledger,
                &self.policy,
                "/".into(),
                vec![self.peer.clone()],
            )
        }

        fn fail(&self, status: i32, stderr: &str) {
            self.shell.on_output(
                &self.command,
                Output {
                    status,
                    stdout: String::new(),
                    stderr: stderr.into(),
                },
            );
        }

        fn attempts(&self) -> usize {
            self.shell
                .calls
                .lock()
                .unwrap()
                .iter()
                .filter(|call| **call == self.command)
                .count()
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.ledger.dir).unwrap();
        }
    }

    #[test]
    fn failed_release_waits_for_the_shared_backoff_and_logs_identical_errors_once() {
        let rig = Rig::new();
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        let mut now = 100;
        for attempt in 1..=8 {
            retries
                .release(&rig.fleet(), now, |line| logs.push(line))
                .unwrap();
            assert_eq!(rig.attempts(), attempt as usize);
            let next = now + crate::backoff::delay(attempt, "refused");
            for skipped in [now, now + 1, next - 1] {
                retries
                    .release(&rig.fleet(), skipped, |line| logs.push(line))
                    .unwrap();
            }
            assert_eq!(rig.attempts(), attempt as usize);
            assert_eq!(logs.len(), 1);
            assert_eq!(
                retries.failures.lock().unwrap()["refused"].backoff.next_ms,
                next
            );
            now = next;
        }
        // An explicit command or a new serve process gets an immediate attempt.
        release_owned(&rig.fleet(), &ReleaseRetries::default(), 100).unwrap();
        assert_eq!(rig.attempts(), 9);
    }

    /// The service saves a launch before it dispatches it, and the item and result after.
    /// While the dispatch holds the admission lock, the release pass leaves the launch alone.
    #[test]
    fn a_launch_whose_dispatch_holds_its_admission_is_not_released() {
        let rig = Rig::new();
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        let dispatch = rig.ledger.child("admissions").try_lock("refused").unwrap();
        retries
            .release(&rig.fleet(), 100, |line| logs.push(line))
            .unwrap();
        assert_eq!(rig.attempts(), 0);
        assert_eq!(logs, Vec::<String>::new());
        drop(dispatch);
        retries
            .release(&rig.fleet(), 100, |line| logs.push(line))
            .unwrap();
        assert_eq!(rig.attempts(), 1);
    }

    #[test]
    fn changed_errors_log_again_and_success_clears_the_failure_with_one_recovery() {
        let rig = Rig::new();
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        retries
            .release(&rig.fleet(), 100, |line| logs.push(line))
            .unwrap();
        rig.fail(255, "Connection refused");
        let changed_at = 100 + crate::backoff::delay(1, "refused");
        retries
            .release(&rig.fleet(), changed_at, |line| logs.push(line))
            .unwrap();
        assert_eq!(logs.len(), 2);
        assert_ne!(logs[0], logs[1]);
        let acknowledgement = OrdinaryReleaseAck {
            certificate: rig.certificate.clone(),
            accepted_ms: 75,
        };
        rig.shell.on(
            &rig.command,
            &serde_json::to_string(&acknowledgement).unwrap(),
        );
        let recovered_at = changed_at + crate::backoff::delay(2, "refused");
        retries
            .release(&rig.fleet(), recovered_at, |line| logs.push(line))
            .unwrap();
        assert!(retries.failures.lock().unwrap().is_empty());
        assert_eq!(logs[2], "dogsled job refusal refused: recovered");
        let attempt = crate::admissions::get(&rig.ledger, "refused")
            .unwrap()
            .unwrap();
        assert_eq!(attempt.finished_ms, Some(50));
        assert_eq!(
            attempt.ordinary_release.unwrap().acknowledgement,
            Some(acknowledgement)
        );
        retries
            .release(&rig.fleet(), recovered_at + 1, |line| logs.push(line))
            .unwrap();
        assert_eq!(logs.len(), 3);
        assert_eq!(rig.attempts(), 3);
    }

    #[test]
    fn retries_drop_admissions_that_no_longer_qualify() {
        let rig = Rig::new();
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        retries
            .release(&rig.fleet(), 100, |line| logs.push(line))
            .unwrap();
        let original = crate::admissions::value(&rig.ledger, "refused")
            .unwrap()
            .unwrap();
        for (field, value) in [("result", json!({})), ("launch", Value::Null)] {
            let mut changed = original.clone();
            changed[field] = value;
            crate::admissions::put_value(&rig.ledger, "refused", &changed).unwrap();
            retries
                .release(&rig.fleet(), 100, |line| logs.push(line))
                .unwrap();
            assert!(retries.failures.lock().unwrap().is_empty());
            crate::admissions::put_value(&rig.ledger, "refused", &original).unwrap();
            retries
                .release(&rig.fleet(), 100, |line| logs.push(line))
                .unwrap();
        }
        crate::admissions::remove(&rig.ledger, "refused").unwrap();
        retries
            .release(&rig.fleet(), 100, |line| logs.push(line))
            .unwrap();
        assert!(retries.failures.lock().unwrap().is_empty());
        assert_eq!(rig.attempts(), 3);
        assert_eq!(logs.len(), 3, "pruning does not claim recovery");
    }

    #[test]
    fn ordinary_release_waits_for_terminal_job_proof_and_retries_only_when_due() {
        let ledger = Ledger::temporary();
        let shell = crate::shell::System::default();
        let policy = crate::config::Policy::default();
        let host = Host::local();
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![host.clone()]);
        let id = "legacy-job";
        let mut job: crate::jobs::Job = serde_json::from_value(json!({
            "id":id,"cmd":["true"],"cwd":"/","host":"local","owner":"owner","pane":"child",
            "state":"working","started_ms":50
        }))
        .unwrap();
        let launch = json!({
            "id":id,"action":{"type":"job","cmd":["true"]},"host":"local","cwd":"/",
            "owner":"owner","owner_host":crate::inbox::hostname()
        });
        crate::admissions::put_value(
            &ledger,
            id,
            &json!({
                "request":{"id":id,"action":launch["action"],"cwd":"/","owner":"owner",
                    "owner_host":launch["owner_host"]},"host":host,"launch":launch,"finished_ms":60
            }),
        )
        .unwrap();
        crate::items::record(
            &ledger,
            crate::items::Item {
                id: id.into(),
                kind: "job".into(),
                host: "local".into(),
                pane: "child".into(),
                owner_pane: "owner".into(),
                created_ms: 40,
                closed_ms: Some(60),
                ..crate::items::Item::default()
            },
        )
        .unwrap();
        crate::job_store::put(&ledger, &job).unwrap();
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        for now in [100, 101] {
            refresh_job_ends(&ledger, now).unwrap();
            retries
                .release(&fleet, now, |line| logs.push(line))
                .unwrap();
        }
        assert_eq!(logs, Vec::<String>::new());
        assert!(retries.failures.lock().unwrap().is_empty());
        assert!(crate::launch_store::release(&ledger, id).unwrap().is_none());

        job.state = "idle".into();
        job.ended_ms = Some(75);
        crate::job_store::put(&ledger, &job).unwrap();
        refresh_job_ends(&ledger, 102).unwrap();
        let item = &crate::items::list(&ledger).unwrap()[0];
        assert_eq!((item.closed_ms, item.job_ended_ms), (Some(75), Some(75)));
        // The correlated job is terminal, but the launch receipt is temporarily unavailable.
        retries
            .release(&fleet, 102, |line| logs.push(line))
            .unwrap();
        assert_eq!(logs.len(), 1);
        assert!(logs[0].contains("ordinary launch receipt missing"));
        crate::launch_store::put_receipt(
            &ledger,
            id,
            &json!({
                "id":id,"host":"local","pane":"child","launch":launch
            }),
        )
        .unwrap();
        let next = 102 + crate::backoff::delay(1, id);
        retries
            .release(&fleet, next - 1, |line| logs.push(line))
            .unwrap();
        assert_eq!(logs.len(), 1);
        assert!(crate::launch_store::release(&ledger, id).unwrap().is_none());
        retries
            .release(&fleet, next, |line| logs.push(line))
            .unwrap();
        assert_eq!(
            logs[1],
            "dogsled ordinary reference release legacy-job: recovered"
        );
        assert!(crate::launch_store::release(&ledger, id).unwrap().is_some());
        let attempt = crate::admissions::get(&ledger, id).unwrap().unwrap();
        assert_eq!(attempt.finished_ms, Some(75));
        assert!(attempt.ordinary_release.unwrap().acknowledgement.is_some());
        let (_, writes) = crate::store::transaction_counts();
        retries
            .release(&fleet, next + 1, |line| logs.push(line))
            .unwrap();
        assert_eq!(logs.len(), 2);
        assert_eq!(crate::store::transaction_counts().1, writes);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn a_lost_dispatch_settles_once_its_host_proves_that_nothing_started() {
        let ledger = Ledger::temporary();
        let shell = crate::shell::System::default();
        let policy = crate::config::Policy::default();
        let host = Host::local();
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![host.clone()]);
        let origin = crate::inbox::hostname();
        // A job whose failed dispatch left a claim that its owner stopped, and an agent that
        // its host never received. A dispatch still holds one admission; a ticket queues one.
        let lost = ["stopped-job", "lost-agent"];
        let open = ["in-flight", "queued"];
        let mut tickets = Vec::new();
        for id in lost.into_iter().chain(open) {
            let validity =
                crate::jobs::issue_request_validity(&ledger, id, "owner", &origin).unwrap();
            let mut request = json!({"id":id,"cwd":"/","owner":"owner","owner_host":origin,
                "action":{"type":"job","cmd":["true"],"validity":validity}});
            if id == "lost-agent" {
                request["validity"] = json!(validity);
                request["action"] =
                    json!({"type":"agent","kind":"pi","name":"child","message":"task"});
            }
            let mut launch = request.clone();
            launch["host"] = json!("local");
            crate::admissions::put_value(
                &ledger,
                id,
                &json!({"request":request,"host":host,"launch":launch,"error":"dispatch failed"}),
            )
            .unwrap();
            if id == "stopped-job" {
                let claim: crate::jobs::Job = serde_json::from_value(json!({
                    "id":id,"cmd":["true"],"cwd":"/","host":"local","owner":"owner",
                    "pane":"pane","state":"blocked","reason":"stopped","ended_ms":90,
                    "validity":validity
                }))
                .unwrap();
                crate::job_store::put(&ledger, &claim).unwrap();
            }
            if let Some(state) = match id {
                "stopped-job" => Some("failed"),
                "queued" => Some("pending"),
                _ => None,
            } {
                tickets.push(work::Ticket {
                    id: format!("ticket-{id}"),
                    request: serde_json::from_value(request).unwrap(),
                    finished_ms: (state == "failed").then_some(95),
                    created_ms: 50,
                    state: state.into(),
                    waiting: false,
                    waiting_until_ms: None,
                    wait_reason: None,
                    notified: true,
                    result: None,
                    error: Some("dispatch failed".into()),
                    diagnostic: None,
                    retry: crate::backoff::Backoff::default(),
                });
            }
        }
        crate::store::put_tickets(&ledger, &tickets).unwrap();
        let dispatch = ledger.child("admissions").try_lock("in-flight").unwrap();
        assert!(dispatch.is_some());
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        retries
            .release(&fleet, 100, |line| logs.push(line))
            .unwrap();
        let now = crate::ledger::now_ms();
        for id in lost {
            let finished = crate::job_store::unstarted_finished(&ledger, id).unwrap();
            assert!(finished.is_some(), "{id}");
            let attempt = crate::admissions::get(&ledger, id).unwrap().unwrap();
            assert_eq!(attempt.finished_ms, finished, "{id}");
            assert!(work::settled(&ledger, id, now).unwrap(), "{id}");
        }
        for id in open {
            assert_eq!(
                crate::job_store::unstarted_finished(&ledger, id).unwrap(),
                None,
                "{id}"
            );
            assert!(!work::settled(&ledger, id, now).unwrap(), "{id}");
        }
        // The launch whose dispatch holds its admission is in flight, so it is not read.
        assert_eq!(logs.len(), 1, "{logs:?}");
        assert!(
            logs[0].starts_with("dogsled job refusal queued: "),
            "{logs:?}"
        );
        // A settled launch is no candidate: a later pass writes nothing.
        let (_, writes) = crate::store::transaction_counts();
        retries
            .release(&fleet, 100 + 3_600_000, |line| logs.push(line))
            .unwrap();
        assert_eq!(crate::store::transaction_counts().1, writes);
        drop(dispatch);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn a_lost_job_result_settles_from_its_host_record() {
        let ledger = Ledger::temporary();
        let shell = crate::shell::System::default();
        let policy = crate::config::Policy::default();
        let host = Host::local();
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![host.clone()]);
        let origin = crate::inbox::hostname();
        // Each dispatch ran its job but saved no origin result. One host saved its receipt;
        // one stopped after its wrapper started, before it saved the receipt. A dispatch
        // still holds the third admission.
        let ids = ["with-receipt", "without-receipt", "in-flight"];
        let mut launches = Vec::new();
        for id in ids {
            let validity =
                crate::jobs::issue_request_validity(&ledger, id, "owner", &origin).unwrap();
            let request = json!({"id":id,"cwd":"/","owner":"owner","owner_host":origin,
                "action":{"type":"job","cmd":["true"],"validity":validity}});
            let mut launch = request.clone();
            launch["host"] = json!("local");
            crate::admissions::put_value(
                &ledger,
                id,
                &json!({"request":request,"host":host,"launch":launch}),
            )
            .unwrap();
            let job: crate::jobs::Job = serde_json::from_value(json!({
                "id":id,"cmd":["true"],"cwd":"/","host":"local","owner":"owner",
                "pane":"pane","state":"idle","exit":0,"started_ms":80,"ended_ms":90,
                "validity":validity
            }))
            .unwrap();
            crate::job_store::put(&ledger, &job).unwrap();
            if id != "without-receipt" {
                crate::launch_store::put_receipt(
                    &ledger,
                    id,
                    &json!({"id":id,"host":"local","pane":"pane","launch":launch}),
                )
                .unwrap();
            }
            launches.push(launch);
        }
        let dispatch = ledger.child("admissions").try_lock("in-flight").unwrap();
        assert!(dispatch.is_some());
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        retries
            .release(&fleet, 100, |line| logs.push(line))
            .unwrap();
        assert_eq!(logs, Vec::<String>::new());
        let now = crate::ledger::now_ms();
        for id in ["with-receipt", "without-receipt"] {
            let attempt = crate::admissions::get(&ledger, id).unwrap().unwrap();
            assert_eq!(attempt.finished_ms, Some(90), "{id}");
            assert!(crate::launch_store::release(&ledger, id).unwrap().is_some());
            assert!(work::settled(&ledger, id, now).unwrap(), "{id}");
        }
        // The recovered receipt is the one the dispatch would have saved for that pane.
        let receipt = crate::launch_store::receipt(&ledger, "without-receipt")
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                &receipt["pane"],
                Launch::deserialize(&receipt["launch"]).unwrap(),
                &receipt["launch_confirmed_ms"]
            ),
            (
                &json!("pane"),
                Launch::deserialize(&launches[1]).unwrap(),
                &json!(80)
            )
        );
        assert!(!work::settled(&ledger, "in-flight", now).unwrap());
        assert!(
            crate::launch_store::release(&ledger, "in-flight")
                .unwrap()
                .is_none()
        );
        drop(dispatch);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn a_lost_agent_result_settles_from_its_host_record() {
        let ledger = Ledger::temporary();
        let shell = Fake::new();
        let policy = crate::config::Policy::default();
        let host = Host::local();
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![host.clone()]);
        let origin = crate::inbox::hostname();
        // Each dispatch started its agent but saved no origin result. A new terminal reuses
        // the first agent's pane ID; the second agent still runs.
        shell.on(
            "herdr pane list",
            &json!({"result":{"panes":[
                {"pane_id":"w1:p1","terminal_id":"new-terminal"},
                {"pane_id":"w1:p2","terminal_id":"running-terminal"}
            ]}})
            .to_string(),
        );
        for (id, pane) in [("ended", "w1:p1"), ("running", "w1:p2")] {
            let validity =
                crate::jobs::issue_request_validity(&ledger, id, "owner", &origin).unwrap();
            let request = json!({"id":id,"validity":validity,"cwd":"/","owner":"owner",
                "owner_host":origin,"action":{"type":"agent","kind":"pi","name":id,"message":"go"}});
            let mut launch = request.clone();
            launch["host"] = json!("local");
            crate::admissions::put_value(
                &ledger,
                id,
                &json!({"request":request,"host":host,"launch":launch}),
            )
            .unwrap();
            crate::launch_store::put_progress_value(
                &ledger,
                id,
                &json!({"request":launch,"pane":pane,"terminal":format!("{id}-terminal"),
                    "attempted":true,"confirmed":true,"result":{}}),
            )
            .unwrap();
        }
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        retries
            .release(&fleet, 100, |line| logs.push(line))
            .unwrap();
        let now = crate::ledger::now_ms();
        let closed = crate::launch_store::progress(&ledger, "ended")
            .unwrap()
            .unwrap()
            .closed_ms;
        assert!(closed.is_some());
        let attempt = crate::admissions::get(&ledger, "ended").unwrap().unwrap();
        assert_eq!(attempt.finished_ms, closed);
        assert!(
            crate::launch_store::release(&ledger, "ended")
                .unwrap()
                .is_some()
        );
        assert!(work::settled(&ledger, "ended", now).unwrap());
        // A running agent has no terminal record, and its host refuses no-start.
        assert_eq!(logs.len(), 1, "{logs:?}");
        assert!(logs[0].starts_with("dogsled lost agent launch running: "));
        let running = crate::launch_store::progress(&ledger, "running")
            .unwrap()
            .unwrap();
        assert_eq!(running.closed_ms, None);
        assert!(!work::settled(&ledger, "running", now).unwrap());
        assert!(
            crate::launch_store::release(&ledger, "running")
                .unwrap()
                .is_none()
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn a_closed_agent_whose_branch_is_gone_releases_and_retires_its_branch() {
        let ledger = Ledger::temporary();
        let shell = Fake::new();
        let policy = crate::config::Policy::default();
        let host = Host::local();
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![host.clone()]);
        let origin = crate::inbox::hostname();
        shell.on(
            "herdr pane list",
            &json!({"result":{"panes":[]}}).to_string(),
        );
        // The owner closed both children. One branch is gone locally and on origin, and the
        // other still has work to land.
        for (id, pane, gone) in [("gone", "w1:p1", Some(70)), ("open", "w1:p2", None)] {
            let validity =
                crate::jobs::issue_request_validity(&ledger, id, "owner", &origin).unwrap();
            let request = json!({"id":id,"validity":validity,"cwd":"/","owner":"owner",
                "owner_host":origin,"action":{"type":"agent","kind":"pi","name":id,"message":"go"}});
            let mut launch = request.clone();
            launch["host"] = json!("local");
            crate::admissions::put_value(
                &ledger,
                id,
                &json!({"request":request,"host":host,"launch":launch,"result":{"pane":pane}}),
            )
            .unwrap();
            crate::launch_store::put_progress_value(
                &ledger,
                id,
                &json!({"request":launch,"pane":pane,"terminal":format!("{id}-terminal"),
                    "attempted":true,"confirmed":true,"result":{}}),
            )
            .unwrap();
            crate::items::record(
                &ledger,
                crate::items::Item {
                    id: id.into(),
                    kind: "agent".into(),
                    host: "local".into(),
                    pane: pane.into(),
                    owner_pane: "owner".into(),
                    created_ms: 40,
                    closed_ms: Some(60),
                    branch_checked_ms: gone,
                    branch: Some(crate::done::Branch {
                        repo: "/repo".into(),
                        name: format!("feat/{id}"),
                        ahead: 1,
                        landed: false,
                        gone,
                    }),
                    ..crate::items::Item::default()
                },
            )
            .unwrap();
        }
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        retries
            .release(&fleet, 100, |line| logs.push(line))
            .unwrap();
        assert_eq!(logs, Vec::<String>::new());
        assert!(
            crate::launch_store::release(&ledger, "gone")
                .unwrap()
                .is_some()
        );
        assert!(
            crate::launch_store::release(&ledger, "open")
                .unwrap()
                .is_none()
        );
        crate::items::retire_gone_branches(&ledger, crate::ledger::now_ms(), None).unwrap();
        let items = crate::items::list(&ledger).unwrap();
        let branch = |id: &str| {
            let item = items.iter().find(|item| item.id == id).unwrap();
            (
                item.branch.as_ref().map(|b| b.name.clone()),
                item.branch_retired.clone(),
            )
        };
        assert_eq!(branch("gone"), (None, Some("feat/gone".into())));
        assert_eq!(branch("open"), (Some("feat/open".into()), None));
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn a_closed_agent_without_its_done_reply_releases_from_its_host_record() {
        let ledger = Ledger::temporary();
        let shell = Fake::new();
        let policy = crate::config::Policy::default();
        let host = Host::local();
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![host.clone()]);
        let origin = crate::inbox::hostname();
        // The owner closed each child before its done reply. One close saved a recovery.
        // The host refused one close, and that agent still runs.
        shell.on(
            "herdr pane list",
            &json!({"result":{"panes":[{"pane_id":"w1:p3","terminal_id":"running-terminal"}]}})
                .to_string(),
        );
        for (id, pane) in [
            ("closed", "w1:p1"),
            ("recovered", "w1:p2"),
            ("running", "w1:p3"),
        ] {
            let validity =
                crate::jobs::issue_request_validity(&ledger, id, "owner", &origin).unwrap();
            let request = json!({"id":id,"validity":validity,"cwd":"/","owner":"owner",
                "owner_host":origin,"action":{"type":"agent","kind":"pi","name":id,"message":"go"}});
            let mut launch = request.clone();
            launch["host"] = json!("local");
            crate::admissions::put_value(
                &ledger,
                id,
                &json!({"request":request,"host":host,"launch":launch,"result":{"pane":pane}}),
            )
            .unwrap();
            crate::launch_store::put_progress_value(
                &ledger,
                id,
                &json!({"request":launch,"pane":pane,"terminal":format!("{id}-terminal"),
                    "attempted":true,"confirmed":true,"result":{}}),
            )
            .unwrap();
            crate::items::record(
                &ledger,
                crate::items::Item {
                    id: id.into(),
                    kind: "agent".into(),
                    host: "local".into(),
                    pane: pane.into(),
                    owner_pane: "owner".into(),
                    created_ms: 40,
                    closed_ms: Some(60),
                    recovery: (id == "recovered").then(|| crate::preservation::Recovery {
                        host: "local".into(),
                        repository: "/repo".into(),
                        id: "saved".into(),
                        pinned_oid: "head".into(),
                        predecessors: Vec::new(),
                        operation: "close".into(),
                        item: Some(id.into()),
                    }),
                    ..crate::items::Item::default()
                },
            )
            .unwrap();
        }
        let retries = ReleaseRetries::default();
        let mut logs = Vec::new();
        retries
            .release(&fleet, 100, |line| logs.push(line))
            .unwrap();
        for id in ["closed", "recovered"] {
            let progress = crate::launch_store::progress(&ledger, id).unwrap().unwrap();
            assert!(progress.closed_ms.is_some(), "{id}");
            assert!(
                crate::launch_store::release(&ledger, id).unwrap().is_some(),
                "{id}"
            );
        }
        // The item's recovery stays with it.
        let items = crate::items::list(&ledger).unwrap();
        let recovered = items.iter().find(|item| item.id == "recovered").unwrap();
        assert_eq!(
            recovered.recovery.as_ref().map(|r| r.id.as_str()),
            Some("saved")
        );
        // A running agent has no terminal record, so it keeps its references.
        assert_eq!(logs.len(), 1, "{logs:?}");
        assert!(
            logs[0].starts_with("dogsled ordinary reference release running: "),
            "{logs:?}"
        );
        let running = crate::launch_store::progress(&ledger, "running")
            .unwrap()
            .unwrap();
        assert_eq!(running.closed_ms, None);
        assert!(
            crate::launch_store::release(&ledger, "running")
                .unwrap()
                .is_none()
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn admission_and_retention_share_one_release_schedule() {
        let rig = Rig::new();
        let retries = std::sync::Arc::new(ReleaseRetries::default());
        let fleet = rig.fleet();
        let admission = crate::observation::captured_actions(&fleet, 100).unwrap();
        let retention = std::sync::Arc::clone(&retries);
        work::tick(&admission, &retries, 100).unwrap();
        assert_eq!(rig.attempts(), 1);
        release_owned(&fleet, &retention, 100).unwrap();
        release_owned(
            &fleet,
            &retention,
            100 + crate::backoff::delay(1, "refused") - 1,
        )
        .unwrap();
        assert_eq!(rig.attempts(), 1);
        let next = 100 + crate::backoff::delay(1, "refused");
        release_owned(&fleet, &retention, next).unwrap();
        work::tick(&admission, &retries, next).unwrap();
        assert_eq!(rig.attempts(), 2);
    }
}

#[cfg(test)]
mod receipt_tests {
    use super::*;
    use crate::unit_transport::ExecutionRef;

    fn execution(request_id: &str) -> ExecutionRef {
        ExecutionRef {
            executor: "dogsled".into(),
            owner_id: "owner".into(),
            request_id: request_id.into(),
        }
    }

    /// Competing launch records contradict each other. They prove neither a launch nor its
    /// absence, so they get their own name and never read as "nothing was launched".
    #[test]
    fn competing_launch_records_are_ambiguous_not_missing() {
        let dir = std::env::temp_dir().join(crate::ledger::new_id());
        let ledger = Ledger::new(dir.clone());
        for id in ["first", "second"] {
            crate::launch_store::put_progress_value(
                &ledger,
                id,
                &json!({
                    "request":{"id":id,"action":{"type":"agent","kind":"pi","name":"worker",
                        "message":"go"},"host":"local","cwd":"/checkout","pane":"w2:p2",
                        "terminal":"term_shell","owner":"w1:p1"},
                    "pane":"w2:p2","terminal":"term_shell","attempted":true,"confirmed":true,
                    "result":{},"error":null
                }),
            )
            .unwrap();
        }
        assert_eq!(
            progress(&ledger, "w2:p2", Some("term_shell")).unwrap(),
            LaunchProgress::Ambiguous
        );
        // One record names the pane: the launch is proved.
        crate::launch_store::remove(&ledger, crate::launch_store::Record::Progress, "second")
            .unwrap();
        assert_eq!(
            progress(&ledger, "w2:p2", Some("term_shell")).unwrap(),
            LaunchProgress::Confirmed
        );
        // No record names the pane: no launch is proved.
        crate::launch_store::remove(&ledger, crate::launch_store::Record::Progress, "first")
            .unwrap();
        assert_eq!(
            progress(&ledger, "w2:p2", Some("term_shell")).unwrap(),
            LaunchProgress::None
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn unit_receipts_answers_each_execution_without_failing_neighbours() {
        let dir = std::env::temp_dir().join(crate::ledger::new_id());
        let ledger = Ledger::new(dir.clone());
        // Malformed persisted bytes are an isolated storage failure.
        crate::store::write(&ledger, |tx| {
            tx.execute("INSERT INTO launch_progress (id, request_message, owner, host, attempted, confirmed, result_message) VALUES (?1, ?2, ?3, ?4, 0, 0, ?2)", rusqlite::params!["r-broken", b"{".as_slice(), "owner", "local"])?;
            Ok(())
        }).unwrap();
        let executions = [
            execution("r-first"),
            execution("../escape"),
            execution("r-broken"),
            execution("r-last"),
        ];
        let entries = unit_receipts(&ledger, &crate::shell::Fake::new(), &executions);
        let ids: Vec<_> = entries.iter().map(|e| e.request_id.as_str()).collect();
        assert_eq!(ids, ["r-first", "../escape", "r-broken", "r-last"]);
        for quiet in [&entries[0], &entries[3]] {
            assert_eq!(
                (&quiet.evidence, &quiet.invalid, &quiet.failed),
                (&None, &None, &None)
            );
        }
        assert_eq!(entries[1].invalid.as_deref(), Some("invalid job id"));
        assert!(entries[1].evidence.is_none() && entries[1].failed.is_none());
        assert!(entries[2].failed.is_some(), "{:?}", entries[2]);
        assert!(entries[2].evidence.is_none() && entries[2].invalid.is_none());
        let wire = serde_json::to_value(&entries[1]).unwrap();
        assert_eq!(
            wire,
            json!({"requestId":"../escape","evidence":null,"invalid":"invalid job id","failed":null})
        );
        assert_eq!(
            serde_json::from_value::<ReceiptEntry>(wire).unwrap(),
            entries[1]
        );
        std::fs::remove_dir_all(dir).ok();
    }
}
