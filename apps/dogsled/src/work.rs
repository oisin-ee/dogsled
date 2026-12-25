//! Placement-backed actions, pane creation, and caller-owned admission tickets.

use std::collections::{BTreeMap, BTreeSet};

mod placement;

fn placement(
    fleet: &ActionFleet,
    request: &Request,
    host: Option<&str>,
    now: u64,
) -> Result<Placement> {
    let validity = request_validity(fleet.ledger, request)?;
    let placed = commands::place_with(fleet, host, &request.id, now, validity, Some(request))
        .map_err(prelaunch_error)?;
    if let Placement::Full { hosts, .. } = &placed {
        defer(fleet, request, hosts, now)?;
    }
    Ok(placed)
}

#[cfg(test)]
#[path = "work_tests/ticket_update.rs"]
mod ticket_update_tests;
pub(crate) use placement::{
    PlacementPhase, PlacementProgress, resume as resume_placement,
    undisposed_failure as undisposed_placement_failure,
    validate_completion as validate_placement_completion,
};

use crate::checkout::Repository;
use crate::commands::{self, Placement};
use crate::diagnostic::Cause;
use crate::error::{Error, Result};
use crate::hosts::{ActionFleet, Fleet, Host};
use crate::items::{self, Item};
use crate::jobs::{self, Job};
use crate::ledger::{Ledger, new_id};
use crate::shell::{Shell, quote};
use crate::worktree::Linked;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Action {
    Place,
    Job {
        cmd: Vec<String>,
        timeout_ms: Option<u64>,
        idle_timeout_ms: Option<u64>,
        /// The request's own creation time, stamped once at its origin.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        validity: Option<crate::jobs::Validity>,
    },
    Agent {
        kind: String,
        name: String,
        message: String,
        /// A Pi profile, resolved on the launch host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
}

/// The harnesses that take their first task as a launch argument.
pub const KINDS: [&str; 3] = ["pi", "claude", "codex"];
/// Launch attempts before a ticket fails.
const LAUNCH_TRIES: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    /// Immutable origin validity, outside the action replaced by unit commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validity: Option<jobs::Validity>,
    pub action: Action,
    pub host: Option<String>,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub cwd: String,
    pub repository: Option<Repository>,
    pub workspace: Option<String>,
    pub workspace_name: Option<String>,
    pub owner: String,
    /// The hostname of the machine where `owner` asked for the work. A pane ID is unique
    /// only on its own host. Requests written before this field have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_host: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validity: Option<jobs::Validity>,
    /// New launch receipts retain this format marker inside their saved request.
    #[serde(
        default,
        deserialize_with = "crate::prepare::receipt_version",
        skip_serializing_if = "Option::is_none"
    )]
    pub preparation_protocol: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparation: Option<Box<crate::prepare::disposition::Binding>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<crate::unit_transport::Seed>,
    pub action: Action,
    pub host: String,
    pub cwd: String,
    pub pane: Option<String>,
    /// Terminal identity captured by preparation, before transport to this host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    pub workspace: Option<String>,
    pub workspace_name: Option<String>,
    pub owner: String,
    /// The originating owner's hostname, copied from its request. Launch records written
    /// before this field have none, and nothing can prove their owner's host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_host: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ticket {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<u64>,
    pub request: Request,
    pub created_ms: u64,
    pub state: String,
    pub waiting: bool,
    pub waiting_until_ms: Option<u64>,
    /// The last host reservation refusals, not a later status snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_reason: Option<String>,
    pub notified: bool,
    pub result: Option<Value>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<crate::diagnostic::Diagnostic>,
    /// Failed launch attempts, and when the next may run.
    #[serde(default)]
    pub retry: crate::backoff::Backoff,
}

pub(crate) fn queue_records(ledger: &Ledger) -> Result<Vec<Value>> {
    crate::store::read(ledger, |tx| {
        crate::tables::tickets(tx)?
            .into_iter()
            .map(|ticket| Ok(serde_json::to_value(ticket)?))
            .collect()
    })
}

/// Whether a ticket was queued for request `id`.
pub(crate) fn queued_request(ledger: &Ledger, id: &str) -> Result<bool> {
    crate::store::read(ledger, |tx| crate::tables::queued_request(tx, id))
}

/// The queue inside the caller's write transaction, as `queue` would return it.
fn tickets_in(tx: &rusqlite::Transaction<'_>) -> Result<Vec<Ticket>> {
    let mut tickets = crate::tables::tickets(tx)?;
    for ticket in &mut tickets {
        end_expired_wait(ticket);
    }
    Ok(tickets)
}

/// Read the queue, change it, and save it in one write transaction.
fn change_queue<T>(
    ledger: &Ledger,
    change: impl FnOnce(&rusqlite::Transaction<'_>, &mut Vec<Ticket>) -> Result<(T, bool)>,
) -> Result<T> {
    crate::store::write(ledger, |tx| {
        let mut tickets = tickets_in(tx)?;
        let (result, changed) = change(tx, &mut tickets)?;
        if changed {
            crate::tables::sync_tickets(tx, &tickets)?;
        }
        Ok(result)
    })
}

/// Job tickets expire only with a conclusively terminal local job record. Missing
/// execution evidence and unsettled tickets are kept. Orphan sidecars expire only
/// without a ticket, job record, or launch receipt.
pub(crate) fn expire_requests(ledger: &Ledger, now: u64) -> Result<()> {
    expire_admissions(ledger, now)?;
    // Only a ticket or a sidecar older than the record window can be due.
    let cutoff = now.saturating_sub(jobs::RECORD_KEEP_MS);
    crate::store::write(ledger, |tx| {
        for ticket in &crate::tables::tickets_finished_before(tx, cutoff)? {
            let cancelled_without_admission =
                cancellation(ledger, &ticket.request)?.is_some_and(|saved| {
                    saved.completion_version == Some(1)
                        && saved.finished_ms.is_some()
                        && saved.admission.is_none()
                        && saved.intent.is_none()
                        && saved.release == "not_needed"
                        && saved.outcome == crate::prepare::disposition::Outcome::NotStarted
                });
            let terminal_job = matches!(ticket.request.action, Action::Job { .. })
                && jobs::record(ledger, &ticket.request.id)?
                    .is_some_and(|job| matches!(jobs::expiry(&job, now), jobs::Expiry::Record));
            if (terminal_job || cancelled_without_admission)
                && matches!(ticket.state.as_str(), "admitted" | "failed" | "cancelled")
                && ticket_completion_in(ledger, tx, ticket)?
                    .is_some_and(|finished| now.saturating_sub(finished) > jobs::RECORD_KEEP_MS)
            {
                if cancellation(ledger, &ticket.request)?
                    .is_some_and(|saved| saved.release == "pending")
                {
                    continue;
                }
                crate::tables::remove_ticket(tx, &ticket.id)?;
                crate::job_store::remove_cancellation_in(tx, &ticket.request.id)?;
            }
        }
        expire_request_sidecars(ledger, tx, now, cutoff)
    })
}

fn expire_request_sidecars(
    ledger: &Ledger,
    tx: &rusqlite::Transaction<'_>,
    now: u64,
    cutoff: u64,
) -> Result<()> {
    for id in crate::job_store::validities_before(tx, cutoff)? {
        let id = id.as_str();
        let admission_owner = crate::admissions::exists(ledger, id)?;
        if admission_owner
            || crate::lead_store::exists_in(tx, id)?
            || crate::preparation_store::exists(ledger, id)?
            || crate::launch_store::exists(ledger, id)?
            || crate::tables::queued_request(tx, id)?
            || crate::launch_store::receipt(ledger, id)?.is_some()
        {
            continue;
        }
        crate::job_store::expire_validity_in(tx, id, now)?;
        crate::leads::deliveries::expire_in(tx, id)?;
    }
    Ok(())
}

/// Positive release proof is independent of settlement delivery. Callers that mutate
/// custody-dependent records hold custody while using this predicate.
pub(crate) fn references_released(ledger: &Ledger, id: &str) -> Result<bool> {
    if shared_reference_hold(ledger, id)?.is_some() {
        return Ok(false);
    }
    let attempt = crate::admissions::get(ledger, id)?;
    Ok(owner_reference_hold(ledger, id, attempt.as_ref())?.is_none())
}

fn shared_reference_hold(ledger: &Ledger, id: &str) -> Result<Option<&'static str>> {
    shared_hold_from(
        || crate::prepare::held(ledger, id),
        || {
            Ok(
                crate::store::read(ledger, |tx| crate::tables::ticket_by_request(tx, id))?
                    .is_some_and(|ticket| active_ticket(&ticket, id)),
            )
        },
        || {
            Ok(crate::preservation::operations(ledger)?
                .iter()
                .filter(|op| active_preservation(op))
                .any(|operation| {
                    operation.expectation.launch.as_deref() == Some(id)
                        || operation
                            .expectation
                            .request
                            .as_ref()
                            .is_some_and(|request| request.item == id)
                        || operation
                            .expectation
                            .owners
                            .iter()
                            .any(|owner| owner.item == id)
                }))
        },
    )
}

fn active_ticket(ticket: &Ticket, id: &str) -> bool {
    ticket.request.id == id && matches!(ticket.state.as_str(), "pending" | "admitting")
}

fn active_preservation(operation: &crate::preservation::Operation) -> bool {
    !matches!(
        operation.stage,
        crate::preservation::Stage::Removed | crate::preservation::Stage::Finished
    )
}

fn shared_hold_from(
    preparation: impl FnOnce() -> Result<bool>,
    ticket: impl FnOnce() -> Result<bool>,
    preservation: impl FnOnce() -> Result<bool>,
) -> Result<Option<&'static str>> {
    if preparation()? {
        return Ok(Some("preparation claim is still held"));
    }
    if ticket()? {
        return Ok(Some("admission ticket is still active"));
    }
    if preservation()? {
        return Ok(Some("preservation operation is still active"));
    }
    Ok(None)
}

fn owner_reference_hold(
    ledger: &Ledger,
    id: &str,
    attempt: Option<&Attempt>,
) -> Result<Option<&'static str>> {
    owner_reference_hold_from(ledger, id, attempt, None)
}

fn owner_reference_hold_from(
    ledger: &Ledger,
    id: &str,
    attempt: Option<&Attempt>,
    snapshot: Option<&SettlementSnapshot>,
) -> Result<Option<&'static str>> {
    let Some(attempt) = attempt else {
        return Ok((!host_references_released(ledger, id, snapshot)?)
            .then_some("missing release proof for current host custody"));
    };
    let request: Request = serde_json::from_value(attempt.request.clone())?;
    if request.id != id {
        return Err(crate::unit_transport::conflict(
            "retention admission identity changed",
        ));
    }
    let cancellation = settlement_cancellation(ledger, &request, snapshot)?;
    if let Some(saved) = &cancellation
        && (saved.release == "pending"
            || (matches!(request.action, Action::Job { .. })
                && saved.outcome == crate::prepare::disposition::Outcome::NotStarted
                && settlement_unstarted(ledger, id, snapshot)?.is_none()))
    {
        return Ok(Some("missing cancellation release proof"));
    }
    if let Some(unit) = &attempt.unit {
        return Ok(
            (!unit_references_released(ledger, id, attempt, unit, snapshot)?).then_some(
                "missing release proof for the current unit binding, terminal evidence or custody",
            ),
        );
    }
    if let Some(placement) = &attempt.placement {
        // The origin saves its selection before it asks any host, and a host that declines
        // keeps no grant. A placement cancelled while recorded has no grant to complete.
        // One cancelled while selecting has none once the asked host fenced the request:
        // that host refuses the fence while it holds a grant, and every later grant after it.
        if cancellation.is_some()
            && match placement.phase {
                PlacementPhase::Recorded => true,
                PlacementPhase::SelectionPending { .. } => {
                    settlement_unstarted(ledger, id, snapshot)?.is_some()
                }
                _ => false,
            }
        {
            return Ok(None);
        }
        if placement.completion_ack != Some(true) {
            return Ok(Some("missing placement completion acknowledgement"));
        }
        let Some(grant) = placement.terminal_grant() else {
            return Ok(Some("missing terminal placement grant"));
        };
        placement::validate_attempt_completion(grant, attempt)?;
        return Ok(None);
    }
    if let Some(intent) = &attempt.ordinary_release {
        intent.certificate.validate()?;
        let acknowledged = intent
            .acknowledgement
            .as_ref()
            .is_some_and(|ack| ack.certificate == intent.certificate);
        let custody =
            settlement_custody(ledger, id, snapshot)?.map_or(0, |custody| custody.revision);
        return Ok(
            (!acknowledged || custody != intent.certificate.custody_revision)
                .then_some("missing ordinary release acknowledgement for current custody"),
        );
    }
    if confirmed_unstarted(ledger, id, attempt, snapshot)? {
        return Ok(None);
    }
    Ok((attempt.launch.is_some()
        || completion_from_admission_with(ledger, id, attempt, snapshot)?.is_none())
    .then_some("missing ordinary release certificate"))
}

/// An ordinary launch that ended without a result, whose host then confirmed that it never
/// started. The origin saved that no-start completion as the admission's own, and a launch
/// that never started holds no reference to release.
fn confirmed_unstarted(
    ledger: &Ledger,
    id: &str,
    attempt: &Attempt,
    snapshot: Option<&SettlementSnapshot>,
) -> Result<bool> {
    Ok(attempt.launch.is_some()
        && attempt.result.is_none()
        && attempt.unit.is_none()
        && attempt.placement.is_none()
        && attempt.ordinary_release.is_none()
        && attempt.finished_ms.is_some()
        && settlement_unstarted(ledger, id, snapshot)? == attempt.finished_ms)
}

fn unit_references_released(
    ledger: &Ledger,
    id: &str,
    attempt: &Attempt,
    unit: &crate::unit_request::Prepared,
    snapshot: Option<&SettlementSnapshot>,
) -> Result<bool> {
    let Some(intent) = &unit.reference_release else {
        return Ok(attempt.launch.is_none()
            && unit.abandoned.is_some()
            && unit.returned.is_none()
            && unit.stopped.is_none()
            && unit.settlement_ack.is_some()
            && settlement_custody(ledger, id, snapshot)?.is_none());
    };
    let Some(ack) = &intent.acknowledgement else {
        return Ok(false);
    };
    intent.certificate.validate()?;
    if ack.certificate != intent.certificate
        || intent.certificate.execution.request_id != id
        || intent.certificate.execution != unit.execution
        || attempt.launch.as_ref() != Some(&intent.certificate.launch)
        || settlement_custody(ledger, id, snapshot)?.map_or(0, |custody| custody.revision)
            != intent.certificate.custody_revision
    {
        return Ok(false);
    }
    Ok(match &intent.certificate.terminal_evidence {
        crate::unit_reply::HostEvidence::Returned(receipt) => {
            unit.returned.is_some()
                && unit.stopped.is_none()
                && unit.abandoned.is_none()
                && unit.terminal_receipt.as_ref() == Some(receipt.as_ref())
        }
        crate::unit_reply::HostEvidence::Stopped(_) => {
            unit.stopped.is_some() && unit.returned.is_none() && unit.abandoned.is_none()
        }
        crate::unit_reply::HostEvidence::Refused(_) => {
            unit.abandoned.is_some() && unit.returned.is_none() && unit.stopped.is_none()
        }
    })
}

fn host_references_released(
    ledger: &Ledger,
    id: &str,
    snapshot: Option<&SettlementSnapshot>,
) -> Result<bool> {
    let custody = settlement_custody(ledger, id, snapshot)?;
    if custody
        .as_ref()
        .is_none_or(crate::custody::Custody::is_unclaimed)
    {
        return Ok(true);
    }
    let revision = custody.map_or(0, |custody| custody.revision);
    let source = snapshot
        .map(|snapshot| crate::launch::RetentionEvidence::captured(ledger, &snapshot.launch));
    if let Some(release) = source.map_or_else(
        || Ok(crate::launch_store::release(ledger, id)?.map(std::borrow::Cow::Owned)),
        |source| source.ordinary(id),
    )? {
        release.certificate.validate()?;
        return Ok(
            release.certificate.launch.id == id && release.certificate.custody_revision == revision
        );
    }
    if let Some(release) = source.map_or_else(
        || Ok(crate::launch_store::reference_release(ledger, id)?.map(std::borrow::Cow::Owned)),
        |source| source.seeded(id),
    )? {
        release.certificate.validate()?;
        return Ok(
            release.certificate.launch.id == id && release.certificate.custody_revision == revision
        );
    }
    Ok(false)
}

/// Preserve conclusive job evidence before the job owner removes its bounded record.
pub(crate) fn job_finished(ledger: &Ledger, job: &Job) -> Result<()> {
    // The caller holds launch before job, just like dispatch.
    {
        let file = job.id.clone();
        if let Some(mut receipt) = crate::launch_store::receipt(ledger, &file)? {
            let Some(launch) = receipt.get("launch") else {
                return Ok(());
            };
            let launch: Launch = serde_json::from_value(launch.clone())?;
            if launch.id != job.id
                || launch.host != job.host
                || receipt["id"] != job.id
                || receipt["host"] != job.host
            {
                // A mismatched historical reader cannot extend the Job record window.
                return Ok(());
            }
            receipt["terminal_job"] = serde_json::to_value(job)?;
            crate::launch_store::put_receipt(ledger, &file, &receipt)?;
        }
        Ok(())
    }
}

fn expire_admissions(ledger: &Ledger, now: u64) -> Result<()> {
    // Only an admission that finished more than the record window ago can be due.
    let cutoff = now.saturating_sub(jobs::RECORD_KEEP_MS);
    for id in crate::admissions::finished_before(ledger, cutoff)? {
        let id = id.as_str();
        if jobs::validate_id(id).is_err() {
            continue;
        }
        let outcome = (|| {
            let Some(attempt) = crate::admissions::get(ledger, id)? else {
                return Ok(());
            };
            // Few admissions are due on a pass, so one that is not due skips both locks.
            // The locked pass decides again.
            if completion_from_admission(ledger, id, &attempt)?
                .is_none_or(|finished| now.saturating_sub(finished) <= jobs::RECORD_KEEP_MS)
            {
                return Ok(());
            }
            let request: Request = serde_json::from_value(attempt.request)?;
            // Same-origin preparation discovery takes this gate before publication.
            let owner = format!(
                "owner-{}",
                crate::unit_transport::digest_hex(request.owner.as_bytes())
            );
            crate::admissions::lock(ledger, &owner, || {
                crate::admissions::lock(ledger, id, || expire_admission(ledger, id, now))
            })
        })();
        if let Err(error) = outcome {
            eprintln!("dogsled admission expiry: {id}: {error}");
        }
    }
    Ok(())
}

fn expire_admission(ledger: &Ledger, id: &str, now: u64) -> Result<()> {
    if admission_completion(ledger, id)?
        .is_none_or(|finished| now.saturating_sub(finished) <= jobs::RECORD_KEEP_MS)
        || !references_released(ledger, id)?
    {
        return Ok(());
    }
    if items::retained(ledger, id, now)? {
        return Ok(());
    }
    let receipts = ledger.child("preparation-receipts");
    receipts.with_lock(id, || {
        if !crate::prepare::retention_ready(ledger, id, now)? {
            return Ok(());
        }
        crate::done::expire(ledger, now)?;
        items::expire(ledger, now)?;
        if !crate::launch::expire_request(ledger, id, now)? {
            return Ok(());
        }
        if !crate::node::expire_grant(ledger, id, now)? {
            return Ok(());
        }
        crate::prepare::expire_record(ledger, id, now)?;
        commands::expire_selection(ledger, id)?;
        change_queue(ledger, |tx, tickets| {
            for ticket in tickets.iter().filter(|ticket| ticket.request.id == id) {
                if ticket_completion_in(ledger, tx, ticket)?
                    .is_none_or(|finished| now.saturating_sub(finished) <= jobs::RECORD_KEEP_MS)
                {
                    return Ok(((), false));
                }
            }
            tickets.retain(|ticket| ticket.request.id != id);
            crate::job_store::remove_cancellation_in(tx, id)?;
            crate::admissions::remove_in(tx, id)?;
            Ok(((), true))
        })?;
        crate::custody::locked(ledger, id, |_| crate::custody::forget_released(ledger, id))
    })
}

/// When a terminal ticket finished, checked inside the caller's write transaction.
fn ticket_completion_in(
    ledger: &Ledger,
    tx: &rusqlite::Transaction<'_>,
    ticket: &Ticket,
) -> Result<Option<u64>> {
    if ticket.finished_ms.is_none() {
        return Ok(None);
    }
    jobs::completion_time_in(
        tx,
        ticket.finished_ms,
        Some(ticket.created_ms),
        ticket_terminal(ledger, ticket)?,
    )
}

fn ticket_terminal(ledger: &Ledger, ticket: &Ticket) -> Result<bool> {
    let pending =
        cancellation(ledger, &ticket.request)?.is_some_and(|saved| saved.release == "pending");
    Ok(matches!(ticket.state.as_str(), "admitted" | "failed" | "cancelled") && !pending)
}

pub fn queue(ledger: &Ledger) -> Result<Vec<Ticket>> {
    read_tickets(ledger, crate::tables::tickets)
}

fn tickets_in_states(ledger: &Ledger, states: &[&str]) -> Result<Vec<Ticket>> {
    read_tickets(ledger, |tx| crate::tables::tickets_in_states(tx, states))
}

fn unnotified_tickets(ledger: &Ledger) -> Result<Vec<Ticket>> {
    read_tickets(ledger, crate::tables::unnotified_tickets)
}

fn read_tickets(
    ledger: &Ledger,
    read: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<Vec<Ticket>>,
) -> Result<Vec<Ticket>> {
    let mut tickets = crate::store::read(ledger, read)?;
    for ticket in &mut tickets {
        end_expired_wait(ticket);
    }
    Ok(tickets)
}

/// One ticket, read fresh by id, as `queue` would return it.
pub(crate) fn queued(ledger: &Ledger, id: &str) -> Result<Option<Ticket>> {
    let ticket = crate::store::read(ledger, |tx| crate::tables::ticket(tx, id))?;
    Ok(ticket.map(|mut ticket| {
        end_expired_wait(&mut ticket);
        ticket
    }))
}

/// Read one ticket by the request it admitted or is waiting to admit.
pub(crate) fn ticket_for_request(ledger: &Ledger, id: &str) -> Result<Option<Ticket>> {
    let mut ticket = crate::store::read(ledger, |tx| crate::tables::ticket_by_request(tx, id))?;
    if let Some(ticket) = &mut ticket {
        end_expired_wait(ticket);
    }
    Ok(ticket)
}

fn end_expired_wait(ticket: &mut Ticket) {
    if ticket
        .waiting_until_ms
        .is_some_and(|end| crate::ledger::now_ms() >= end)
    {
        ticket.waiting = false;
    }
}

/// Inline evidence is transport only. After ingress, the immutable sidecar is the
/// authority, even when an older queue writer strips or changes the inline copy.
pub(crate) fn request_validity(
    ledger: &Ledger,
    request: &Request,
) -> Result<Option<jobs::Validity>> {
    let saved = jobs::request_validity(ledger, &request.id)?;
    if !matches!(request.action, Action::Job { .. }) {
        jobs::match_request_validity(saved, request.validity)?;
    }
    Ok(saved)
}

pub(crate) fn check_launch_validity(ledger: &Ledger, launch: &Launch) -> Result<()> {
    jobs::check_validity(ledger, launch_validity(ledger, launch)?.as_ref())
        .map_err(|error| validity_refusal(error, &launch.id))
}

pub(crate) fn launch_validity(ledger: &Ledger, launch: &Launch) -> Result<Option<jobs::Validity>> {
    jobs::reject_unstarted(ledger, &launch.id)?;
    let saved = jobs::request_validity(ledger, &launch.id)?;
    if !matches!(launch.action, Action::Job { .. }) {
        jobs::match_request_validity(saved, launch.validity)?;
    }
    Ok(saved)
}

fn record_request_validity(ledger: &Ledger, request: &Request) -> Result<()> {
    let incoming = match &request.action {
        Action::Job { validity, .. } if !queued_request(ledger, &request.id)? => {
            if jobs::request_validity(ledger, &request.id)?.is_none() {
                jobs::check_validity(ledger, validity.as_ref())?;
            }
            Some(*validity)
        }
        _ => None,
    };
    crate::store::write(ledger, |tx| {
        if let Some(validity) = incoming {
            jobs::record_request_validity_in(tx, &request.id, validity)?;
        }
        crate::job_store::remember_owner_in(
            tx,
            &request.id,
            &request.owner,
            request.owner_host.as_deref(),
        )
    })
}

/// Check a request against this host's clock. A request that may not start new execution
/// is refused here, before any placement, preparation, dispatch, or ownership change.
pub(crate) fn check_request_validity(ledger: &Ledger, request: &Request) -> Result<()> {
    crate::jobs::check_validity(ledger, request_validity(ledger, request)?.as_ref())
        .map_err(|error| validity_refusal(error, &request.id))
}

/// Check the validity that a request carries against this host's clock.
pub(crate) fn check_supplied_validity(ledger: &Ledger, request: &Request) -> Result<()> {
    crate::jobs::check_validity(ledger, request.validity.as_ref())
        .map_err(|error| validity_refusal(error, &request.id))
}

fn validity_refusal(error: Error, id: &str) -> Error {
    let error = match error {
        Error::Refused { code, detail } => Error::Refused {
            code,
            detail: format!(
                "{detail}; request {id}: unresolved preparation remains held; inspect preparation and use request-scoped retirement"
            ),
        },
        error => error,
    };
    error.correlate(Some(id))
}

pub fn enqueue(ledger: &Ledger, request: Request, waiting: bool, now: u64) -> Result<String> {
    jobs::validate_id(&request.id)?;
    // Publish the immutable sidecar before the ticket becomes visible. Existing tickets
    // never recover missing evidence from their inline copy.
    record_request_validity(ledger, &request)?;
    check_request_validity(ledger, &request)?;
    let saved = match &request.action {
        Action::Job { .. } => Some(jobs::request_validity(ledger, &request.id)?),
        _ => None,
    };
    change_queue(ledger, |_, tickets| {
        if let Some(ticket) = tickets.iter_mut().find(|t| t.request.id == request.id) {
            let mut queued = ticket.request.clone();
            if let (Action::Job { validity, .. }, Some(saved)) = (&mut queued.action, saved) {
                *validity = saved;
            }
            if serde_json::to_value(&queued)? != serde_json::to_value(&request)? {
                return Err(crate::unit_transport::conflict("queued request changed"));
            }
            let id = ticket.id.clone();
            // Placement may have queued the refusal before the caller selected a wait.
            let changed = waiting && !ticket.waiting;
            if changed {
                ticket.waiting = true;
                ticket.waiting_until_ms = waiting_until(ledger, now);
            }
            return Ok((id, changed));
        }
        let id = new_id();
        tickets.push(Ticket {
            id: id.clone(),
            finished_ms: None,
            request,
            created_ms: now,
            state: "pending".into(),
            waiting,
            waiting_until_ms: waiting.then(|| waiting_until(ledger, now)).flatten(),
            wait_reason: None,
            notified: false,
            result: None,
            error: None,
            diagnostic: None,
            retry: crate::backoff::Backoff::default(),
        });
        Ok((id, true))
    })
}

fn waiting_until(ledger: &Ledger, now: u64) -> Option<u64> {
    ledger.budget.deadline.map(|end| {
        now.saturating_add(
            end.saturating_duration_since(crate::budget::Moment::now())
                .as_millis() as u64,
        )
    })
}

/// Save the actual placement refusals even when the first caller has not queued yet.
fn defer(
    fleet: &Fleet,
    request: &Request,
    hosts: &[crate::hosts::HostReport],
    now: u64,
) -> Result<()> {
    let pinned = request
        .host
        .as_deref()
        .map(|h| crate::hosts::command_host(fleet, h))
        .transpose()?;
    let reason = hosts
        .iter()
        .filter(|h| pinned.as_ref().is_none_or(|p| p.id == h.host.id))
        .map(|h| {
            let reason = h
                .headroom
                .as_ref()
                .and_then(|r| r.reason.as_deref())
                .or(h.error.as_deref())
                .unwrap_or("reservation refused");
            format!("{}: {reason}", h.host.label)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let queued = queued_request(fleet.ledger, &request.id)?;
    let id = enqueue(fleet.ledger, request.clone(), false, now)?;
    let explain = || {
        update_ticket(fleet.ledger, &id, |t| {
            t.wait_reason = (!reason.is_empty()).then_some(reason);
        })
    };
    // A new reason for a ticket that already waits wakes no observation pass. Live host
    // figures change it on most attempts, and the next scheduled pass shows it.
    if queued {
        crate::store::observing(explain)?;
    } else {
        explain()?;
    }
    Ok(())
}

/// Queue `request` after its first launch failed, so the service retries it with backoff.
pub fn enqueue_retry(
    ledger: &Ledger,
    request: Request,
    waiting: bool,
    error: &Error,
    now: u64,
) -> Result<String> {
    let id = enqueue(ledger, request, waiting, now)?;
    update_ticket(ledger, &id, |t| {
        t.retry.fail(now, &t.id);
        t.error = Some(format!("attempt 1: {error}"));
        t.diagnostic = error.diagnostic().cloned();
    })?;
    Ok(id)
}

/// The expectation is captured once under admission. Release progress never replaces it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Cancellation {
    pub(crate) version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) completion_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) finished_ms: Option<u64>,
    pub(crate) operation_id: String,
    pub(crate) ticket: Ticket,
    pub(crate) admission: Option<Value>,
    pub(crate) preparation: Option<crate::prepare::PreparationLookup>,
    pub(crate) placement: Option<crate::prepare::LookupRequest>,
    pub(crate) outcome: crate::prepare::disposition::Outcome,
    pub(crate) release: String,
    pub(crate) intent: Option<crate::prepare::disposition::Request>,
    pub(crate) acknowledgement: Option<crate::prepare::disposition::Acknowledgement>,
    pub(crate) error: Option<String>,
    /// Release needs an operator. The release stays pending, and repair skips the
    /// record until the evidence it was held on changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) held: Option<Held>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Held {
    pub(crate) reason: String,
    pub(crate) evidence: String,
}

const MISSING_IDENTITY: &str =
    "missing historical preparation identity; release requires inspection";
/// The receipt has no outcome and its gate is free: the preparer was interrupted.
const INTERRUPTED: &str =
    "preparation was interrupted and nothing is preparing it; release requires inspection";
const MISMATCHED: &str =
    "host preparation records do not match this request; release requires inspection";

/// Release attempts per service pass. Each one can call a host, so a pass stays
/// bounded however many cancellations are waiting.
pub(crate) const REPAIR_BATCH: usize = 16;

fn cancellation(ledger: &Ledger, request: &Request) -> Result<Option<Cancellation>> {
    validate_saved_cancellation(
        crate::job_store::cancellation(ledger, &request.id)?,
        request,
    )
}

fn validate_saved_cancellation(
    saved: Option<Cancellation>,
    request: &Request,
) -> Result<Option<Cancellation>> {
    if let Some(saved) = &saved {
        jobs::validate_id(&saved.operation_id)?;
        if saved.version != 1
            || serde_json::to_value(&saved.ticket.request)? != serde_json::to_value(request)?
        {
            return Err(crate::unit_transport::conflict(
                "cancellation expectation changed or unsupported",
            ));
        }
    }
    Ok(saved)
}

/// Every caller owns admission before checking this durable prohibition.
pub(crate) fn admission_prohibited(ledger: &Ledger, request: &Request) -> Result<bool> {
    Ok(crate::preparation_retirement::prohibited(ledger, request)?
        || cancellation(ledger, request)?.is_some())
}

pub(crate) fn allow_admission(ledger: &Ledger, request: &Request) -> Result<()> {
    if admission_prohibited(ledger, request)? {
        return Err(crate::unit_transport::conflict(
            "request cancelled; future admission prohibited",
        ));
    }
    Ok(())
}

fn capture_cancellation(ledger: &Ledger, ticket: &Ticket) -> Result<Cancellation> {
    let admission = crate::admissions::get_as::<Value>(ledger, &ticket.request.id)?;
    capture_cancellation_from(ledger, ticket, admission)
}

fn capture_cancellation_from(
    ledger: &Ledger,
    ticket: &Ticket,
    admission: Option<Value>,
) -> Result<Cancellation> {
    use crate::prepare::disposition::Outcome;
    let request = &ticket.request;
    if let Some(saved) = cancellation(ledger, request)? {
        if saved.ticket.id != ticket.id {
            return Err(crate::unit_transport::conflict(
                "cancellation ticket changed",
            ));
        }
        return Ok(saved);
    }
    let expected_request = serde_json::to_value(request)?;
    let attempt = admission
        .clone()
        .map(serde_json::from_value::<Attempt>)
        .transpose()?;
    if attempt
        .as_ref()
        .is_some_and(|a| a.request != expected_request)
    {
        return Err(crate::unit_transport::conflict(
            "cancellation admission request changed",
        ));
    }
    // The caller holds the admission lock. Every dispatch saves its admission before it
    // prepares or launches anything, so a request with no admission has not started.
    let no_launch = attempt
        .as_ref()
        .is_none_or(|a| a.launch.is_none() && a.result.is_none())
        && ticket.result.is_none()
        && crate::launch_store::receipt(ledger, &request.id)?.is_none()
        && crate::launch_store::progress_value(ledger, &request.id)?.is_none();
    let outcome = if no_launch {
        Outcome::NotStarted
    } else if attempt.as_ref().is_some_and(|a| a.launch.is_some()) {
        Outcome::PossiblyExecuted
    } else {
        Outcome::Unknown
    };
    let operation_id = new_id();
    let mut preparation = crate::preparation_store::expectations::get(ledger, &request.id)?;
    if let Some(query) = &mut preparation {
        if serde_json::to_value(&query.request)? != expected_request
            || attempt.as_ref().and_then(|a| a.host.as_ref()) != Some(&query.host)
        {
            return Err(crate::unit_transport::conflict(
                "cancellation preparation expectation changed",
            ));
        }
        query.binding = attempt
            .as_ref()
            .and_then(|a| a.launch.as_ref())
            .and_then(|l| l.preparation.as_deref().cloned());
    }
    let placement = cancellation_placement(request, attempt.as_ref(), admission.as_ref())?;
    cancellation_intent(
        ledger,
        ticket,
        admission,
        preparation,
        placement,
        outcome,
        operation_id,
    )
}

fn cancellation_placement(
    request: &Request,
    attempt: Option<&Attempt>,
    admission: Option<&Value>,
) -> Result<Option<crate::prepare::LookupRequest>> {
    Ok(if let Some(a) = &attempt {
        if let Some(p) = &a.placement {
            let transport = p.expectation(request)?;
            let envelope = admission
                .as_ref()
                .and_then(|a| {
                    a.pointer("/placement/preparation")
                        .or_else(|| a.pointer("/placement/prepared/preparation"))
                        .or_else(|| a.pointer("/placement/saved/prepared/preparation"))
                        .or_else(|| a.pointer("/placement/failed/preparation"))
                })
                .filter(|e| !e.is_null());
            match (transport, envelope) {
                (Some(placement), Some(envelope)) => Some(crate::prepare::LookupRequest {
                    version: crate::prepare::disposition::VERSION,
                    placement,
                    preparation: serde_json::from_value(envelope.clone())?,
                    binding: a
                        .launch
                        .as_ref()
                        .and_then(|l| l.preparation.as_deref().cloned()),
                }),
                _ => None,
            }
        } else {
            None
        }
    } else {
        None
    })
}

fn cancellation_intent(
    ledger: &Ledger,
    ticket: &Ticket,
    admission: Option<Value>,
    preparation: Option<crate::prepare::PreparationLookup>,
    placement: Option<crate::prepare::LookupRequest>,
    outcome: crate::prepare::disposition::Outcome,
    operation_id: String,
) -> Result<Cancellation> {
    let request = &ticket.request;
    let attempt = admission
        .clone()
        .map(serde_json::from_value::<Attempt>)
        .transpose()?;
    // A placement may already have persisted its C3 release. Preserve that exact intent.
    let existing_intent = admission
        .as_ref()
        .and_then(|a| {
            a.pointer("/placement/saved/disposition")
                .or_else(|| a.pointer("/placement/failed/disposition"))
        })
        .filter(|v| !v.is_null());
    let intent = if let Some(intent) = existing_intent {
        Some(serde_json::from_value(intent.clone())?)
    } else {
        attempt
            .as_ref()
            .and_then(|a| a.launch.as_ref())
            .and_then(|l| l.preparation.as_ref())
            .map(|binding| crate::prepare::disposition::Request {
                version: crate::prepare::disposition::VERSION,
                binding: *binding.clone(),
                policy: crate::prepare::disposition::Policy::Prohibit {
                    basis: crate::prepare::disposition::Basis::Cancelled {
                        operation_id: operation_id.clone(),
                        request_id: request.id.clone(),
                    },
                },
                outcome: outcome.clone(),
            })
    };
    let pending = intent.is_some()
        || request.branch.is_some() && attempt.as_ref().is_some_and(|a| a.host.is_some());
    let mut finished_ms = None;
    if !pending {
        jobs::finish_once(ledger, &mut finished_ms, Some(ticket.created_ms))?;
    }
    let saved = Cancellation {
        version: 1,
        completion_version: Some(1),
        finished_ms,
        operation_id,
        ticket: ticket.clone(),
        admission,
        preparation,
        placement,
        outcome,
        release: if pending { "pending" } else { "not_needed" }.into(),
        intent,
        acknowledgement: None,
        error: pending.then(|| "preparation release pending".into()),
        held: None,
    };
    crate::job_store::put_cancellation(ledger, &saved)?;
    crate::unit_request::crash_point("cancellation-intent-saved");
    Ok(saved)
}

fn validate_cancellation_admission(request: &Request, admission: Option<&Value>) -> Result<()> {
    let Some(admission) = admission else {
        return Ok(());
    };
    let attempt: Attempt = serde_json::from_value(admission.clone())?;
    if attempt.request != serde_json::to_value(request)? {
        return Err(crate::unit_transport::conflict(
            "cancellation request changed",
        ));
    }
    if let Some(progress) = &attempt.placement {
        if let Some(transport) = progress.expectation(request)?
            && transport.expected_grant.is_some()
            && attempt.host.as_ref() != Some(&transport.envelope.host)
        {
            return Err(crate::unit_transport::conflict(
                "cancellation placement host changed",
            ));
        }
        match &progress.phase {
            placement::PlacementPhase::ResultSaved { saved }
            | placement::PlacementPhase::ReleaseAcknowledged { saved, .. }
            | placement::PlacementPhase::Completed { saved, .. } => {
                placement::validate_saved(request, saved)?;
            }
            _ => (),
        }
    }
    Ok(())
}

/// Reads and writes only the cancelled ticket: settlement passes project every failed job
/// ticket, so a whole-queue read per ticket would grow with the square of the queue.
fn project_cancellation(ledger: &Ledger, saved: &Cancellation) -> Result<()> {
    project_attempt(ledger, saved)?;
    crate::store::write(ledger, |tx| {
        let mut tickets = Vec::from_iter(crate::tables::ticket(tx, &saved.ticket.id)?);
        for ticket in &mut tickets {
            end_expired_wait(ticket);
        }
        if project_ticket(&mut tickets, saved)? {
            for ticket in &tickets {
                crate::tables::put_ticket(tx, ticket)?;
            }
        }
        Ok(())
    })
}

fn project_attempt(ledger: &Ledger, saved: &Cancellation) -> Result<()> {
    if let Some(finished) = saved.finished_ms {
        let id = &saved.ticket.request.id;
        if let Some(mut attempt) = crate::admissions::get(ledger, id)?
            && attempt.unit.is_none()
            && attempt.finished_ms.is_none()
        {
            attempt.finished_ms = Some(finished);
            crate::admissions::put(ledger, id, &attempt)?;
        }
    }
    Ok(())
}

/// Applies one saved cancellation to its ticket. Returns whether the ticket changed.
fn project_ticket(tickets: &mut [Ticket], saved: &Cancellation) -> Result<bool> {
    let Some(ticket) = tickets.iter_mut().find(|t| t.id == saved.ticket.id) else {
        return if saved.release == "pending" {
            Err(crate::unit_transport::conflict(
                "cancelled ticket disappeared; release remains held",
            ))
        } else {
            Ok(false)
        };
    };
    if serde_json::to_value(&ticket.request)? != serde_json::to_value(&saved.ticket.request)? {
        return Err(crate::unit_transport::conflict(
            "cancelled ticket request changed",
        ));
    }
    let before = serde_json::to_value(&*ticket)?;
    if saved.ticket.state != "failed" {
        ticket.error.clone_from(&saved.error);
    }
    ticket.state = if saved.ticket.state == "failed" {
        "failed"
    } else {
        "cancelled"
    }
    .into();
    if saved.release != "pending" && ticket.finished_ms.is_none() {
        ticket.finished_ms = saved.finished_ms;
    }
    Ok(serde_json::to_value(&*ticket)? != before)
}

pub fn cancel(ledger: &Ledger, id: &str) -> Result<Value> {
    let (original, direct) = match queued_ticket(ledger, id) {
        Ok(ticket) => (ticket, false),
        Err(error) => (direct_placement(ledger, id)?.ok_or(error)?, true),
    };
    let id = original.id.as_str();
    launch_test_barrier("CANCEL_BEFORE_ADMISSION")?;
    crate::admissions::lock(ledger, &original.request.id, || {
        launch_test_barrier("CANCEL_ENTERED_ADMISSION")?;
        let ticket = if direct {
            direct_placement(ledger, id)?
        } else {
            queued(ledger, id)?
        }
        .ok_or_else(|| Error::Invalid(format!("unknown ticket {id}")))?;
        if serde_json::to_value(&original.request)? != serde_json::to_value(&ticket.request)? {
            return Err(crate::unit_transport::conflict(
                "ticket changed while cancelling",
            ));
        }
        if ticket.state == "admitted" {
            return Ok(json!({"status":"too_late","ticket":id,"result":ticket.result}));
        }
        if !matches!(ticket.state.as_str(), "pending" | "admitting" | "cancelled")
            && (ticket.state != "failed" || !abandoned_placement(ledger, &ticket.request)?)
        {
            return Err(Error::Invalid(format!("ticket {id} is {}", ticket.state)));
        }
        let admission = crate::admissions::get_as::<Value>(ledger, &ticket.request.id)?;
        if let Err(error) = validate_cancellation_admission(&ticket.request, admission.as_ref()) {
            let mut saved = capture_cancellation_from(ledger, &ticket, admission)?;
            saved.release = "pending".into();
            saved.intent = None;
            saved.error = Some(error.to_string());
            crate::job_store::put_cancellation(ledger, &saved)?;
            project_cancellation(ledger, &saved)?;
            return Err(error);
        }
        if !admission_prohibited(ledger, &ticket.request)?
            && let Some(result) = completed_admission(&ticket.request, admission.as_ref())?
        {
            // A saved placement result is final to the caller, but admission still owns
            // its unacknowledged release and must keep replaying the original journal.
            let release_pending = admission
                .as_ref()
                .and_then(|a| a.pointer("/placement/phase"))
                .and_then(Value::as_str)
                == Some("result_saved");
            update_ticket(ledger, id, |t| {
                t.state = if release_pending {
                    "pending"
                } else {
                    "admitted"
                }
                .into();
                t.result = Some(result.clone());
                t.error = release_pending.then(|| "placement release pending".into());
                t.diagnostic = None;
                t.wait_reason = None;
            })?;
            return Ok(json!({"status":"too_late","ticket":id,"result":result}));
        }
        let saved = capture_cancellation_from(ledger, &ticket, admission)?;
        project_cancellation(ledger, &saved)?;
        Ok(
            json!({"cancelled":id,"status":"cancelled","operation_id":saved.operation_id,
            "future_admission":"prohibited","outcome":saved.outcome,"release":saved.release,"error":saved.error}),
        )
    })
}

/// A placement that `dogsled place` admitted without a queue ticket. Only its caller replays
/// it, so a placement whose caller is gone waits forever unless an operator cancels it by its
/// request id. Before a host grant is saved, cancelling it is the same as cancelling a queued
/// placement, and the cancellation names the request as its ticket. A placement with a saved
/// grant can have a prepared checkout; its preparation is retired instead.
fn direct_placement(ledger: &Ledger, id: &str) -> Result<Option<Ticket>> {
    let Some(attempt) = crate::admissions::get(ledger, id)? else {
        return Ok(None);
    };
    let request: Request = serde_json::from_value(attempt.request.clone())?;
    if request.id != id
        || !matches!(request.action, Action::Place)
        || ticket_for_request(ledger, id)?.is_some()
    {
        return Ok(None);
    }
    if !before_grant(&attempt) {
        return Err(Error::Invalid(format!(
            "placement {id} has a host grant; run `dogsled retire-preparation {id}`, then `dogsled place --resume {id}`"
        )));
    }
    Ok(Some(Ticket {
        id: id.to_owned(),
        finished_ms: None,
        created_ms: request.validity.map_or(0, |validity| validity.created_ms),
        request,
        state: "pending".into(),
        waiting: false,
        waiting_until_ms: None,
        wait_reason: None,
        notified: false,
        result: None,
        error: None,
        diagnostic: None,
        retry: crate::backoff::Backoff::default(),
    }))
}

/// A placement before the origin saved a host grant. No host prepared anything for it.
fn before_grant(attempt: &Attempt) -> bool {
    matches!(
        attempt.placement.as_ref().map(|progress| &progress.phase),
        Some(PlacementPhase::Recorded | PlacementPhase::SelectionPending { .. })
    )
}

/// A placement whose queue ticket failed before it got a host grant. The queue never admits
/// it again, and only an operator resume could replay it, so an operator may cancel it.
fn abandoned_placement(ledger: &Ledger, request: &Request) -> Result<bool> {
    if !matches!(request.action, Action::Place) {
        return Ok(false);
    }
    if cancellation(ledger, request)?.is_some() {
        return Ok(true);
    }
    Ok(crate::admissions::get(ledger, &request.id)?
        .is_some_and(|attempt| attempt.finished_ms.is_none() && before_grant(&attempt)))
}

fn completed_admission(request: &Request, admission: Option<&Value>) -> Result<Option<Value>> {
    let Some(admission) = admission else {
        return Ok(None);
    };
    if admission["request"] != serde_json::to_value(request)? {
        return Err(crate::unit_transport::conflict(
            "admission request changed while cancelling",
        ));
    }
    if matches!(request.action, Action::Place) {
        return Ok(admission
            .pointer("/placement/saved/result")
            .filter(|result| !result.is_null())
            .cloned());
    }
    Ok(admission.get("result").filter(|r| !r.is_null()).cloned())
}

/// An admission-locked witness, saved before the existing provider settlement event.
/// A retirement fence never settles a task, so a retired request gives no witness here.
pub(crate) fn no_launch_proof(ledger: &Ledger, ticket: &Ticket) -> Result<bool> {
    if crate::preparation_retirement::prohibited(ledger, &ticket.request)?
        || crate::prepare::disposition::retired(ledger, &ticket.request.id)?
    {
        return Ok(false);
    }
    unlaunched_witness(ledger, ticket)
}

/// The admission-locked witness of an ordinary job or agent dispatch. Every dispatch saves
/// its launch under the admission lock before it starts anything, so an admission without a
/// launch proves that nothing started. A retirement of the request's preparation neither
/// proves that nor changes it. Once its host acknowledged the retirement, the cancellation
/// that this witness saves settles as retired. A retirement that its host did not
/// acknowledge yet, or one that only the host recorded, still owns the release: the
/// cancellation waits for the origin's acknowledged retirement.
fn ordinary_no_launch_proof(ledger: &Ledger, ticket: &Ticket) -> Result<bool> {
    let retired = if crate::preparation_retirement::prohibited(ledger, &ticket.request)? {
        !crate::preparation_retirement::released(ledger, &ticket.request)?
    } else {
        crate::prepare::disposition::retired(ledger, &ticket.request.id)?
    };
    if retired {
        return Ok(false);
    }
    unlaunched_witness(ledger, ticket)
}

fn unlaunched_witness(ledger: &Ledger, ticket: &Ticket) -> Result<bool> {
    let saved = if let Some(saved) = cancellation(ledger, &ticket.request)? {
        saved
    } else if ticket.state == "failed" {
        capture_cancellation(ledger, ticket)?
    } else {
        return Ok(false);
    };
    if saved.intent.as_ref().is_some_and(|intent| {
        matches!(
            intent.policy,
            crate::prepare::disposition::Policy::Prohibit {
                basis: crate::prepare::disposition::Basis::Retired { .. }
            }
        )
    }) {
        return Ok(false);
    }
    Ok(saved.ticket.id == ticket.id && never_launched(ledger, &saved)?)
}

/// The origin's own evidence that it never launched the request: the cancellation saw no
/// launch, and the admission has not changed since. Retirement is no part of it.
fn never_launched(ledger: &Ledger, saved: &Cancellation) -> Result<bool> {
    let current = crate::admissions::get_as::<Value>(ledger, &saved.ticket.request.id)?;
    let matches = ["request", "host", "launch", "result", "placement"]
        .iter()
        .all(|field| {
            current.as_ref().map(|a| &a[field]) == saved.admission.as_ref().map(|a| &a[field])
        });
    Ok(matches && saved.outcome == crate::prepare::disposition::Outcome::NotStarted)
}

/// One bounded pass. Released and held records cost no host call and no queue write.
/// At most `REPAIR_BATCH` releases are attempted, least recently attempted first, and
/// every changed ticket is saved in one queue write at the end.
pub(crate) fn repair_cancellations(fleet: &Fleet) -> Result<()> {
    let records = crate::job_store::cancellations(fleet.ledger)?;
    let mut tickets = queue(fleet.ledger)?;
    let mut projected = Vec::new();
    let mut attempts = 0;
    for record in records {
        let id = record.ticket.request.id;
        let result = jobs::validate_id(&id).and_then(|()| {
            crate::admissions::lock(fleet.ledger, &id, || {
                repair_cancellation(fleet, &id, &mut tickets, attempts < REPAIR_BATCH)
            })
        });
        match result {
            Ok(Repair::Unchanged) => (),
            Ok(Repair::Project(saved)) => projected.push(saved),
            Ok(Repair::Attempted(saved)) => {
                attempts += 1;
                projected.push(saved);
            }
            Err(error) => eprintln!("dogsled cancellation {id}: {error}"),
        }
    }
    if projected.is_empty() {
        return Ok(());
    }
    change_queue(fleet.ledger, |_, tickets| {
        let mut changed = false;
        for saved in &projected {
            match project_ticket(tickets, saved) {
                Ok(projected) => changed |= projected,
                Err(error) => {
                    eprintln!("dogsled cancellation {}: {error}", saved.ticket.request.id);
                }
            }
        }
        Ok(((), changed))
    })
}

enum Repair {
    Unchanged,
    Project(Box<Cancellation>),
    Attempted(Box<Cancellation>),
}

/// The caller owns the request's admission lock. `tickets` is this pass's queue
/// snapshot; the caller projects the returned record under the queue lock.
fn repair_cancellation(
    fleet: &Fleet,
    id: &str,
    tickets: &mut [Ticket],
    may_attempt: bool,
) -> Result<Repair> {
    let saved = crate::job_store::cancellation(fleet.ledger, id)?
        .ok_or_else(|| crate::unit_transport::conflict("cancellation disappeared"))?;
    let mut saved = cancellation(fleet.ledger, &saved.ticket.request)?
        .ok_or_else(|| crate::unit_transport::conflict("cancellation disappeared"))?;
    let changes = match project_ticket(tickets, &saved) {
        Ok(changes) => changes,
        Err(error) => {
            if saved.error.as_deref() != Some(error.to_string().as_str()) {
                saved.error = Some(error.to_string());
                crate::job_store::put_cancellation(fleet.ledger, &saved)?;
            }
            return Err(error);
        }
    };
    let unchanged = if changes {
        Repair::Project(Box::new(saved.clone()))
    } else {
        Repair::Unchanged
    };
    if saved.release != "pending" {
        project_attempt(fleet.ledger, &saved)?;
        return Ok(unchanged);
    }
    let evidence = held_evidence(fleet.ledger, id)?;
    if !may_attempt
        || saved
            .held
            .as_ref()
            .is_some_and(|held| held.evidence == evidence)
    {
        return Ok(unchanged);
    }
    let before = serde_json::to_value(&saved)?;
    saved.held = None;
    match release_cancelled(fleet, &mut saved) {
        Ok(Some(reason)) if saved.release == "pending" => {
            saved.error = Some(crate::unit_transport::conflict(reason).to_string());
            saved.held = Some(Held {
                reason: reason.into(),
                evidence,
            });
        }
        Ok(_) => (),
        Err(error) => saved.error = Some(error.to_string()),
    }
    if saved.release != "pending" && saved.completion_version == Some(1) {
        jobs::finish_once(
            fleet.ledger,
            &mut saved.finished_ms,
            Some(saved.ticket.created_ms),
        )?;
    }
    // An attempt that learned nothing still moves the record to the back of the batch
    // order. That bookkeeping write is not an observation.
    if serde_json::to_value(&saved)? == before {
        crate::store::observing(|| crate::job_store::put_cancellation(fleet.ledger, &saved))?;
    } else {
        crate::job_store::put_cancellation(fleet.ledger, &saved)?;
    }
    project_attempt(fleet.ledger, &saved)?;
    project_ticket(tickets, &saved)?;
    Ok(Repair::Attempted(Box::new(saved)))
}

/// Everything a held release can be retried on. A change to any of them retries it.
fn held_evidence(ledger: &Ledger, id: &str) -> Result<String> {
    let evidence = vec![
        crate::admissions::value(ledger, id)?,
        crate::preparation_store::expectations::value(ledger, id)?,
        crate::preparation_store::retirements::value(ledger, id)?,
    ];
    Ok(crate::unit_transport::digest_hex(&serde_json::to_vec(
        &evidence,
    )?))
}

/// `Some(reason)`: the release cannot progress until the request's own records change.
fn release_cancelled(fleet: &Fleet, saved: &mut Cancellation) -> Result<Option<&'static str>> {
    let request = &saved.ticket.request;
    let attempt = crate::admissions::value(fleet.ledger, &request.id)?;
    for field in ["request", "host", "launch", "result", "placement"] {
        if attempt.as_ref().map(|a| &a[field]) != saved.admission.as_ref().map(|a| &a[field]) {
            return Err(crate::unit_transport::conflict(
                "cancelled admission evidence changed",
            ));
        }
    }
    let host: Host =
        serde_json::from_value(
            saved
                .admission
                .as_ref()
                .ok_or_else(|| crate::unit_transport::conflict("missing cancellation admission"))?
                ["host"]
                .clone(),
        )?;
    if crate::hosts::command_host(fleet, &host.id)? != host {
        return Err(crate::unit_transport::conflict(
            "cancelled host target changed",
        ));
    }
    validate_cancellation_admission(request, saved.admission.as_ref())?;
    // Durable release proof survives host loss. Validate it before any lookup can
    // replace the captured intent or require the host to repeat its acknowledgement.
    if saved.acknowledgement.is_some() {
        return acknowledge_cancellation(fleet, &host, saved).map(|()| None);
    }
    if let Some(stalled) = resolve_cancelled_intent(fleet, saved)? {
        return Ok(Some(stalled));
    }
    if saved.release != "pending" {
        return Ok(None);
    }
    match acknowledge_cancellation(fleet, &host, saved) {
        Ok(()) => Ok(None),
        Err(error) => {
            let previous = saved.intent.clone();
            if resolve_cancelled_intent(fleet, saved)?.is_some() || saved.intent == previous {
                Err(error)
            } else {
                acknowledge_cancellation(fleet, &host, saved).map(|()| None)
            }
        }
    }
}

/// `Some(reason)`: the host's answer cannot change until the request's own records do,
/// so the release is held instead of asking again every pass.
fn resolve_cancelled_intent(
    fleet: &Fleet,
    saved: &mut Cancellation,
) -> Result<Option<&'static str>> {
    use crate::prepare::{self, LookupOutcome, LookupState, disposition};
    let request = &saved.ticket.request;
    if crate::preparation_retirement::released(fleet.ledger, request)? {
        // The host acknowledged a request-scoped retirement: ownership is released,
        // whatever a lookup of the claim would answer.
        saved.release = "retired".into();
        saved.error = None;
        return Ok(None);
    }
    let observed = if let Some(query) = &saved.placement {
        prepare::lookup(fleet, query)?
    } else if let Some(query) = &saved.preparation {
        prepare::lookup_preparation(fleet, query)?
    } else {
        return Ok(Some(MISSING_IDENTITY));
    };
    let binding = match observed {
        LookupState::ReceiptOnly {
            outcome: LookupOutcome::Prepared { prepared },
        } => prepared.binding.map(|b| *b),
        LookupState::ReceiptOnly {
            outcome: LookupOutcome::Failed { binding, .. },
        } => binding.map(|b| *b),
        LookupState::Absent => {
            saved.release = "not_needed".into();
            saved.error = None;
            return Ok(None);
        }
        LookupState::Disposition { receipt, .. } => {
            saved.intent = Some(receipt.request);
            crate::job_store::put_cancellation(fleet.ledger, saved)?;
            return Ok(None);
        }
        // The gate was free, so no preparer can finish this receipt.
        LookupState::ReceiptOnly {
            outcome: LookupOutcome::Incomplete,
        } => return Ok(Some(INTERRUPTED)),
        LookupState::Mismatch => return Ok(Some(MISMATCHED)),
        _ => {
            return Err(crate::unit_transport::conflict(
                "preparation unresolved; release remains pending",
            ));
        }
    };
    let Some(binding) = binding else {
        saved.release = "not_needed".into();
        saved.error = None;
        return Ok(None);
    };
    if let Some(intent) = &saved.intent {
        if intent.binding != binding {
            return Err(crate::unit_transport::conflict(
                "cancellation disposition binding changed",
            ));
        }
        return Ok(None);
    }
    saved.intent = Some(disposition::Request {
        version: disposition::VERSION,
        binding,
        policy: disposition::Policy::Prohibit {
            basis: disposition::Basis::Cancelled {
                operation_id: saved.operation_id.clone(),
                request_id: request.id.clone(),
            },
        },
        outcome: saved.outcome.clone(),
    });
    crate::job_store::put_cancellation(fleet.ledger, saved)?;
    Ok(None)
}

fn acknowledge_cancellation(fleet: &Fleet, host: &Host, saved: &mut Cancellation) -> Result<()> {
    use crate::prepare;
    let request = &saved.ticket.request;
    let intent = saved
        .intent
        .as_ref()
        .ok_or_else(|| crate::unit_transport::conflict("missing cancellation disposition"))?;
    if intent.binding.request_id != request.id
        || intent
            .binding
            .claim
            .as_ref()
            .is_none_or(|claim| claim.request_id != request.id)
        || request.branch.as_ref() != Some(&intent.binding.request.1)
        || request.base != intent.binding.request.2
        || saved
            .preparation
            .as_ref()
            .and_then(|q| q.binding.as_ref())
            .is_some_and(|binding| *binding != intent.binding)
        || saved
            .placement
            .as_ref()
            .and_then(|q| q.binding.as_ref())
            .is_some_and(|binding| *binding != intent.binding)
    {
        return Err(crate::unit_transport::conflict(
            "cancellation disposition binding changed",
        ));
    }
    if let Some(ack) = &saved.acknowledgement {
        prepare::validate_ack(intent, ack)?;
    } else {
        saved.acknowledgement = Some(prepare::dispose(fleet, host, intent)?);
        crate::job_store::put_cancellation(fleet.ledger, saved)?;
        crate::unit_request::crash_point("cancellation-acknowledgement-saved");
    }
    saved.release = "acknowledged".into();
    saved.error = None;
    Ok(())
}

pub fn workspace(shell: &dyn Shell, id: &str) -> Result<String> {
    let value = herdr(shell, &["workspace".into(), "list".into()])?;
    value
        .pointer("/result/workspaces")
        .and_then(Value::as_array)
        .and_then(|rows| rows.iter().find(|w| w["workspace_id"] == id))
        .and_then(|w| w["label"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            Error::Invalid(format!("caller workspace {id} has no label"))
                .because(Cause::WorkspaceUnavailable)
        })
}

fn herdr(shell: &dyn Shell, args: &[String]) -> Result<Value> {
    let out = shell.run_ok("herdr", args)?;
    Ok(serde_json::from_str(&out.stdout)?)
}

pub(crate) fn pane(shell: &dyn Shell, launch: &Launch) -> Result<(String, Option<String>)> {
    crate::worktree::require_execution_directory(&launch.cwd)?;
    if let Some(pane) = &launch.pane {
        return Ok((pane.clone(), launch.terminal.clone()));
    }
    // Work in a repository opens where that repository is shown, never in the caller's
    // unrelated workspace.
    let args = match crate::worktree::home(shell, &launch.cwd)? {
        crate::worktree::Home::Shown(id) => tab(id),
        crate::worktree::Home::Unshown => vec!["workspace".into(), "create".into()],
        crate::worktree::Home::Outside => callers(shell, launch)?,
    };
    open_pane(shell, args, &launch.cwd)
}

/// A new pane for work in the repository at `cwd`, where that repository is shown or in a
/// new workspace. It never uses a caller's workspace, so it needs no owner.
pub(crate) fn repository_pane(shell: &dyn Shell, cwd: &str) -> Result<(String, Option<String>)> {
    crate::worktree::require_execution_directory(cwd)?;
    let args = match crate::worktree::home(shell, cwd)? {
        crate::worktree::Home::Shown(id) => tab(id),
        crate::worktree::Home::Unshown => vec!["workspace".into(), "create".into()],
        crate::worktree::Home::Outside => {
            return Err(Error::Invalid(format!("{cwd} is not in a repository"))
                .because(Cause::CheckoutUnavailable));
        }
    };
    open_pane(shell, args, cwd)
}

fn open_pane(
    shell: &dyn Shell,
    mut args: Vec<String>,
    cwd: &str,
) -> Result<(String, Option<String>)> {
    args.extend(["--cwd".into(), cwd.into(), "--no-focus".into()]);
    let value = herdr(shell, &args)?;
    let pane = value
        .pointer("/result/root_pane/pane_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            Error::Invalid(format!("herdr create returned no root pane: {value}"))
                .because(Cause::WorkspaceUnavailable)
        })?;
    let terminal = value
        .pointer("/result/root_pane/terminal_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    Ok((pane, terminal))
}

/// The pane's live terminal identity, or an error when the pane is not listed with one.
/// A pane that is not listed has no proven identity, and a pane that is listed without a
/// terminal id has none either.
fn live_terminal(shell: &dyn Shell, pane: &str) -> Result<String> {
    crate::cleanup::pane_snapshot(shell)?
        .1
        .get(pane)
        .cloned()
        .ok_or_else(|| {
            Error::Invalid(format!("{pane}: cannot establish launch terminal identity"))
                .because(Cause::PaneUnavailable)
        })
}

/// Retire a pane this launch allocated. Only that pane is closed, and only after the same
/// guards the launch cleanup uses: the caller's own pane, a focused pane, a pane an agent
/// owns, a busy pane, and a pane whose terminal identity changed are never closed here.
///
/// The terminal identity must be proven before the pane closes. The launch recorded one,
/// the pane is listed, and the listed terminal equals the recorded one. A missing recorded
/// identity, an unlisted pane, or a different live terminal is not proof, so the pane
/// stays open.
pub(crate) fn retire_pane(shell: &dyn Shell, pane: &str, terminal: Option<&str>) -> Result<()> {
    if std::env::var("HERDR_PANE_ID").ok().as_deref() == Some(pane)
        || crate::cleanup::current_panes(shell)?
            .iter()
            .any(|p| p.pane_id == pane && p.focused)
    {
        return Err(
            Error::Invalid(format!("{pane}: caller or focused pane")).because(Cause::PaneBusy)
        );
    }
    let Some(expected) = terminal.filter(|id| !id.is_empty()) else {
        return Err(
            Error::Invalid(format!("{pane}: the launch recorded no terminal identity"))
                .because(Cause::PaneUnavailable),
        );
    };
    if live_terminal(shell, pane)? != expected {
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
    if crate::probe::foreground(shell, pane)?.is_some() {
        return Err(Error::Invalid(format!("{pane}: the pane is busy")).because(Cause::PaneBusy));
    }
    // Inspection must not authorize closing a replacement terminal.
    if live_terminal(shell, pane)? != expected {
        return Err(Error::Invalid(format!("{pane}: launch terminal changed"))
            .because(Cause::PaneIdentityMismatch));
    }
    shell.run_ok("herdr", &["pane".into(), "close".into(), pane.into()])?;
    Ok(())
}

fn tab(workspace: String) -> Vec<String> {
    vec![
        "tab".into(),
        "create".into(),
        "--workspace".into(),
        workspace,
    ]
}

/// A tab in the caller's workspace, or a new workspace with the caller's workspace name.
fn callers(shell: &dyn Shell, launch: &Launch) -> Result<Vec<String>> {
    let workspace = if let Some(id) = &launch.workspace {
        Some(id.clone())
    } else {
        let name = launch.workspace_name.as_ref().ok_or_else(|| {
            Error::Invalid("caller workspace name is required".into())
                .because(Cause::WorkspaceUnavailable)
        })?;
        let value = herdr(shell, &["workspace".into(), "list".into()])?;
        value
            .pointer("/result/workspaces")
            .and_then(Value::as_array)
            .and_then(|rows| rows.iter().find(|w| w["label"] == *name))
            .and_then(|w| w["workspace_id"].as_str())
            .map(str::to_owned)
    };
    Ok(match workspace {
        Some(id) => tab(id),
        None => vec![
            "workspace".into(),
            "create".into(),
            "--label".into(),
            launch.workspace_name.clone().ok_or_else(|| {
                Error::Invalid("missing workspace name".into()).because(Cause::WorkspaceUnavailable)
            })?,
        ],
    })
}

/// The request facts a job launch receipt keeps. The receipt names the command it
/// dispatched, so the receipt alone proves which job it belongs to. The job record keeps
/// the same facts, and the prune removes that record.
fn request_evidence(
    ledger: &Ledger,
    launch: &Launch,
    cmd: &[String],
    timeout_ms: Option<u64>,
    idle_timeout_ms: Option<u64>,
) -> Result<Value> {
    let mut evidence = json!({"cmd":cmd,"cwd":launch.cwd,"owner":launch.owner,
        "timeout_ms":timeout_ms,"idle_timeout_ms":idle_timeout_ms});
    // The validity evidence joins the receipt only when the request carries it. A legacy
    // receipt keeps its own shape, and a new request never correlates to a receipt that
    // names no request time.
    if let Some(validity) = launch_validity(ledger, launch)? {
        evidence["validity"] = json!(validity);
    }
    if let Some(version) = launch.preparation_protocol {
        evidence["preparation_protocol"] = json!(version);
    }
    Ok(evidence)
}

/// The saved receipt of a job launch must name this request and the command it dispatched.
/// A conflicting same-id request, a receipt for another pane, and a receipt that names a
/// different command or options all refuse: a receipt never replays for another job.
///
/// The job record is a second check, not a prerequisite. The prune removes a terminal job
/// record and keeps its receipt, so the receipt's own evidence carries the replay. A
/// receipt that carries the request evidence but no pane is not complete: it names no
/// dispatch, so a replay without the job record refuses.
pub(crate) fn correlate(
    ledger: &Ledger,
    launch: &Launch,
    cmd: &[String],
    timeout_ms: Option<u64>,
    idle_timeout_ms: Option<u64>,
    saved: &Value,
) -> Result<()> {
    if saved["id"] != json!(launch.id) {
        return Err(Error::Invalid(format!(
            "job {} has a saved launch receipt for another request",
            launch.id
        ))
        .because(Cause::LaunchReceiptMismatch));
    }
    if saved["host"] != json!(launch.host) {
        return Err(Error::Invalid(format!(
            "job {} has a saved launch receipt for another host",
            launch.id
        ))
        .because(Cause::LaunchReceiptMismatch));
    }
    // The receipt's own evidence is the first check. A receipt that names another command
    // or another request dispatched another job, whether or not its job record remains.
    let evidence = request_evidence(ledger, launch, cmd, timeout_ms, idle_timeout_ms)?;
    if let Some(request) = saved.get("request")
        && *request != evidence
    {
        return Err(Error::Invalid(format!(
            "job {} has a saved launch receipt for another command or request",
            launch.id
        ))
        .because(Cause::LaunchReceiptMismatch));
    }
    // The job record is a second check, not a prerequisite. The prune removes a terminal
    // job record and keeps its receipt, so the receipt carries the replay alone.
    let Some(job) = jobs::record(ledger, &launch.id)? else {
        // Without the record, the receipt must be complete on its own: it names the
        // request it dispatched and the pane it dispatched into. A receipt that predates
        // the request evidence proves nothing about what it dispatched.
        if saved.get("request").is_none() {
            return Err(Error::Invalid(format!(
                "job {} has a legacy launch receipt without request evidence; inspect that host before resubmitting",
                launch.id
            )).because(Cause::LaunchReceiptMissing));
        }
        // A complete receipt also names the pane it dispatched into. Without it the receipt
        // proves no dispatch, so a replay refuses.
        if saved
            .get("pane")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err(Error::Invalid(format!(
                "job {} has a launch receipt without a pane; inspect that host before resubmitting",
                launch.id
            ))
            .because(Cause::LaunchReceiptMissing));
        }
        return Ok(());
    };
    if job.id != launch.id {
        return Err(
            Error::Invalid(format!("job {} claim belongs to job {}", launch.id, job.id))
                .because(Cause::LaunchReceiptMismatch),
        );
    }
    if saved["pane"] != json!(job.pane) {
        return Err(Error::Invalid(format!(
            "job {} has a saved launch receipt for another pane",
            launch.id
        ))
        .because(Cause::LaunchReceiptMismatch));
    }
    if job.cmd != cmd
        || job.cwd != launch.cwd
        || job.host != launch.host
        || job.owner != launch.owner
        || job.timeout_ms != timeout_ms
        || job.idle_timeout_ms != idle_timeout_ms
        || job.validity != launch_validity(ledger, launch)?
    {
        return Err(Error::Invalid(format!(
            "job {} has a saved launch receipt for another command or request",
            launch.id
        ))
        .because(Cause::LaunchReceiptMismatch));
    }
    Ok(())
}

/// A job dispatch that stopped after its wrapper started saved no receipt, so its origin
/// keeps a launch without a result. The wrapper's own record proves that this host ran the
/// command. When that record correlates to the origin's saved launch, the host records the
/// receipt that the dispatch did not save, as the dispatch would have saved it, and releases
/// its preparation the same way. It allocates nothing and dispatches nothing. Only a job that
/// ended has a result to release, so a running job gets no receipt yet. A claim that no
/// wrapper started proves no dispatch, so it never gets one.
pub(crate) fn recover_job_receipt(ledger: &Ledger, launch: &Launch) -> Result<()> {
    let Action::Job {
        cmd,
        timeout_ms,
        idle_timeout_ms,
        validity,
    } = &launch.action
    else {
        return Ok(());
    };
    jobs::validate_id(&launch.id)?;
    ledger.with_lock("done", || {
        ledger.child("launches").with_lock(&launch.id, || {
            if crate::launch_store::exists(ledger, &launch.id)? {
                return Ok(());
            }
            let Some(job) = jobs::record(ledger, &launch.id)? else {
                return Ok(());
            };
            let Some(started_ms) = job.started_ms.filter(|_| jobs::terminal(&job)) else {
                return Ok(());
            };
            if jobs::request_validity(ledger, &launch.id)? != *validity {
                return Err(
                    Error::Invalid(format!("job {} request validity changed", launch.id))
                        .because(Cause::RequestChanged),
                );
            }
            // The wrapper started in the pane, so the pane existed by then.
            let mut receipt = json!({"id":launch.id,"host":launch.host,"pane":job.pane,
                "launch_confirmed_ms":started_ms,"launch":launch,
                "request":request_evidence(ledger, launch, cmd, *timeout_ms, *idle_timeout_ms)?});
            if let Some(crate::jobs::Startup {
                scope: crate::jobs::ExecutionScope::Git { checkout },
                ..
            }) = &job.startup
            {
                receipt["checkout"] = serde_json::to_value(checkout)?;
            }
            correlate(ledger, launch, cmd, *timeout_ms, *idle_timeout_ms, &receipt)?;
            crate::launch_store::put_receipt(ledger, &launch.id, &receipt)?;
            crate::prepare::disposition::transfer_guarded(ledger, launch, &receipt)
        })
    })
}

fn require_unclaimed(ledger: &Ledger, id: &str) -> Result<()> {
    let existing = match jobs::ownership(ledger, id)? {
        jobs::Ownership::Unclaimed => None,
        jobs::Ownership::Uncertain(held) => {
            return Err(Error::Invalid(format!(
                "job {} has an unresolved claim; inspect that host before resubmitting: {}",
                id,
                held.reason.unwrap_or_else(|| "outcome unknown".into())
            ))
            .because(Cause::JobClaimUnresolved));
        }
        jobs::Ownership::Pending(_)
        | jobs::Ownership::Started(_)
        | jobs::Ownership::Terminal(_) => Some(()),
    };
    if existing.is_some() {
        // A claim is not a dispatch receipt. Without a saved receipt that proves
        // this request dispatched, the claim proves only that something was
        // claimed: this launch refuses, allocates nothing, dispatches nothing,
        // overwrites nothing, saves no receipt, and releases no preparation.
        return Err(Error::Invalid(format!(
            "job {id} has a claim but no saved launch receipt; inspect that host before resubmitting"
        )).because(Cause::JobClaimExists));
    }
    Ok(())
}

/// The launch of a job on this host. The claim is published before the pane side effect, and
/// the wrapper that runs in that pane reads the claim before it runs anything.
fn launch_job(
    ledger: &Ledger,
    shell: &dyn Shell,
    launch: &Launch,
    cmd: &[String],
    timeout_ms: Option<u64>,
    idle_timeout_ms: Option<u64>,
    checkout: Option<&crate::cleanup::Tree>,
) -> Result<Value> {
    let job = Job {
        id: launch.id.clone(),
        cmd: cmd.to_vec(),
        cwd: launch.cwd.clone(),
        host: launch.host.clone(),
        owner: launch.owner.clone(),
        pane: String::new(),
        state: jobs::CLAIMING.into(),
        exit: None,
        signal: None,
        reason: None,
        started_ms: None,
        ended_ms: None,
        timeout_ms,
        idle_timeout_ms,
        validity: launch_validity(ledger, launch)?,
        startup: Some(crate::prepare::disposition::startup_claim(
            ledger, launch, checkout,
        )?),
        output_expired: false,
    };
    // The job's ownership is read before any pane side effect. A job that already
    // has an owner keeps it: this launch never takes it over, never allocates a
    // second pane, and never dispatches the command again.
    require_unclaimed(ledger, &launch.id)?;
    // The intent is published before the pane side effect. It is not
    // executable: an allocation that stops here stays uncertain, and no other
    // allocation may take the job over.
    jobs::publish_intent(ledger, &job)?;
    let (pane, terminal) = match pane(shell, launch) {
        Ok(allocated) => allocated,
        Err(error) => {
            jobs::refuse_intent(ledger, &job, &error.to_string())?;
            return Err(error);
        }
    };
    // Allocation blocks, so the request can expire during it. The recheck runs before the
    // executable claim is published and before the command is dispatched. A refusal writes
    // no receipt, releases no preparation, and retires only the pane this attempt
    // allocated.
    if let Err(refusal) = jobs::check_validity(ledger, job.validity.as_ref()) {
        if launch.pane.is_none()
            && let Err(error) = retire_pane(shell, &pane, terminal.as_deref())
        {
            eprintln!("dogsled pane close: {error}");
        }
        jobs::refuse_intent(ledger, &job, &refusal.to_string())?;
        return Err(refusal);
    }
    // The pane is known, so the claim becomes executable. The wrapper reads it
    // before it runs anything.
    let mut claim = job.clone();
    claim.pane.clone_from(&pane);
    claim.state = jobs::PENDING.into();
    jobs::publish_claim(ledger, &claim)?;
    let executable = std::env::current_exe()?.display().to_string();
    let files = crate::launch_files::directory(ledger, &launch.id)?
        .map_or_else(String::new, |dir| {
            format!("DOGSLED_FILES={} ", quote(&dir.display().to_string()))
        });
    // The wrapper carries the protocol it speaks and the request's own creation time, so
    // the wrapper checks the same age the launch checked. It runs the claim's command, so the
    // typed line stays short: a terminal in canonical mode refuses a longer line, at 1024
    // bytes on macOS.
    let command = format!(
        "{files}DOGSLED_STATE={} {} exec --job-validity {} {}",
        quote(&ledger.dir.display().to_string()),
        quote(&executable),
        crate::jobs::VALIDITY_PROTOCOL_VERSION,
        quote(&launch.id),
    );
    if let Err(error) = shell.run_ok(
        "herdr",
        &["pane".into(), "run".into(), pane.clone(), command],
    ) {
        // The dispatch failed. The wrapper's own record is the evidence: a
        // wrapper that already started or ended keeps its state, and nothing
        // overwrites it with the pending copy. A startup that was never proved
        // stays uncertain, so no later execution and no safe retry is invented.
        jobs::uncertain(ledger, &claim, error.to_string())?;
        return Err(error);
    }
    // Stamped on the pane's host after the pane exists and the command is dispatched. A
    // snapshot sampled before it may predate the pane, so it cannot prove the pane gone.
    Ok(json!({"id":launch.id,"host":launch.host,"pane":pane,
        "launch_confirmed_ms":crate::ledger::now_ms(),
        "launch":launch,
        "request":request_evidence(ledger, launch, cmd, timeout_ms, idle_timeout_ms)?}))
}

/// Transport ingress records evidence before the execution path reads it. Internal
/// launches do not reconstitute a missing sidecar from a rewritten queue action.
pub fn receive_launch(
    ledger: &Ledger,
    shell: &dyn Shell,
    launch: &Launch,
    now: u64,
    peer_validity: Option<u32>,
) -> Result<Value> {
    jobs::reject_unstarted(ledger, &launch.id)?;
    if let Action::Job { validity, .. } = &launch.action
        && peer_validity == Some(jobs::VALIDITY_PROTOCOL_VERSION)
        && !queued_request(ledger, &launch.id)?
    {
        jobs::validate_id(&launch.id)?;
        ledger
            .child("preparation-receipts")
            .with_lock(&launch.id, || {
                // Ingress can publish validity. Validate the disposition before that first write;
                // a final correlated receipt remains a read-only replay instead.
                if crate::prepare::validate_launch_binding(ledger, launch)?.legacy_final {
                    return Ok(());
                }
                crate::prepare::disposition::replay_guarded(ledger, shell, launch)?;
                if replay_launch(ledger, launch)?.is_some() {
                    return Ok(());
                }
                crate::prepare::disposition::allow_launch(ledger, launch)?;
                let saved = jobs::request_validity(ledger, &launch.id)?;
                if let (Some(saved), Some(incoming)) = (saved, validity)
                    && saved != *incoming
                {
                    return Err(Error::Invalid(format!(
                        "job {} request validity changed",
                        launch.id
                    ))
                    .because(Cause::RequestChanged));
                }
                jobs::receive_owned_validity(
                    ledger,
                    &launch.id,
                    validity.or(saved),
                    &launch.owner,
                    launch.owner_host.as_deref(),
                )
            })?;
    }
    launch_with_ingress(ledger, shell, launch, now, peer_validity, true)
}

pub fn launch(
    ledger: &Ledger,
    shell: &dyn Shell,
    launch: &Launch,
    now: u64,
    peer_validity: Option<u32>,
) -> Result<Value> {
    launch_with_ingress(ledger, shell, launch, now, peer_validity, false)
}

fn launch_with_ingress(
    ledger: &Ledger,
    shell: &dyn Shell,
    launch: &Launch,
    _now: u64,
    peer_validity: Option<u32>,
    ingress: bool,
) -> Result<Value> {
    jobs::validate_id(&launch.id)?;
    if launch.unit.is_some() && !matches!(launch.action, Action::Agent { .. }) {
        return Err(crate::unit_transport::conflict(
            "seed requires an agent launch",
        ));
    }
    // A job launch needs the validity protocol. A peer that speaks another version, or
    // none, never creates a claim or a pane.
    if matches!(launch.action, Action::Job { .. })
        && peer_validity != Some(jobs::VALIDITY_PROTOCOL_VERSION)
    {
        return Err(Error::Refused {
            code: crate::error::Refusal::JobValidityUnsupported,
            detail: crate::error::Refusal::JobValidityUnsupported
                .message()
                .to_owned(),
        });
    }
    // Complete ownership separately; the final launch receipt itself remains read-only.
    let replay = replay_launch(ledger, launch);
    if !matches!(replay, Ok(None)) {
        ledger
            .child("preparation-receipts")
            .with_lock(&launch.id, || {
                if crate::prepare::validate_launch_binding(ledger, launch)?.legacy_final {
                    return Ok(());
                }
                crate::prepare::disposition::replay_guarded(ledger, shell, launch)
            })?;
        return replay?.ok_or_else(|| {
            Error::Invalid("final launch receipt disappeared".into())
                .because(Cause::LaunchReceiptMissing)
        });
    }
    if !matches!(launch.action, Action::Job { .. })
        && peer_validity != Some(jobs::REQUEST_VALIDITY_PROTOCOL_VERSION)
    {
        return Err(
            Error::Invalid("unsupported non-job request validity protocol".into())
                .because(Cause::ProtocolUnsupported),
        );
    }
    if matches!(launch.action, Action::Job { .. }) {
        require_unclaimed(ledger, &launch.id)?;
    }
    launch_test_barrier("BEFORE_GATE")?;
    ledger
        .child("preparation-receipts")
        .with_lock(&launch.id, || {
            launch_test_barrier("ENTERED_GATE")?;
            if crate::prepare::validate_launch_binding(ledger, launch)?.legacy_final {
                return replay_launch(ledger, launch)?.ok_or_else(|| {
                    crate::worktree::refuse("historical final launch disappeared")
                        .because(Cause::LaunchReceiptMissing)
                });
            }
            // The preparation gate can wait behind a completed dispatch.
            jobs::reject_unstarted(ledger, &launch.id)?;
            crate::prepare::disposition::replay_guarded(ledger, shell, launch)?;
            if let Some(result) = replay_launch(ledger, launch)? {
                return Ok(result);
            }
            crate::prepare::disposition::allow_launch(ledger, launch)?;
            if ingress && !matches!(launch.action, Action::Job { .. }) {
                jobs::receive_owned_validity(
                    ledger,
                    &launch.id,
                    launch.validity,
                    &launch.owner,
                    launch.owner_host.as_deref(),
                )?;
            }
            let result = launch_owned(ledger, shell, launch);
            if matches!(launch.action, Action::Job { .. })
                && let Err(error) = &result
                && !matches!(error, Error::Deadline(_))
            {
                crate::launch::job_refused(ledger, launch, error)?;
                if crate::launch::job_refusal(ledger, launch)?.is_some() {
                    crate::prepare::disposition::replay_guarded(ledger, shell, launch)?;
                }
            }
            launch_test_barrier("COMPLETED_GATE")?;
            result
        })
}

/// Debug CLI fixtures stop at real lock boundaries, without sleeps or production controls.
pub(crate) fn launch_test_barrier(phase: &str) -> Result<()> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os(format!("DOGSLED_TEST_LAUNCH_{phase}")) {
        use std::io::BufRead as _;
        let path = std::path::PathBuf::from(path);
        std::fs::write(path.with_extension("ready"), b"ready\n")?;
        let mut go = std::io::BufReader::new(std::fs::File::open(path.with_extension("go"))?);
        go.read_line(&mut String::new())?;
    }
    let _ = phase;
    Ok(())
}

fn launch_owned(ledger: &Ledger, shell: &dyn Shell, launch: &Launch) -> Result<Value> {
    let job = matches!(launch.action, Action::Job { .. });
    if job {
        crate::worktree::require_execution_directory(&launch.cwd)?;
    }
    let (_, saved) = launch_checkout(ledger, launch)?;
    let before = if job {
        crate::worktree::snapshot(shell, &launch.cwd)?
    } else {
        None
    };
    let pin = before.as_ref().map(Linked::pin).transpose()?;
    let repo = saved.as_ref().map(|t| std::path::PathBuf::from(&t.repo));
    let common = crate::worktree::common_dir(shell, std::path::Path::new(&launch.cwd));
    if repo.is_none() && before.is_none() && common.is_err() {
        return launch_guarded(ledger, shell, launch, None);
    }
    let root = repo
        .as_deref()
        .unwrap_or_else(|| std::path::Path::new(&launch.cwd));
    crate::worktree::with_lifecycle(shell, ledger, root, |guard| {
        // Another invocation may have completed or captured this request while we waited.
        // Re-read every owner before fresh discovery can create a generation marker.
        if let Some(result) = replay_launch(ledger, launch)? {
            ledger.with_lock("done", || {
                ledger.child("launches").with_lock(&launch.id, || {
                    crate::prepare::disposition::transfer_guarded(ledger, launch, &result)
                })
            })?;
            return Ok(result);
        }
        if matches!(launch.action, Action::Job { .. }) {
            require_unclaimed(ledger, &launch.id)?;
        }
        crate::prepare::disposition::allow_launch(ledger, launch)?;
        let (recorded, current) = launch_checkout(ledger, launch)?;
        if !recorded {
            check_launch_validity(ledger, launch)?;
        }
        if current != saved {
            return Err(
                crate::worktree::refuse("launch checkout changed while waiting")
                    .because(Cause::CheckoutIdentityMismatch),
            );
        }
        if recorded && saved.is_none() {
            return Err(
                crate::worktree::refuse("recorded launch has no checkout identity")
                    .because(Cause::CheckoutUnavailable),
            );
        }
        let live = if let Some(saved) = &saved {
            let live = crate::worktree::snapshot(shell, &launch.cwd)?.ok_or_else(|| {
                crate::worktree::refuse("prepared checkout disappeared")
                    .because(Cause::CheckoutUnavailable)
            })?;
            crate::worktree::validate_identity(shell, &live)?;
            if saved.identity != live.identity
                || saved.branch != live.branch
                || !crate::worktree::same(&saved.path, &live.path)
            {
                return Err(
                    crate::worktree::refuse("prepared checkout identity changed")
                        .because(Cause::CheckoutIdentityMismatch),
                );
            }
            guard.check_removal(&live)?;
            Some(live)
        } else if let Some(before) = &before {
            let pin = pin.as_ref().ok_or_else(|| {
                crate::worktree::refuse("checkout is unpinned").because(Cause::CheckoutUnavailable)
            })?;
            pin.validate(before)?;
            let observed = crate::worktree::snapshot(shell, &launch.cwd)?.ok_or_else(|| {
                crate::worktree::refuse("checkout disappeared").because(Cause::CheckoutUnavailable)
            })?;
            if before.identity.is_some()
                && before.tree().drift(&observed.tree()) != crate::cleanup::Drift::Same
            {
                return Err(
                    crate::worktree::refuse("checkout identity changed before launch")
                        .because(Cause::CheckoutIdentityMismatch),
                );
            }
            if before.gitdir != observed.gitdir
                || before.head != observed.head
                || before.branch != observed.branch
            {
                return Err(crate::worktree::refuse("checkout changed before launch")
                    .because(Cause::CheckoutIdentityMismatch));
            }
            // Both directory inodes are pinned across the wait. Fresh discovery may create
            // the first generation, but must never replace a known pre-lock identity.
            let live = guard.discover(shell, &launch.cwd)?;
            pin.validate(before)?;
            live
        } else if job {
            return Err(crate::worktree::refuse("repository checkout is unreadable")
                .because(Cause::CheckoutUnavailable));
        } else {
            guard.discover(shell, &launch.cwd)?
        };
        let checkout = live.as_ref().map(crate::worktree::Linked::tree);
        launch_guarded(ledger, shell, launch, checkout.as_ref())
    })
}

fn replay_launch(ledger: &Ledger, launch: &Launch) -> Result<Option<Value>> {
    if let Some(failed) = crate::launch::job_refusal(ledger, launch)? {
        return Err(Error::Invalid(failed));
    }
    if matches!(launch.action, Action::Agent { .. }) {
        return crate::launch::replay(ledger, launch);
    }
    if let Some(value) = crate::launch_store::receipt(ledger, &launch.id)? {
        if let Action::Job {
            cmd,
            timeout_ms,
            idle_timeout_ms,
            ..
        } = &launch.action
        {
            correlate(ledger, launch, cmd, *timeout_ms, *idle_timeout_ms, &value)?;
        }
        return Ok(Some(value));
    }
    Ok(None)
}

fn launch_checkout(
    ledger: &Ledger,
    launch: &Launch,
) -> Result<(bool, Option<crate::cleanup::Tree>)> {
    let preparation = crate::prepare::saved_tree(ledger, &launch.cwd, Some(&launch.id))?;
    let (recorded, captured) = crate::launch::checkout_for_request(ledger, launch)?;
    if preparation
        .as_ref()
        .zip(captured.as_ref())
        .is_some_and(|(prepared, saved)| prepared.identity != saved.identity)
    {
        return Err(
            crate::worktree::refuse("preparation and launch checkout identities differ")
                .because(Cause::CheckoutIdentityMismatch),
        );
    }
    Ok((recorded, preparation.or(captured)))
}

fn launch_guarded(
    ledger: &Ledger,
    shell: &dyn Shell,
    launch: &Launch,
    checkout: Option<&crate::cleanup::Tree>,
) -> Result<Value> {
    if matches!(launch.action, Action::Agent { .. }) {
        let result = crate::launch::agent_guarded(ledger, shell, launch, checkout);
        ledger.with_lock("done", || {
            ledger
                .child("launches")
                .with_lock(&launch.id, || match &result {
                    Ok(value) => {
                        crate::prepare::disposition::transfer_guarded(ledger, launch, value)
                    }
                    Err(_) => crate::prepare::disposition::agent_refused_guarded(ledger, launch),
                })
        })?;
        return result;
    }
    let receipts = ledger.child("launches");
    ledger.with_lock("done", || {
        receipts.with_lock(&launch.id, || {
            let file = launch.id.clone();
            if let Some(value) = crate::launch_store::receipt(ledger, &file)? {
                // A saved receipt is the only evidence that this request dispatched. It
                // replays only when it correlates to this request and to the recorded job.
                if let Action::Job {
                    cmd,
                    timeout_ms,
                    idle_timeout_ms,
                    ..
                } = &launch.action
                {
                    // A correlated receipt replays after expiry. It is read-only: it returns
                    // the saved result and dispatches nothing.
                    correlate(ledger, launch, cmd, *timeout_ms, *idle_timeout_ms, &value)?;
                }
                crate::prepare::disposition::transfer_guarded(ledger, launch, &value)?;
                return Ok(value);
            }
            // New execution checks the request's age before it claims anything, allocates a
            // pane, or dispatches the command.
            if matches!(launch.action, Action::Job { .. }) {
                jobs::check_validity(ledger, launch_validity(ledger, launch)?.as_ref())?;
            }
            let mut result = match &launch.action {
                Action::Job {
                    cmd,
                    timeout_ms,
                    idle_timeout_ms,
                    ..
                } => launch_job(
                    ledger,
                    shell,
                    launch,
                    cmd,
                    *timeout_ms,
                    *idle_timeout_ms,
                    checkout,
                )?,
                Action::Agent { .. } => {
                    return Err(
                        Error::Invalid("agent launch must use its receipt owner".into())
                            .because(Cause::RequestChanged),
                    );
                }
                Action::Place => {
                    return Err(Error::Invalid("place does not launch a pane".into())
                        .because(Cause::InvalidRequest));
                }
            };
            if let Some(checkout) = checkout {
                result["checkout"] = serde_json::to_value(checkout)?;
            }
            crate::launch_store::put_receipt(ledger, &file, &result)?;
            crate::prepare::disposition::transfer_guarded(ledger, launch, &result)?;
            Ok(result)
        })
    })
}

/// Herdr types `agent start` into the pane as one line. A terminal in canonical mode refuses a
/// line over 1024 bytes (`agent_start_input_failed`). The task and the child contract never go on
/// that line, so its length does not depend on them; what remains is the name, the profile's
/// flags and paths on the launch host. This budget refuses a line those make too long. The
/// margin covers the newline and Herdr's own quoting, which can differ from ours.
pub const LINE_BUDGET: usize = 960;

/// The bytes of the line Herdr types for `kind` with `args`, with each argument quoted for a
/// POSIX shell.
#[must_use]
pub fn line_len(kind: &str, args: &[String]) -> usize {
    kind.len()
        + args
            .iter()
            .map(|arg| 1 + crate::shell::quote(arg).len())
            .sum::<usize>()
}

/// The files on the launch host that hold the text a launch does not type: the task and the
/// child contract. They outlive the pane for review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub task: String,
    pub contract: String,
}

impl Files {
    /// The paths for launch `id` in the `launches` directory `dir`. Nothing is written.
    #[must_use]
    pub fn at(dir: &std::path::Path, id: &str) -> Self {
        let path = |suffix: &str| dir.join(format!("{id}.{suffix}")).display().to_string();
        Self {
            task: path("task.md"),
            contract: path("contract.md"),
        }
    }

    /// Write the task and the child contract for launch `id`, and return their paths.
    pub fn write(dir: &std::path::Path, id: &str, message: &str) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let files = Self::at(dir, id);
        std::fs::write(&files.task, message)?;
        std::fs::write(&files.contract, crate::done::CONTRACT)?;
        Ok(files)
    }
}

/// The harness arguments after `--`: `lead` (the unit seed flags), Pi's session name and profile
/// flags, the child contract (`crate::done::CONTRACT`) as system instructions, then the task.
/// The task is always read from `files.task`: Pi's `@file`, or a pointer for Claude and Codex.
/// Pi and Claude read the contract from `files.contract`. Codex has no file form for
/// `developer_instructions`, so its contract stays inline; that text is fixed. No argument
/// holds task text, so the line is the same for any task. A line over `LINE_BUDGET` is refused
/// here, before Herdr can refuse it in the pane.
pub fn agent_args(
    kind: &str,
    name: &str,
    lead: &[String],
    files: &Files,
    profile: Option<&crate::profiles::Profile>,
) -> Result<Vec<String>> {
    let args = agent_argv(kind, name, lead, files, profile)?;
    let len = line_len(kind, &args);
    if len > LINE_BUDGET {
        return Err(line_budget_error(kind, len));
    }
    Ok(args)
}

/// The Pi arguments that resume a child's session, from the same inputs as `agent_argv`.
/// The session keeps the child's name, model, and thinking level, and its transcript holds
/// the task, so none of them is given again. Its profile's prompt files and `pi_args`, the
/// child contract, and the unit seed are given again, as at launch. The unit seed's session
/// selection is replaced by the session file.
pub(crate) fn resume_argv(
    session: &str,
    unit_file: Option<&str>,
    files: &Files,
    profile: Option<&crate::profiles::Profile>,
) -> Vec<String> {
    let mut args = vec!["--session".to_owned(), session.to_owned()];
    if let Some(file) = unit_file {
        args.extend(["--todo-unit-file".to_owned(), file.to_owned()]);
    }
    args.extend(
        profile
            .map(crate::profiles::Profile::resume_flags)
            .unwrap_or_default(),
    );
    args.extend(["--append-system-prompt".to_owned(), files.contract.clone()]);
    args
}

/// Encode argv without dispatch. The launch owner records a typed budget refusal before
/// allocation; every dispatch still uses `agent_args` to enforce the limit.
pub(crate) fn agent_argv(
    kind: &str,
    name: &str,
    lead: &[String],
    files: &Files,
    profile: Option<&crate::profiles::Profile>,
) -> Result<Vec<String>> {
    let mut args = lead.to_vec();
    let task = match kind {
        "pi" => {
            args.extend(["--name".to_owned(), name.to_owned()]);
            args.extend(
                profile
                    .map(crate::profiles::Profile::pi_flags)
                    .unwrap_or_default(),
            );
            args.extend(["--append-system-prompt".to_owned(), files.contract.clone()]);
            format!("@{}", files.task)
        }
        "claude" | "codex" if profile.is_none() => {
            if kind == "claude" {
                args.extend([
                    "--append-system-prompt-file".to_owned(),
                    files.contract.clone(),
                ]);
            } else {
                // Codex adds `developer_instructions` to its own; the value is TOML.
                args.extend([
                    "-c".to_owned(),
                    format!(
                        "developer_instructions={}",
                        toml::Value::String(crate::done::CONTRACT.to_owned())
                    ),
                ]);
            }
            format!(
                "Your task is in {}. Read that file and do the task.",
                files.task
            )
        }
        "claude" | "codex" => {
            return Err(Error::Invalid(
                "profiles configure Pi children; omit --profile or use --kind pi".into(),
            )
            .because(Cause::ProfileInvalid));
        }
        other => {
            return Err(Error::Invalid(format!(
                "kind {other} cannot take its task at launch; use one of {}",
                KINDS.join(", ")
            ))
            .because(Cause::InvalidRequest));
        }
    };
    args.push(task);
    Ok(args)
}

pub(crate) fn line_budget_error(kind: &str, len: usize) -> Error {
    Error::Invalid(format!(
        "the {kind} launch line is {len} bytes, over the {LINE_BUDGET}-byte budget: Herdr \
         types it as one terminal line, which holds at most 1024 bytes; the task is not on \
         it, so shorten the name, the profile's flags or the state directory's path"
    ))
    .because(Cause::CommandTooLong)
}

/// A new request runs now only when no ticket that could take one of its hosts waits ahead of
/// it; otherwise the caller enqueues it, and admission serves the queue in order. `None` means
/// queue it.
#[cfg(test)]
pub fn submit(fleet: &ActionFleet, request: &Request, now: u64) -> Result<Option<Value>> {
    admit_direct(fleet, request, || submit_selected(fleet, request, now))
}

/// Commands keep known-result replay and queueing independent of observation.
pub(crate) fn submit_current(
    fleet: &Fleet,
    request: &Request,
    waiting: bool,
    now: u64,
) -> Result<Option<Value>> {
    submit_using(fleet, request, waiting, now, || {
        if let Some(result) = retained_admission(fleet, request, now)? {
            return Ok(Some(result));
        }
        submit_selected(&ActionFleet::from_fleet(fleet)?, request, now)
    })
}

/// Runs `perform` under the request's admission lock. Every queue ticket that the attempt
/// needs is saved before the lock is released, so an attempt with no launch and no ticket
/// whose lock is free lost its dispatcher (`fail_abandoned_dispatches`).
fn submit_using(
    fleet: &Fleet,
    request: &Request,
    waiting: bool,
    now: u64,
    perform: impl FnOnce() -> Result<Option<Value>>,
) -> Result<Option<Value>> {
    admit_direct(fleet, request, || {
        match perform() {
            Ok(None) => {
                let ticket = enqueue(fleet.ledger, request.clone(), waiting, now)?;
                Ok(Some(json!({"queued":true,"ticket":ticket})))
            }
            Err(error @ Error::Launch(_)) => {
                let ticket = enqueue_retry(fleet.ledger, request.clone(), waiting, &error, now)?;
                Ok(Some(
                    json!({"queued":true,"ticket":ticket,"retrying":error.to_string()}),
                ))
            }
            // A failed direct job or agent keeps a failed ticket, so the service settles what
            // it holds as it settles a failed queued request. Its caller gets the error now, so
            // no ticket notice repeats it.
            Err(error) if matches!(request.action, Action::Job { .. } | Action::Agent { .. }) => {
                let ticket = enqueue(fleet.ledger, request.clone(), false, now)?;
                update_ticket(fleet.ledger, &ticket, |ticket| {
                    ticket.state = "failed".into();
                    ticket.error = Some(error.to_string());
                    ticket.diagnostic = error.diagnostic().cloned();
                    ticket.notified = true;
                })?;
                Err(error)
            }
            result => result,
        }
    })
}

/// Runs `perform` under the request's admission lock, once the request may be admitted.
fn admit_direct(
    fleet: &Fleet,
    request: &Request,
    perform: impl FnOnce() -> Result<Option<Value>>,
) -> Result<Option<Value>> {
    record_request_validity(fleet.ledger, request)?;
    launch_test_barrier("PLACEMENT_BEFORE_ADMISSION")?;
    crate::admissions::lock(fleet.ledger, &request.id, || {
        if matches!(request.action, Action::Place)
            && crate::preparation_retirement::prohibited(fleet.ledger, request)?
        {
            placement::settle_retired(fleet, request)?;
        }
        allow_admission(fleet.ledger, request)?;
        perform()
    })
}

fn submit_selected(fleet: &ActionFleet, request: &Request, now: u64) -> Result<Option<Value>> {
    if !placement::reserved(fleet.ledger, request)? && waits_behind(fleet, request)? {
        placement::record(fleet.ledger, request)?;
        return Ok(None);
    }
    perform_locked(fleet, request, now)
}

/// The hosts a request may use: its pinned host, or every host.
fn candidates(fleet: &Fleet, request: &Request) -> Vec<String> {
    match request.host.as_deref() {
        Some(host) => vec![
            fleet
                .find(host)
                .map_or_else(|_| host.to_owned(), |h| h.id.clone()),
        ],
        None => fleet.hosts.iter().map(|h| h.id.clone()).collect(),
    }
}

/// Order holds per host. A pending ticket keeps `request` back only when the two could take the
/// same host, so a full peer never holds back work for a host with room.
pub(crate) fn waits_behind(fleet: &Fleet, request: &Request) -> Result<bool> {
    let wanted = candidates(fleet, request);
    Ok(queue(fleet.ledger)?
        .iter()
        .filter(|t| t.state == "pending" && t.request.id != request.id)
        .any(|t| {
            candidates(fleet, &t.request)
                .iter()
                .any(|h| wanted.contains(h))
        }))
}

/// Caller-owned progress is durable before any preparation or launch side effect. An
/// interrupted preparation cannot be adopted: only a saved launch may be resumed.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Attempt {
    pub request: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<u64>,
    /// Boxed with `unit`: few admissions carry either, and settlement holds every admission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordinary_release: Option<Box<crate::launch::OrdinaryReleaseIntent>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<PlacementProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<Host>,
    pub launch: Option<Launch>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<crate::diagnostic::Diagnostic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<Box<crate::unit_request::Prepared>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}

#[cfg(test)]
pub fn perform(fleet: &ActionFleet, request: &Request, now: u64) -> Result<Option<Value>> {
    jobs::validate_id(&request.id)?;
    crate::admissions::lock(fleet.ledger, &request.id, || {
        perform_locked(fleet, request, now)
    })
}

/// The caller owns the request's admission lock. Commit uses this path so the lock is
/// never reacquired while `runtime::start` enters admission.
pub(crate) fn admission_completion(ledger: &Ledger, id: &str) -> Result<Option<u64>> {
    jobs::validate_id(id)?;
    let Some(attempt) = crate::admissions::get(ledger, id)? else {
        return Ok(None);
    };
    completion_from_admission(ledger, id, &attempt)
}

fn completion_from_admission(ledger: &Ledger, id: &str, attempt: &Attempt) -> Result<Option<u64>> {
    completion_from_admission_with(ledger, id, attempt, None)
}

fn completion_from_admission_with(
    ledger: &Ledger,
    id: &str,
    attempt: &Attempt,
    snapshot: Option<&SettlementSnapshot>,
) -> Result<Option<u64>> {
    if attempt.finished_ms.is_none() {
        return Ok(None);
    }
    let request: Request = serde_json::from_value(attempt.request.clone())?;
    let terminal = if let Some(intent) = &attempt.ordinary_release {
        intent.certificate.validate()?;
        attempt.launch.as_ref() == Some(&intent.certificate.launch)
            && intent
                .acknowledgement
                .as_ref()
                .is_some_and(|ack| ack.certificate == intent.certificate)
    } else if let Some(unit) = &attempt.unit {
        let terminal = usize::from(unit.abandoned.is_some())
            + usize::from(unit.returned.is_some())
            + usize::from(unit.stopped.is_some());
        terminal == 1 && (unit.settlement_ack.is_some() || !unit.custody_acks.is_empty())
    } else if settlement_cancellation(ledger, &request, snapshot)?.is_some() {
        true
    } else if let Some(progress) = &attempt.placement {
        progress.version == crate::node::PLACEMENT_VERSION
            && matches!(
                progress.phase,
                PlacementPhase::Completed { .. } | PlacementPhase::PreparationFailed { .. }
            )
    } else {
        attempt.launch.as_ref().is_some_and(|launch| {
            let item = snapshot.map_or_else(
                || crate::store::read(ledger, |tx| crate::tables::item(tx, id)),
                |rows| Ok(retained_row(&rows.items, id)?.cloned()),
            );
            item.is_ok_and(|item| {
                item.is_some_and(|item| {
                    item.id == id
                        && item.host == launch.host
                        && item.closed_ms == attempt.finished_ms
                        && item.resource_closed_ms.is_none()
                })
            })
        }) || settlement_cancellation(ledger, &request, snapshot)?.is_some()
            || confirmed_unstarted(ledger, id, attempt, snapshot)?
    };
    let created = request.validity.map(|v| v.created_ms);
    if let Some(snapshot) = snapshot {
        completion_from_clock(
            &snapshot.launch.clock,
            attempt.finished_ms,
            created,
            terminal,
        )
    } else {
        jobs::completion_time(ledger, attempt.finished_ms, created, terminal)
    }
}

fn retained_admission(fleet: &Fleet, request: &Request, now: u64) -> Result<Option<Value>> {
    if !matches!(request.action, Action::Job { .. }) {
        let attempt = crate::admissions::get(fleet.ledger, &request.id)?;
        if let Some(mut attempt) = attempt {
            if attempt.request != serde_json::to_value(request)? {
                return Err(crate::unit_transport::conflict("admission request changed"));
            }
            if attempt
                .host
                .as_ref()
                .is_some_and(|host| fleet.find(&host.id).is_err())
            {
                // Replay still validates its recorded transport against the selected source.
                return Ok(None);
            }
            if matches!(request.action, Action::Place) {
                if let Some(result) = placement::retained(fleet, &attempt, request)? {
                    return Ok(Some(result));
                }
            } else if matches!(request.action, Action::Agent { .. }) {
                if let Some(result) = attempt.result.clone() {
                    return Ok(Some(result));
                }
                if let (Some(host), Some(launch)) = (&attempt.host, &attempt.launch)
                    && host.is_local()
                {
                    // Selection is complete. Recover finish() without acquiring a fleet view.
                    record_request_validity(fleet.ledger, request)?;
                    admission_completion(fleet.ledger, &request.id)?;
                    allow_admission(fleet.ledger, request)?;
                    check_request_validity(fleet.ledger, request)?;
                    if let Some(unit) = &attempt.unit
                        && (unit.committed.is_none() || unit.abandoned.is_some())
                    {
                        return Err(crate::unit_transport::conflict("request is not committed"));
                    }
                    let result = finish(fleet, request, host, launch, now);
                    let result =
                        record_launch_outcome(fleet.ledger, &request.id, &mut attempt, result)?;
                    save_result(fleet.ledger, &request.id, attempt, &result)?;
                    return Ok(Some(result));
                }
            }
        }
    }
    Ok(None)
}

fn restored_request(ledger: &Ledger, request: &Request) -> Result<Request> {
    let mut request = request.clone();
    if let Action::Job { validity, .. } = &mut request.action {
        *validity = jobs::request_validity(ledger, &request.id)?;
    }
    Ok(request)
}

pub(crate) fn perform_current_locked(
    fleet: &Fleet,
    request: &Request,
    now: u64,
) -> Result<Option<Value>> {
    if let Some(result) = retained_admission(fleet, request, now)? {
        return Ok(Some(result));
    }
    perform_locked(&ActionFleet::from_fleet(fleet)?, request, now)
}

pub(crate) fn perform_locked(
    fleet: &ActionFleet,
    request: &Request,
    now: u64,
) -> Result<Option<Value>> {
    record_request_validity(fleet.ledger, request)?;
    admission_completion(fleet.ledger, &request.id)?;
    if let Some(result) = retained_admission(fleet, request, now)? {
        return Ok(Some(result));
    }
    // Admission checks the request's age before it places, prepares, or dispatches
    // anything. A request that may not start new execution is refused here.
    allow_admission(fleet.ledger, request)?;
    if !matches!(request.action, Action::Place) {
        check_request_validity(fleet.ledger, request)?;
    }
    if matches!(request.action, Action::Place) {
        let mut result = placement::perform(fleet, request, now)?;
        if let Some(value) = &mut result
            && value["status"] == "pending_release"
        {
            let ticket = enqueue(fleet.ledger, request.clone(), false, now)?;
            update_ticket(fleet.ledger, &ticket, |t| {
                t.result = Some(value.clone());
            })?;
            value["ticket"] = json!(ticket);
        }
        return Ok(result);
    }
    let restored = restored_request(fleet.ledger, request)?;
    let request = &restored;
    let id = request.id.as_str();
    if let Some(mut attempt) = crate::admissions::get(fleet.ledger, id)? {
        if attempt.request != serde_json::to_value(request)? {
            return Err(Error::Invalid(format!(
                "request {} changed after placement",
                request.id
            )));
        }
        if let Some(unit) = &attempt.unit {
            if unit.committed.is_none() || unit.abandoned.is_some() {
                return Err(crate::unit_transport::conflict("request is not committed"));
            }
            if let Some(result) = &attempt.result {
                return Ok(Some(result.clone()));
            }
        }
        if attempt.launch.is_some() && !matches!(request.action, Action::Agent { .. }) {
            return Err(Error::Invalid(format!(
                "request {} already attempted a non-reconcilable launch; inspect before resubmitting",
                request.id
            )));
        }
        if let Some(host) = attempt.host.clone() {
            if attempt.launch.is_none() {
                // A returned remote failure is safe to repeat: checkout validates identity,
                // and preparation replays its request-keyed receipt. An interrupted local
                // preparation, or one with no returned error, still requires inspection.
                let retry_queued = queue(fleet.ledger)?.iter().any(|t| {
                    t.request.id == request.id
                        && t.retry.attempts > 0
                        && matches!(t.state.as_str(), "pending" | "admitting")
                });
                if host.is_local() || attempt.error.is_none() || !retry_queued {
                    return Err(Error::Invalid(format!(
                        "request {} stopped during preparation on {}; inspect that host before resubmitting: {}",
                        request.id,
                        host.label,
                        attempt
                            .error
                            .as_deref()
                            .unwrap_or("preparation outcome is unknown")
                    )));
                }
                if matches!(
                    placement(fleet, request, Some(&host.id), now)?,
                    Placement::Full { .. }
                ) {
                    return Ok(None);
                }
                let prepared = prepare_launch(fleet, request, &host);
                let launch = match prepared {
                    Ok(launch) => launch,
                    Err(error) => {
                        attempt.error = Some(error.to_string());
                        attempt.diagnostic = error.diagnostic().cloned();
                        crate::admissions::put(fleet.ledger, id, &attempt)?;
                        return Err(prelaunch_error(error));
                    }
                };
                attempt.launch = Some(launch);
                attempt.error = None;
                attempt.diagnostic = None;
                crate::admissions::put(fleet.ledger, id, &attempt)?;
            }
            let launch = attempt
                .launch
                .as_ref()
                .ok_or_else(|| Error::Invalid("missing prepared launch".into()))?;
            let result = finish(fleet, request, &host, launch, now);
            let result = record_launch_outcome(fleet.ledger, id, &mut attempt, result)?;
            save_result(fleet.ledger, id, attempt, &result)?;
            return Ok(Some(result));
        }
        if attempt.unit.is_none() && (attempt.launch.is_some() || attempt.result.is_some()) {
            return Err(Error::Invalid("admission has no selected host".into()));
        }
    }
    begin(fleet, request, now)
}

fn record_launch_outcome(
    ledger: &Ledger,
    id: &str,
    attempt: &mut Attempt,
    outcome: Result<Value>,
) -> Result<Value> {
    if let Err(error) = &outcome {
        attempt.error = Some(error.to_string());
        attempt.diagnostic = error.diagnostic().cloned();
        crate::admissions::put(ledger, id, attempt)?;
    }
    outcome
}

fn save_result(ledger: &Ledger, id: &str, mut attempt: Attempt, result: &Value) -> Result<()> {
    attempt.result = Some(result.clone());
    crate::admissions::put(ledger, id, &attempt)?;
    crate::unit_request::crash_point("admission-result-saved");
    Ok(())
}

fn begin(fleet: &ActionFleet, request: &Request, now: u64) -> Result<Option<Value>> {
    let mut attempt = Attempt {
        ordinary_release: None,
        request: serde_json::to_value(request)?,
        finished_ms: None,
        placement: None,
        host: None,
        launch: None,
        error: None,
        diagnostic: None,
        unit: crate::admissions::get(fleet.ledger, &request.id)?.and_then(|a| a.unit),
        result: None,
    };
    if matches!(request.action, Action::Job { .. }) {
        crate::admissions::put(fleet.ledger, &request.id, &attempt)?;
    }
    let placed = match placement(fleet, request, request.host.as_deref(), now) {
        Ok(placed) => placed,
        Err(error) => {
            attempt.host = crate::job_store::selection(fleet.ledger, &request.id)?
                .map(|id| fleet.find(&id).cloned())
                .transpose()?;
            attempt.error = Some(error.to_string());
            attempt.diagnostic = error.diagnostic().cloned();
            if matches!(request.action, Action::Job { .. }) {
                crate::admissions::put(fleet.ledger, &request.id, &attempt)?;
            }
            return Err(error);
        }
    };
    let Placement::Placed { host, .. } = placed else {
        return Ok(None);
    };
    attempt.host = Some(host.clone());
    crate::admissions::put(fleet.ledger, &request.id, &attempt)?;
    let prepared = prepare_launch(fleet, request, &host);
    let launch_request = match prepared {
        Ok(launch) => launch,
        Err(error) => {
            attempt.error = Some(error.to_string());
            attempt.diagnostic = error.diagnostic().cloned();
            crate::admissions::put(fleet.ledger, &request.id, &attempt)?;
            return Err(prelaunch_error(error));
        }
    };
    attempt.launch = Some(launch_request.clone());
    crate::admissions::put(fleet.ledger, &request.id, &attempt)?;
    let result = finish(fleet, request, &host, &launch_request, now);
    let result = record_launch_outcome(fleet.ledger, &request.id, &mut attempt, result)?;
    save_result(fleet.ledger, &request.id, attempt, &result)?;
    Ok(Some(result))
}

/// Only transport errors are retryable before a launch receipt exists. Local setup errors
/// and the peer's structured refusals remain terminal.
fn prelaunch_error(error: Error) -> Error {
    if transient_ssh(&error) {
        Error::Launch(error.to_string())
    } else {
        error
    }
}

fn prepare_launch(fleet: &Fleet, request: &Request, host: &Host) -> Result<Launch> {
    let checkout = request
        .repository
        .as_ref()
        .map(|repo| {
            crate::checkout::ensure(fleet, host, repo, request)
                .map_err(|error| error.correlate(Some(&request.id)).on_host(&host.label))
        })
        .transpose()?;
    let prepared = if let Some(branch) = &request.branch {
        let repo = request
            .repository
            .as_ref()
            .ok_or_else(|| Error::Invalid("branch requires repository".into()))?;
        let query = crate::prepare::PreparationLookup {
            version: crate::prepare::disposition::VERSION,
            request: request.clone(),
            host: host.clone(),
            preparation: crate::prepare::envelope(
                fleet,
                host,
                repo,
                branch,
                request.base.as_deref(),
                &request.id,
            )?,
            binding: None,
        };
        if let Some(saved) = crate::preparation_store::expectations::get(fleet.ledger, &request.id)?
        {
            if serde_json::to_value(&saved)? != serde_json::to_value(&query)? {
                return Err(crate::unit_transport::conflict(
                    "preparation expectation changed",
                ));
            }
        } else {
            crate::preparation_store::expectations::put(fleet.ledger, &request.id, &query)?;
        }
        crate::prepare::run(
            fleet,
            host,
            repo,
            branch,
            request.base.as_deref(),
            &request.id,
        )
        .map_err(|error| error.correlate(Some(&request.id)).on_host(&host.label))?
    } else {
        crate::prepare::Prepared::default()
    };
    prepared_launch(fleet, request, host, checkout, prepared)
}

fn prepared_launch(
    fleet: &Fleet,
    request: &Request,
    host: &Host,
    checkout: Option<String>,
    prepared: crate::prepare::Prepared,
) -> Result<Launch> {
    let cwd = if request.branch.is_some() {
        prepared
            .path
            .clone()
            .ok_or_else(|| Error::Invalid("the prepared worktree has no path".into()))?
    } else if host.is_local() {
        request.cwd.clone()
    } else if let (Some(checkout), Some(repo)) = (checkout, &request.repository) {
        let cwd = std::path::Path::new(&request.cwd).canonicalize()?;
        let working_root = std::path::Path::new(&repo.working_root).canonicalize()?;
        let relative = cwd
            .strip_prefix(&working_root)
            .map_err(|_| Error::Invalid("repository cwd is outside its working root".into()))?;
        std::path::Path::new(&checkout)
            .join(relative)
            .display()
            .to_string()
    } else {
        request.cwd.clone()
    };
    let unit = crate::admissions::get(fleet.ledger, &request.id)?
        .and_then(|a| a.unit)
        .and_then(|u| u.committed)
        .map(crate::unit_transport::seed_from_commit);
    crate::unit_request::crash_point("preparation-returned-before-launch");
    let mut action = request.action.clone();
    if let Action::Job { validity, .. } = &mut action {
        *validity = jobs::request_validity(fleet.ledger, &request.id)?;
    }
    Ok(Launch {
        id: request.id.clone(),
        validity: request.validity,
        preparation_protocol: prepared
            .binding
            .as_ref()
            .map(|_| crate::prepare::disposition::VERSION),
        preparation: prepared.binding,
        unit,
        action,
        host: host.id.clone(),
        cwd,
        pane: if matches!(request.action, Action::Agent { .. } | Action::Place) {
            prepared.pane_id
        } else {
            None
        },
        terminal: if matches!(request.action, Action::Agent { .. }) {
            prepared.terminal_id
        } else {
            None
        },
        workspace: host.is_local().then(|| request.workspace.clone()).flatten(),
        workspace_name: request.workspace_name.clone(),
        owner: request.owner.clone(),
        owner_host: request.owner_host.clone(),
    })
}

fn finish(
    fleet: &Fleet,
    request: &Request,
    host: &Host,
    launch_request: &Launch,
    now: u64,
) -> Result<Value> {
    let launched = if host.is_local() {
        launch(
            fleet.ledger,
            fleet.shell,
            launch_request,
            now,
            Some(if matches!(request.action, Action::Job { .. }) {
                jobs::VALIDITY_PROTOCOL_VERSION
            } else {
                jobs::REQUEST_VALIDITY_PROTOCOL_VERSION
            }),
        )
    } else {
        crate::launch_files::push(fleet, host, &request.id)?;
        let mut args = vec![
            "launch".into(),
            "--preparation-protocol".into(),
            crate::prepare::disposition::VERSION.to_string(),
            "--request".into(),
            serde_json::to_string(launch_request)?,
        ];
        // The validity protocol rides with a job launch. A peer that does not speak it
        // rejects the flag, and the caller reports an unsupported protocol.
        if matches!(request.action, Action::Job { .. }) {
            args.extend([
                "--job-validity".into(),
                crate::jobs::VALIDITY_PROTOCOL_VERSION.to_string(),
            ]);
        } else {
            args.extend([
                "--request-validity".into(),
                jobs::REQUEST_VALIDITY_PROTOCOL_VERSION.to_string(),
            ]);
        }
        fleet.remote_setup(host, &args)
    };
    let response = launched.map_err(|e| {
        if retryable(&e) && matches!(request.action, Action::Agent { .. }) {
            Error::Launch(e.to_string())
        } else {
            e
        }
    })?;
    let result = if launch_request.preparation.is_some() {
        let response = if host.is_local() {
            crate::prepare::launch_response(fleet.ledger, launch_request, response)?
        } else {
            response
        };
        crate::prepare::accept_launch(fleet, host, launch_request, response)?
    } else {
        response
    };
    let pane = result["pane"]
        .as_str()
        .ok_or_else(|| Error::Invalid("launch returned no pane".into()))?;
    // Queued and still-launching requests have no item: only a successful receipt
    // reaches this point. Preserve its host-clock confirmation, not admission's `now`.
    // Both agents and jobs record a provable local owner session for lead attribution.
    let owner_session = owner_session(fleet, request);
    let item = item(request, host.id.clone(), pane, &result, now, owner_session)?;
    record_child(fleet.ledger, &item, result)
}

/// Record the launched child and its custody, and return the launch result.
///
/// The custody starts at the origin: the owner holds the child until a lead claims it.
/// A custody record that cannot be read or written is a diagnostic only. The child is
/// running, and a claim derives the origin record from the item when the custody file
/// holds none, so a custody failure never turns confirmed execution into a failed
/// launch.
pub(crate) fn record_child(ledger: &Ledger, item: &Item, result: Value) -> Result<Value> {
    items::record(ledger, item.clone())?;
    if item.kind == "agent"
        && let Err(error) = crate::custody::ensure(ledger, item)
    {
        eprintln!(
            "dogsled: custody record for {} failed: {error}; a claim derives it from the item",
            item.id
        );
    }
    Ok(result)
}

/// The owner's harness session identity, when this host can prove it.
///
/// Only the owner host can observe this identity. Lead history uses it for attribution;
/// only agent custody uses it to decide whether the owner session ended.
fn owner_session(fleet: &Fleet, request: &Request) -> Option<String> {
    let hostname = crate::inbox::hostname();
    if request.owner_host.as_deref() != Some(hostname.as_str()) {
        return None;
    }
    crate::probe::agent_list(fleet.shell)
        .ok()?
        .into_iter()
        .find(|agent| agent.pane == request.owner)
        .and_then(|agent| agent.agent_session)
}

/// The owner's record of what `request` started. The profile's role wins; otherwise a child
/// with a branch is a writer.
fn item(
    request: &Request,
    host: String,
    pane: &str,
    result: &Value,
    now: u64,
    owner_session: Option<String>,
) -> Result<Item> {
    let text = |key: &str| result[key].as_str().map(str::to_owned);
    let (kind, name, harness) = match &request.action {
        // A job is named for its program, so the board shows it before any snapshot has it.
        Action::Job { cmd, .. } => (
            "job",
            cmd.first()
                .map(|c| c.rsplit('/').next().unwrap_or(c).to_owned()),
            None,
        ),
        Action::Agent { name, kind, .. } => ("agent", Some(name.clone()), Some(kind.clone())),
        Action::Place => return Err(Error::Invalid("place cannot create an item".into())),
    };
    let role = harness.as_ref().map(|_| {
        text("role").unwrap_or_else(|| {
            if request.branch.is_some() {
                "writer"
            } else {
                "reader"
            }
            .into()
        })
    });
    Ok(Item {
        id: request.id.clone(),
        kind: kind.into(),
        host,
        pane: pane.into(),
        owner_pane: request.owner.clone(),
        owner_session,
        name,
        created_ms: now,
        launch_confirmed_ms: result["launch_confirmed_ms"].as_u64(),
        closed_ms: None,
        harness,
        role,
        profile: text("profile"),
        model: text("model"),
        ..Item::default()
    })
}

/// The ticket addressed by a request ID or ticket ID on this host.
fn queued_ticket(ledger: &Ledger, id: &str) -> Result<Ticket> {
    if let Some(request) = crate::address::request_id(ledger, id)?
        && let Some(ticket) = ticket_for_request(ledger, &request)?
    {
        return Ok(ticket);
    }
    Err(Error::Invalid(format!("unknown ticket {id}")))
}

fn update_ticket(ledger: &Ledger, id: &str, update: impl FnOnce(&mut Ticket)) -> Result<Ticket> {
    let floor = jobs::clock_floor(ledger)?;
    crate::store::write(ledger, |tx| {
        let mut ticket = crate::tables::ticket(tx, id)?
            .ok_or_else(|| Error::Invalid(format!("unknown ticket {id}")))?;
        let before = serde_json::to_vec(&ticket)?;
        end_expired_wait(&mut ticket);
        let state = ticket.state.clone();
        update(&mut ticket);
        if state != ticket.state
            && matches!(ticket.state.as_str(), "admitted" | "failed" | "cancelled")
            && cancellation(ledger, &ticket.request)?.is_none_or(|saved| saved.release != "pending")
        {
            jobs::finish_once_in(tx, floor, &mut ticket.finished_ms, Some(ticket.created_ms))?;
            ticket_completion_in(ledger, tx, &ticket)?;
        }
        if serde_json::to_vec(&ticket)? != before {
            crate::tables::put_ticket(tx, &ticket)?;
        }
        Ok(ticket)
    })
}

fn report_admission_failure(ledger: &Ledger, ticket: &Ticket, error: &Error) -> Result<()> {
    eprintln!("dogsled admission {}: {error}", ticket.request.id);
    update_ticket(ledger, &ticket.id, |t| {
        t.error = Some(error.to_string());
    })?;
    Ok(())
}

/// A ticket left admitting by a stopped service. Work that can resume safely goes back to
/// pending; any other ticket fails and names the host to inspect.
fn interrupted_admission(ledger: &Ledger, ticket: &Ticket) -> Result<Ticket> {
    let saved = crate::admissions::get(ledger, &ticket.request.id)?;
    let recoverable = (matches!(ticket.request.action, Action::Place)
        && saved.as_ref().is_some_and(|a| {
            a.placement
                .as_ref()
                .is_some_and(|p| p.version == crate::node::PLACEMENT_VERSION)
        }))
        || matches!(ticket.request.action, Action::Agent { .. })
            && saved.as_ref().is_some_and(|a| {
                a.launch.is_some()
                    || (a.unit.is_some() && a.host.is_none())
                    || (ticket.retry.attempts > 0
                        && a.error.is_some()
                        && a.host.as_ref().is_some_and(|h| !h.is_local()))
            });
    update_ticket(ledger, &ticket.id, |t| {
        t.state = if recoverable { "pending" } else { "failed" }.into();
        t.diagnostic = saved.as_ref().and_then(|a| a.diagnostic.clone());
        let message =
            "service stopped during admission; inspect the selected host before resubmitting";
        t.error = Some(t.diagnostic.as_ref().map_or_else(
            || message.into(),
            |diagnostic| format!("{message}; {diagnostic}"),
        ));
    })
}

fn admit(fleet: &ActionFleet, now: u64) -> Result<()> {
    // Hosts that had no room for an earlier ticket in this pass. A later ticket that can use
    // only these hosts waits, so it cannot pass an earlier one; any other ticket is still served.
    let mut full: Vec<String> = Vec::new();
    // Finished tickets that were already notified are projected by repair_cancellations.
    for ticket in tickets_in_states(fleet.ledger, &["pending", "admitting"])? {
        let expected_request = serde_json::to_value(&ticket.request)?;
        let result = crate::admissions::lock(fleet.ledger, &ticket.request.id, || {
            let Some(mut ticket) = queued(fleet.ledger, &ticket.id)? else {
                return Ok(());
            };
            if serde_json::to_value(&ticket.request)? != expected_request {
                return Err(crate::unit_transport::conflict(
                    "queued request changed before admission",
                ));
            }
            if let Some(saved) = cancellation(fleet.ledger, &ticket.request)? {
                project_cancellation(fleet.ledger, &saved)?;
                return Ok(());
            }
            if ticket.state == "admitting" {
                ticket = interrupted_admission(fleet.ledger, &ticket)?;
            }
            if ticket.state != "pending" || !ticket.retry.ready(now) {
                return Ok(());
            }
            let hosts = candidates(fleet, &ticket.request);
            if hosts.iter().all(|h| full.contains(h)) {
                return Ok(());
            }
            // The claim alone wakes no observation pass: an attempt that finds no room
            // returns the ticket to `pending`, and a launch's own writes wake observation.
            let claimed = crate::store::observing(|| {
                update_ticket(fleet.ledger, &ticket.id, |t| {
                    if t.state == "pending" {
                        t.state = "admitting".into();
                    }
                })
            })?;
            if claimed.state != "admitting" {
                return Ok(());
            }
            // No store lock spans SSH, cloning, hooks, or agent readiness.
            let outcome = perform_locked(fleet, &claimed.request, now);
            launch_test_barrier("BEFORE_FINALIZATION")?;
            let no_room = matches!(&outcome, Ok(None));
            let finish = |t: &mut Ticket| match outcome {
                Ok(Some(result)) if result["status"] == "pending_release" => {
                    t.state = "pending".into();
                    t.result = Some(result);
                    t.error = Some("placement release pending; resume the original request".into());
                }
                Ok(Some(result)) => {
                    t.state = "admitted".into();
                    t.result = Some(result);
                    t.wait_reason = None;
                    t.error = None;
                    t.diagnostic = None;
                }
                Ok(None) => t.state = "pending".into(),
                // A refused request fails at once; a failed launch, SSH, or Herdr call is retried.
                Err(error @ Error::Launch(_)) if t.retry.attempts + 1 < LAUNCH_TRIES => {
                    t.state = "pending".into();
                    t.retry.fail(now, &t.id);
                    t.error = Some(format!("attempt {}: {error}", t.retry.attempts));
                    t.diagnostic = error.diagnostic().cloned();
                }
                Err(error) => {
                    t.state = "failed".into();
                    t.diagnostic = error.diagnostic().cloned();
                    t.error = Some(if t.retry.attempts > 0 {
                        format!("{error} (after {} attempts)", t.retry.attempts + 1)
                    } else {
                        error.to_string()
                    });
                }
            };
            if no_room {
                // The ticket waits as before, so the attempt wakes nothing. Each lane round
                // retries it, and the next scheduled pass shows its new wait reason.
                crate::store::observing(|| update_ticket(fleet.ledger, &ticket.id, finish))?;
                full.extend(hosts);
            } else {
                update_ticket(fleet.ledger, &ticket.id, finish)?;
            }
            Ok(())
        });
        if let Err(error) = result {
            report_admission_failure(fleet.ledger, &ticket, &error)?;
        }
        if fleet.hosts.iter().all(|h| full.contains(&h.id)) {
            break;
        }
    }
    Ok(())
}

/// A launch that failed after placement: Herdr did not start the agent in time, or the SSH
/// launch call failed. Refusals and deadlines are not retried.
fn retryable(error: &Error) -> bool {
    transient_ssh(error) || matches!(error.root(), Error::Command { .. } | Error::Io(_))
}

/// Retry only SSH transport categories. Authentication, remote commands, malformed replies,
/// structured refusals, and deadlines are terminal, even when wrapped in startup diagnostics.
fn transient_ssh(error: &Error) -> bool {
    use crate::hosts::Failure;
    matches!(
        error.root(),
        Error::Ssh {
            failure: Failure::Timeout
                | Failure::ConnectionRefused
                | Failure::HostNotResolved
                | Failure::Other,
            refusal: None,
            ..
        }
    )
}

fn matching_close_admission(ledger: &Ledger, item: &Item) -> Result<Option<Attempt>> {
    Ok(crate::admissions::get(ledger, &item.id)?.filter(|attempt| {
        attempt.unit.is_none()
            && attempt.placement.is_none()
            && attempt
                .launch
                .as_ref()
                .is_some_and(|launch| launch.id == item.id && launch.host == item.host)
            && attempt
                .result
                .as_ref()
                .is_some_and(|result| result["pane"].as_str() == Some(&item.pane))
    }))
}

fn launch_close_needs_reconcile(ledger: &Ledger, item: &Item, closed: u64) -> Result<bool> {
    Ok(
        crate::launch_store::progress(ledger, &item.id)?.is_some_and(|progress| {
            progress.request.id == item.id
            && progress.request.host == item.host
            && progress.pane.as_ref() == Some(&item.pane)
            && progress.confirmed
            // A conflicting time must still reach execution_closed's refusal.
            && progress.closed_ms != Some(closed)
        }),
    )
}

/// Owner-specific closure evidence remains distinct from unit settlement and resources.
pub(crate) fn reconcile_finished(ledger: &Ledger) -> Result<()> {
    for candidate in crate::store::read(ledger, crate::tables::finished_item_candidates)? {
        let Some(closed) = candidate.closed_ms else {
            continue;
        };
        let id = candidate.id.as_str();
        jobs::validate_id(id)?;
        let Some(attempt) = matching_close_admission(ledger, &candidate)? else {
            continue;
        };
        if attempt.finished_ms.is_some()
            && !launch_close_needs_reconcile(ledger, &candidate, closed)?
        {
            continue;
        }

        crate::admissions::lock(ledger, id, || {
            // The shortlist is only a hint. Recheck the current item and admission before writing.
            let Some(item) = crate::store::read(ledger, |tx| crate::tables::item(tx, id))? else {
                return Ok(());
            };
            let Some(closed) = item.closed_ms.filter(|_| item.resource_closed_ms.is_none()) else {
                return Ok(());
            };
            if items::job_needs_completion(&item) {
                return Ok(());
            }
            let Some(mut attempt) = matching_close_admission(ledger, &item)? else {
                return Ok(());
            };
            // Completion is written once. An ordinary release may already have saved the
            // execution host's own close time, which precedes this host's observation.
            if attempt.finished_ms.is_none() {
                jobs::advance_clock(ledger, crate::ledger::now_ms().max(closed))?;
                attempt.finished_ms = Some(closed);
                crate::admissions::put(ledger, id, &attempt)?;
            }
            if launch_close_needs_reconcile(ledger, &item, closed)? {
                crate::launch::execution_closed(ledger, &item)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// Failed ordinary jobs and agents with a saved pre-dispatch witness use the same durable
/// prohibition and preparation-release protocol as cancelled requests. Every dispatch saves
/// its launch under the admission lock before it starts anything, so an admission without a
/// launch never started one, and neither did a request that failed before it saved an
/// admission. An agent's preparation can still be uncertain; the release asks its host, as
/// for a cancelled agent.
pub(crate) fn settle_failed_dispatches(ledger: &Ledger) -> Result<()> {
    fail_abandoned_dispatches(ledger)?;
    release_abandoned_intakes(ledger, crate::ledger::now_ms())?;
    for ticket in tickets_in_states(ledger, &["failed"])? {
        if !matches!(
            ticket.request.action,
            Action::Job { .. } | Action::Agent { .. }
        ) {
            continue;
        }
        // A failed ticket stays in the queue. Only an unsettled request without a launch
        // needs the lock, so a settled or launched request costs no lock on later passes.
        // The locked check decides again.
        let unsettled = crate::admissions::get(ledger, &ticket.request.id)?.is_none_or(|attempt| {
            attempt.unit.is_none() && attempt.launch.is_none() && attempt.finished_ms.is_none()
        });
        if !unsettled || cancellation(ledger, &ticket.request)?.is_some() {
            continue;
        }
        crate::admissions::lock(ledger, &ticket.request.id, || {
            if crate::admissions::get(ledger, &ticket.request.id)?
                .is_none_or(|attempt| attempt.unit.is_none() && attempt.launch.is_none())
                && ordinary_no_launch_proof(ledger, &ticket)?
                && let Some(saved) = cancellation(ledger, &ticket.request)?
            {
                project_cancellation(ledger, &saved)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// How long intake may take to save a request's ticket or admission after it saved the
/// request's validity. Intake runs within one command or tool call.
const INTAKE_MS: u64 = 60 * 60 * 1000;

/// Intake saves a request's validity, then its ticket or admission. A failure between them,
/// such as a busy store or an unavailable observation, leaves only the validity. Every
/// dispatch saves its admission before it prepares or launches anything, so under the free
/// admission lock, an origin's validity that no admission, ticket, cancellation, lead, job,
/// launch or preparation names started nothing anywhere. The origin fences it with the host's
/// own no-start proof. The fence prohibits every later dispatch and settles the validity.
fn release_abandoned_intakes(ledger: &Ledger, now: u64) -> Result<()> {
    let hostname = crate::inbox::hostname();
    for saved in crate::job_store::owned_validities(ledger)? {
        let (Some(owner), Some(owner_host)) = (saved.owner, saved.owner_host) else {
            continue;
        };
        if owner_host != hostname
            || saved.unstarted_finished.is_some()
            || now.saturating_sub(saved.validity.created_ms) <= INTAKE_MS
            || intake_saved(ledger, &saved.id)?
        {
            continue;
        }
        let Some(_admission) = ledger.child("admissions").try_lock(&saved.id)? else {
            continue;
        };
        if intake_saved(ledger, &saved.id)? {
            continue;
        }
        let release = jobs::UnstartedRelease {
            id: saved.id,
            validity: saved.validity,
            owner,
            owner_host,
        };
        if let Err(error) = jobs::confirm_unstarted(ledger, &release) {
            eprintln!("dogsled abandoned intake {}: {error}", release.id);
        }
    }
    Ok(())
}

/// Whether a record other than the validity names the request.
fn intake_saved(ledger: &Ledger, id: &str) -> Result<bool> {
    Ok(crate::admissions::exists(ledger, id)?
        || queued_request(ledger, id)?
        || crate::job_store::cancellation(ledger, id)?.is_some()
        || crate::store::read(ledger, |tx| crate::lead_store::exists_in(tx, id))?
        || jobs::record(ledger, id)?.is_some()
        || crate::launch_store::exists(ledger, id)?
        || crate::preparation_store::exists(ledger, id)?)
}

/// A direct job or agent dispatch holds its admission lock until it saves a launch or a
/// queue ticket. An attempt with neither, whose lock is free, lost its dispatcher: the process
/// that ran it stopped. Nothing replays it, and it started nothing. It gets the failed ticket
/// that its dispatcher would have saved, so it settles as a failed dispatch.
fn fail_abandoned_dispatches(ledger: &Ledger) -> Result<()> {
    for attempt in crate::admissions::unticketed(ledger)? {
        let request: Request = serde_json::from_value(attempt.request)?;
        let Some(_admission) = ledger.child("admissions").try_lock(&request.id)? else {
            continue;
        };
        let Some(abandoned) = crate::admissions::get(ledger, &request.id)?.filter(|attempt| {
            attempt.unit.is_none()
                && attempt.placement.is_none()
                && attempt.launch.is_none()
                && attempt.finished_ms.is_none()
        }) else {
            continue;
        };
        if serde_json::to_value(&request)? != abandoned.request
            || !matches!(request.action, Action::Job { .. } | Action::Agent { .. })
        {
            continue;
        }
        let error = abandoned
            .error
            .unwrap_or_else(|| "the dispatch stopped before it launched anything".into());
        let floor = jobs::clock_floor(ledger)?;
        let now = crate::ledger::now_ms();
        change_queue(ledger, |tx, tickets| {
            if tickets.iter().any(|t| t.request.id == request.id) {
                return Ok(((), false));
            }
            let mut ticket = Ticket {
                id: new_id(),
                finished_ms: None,
                request,
                created_ms: now,
                state: "failed".into(),
                waiting: false,
                waiting_until_ms: None,
                wait_reason: None,
                notified: false,
                result: None,
                error: Some(error),
                diagnostic: abandoned.diagnostic,
                retry: crate::backoff::Backoff::default(),
            };
            jobs::finish_once_in(tx, floor, &mut ticket.finished_ms, Some(now))?;
            ticket_completion_in(ledger, tx, &ticket)?;
            tickets.push(ticket);
            Ok(((), true))
        })?;
    }
    Ok(())
}

/// Release the host's ownership of every cancelled request that never started, so the host
/// holds nothing for it. A job, an agent launch, and a placement each bind a validity on
/// their host, and only this release frees the validity of one that never ran.
pub(crate) fn release_unstarted_requests(fleet: &Fleet) -> Result<()> {
    for saved in crate::job_store::cancellations(fleet.ledger)? {
        let request = &saved.ticket.request;
        if saved.outcome != crate::prepare::disposition::Outcome::NotStarted
            || saved.release == "pending"
            || crate::job_store::unstarted_finished(fleet.ledger, &request.id)?.is_some()
        {
            continue;
        }
        let result = (|| {
            // Releasing ownership settles no task, so a retirement does not veto it: the
            // retirement already released the preparation. The host refuses if it holds any
            // execution evidence for the request.
            let proven = crate::admissions::lock(fleet.ledger, &request.id, || {
                cancellation(fleet.ledger, request)?
                    .map_or(Ok(false), |current| never_launched(fleet.ledger, &current))
            })?;
            if !proven {
                return Err(Error::Invalid("unstarted origin proof changed".into()));
            }
            let validity = request_validity(fleet.ledger, request)?
                .ok_or_else(|| Error::Invalid("unstarted release validity missing".into()))?;
            let proof = jobs::UnstartedRelease {
                id: request.id.clone(),
                validity,
                owner: request.owner.clone(),
                owner_host: request
                    .owner_host
                    .clone()
                    .ok_or_else(|| Error::Invalid("unstarted origin missing".into()))?,
            };
            // A request that named its host reached that host even when its admission saved
            // no host: a reserve can record the request there and then fail to answer. A
            // placement that was selecting a host asked the host its envelope names.
            let admission = saved.admission.as_ref();
            let selected = admission
                .and_then(|value| value.pointer("/host/id").and_then(Value::as_str))
                .or_else(|| {
                    admission
                        .filter(|value| {
                            value.pointer("/placement/phase").and_then(Value::as_str)
                                == Some("selection_pending")
                        })
                        .and_then(|value| value.pointer("/placement/envelope/host/id"))
                        .and_then(Value::as_str)
                })
                .map(str::to_owned)
                .or(crate::job_store::selection(fleet.ledger, &request.id)?);
            let host = match (selected, request.host.as_deref()) {
                (Some(selected), _) => Some(crate::hosts::command_host(fleet, &selected)?),
                (None, Some(named)) => match crate::hosts::command_host(fleet, named) {
                    Ok(host) => Some(host),
                    // The origin saved no host, and the fleet has no host of this name, so
                    // the request reached no host. A host that later reports its validity
                    // gets the stray release instead (`stray_validities`).
                    Err(Error::UnknownMachine(_)) => None,
                    Err(error) => return Err(error),
                },
                (None, None) => Some(crate::hosts::command_host(fleet, crate::hosts::LOCAL)?),
            };
            if let Some(host) = host {
                let ack = fleet.release_unstarted(&host, &proof)?;
                if ack.request != proof {
                    return Err(crate::unit_transport::conflict(
                        "unstarted acknowledgement changed",
                    ));
                }
            }
            let mut finished = None;
            jobs::finish_once(fleet.ledger, &mut finished, Some(validity.created_ms))?;
            crate::job_store::finish_unstarted(
                fleet.ledger,
                &request.id,
                finished.ok_or_else(|| Error::Invalid("unstarted completion missing".into()))?,
            )
        })();
        if let Err(error) = result {
            eprintln!("dogsled unstarted release {}: {error}", request.id);
        }
    }
    Ok(())
}

/// Before a host saved a request's validity only when it granted the request (#793), a host
/// that refused a request saved it all the same, and the request then ran on another host.
/// Such a host keeps the validity, and reports it as held. The origin's finished admission
/// names the host that ran the request, so the request never starts on any other host. A
/// request that the origin cancelled before it started never runs on any host.
/// Returns each such host that reports the request's validity, with the request.
pub(crate) fn stray_validities(fleet: &ActionFleet) -> Result<Vec<(Host, String)>> {
    let mut strays = Vec::new();
    for report in fleet
        .reports()?
        .into_iter()
        .filter(|report| report.reachable && !report.host.is_local())
    {
        let ids: BTreeSet<String> = report
            .holds
            .iter()
            .filter(|hold| hold.code == "validity")
            .filter_map(|hold| hold.request_id.clone())
            .collect();
        for id in ids {
            if jobs::validate_id(&id).is_ok()
                && never_ran_on(fleet.ledger, &id, &report.host.id)?.is_some()
            {
                strays.push((report.host.clone(), id));
            }
        }
    }
    Ok(strays)
}

/// The request, when it never ran on `peer`: the origin's finished admission names another
/// host, or the origin cancelled the request before it saved a host, and it never started.
pub(crate) fn never_ran_on(ledger: &Ledger, id: &str, peer: &str) -> Result<Option<Request>> {
    if let Some(attempt) = crate::admissions::get(ledger, id)? {
        if attempt.finished_ms.is_none() {
            return Ok(None);
        }
        if let Some(selected) = &attempt.host {
            if selected.id == peer {
                return Ok(None);
            }
            return Ok(Some(serde_json::from_value(attempt.request)?));
        }
    }
    Ok(crate::job_store::cancellation(ledger, id)?
        .filter(|saved| {
            saved.completion_version == Some(1)
                && saved.finished_ms.is_some()
                && saved.outcome == crate::prepare::disposition::Outcome::NotStarted
                && saved.release == "not_needed"
        })
        .map(|saved| saved.ticket.request))
}

/// The origin sends a host that holds a stray validity an unstarted release. That host
/// refuses it while it holds any execution or preparation of the request; else it fences the
/// request and settles its validity.
pub(crate) fn release_stray_validity(fleet: &Fleet, peer: &Host, id: &str) -> Result<()> {
    let Some(request) = never_ran_on(fleet.ledger, id, &peer.id)? else {
        return Ok(());
    };
    let validity = request_validity(fleet.ledger, &request)?
        .ok_or_else(|| crate::unit_transport::conflict("stray validity has no request validity"))?;
    let owner_host = request
        .owner_host
        .clone()
        .ok_or_else(|| crate::unit_transport::conflict("stray validity has no origin host"))?;
    let proof = jobs::UnstartedRelease {
        id: request.id.clone(),
        validity,
        owner: request.owner.clone(),
        owner_host,
    };
    let host = crate::hosts::command_host(fleet, &peer.id)?;
    if fleet.release_unstarted(&host, &proof)?.request != proof {
        return Err(crate::unit_transport::conflict(
            "unstarted acknowledgement changed",
        ));
    }
    Ok(())
}

pub(crate) const PROVIDER_RELEASE_MISSING: &str =
    "awaiting origin reference release: missing provider release certificate";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Settlement {
    Settled,
    Pending(&'static str),
}

pub(crate) type SettlementRows<T> = Result<BTreeMap<String, Result<T>>>;
pub(crate) type SettlementClock = Result<Option<u64>>;

pub(crate) fn retained_error(error: &Error) -> Error {
    match error {
        Error::Deadline(operation) => Error::Deadline(operation.clone()),
        Error::Refused { code, detail } => Error::Refused {
            code: *code,
            detail: detail.clone(),
        },
        error => Error::Invalid(error.to_string()),
    }
}

pub(crate) fn retained_row<'a, T>(rows: &'a SettlementRows<T>, id: &str) -> Result<Option<&'a T>> {
    index_row(rows.as_ref().map_err(retained_error)?, id)
}

fn index_row<'a, T>(rows: &'a BTreeMap<String, Result<T>>, id: &str) -> Result<Option<&'a T>> {
    rows.get(id)
        .map(|row| row.as_ref().map_err(retained_error))
        .transpose()
}

pub(crate) fn settlement_rows<T>(
    tx: &rusqlite::Transaction<'_>,
    sql: &str,
    decode: impl Fn(&rusqlite::Row<'_>) -> Result<T>,
) -> SettlementRows<T> {
    let mut statement = tx.prepare_cached(sql)?;
    let mut rows = statement.query([])?;
    let mut records = BTreeMap::new();
    while let Some(row) = rows.next()? {
        records.insert(row.get("id")?, decode(row));
    }
    Ok(records)
}

/// One read of the settlement evidence for every request, so a caller that needs the
/// admissions too, such as the holds pass, reads and decodes them only once.
pub(crate) struct SettlementSnapshot {
    admissions: SettlementRows<Attempt>,
    items: SettlementRows<Item>,
    tickets: SettlementRows<Ticket>,
    pending: Result<BTreeSet<String>>,
    preserving: Result<BTreeSet<String>>,
    custodies: Result<BTreeMap<String, crate::custody::Custody>>,
    validities: Result<BTreeMap<String, crate::job_store::SettlementValidity>>,
    cancellations: SettlementRows<Cancellation>,
    delivered_leads: Result<BTreeSet<String>>,
    closed_leads: Result<BTreeSet<String>>,
    launch: crate::launch::RetentionSnapshot,
}

/// Preserve the normal bulk read, but isolate damaged rows with the owner's keyed reader.
/// This slow path is only for a failed table decode, never for a healthy store. It reads
/// every key the table holds, so the snapshot does not depend on the requests asked about.
fn settlement_index<T>(
    tx: &rusqlite::Transaction<'_>,
    rows: Result<Vec<T>>,
    keys: impl Fn(&T) -> &str,
    stored_keys: &str,
    one: impl Fn(&str) -> Result<Option<T>>,
) -> SettlementRows<T> {
    if let Ok(rows) = rows {
        return Ok(rows
            .into_iter()
            .map(|row| (keys(&row).into(), Ok(row)))
            .collect());
    }
    let mut statement = tx.prepare_cached(stored_keys)?;
    let ids = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids
        .into_iter()
        .filter_map(|id| one(&id).transpose().map(|row| (id, row)))
        .collect())
}

impl SettlementSnapshot {
    pub(crate) fn capture(ledger: &Ledger) -> Result<Self> {
        crate::store::read(ledger, |tx| Ok(Self::read(tx)))
    }

    fn read(tx: &rusqlite::Transaction<'_>) -> Self {
        Self {
            admissions: crate::admissions::settlement_rows(tx),
            items: settlement_index(
                tx,
                crate::tables::items(tx),
                |item| &item.id,
                "SELECT id FROM items",
                |id| crate::tables::item(tx, id),
            ),
            tickets: settlement_index(
                tx,
                crate::tables::tickets(tx),
                |ticket| &ticket.request.id,
                "SELECT DISTINCT request_id FROM tickets",
                |id| crate::tables::ticket_by_request(tx, id),
            ),
            pending: crate::preparation_store::pending_rows(tx)
                .map(|claims| claims.into_iter().map(|claim| claim.request_id).collect()),
            preserving: crate::host_store::operations_rows(tx).map(|operations| {
                let mut ids = BTreeSet::new();
                for operation in operations.into_values().filter(active_preservation) {
                    ids.extend(operation.expectation.launch);
                    ids.extend(operation.expectation.request.map(|request| request.item));
                    ids.extend(
                        operation
                            .expectation
                            .owners
                            .into_iter()
                            .map(|owner| owner.item),
                    );
                }
                ids
            }),
            custodies: crate::host_store::custodies_rows(tx).map(|custodies| {
                let mut index = BTreeMap::new();
                for custody in custodies {
                    index.entry(custody.item.clone()).or_insert(custody);
                }
                index
            }),
            validities: crate::job_store::settlement_validities(tx),
            cancellations: crate::job_store::settlement_cancellations(tx),
            delivered_leads: crate::leads::requests::delivered_elsewhere(tx).and_then(|leads| {
                let mut delivered: BTreeSet<String> = leads.into_keys().collect();
                delivered.extend(crate::leads::deliveries::answered_in(tx)?);
                Ok(delivered)
            }),
            closed_leads: crate::lead_store::closed_in(tx),
            launch: crate::launch::RetentionSnapshot {
                launch: crate::launch_store::SettlementRows::read(tx),
                jobs: crate::job_store::settlement_jobs(tx),
                done: crate::host_store::marks_rows(tx).map(|marks| marks.into_values().collect()),
                clock: crate::job_store::clock(tx)
                    .map(|clock| clock.map(|clock| clock.high_water_ms)),
                backfilled: std::cell::RefCell::default(),
            },
        }
    }

    fn shared_hold(&self, id: &str) -> Result<Option<&'static str>> {
        shared_hold_from(
            || Ok(self.pending.as_ref().map_err(retained_error)?.contains(id)),
            || Ok(retained_row(&self.tickets, id)?.is_some_and(|ticket| active_ticket(ticket, id))),
            || {
                Ok(self
                    .preserving
                    .as_ref()
                    .map_err(retained_error)?
                    .contains(id))
            },
        )
    }
}

fn stored_refusal(code: crate::error::Refusal, error: &Error) -> Error {
    match error {
        Error::Deadline(operation) => Error::Deadline(operation.clone()),
        _ => Error::Refused {
            code,
            detail: code.message().to_owned(),
        },
    }
}

pub(crate) fn completion_from_clock(
    clock: &SettlementClock,
    finished: Option<u64>,
    created: Option<u64>,
    terminal: bool,
) -> Result<Option<u64>> {
    if finished.is_none() {
        return Ok(None);
    }
    let clock = *clock
        .as_ref()
        .map_err(|error| stored_refusal(crate::error::Refusal::JobClockUnavailable, error))?;
    jobs::completion_at(clock, finished, created, terminal)
}

fn settlement_custody(
    ledger: &Ledger,
    id: &str,
    snapshot: Option<&SettlementSnapshot>,
) -> Result<Option<crate::custody::Custody>> {
    snapshot.map_or_else(
        || crate::custody::get(ledger, id),
        |rows| {
            Ok(rows
                .custodies
                .as_ref()
                .map_err(retained_error)?
                .get(id)
                .cloned())
        },
    )
}

fn settlement_unstarted(
    ledger: &Ledger,
    id: &str,
    snapshot: Option<&SettlementSnapshot>,
) -> Result<Option<u64>> {
    snapshot.map_or_else(
        || crate::job_store::unstarted_finished(ledger, id),
        |rows| {
            rows.validities
                .as_ref()
                .map_err(retained_error)?
                .get(id)
                .map_or(Ok(None), |row| {
                    row.finished.as_ref().copied().map_err(retained_error)
                })
        },
    )
}

fn settlement_cancellation(
    ledger: &Ledger,
    request: &Request,
    snapshot: Option<&SettlementSnapshot>,
) -> Result<Option<Cancellation>> {
    let saved = snapshot.map_or_else(
        || crate::job_store::cancellation(ledger, &request.id),
        |rows| Ok(retained_row(&rows.cancellations, &request.id)?.cloned()),
    )?;
    validate_saved_cancellation(saved, request)
}

#[derive(Default)]
pub(crate) struct SettlementBatch<'a> {
    pub decisions: BTreeMap<&'a str, Result<Settlement>>,
    pub backfilled: BTreeMap<String, Option<u64>>,
}

impl SettlementSnapshot {
    /// Capture fresh evidence on every pass; a later request can claim a released
    /// reference. Decide each request against this one snapshot.
    pub(crate) fn decide<'a>(
        &self,
        ledger: &Ledger,
        ids: impl IntoIterator<Item = &'a str>,
        now: u64,
    ) -> SettlementBatch<'a> {
        let decisions = ids
            .into_iter()
            .map(|id| (id, decide_settlement(ledger, self, id, now)))
            .collect();
        SettlementBatch {
            decisions,
            backfilled: self.launch.backfilled.take(),
        }
    }

    /// Whether the host that a lead was routed to started it, or answered for it. Such a
    /// validity has no owner pane at this origin.
    pub(crate) fn delivered_lead(&self, id: &str) -> bool {
        self.delivered_leads
            .as_ref()
            .is_ok_and(|delivered| delivered.contains(id))
    }

    /// Every admission of the snapshot, or the first error that kept one unread.
    pub(crate) fn admissions(&self) -> Result<Vec<(&str, &Attempt)>> {
        retained_rows(&self.admissions)
    }

    /// Every launch progress record of the snapshot, or the first error that kept one unread.
    pub(crate) fn launch_progress(&self) -> Result<Vec<(&str, &crate::launch::Progress)>> {
        retained_rows(&self.launch.launch.progress)
    }

    /// The launch whose owner each ordinary release or launch receipt of the snapshot names.
    pub(crate) fn owner_launches(&self) -> Result<Vec<(&str, std::borrow::Cow<'_, Launch>)>> {
        self.launch.launch.owner_launches()
    }
}

/// Every row of a snapshot table in id order, or the first error that kept one unread.
pub(crate) fn retained_rows<T>(rows: &SettlementRows<T>) -> Result<Vec<(&str, &T)>> {
    rows.as_ref()
        .map_err(retained_error)?
        .iter()
        .map(|(id, row)| Ok((id.as_str(), row.as_ref().map_err(retained_error)?)))
        .collect()
}

#[cfg(test)]
pub(crate) fn settlements<'a>(
    ledger: &Ledger,
    ids: impl IntoIterator<Item = &'a str>,
    now: u64,
) -> Result<SettlementBatch<'a>> {
    Ok(SettlementSnapshot::capture(ledger)?.decide(ledger, ids, now))
}

// A point read is the same decision on a batch of one.
#[cfg(test)]
pub(crate) fn settlement(ledger: &Ledger, id: &str, now: u64) -> Result<Settlement> {
    SettlementSnapshot::capture(ledger)?
        .decide(ledger, [id], now)
        .decisions
        .remove(id)
        .expect("one settlement requested")
}

/// A retained row is not ownership once its owner has validated completion and
/// released every dependent reference. Observation does not create proof.
fn decide_settlement(
    ledger: &Ledger,
    snapshot: &SettlementSnapshot,
    id: &str,
    now: u64,
) -> Result<Settlement> {
    use Settlement::{Pending, Settled};

    let attempt = retained_row(&snapshot.admissions, id)?;
    let launch = crate::launch::RetentionEvidence::captured(ledger, &snapshot.launch);
    if let Some(attempt) = attempt {
        if let Some(unit) = &attempt.unit
            && attempt.launch.is_some()
        {
            match &unit.reference_release {
                None => return Ok(Pending(PROVIDER_RELEASE_MISSING)),
                Some(intent) if intent.acknowledgement.is_none() => {
                    return Ok(Pending("awaiting execution host release acknowledgement"));
                }
                Some(_) => (),
            }
        }
        if completion_from_admission_with(ledger, id, attempt, Some(snapshot))?.is_none() {
            return Ok(Pending("missing origin completion proof"));
        }
    } else if let Some(proof) = crate::launch::seeded_release_completion(launch, id, now)? {
        if let Pending(_) = proof {
            return Ok(proof);
        }
    } else if !crate::launch::ordinary_released(launch, id, now)? {
        if let Some(finished) = settlement_unstarted(ledger, id, Some(snapshot))? {
            jobs::validate_id(id)?;
            let validity_error =
                |error| stored_refusal(crate::error::Refusal::JobValidityUnprovable, error);
            let validity = snapshot
                .validities
                .as_ref()
                .map_err(validity_error)?
                .get(id)
                .map_or(Ok(None), |row| {
                    row.validity.as_ref().copied().map_err(validity_error)
                })?;
            launch.completion(Some(finished), validity.map(|v| v.created_ms), true)?;
            return Ok(Settled);
        }
        if let Some(saved) = retained_row(&snapshot.cancellations, id)? {
            return Ok(
                if saved.completion_version == Some(1)
                    && saved.finished_ms.is_some()
                    && saved.outcome == crate::prepare::disposition::Outcome::NotStarted
                    && saved.release == "not_needed"
                {
                    Settled
                } else {
                    Pending("missing no-launch completion or preparation release proof")
                },
            );
        }
        // A lead placed on another host holds nothing here once that host has answered for it:
        // it holds the lead, or it never started it and refuses it now. A lead the owner
        // closed holds nothing either: its pane closed, and its prune settles its team.
        let lead_done = |leads: &Result<BTreeSet<String>>| -> Result<bool> {
            Ok(leads.as_ref().map_err(retained_error)?.contains(id))
        };
        // A placement that this host granted to another origin holds nothing here once that
        // origin proved its completion. The grant stays only for same-request replay.
        if !lead_done(&snapshot.delivered_leads)?
            && !lead_done(&snapshot.closed_leads)?
            && crate::node::grant_completion(ledger, id)?.is_none()
        {
            return Ok(Pending("missing completion or ordinary release proof"));
        }
    }
    if let Some(reason) = snapshot.shared_hold(id)? {
        return Ok(Pending(reason));
    }
    Ok(owner_reference_hold_from(ledger, id, attempt, Some(snapshot))?.map_or(Settled, Pending))
}

#[cfg(test)]
pub(crate) fn settled(ledger: &Ledger, id: &str, now: u64) -> Result<bool> {
    Ok(matches!(settlement(ledger, id, now)?, Settlement::Settled))
}

#[test]
fn a_job_launched_by_a_local_lead_joins_its_team() -> Result<()> {
    crate::work_tests::assert_a_job_launched_by_a_local_lead_joins_its_team()
}

#[test]
fn settlement_decisions_preserve_reasons_and_recheck_references() {
    crate::work_tests::assert_settlement_decisions_preserve_reasons_and_recheck_references();
}

#[test]
fn settlement_backfills_progress_only_once() {
    crate::work_tests::assert_settlement_backfills_progress_only_once();
}

#[test]
fn local_holds_use_bounded_transactions() {
    crate::work_tests::assert_local_holds_use_bounded_transactions();
}

#[test]
fn seeded_release_requires_matching_terminal_proof_and_an_ack_on_each_host() {
    crate::work_tests::assert_seeded_release_requires_matching_terminal_proof_and_an_ack_on_each_host();
}

#[test]
fn an_unstarted_reference_release_settles_the_hosts_validity() {
    crate::work_tests::assert_an_unstarted_reference_release_settles_the_hosts_validity();
}

#[test]
fn an_origin_settles_the_validity_of_an_abandoned_intake() {
    crate::work_tests::assert_an_origin_settles_the_validity_of_an_abandoned_intake();
}

#[test]
fn a_request_cancelled_before_it_started_never_ran_on_a_peer() {
    crate::work_tests::assert_a_request_cancelled_before_it_started_never_ran_on_a_peer();
}

pub fn tick(
    fleet: &ActionFleet,
    release_retries: &crate::launch::ReleaseRetries,
    now: u64,
) -> Result<()> {
    reconcile_finished(fleet.ledger)?;
    crate::launch::release_owned(fleet, release_retries, now)?;
    let reports = fleet.reports()?;
    launch_test_barrier("PLACEMENT_SERVICE_BEFORE_ADMISSION")?;
    fleet.ledger.with_lock("admission", || {
        crate::preparation_retirement::recover(fleet)?;
        crate::unit_request::recover(fleet.ledger, now)?;
        admit(fleet, now)?;
        for ticket in unnotified_tickets(fleet.ledger)? {
            let projected = crate::admissions::lock(fleet.ledger, &ticket.request.id, || {
                if let Some(saved) = cancellation(fleet.ledger, &ticket.request)? {
                    project_cancellation(fleet.ledger, &saved)?;
                }
                Ok(())
            });
            if let Err(error) = projected {
                report_admission_failure(fleet.ledger, &ticket, &error)?;
                continue;
            }
            let Some(ticket) = queued(fleet.ledger, &ticket.id)? else {
                continue;
            };
            if ticket.waiting
                || ticket.notified
                || !matches!(ticket.state.as_str(), "admitted" | "failed")
            {
                continue;
            }
            let result = ticket.result.as_ref();
            let selected =
                crate::admissions::get(fleet.ledger, &ticket.request.id)?.and_then(|a| a.host);
            let host = result
                .and_then(|r| r["host"].as_str().or_else(|| r["host"]["id"].as_str()))
                .or_else(|| selected.as_ref().map(|h| h.label.as_str()))
                .or_else(|| ticket.diagnostic.as_ref().and_then(|d| d.host.as_deref()))
                .or(ticket.request.host.as_deref())
                .unwrap_or("unselected");
            let text = ticket_notice(&ticket, host);
            // The owner's inbox reader shows it. An owner without a reader hears nothing until
            // it has one; nothing types into its terminal.
            let id = format!("ticket-{}", ticket.id);
            if !crate::inbox::notify(
                fleet,
                &reports,
                &ticket.request.owner,
                &id,
                "ticket",
                text,
                now,
            )? {
                continue;
            }
            update_ticket(fleet.ledger, &ticket.id, |t| t.notified = true)?;
        }
        Ok(())
    })?;
    // After admission and outside its lock: each record takes its own request lock,
    // so release work never delays admission of unrelated tickets.
    settle_failed_dispatches(fleet.ledger)?;
    repair_cancellations(fleet)?;
    release_unstarted_requests(fleet)
}

fn ticket_notice(ticket: &Ticket, host: &str) -> String {
    use std::fmt::Write as _;

    let mut text = format!("dogsled: ticket {} {} on {host}", ticket.id, ticket.state);
    if let Some(error) = &ticket.error {
        let _ = write!(
            text,
            ": {}",
            error.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        return text;
    }
    if let Some(branch) = &ticket.request.branch {
        let _ = write!(text, "; branch {branch}");
    }
    let name = ticket
        .result
        .as_ref()
        .and_then(|result| result["name"].as_str())
        .or(match &ticket.request.action {
            Action::Agent { name, .. } => Some(name.as_str()),
            _ => None,
        });
    if let Some(name) = name {
        let _ = write!(text, "; item {name}");
    }
    text
}

pub fn job_host(fleet: &Fleet<'_>, id: &str) -> Result<Host> {
    jobs::validate_id(id)?;
    if jobs::get(fleet.ledger, id).is_ok() {
        return crate::hosts::command_host(fleet, "local");
    }
    if let Some(item) = items::list(fleet.ledger)?
        .iter()
        .find(|i| i.kind == "job" && i.id == id)
    {
        return crate::hosts::request_host(fleet, &item.id, &item.host);
    }
    if let Some(job) = crate::launch::retained_job(fleet.ledger, id)? {
        return crate::hosts::request_host(fleet, &job.id, &job.host);
    }
    for host in ActionFleet::from_fleet(fleet)?.reports()? {
        if host.jobs.iter().any(|j| j.id == id) {
            return Ok(host.host);
        }
    }
    Err(Error::Refused {
        code: crate::error::Refusal::ResultUnavailable,
        detail: jobs::RESULT_UNAVAILABLE.into(),
    })
}

#[cfg(test)]
mod line_limit_tests {
    use super::*;

    fn files() -> Files {
        Files::at(
            std::path::Path::new("/state/launches"),
            "r-1792603096562-36969-335",
        )
    }

    fn build(kind: &str, name: &str) -> Result<Vec<String>> {
        agent_args(kind, name, &[], &files(), None)
    }

    #[test]
    fn the_line_is_the_same_for_every_task_and_fits() {
        for kind in KINDS {
            let args = build(kind, "cleanup-identity-rondo").unwrap();
            assert!(line_len(kind, &args) <= LINE_BUDGET, "{kind}");
            assert!(
                args.last()
                    .unwrap()
                    .contains("r-1792603096562-36969-335.task.md")
            );
        }
    }

    #[test]
    fn pi_and_claude_read_the_contract_from_a_file() {
        for (kind, flag) in [
            ("pi", "--append-system-prompt"),
            ("claude", "--append-system-prompt-file"),
        ] {
            let args = build(kind, "n").unwrap();
            let at = args.iter().position(|a| a == flag).unwrap();
            assert_eq!(args[at + 1], files().contract, "{kind}");
            assert!(
                !args.iter().any(|a| a.contains("Dogsled started you")),
                "{kind}"
            );
        }
    }

    #[test]
    fn a_long_name_is_refused() {
        let error = build("pi", &"n".repeat(2_000)).unwrap_err().to_string();
        assert!(error.contains("budget"), "{error}");
    }

    #[test]
    fn a_long_state_path_is_refused_where_the_files_live() {
        let dir = std::path::PathBuf::from(format!("/{}", "d".repeat(1_000)));
        let files = Files::at(&dir, "r-1");
        assert!(agent_args("pi", "n", &[], &files, None).is_err());
    }

    #[test]
    fn a_resumed_child_keeps_its_launch_flags_but_not_what_its_session_keeps() {
        let profile = crate::profiles::Profile {
            model: Some("tier/scout".into()),
            thinking: Some("low".into()),
            prompt_paths: vec!["/p/_shared/lead.md".into(), "/p/scout/prompt.md".into()],
            pi_args: vec!["--tools".into(), "read".into()],
            ..crate::profiles::Profile::default()
        };
        let contract = ["--append-system-prompt".to_owned(), files().contract];
        let args = resume_argv("/s/a.jsonl", None, &files(), Some(&profile));
        let mut expected = vec![
            "--session",
            "/s/a.jsonl",
            "--append-system-prompt",
            "/p/_shared/lead.md",
            "--append-system-prompt",
            "/p/scout/prompt.md",
            "--tools",
            "read",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        expected.extend(contract.clone());
        assert_eq!(args, expected);

        // A unit child keeps its seed, but its session is selected by file, not by id.
        let args = resume_argv("/s/b.jsonl", Some("/l/r-1.unit.json"), &files(), None);
        let mut expected = [
            "--session",
            "/s/b.jsonl",
            "--todo-unit-file",
            "/l/r-1.unit.json",
        ]
        .map(str::to_owned)
        .to_vec();
        expected.extend(contract);
        assert_eq!(args, expected);
    }
}
