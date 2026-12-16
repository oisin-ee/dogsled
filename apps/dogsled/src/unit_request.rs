//! Unit requests extend admissions, not task state. The admission lock owns commitment,
//! abandonment, and launch transitions. The service repairs the commit/enqueue crash gap.

use crate::admissions;
use crate::error::{Error, Result};
use crate::hosts::Fleet;
use crate::ledger::Ledger;
use crate::unit_transport::{
    CommitInput, ExecutionRef, NotStarted, NotStartedResult, Placement, PrepareInput, UnitRef,
    conflict,
};
use crate::work::{self, Action, Attempt, Request};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Serialize, Deserialize)]
pub struct Prepared {
    pub origin: UnitRef,
    pub execution: ExecutionRef,
    pub placement: Placement,
    /// The originating invocation is retained, never treated as expired by time alone.
    pub tool_call_id: String,
    pub committed: Option<CommitInput>,
    pub abandoned: Option<NotStarted>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returned: Option<crate::unit_transport::Returned>,
    /// Retain full immutable evidence so item repair survives host unavailability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_receipt: Option<crate::unit_reply::Receipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement_ack: Option<String>,
    /// The custody claims whose custodian acknowledged the saved settlement. The owner's
    /// `settlement_ack` never covers a later custodian.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custody_acks: Vec<String>,
    /// The acceptance a custodian recorded for the returned result, one per custody claim.
    /// It is a review fact only: it never completes or changes the original task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<crate::unit_transport::Review>,
    /// The settlement for host proof that the worker ended without a sealed reply. Final:
    /// refresh no longer reads its host, and later returned or refusal evidence is rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<crate::unit_transport::Returned>,
    /// Explicit reference-release intent, retained through a lost host acknowledgement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_release: Option<ReferenceReleaseIntent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceReleaseIntent {
    pub certificate: crate::launch::ReferenceRelease,
    pub acknowledgement: Option<crate::launch::ReferenceReleaseAck>,
    pub reason: Option<String>,
}

fn owner() -> Result<String> {
    std::env::var("HERDR_PANE_ID")
        .ok()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| conflict("HERDR_PANE_ID is required"))
}

pub fn prepare(fleet: &Fleet, input: PrepareInput, tool_call_id: String) -> Result<ExecutionRef> {
    crate::unit_transport::validate_origin(&input.origin)?;
    if tool_call_id.is_empty() {
        return Err(conflict("tool-call-id must be nonempty"));
    }
    if input.placement.base.is_some() && input.placement.branch.is_none() {
        return Err(conflict("base requires branch"));
    }
    let owner = owner()?;
    let lock = format!(
        "owner-{}",
        crate::unit_transport::digest_hex(owner.as_bytes())
    );
    admissions::lock(fleet.ledger, &lock, || {
        for attempt in admissions::owned(fleet.ledger, &owner)? {
            if let Some(unit) = &attempt.unit
                && unit.origin == input.origin
            {
                if unit.placement != input.placement {
                    return Err(placement_conflict(fleet.ledger, &attempt, unit)?);
                }
                return Ok(unit.execution.clone());
            }
        }
        let args = crate::cli::WorkArgs {
            host: input.placement.host.clone(),
            branch: input.placement.branch.clone(),
            base: input.placement.base.clone(),
            cwd: None,
            wait: false,
            max: 0,
        };
        // Discovery is read-only. No capacity reservation, checkout, or pane before commit.
        let request = crate::runtime::request(
            fleet,
            &args,
            Action::Agent {
                kind: "pi".into(),
                name: String::new(),
                message: String::new(),
                profile: None,
            },
        )?;
        let execution = ExecutionRef {
            executor: "dogsled".into(),
            owner_id: owner,
            request_id: request.id.clone(),
        };
        let attempt = Attempt {
            ordinary_release: None,
            finished_ms: None,
            request: serde_json::to_value(request)?,
            placement: None,
            host: None,
            launch: None,
            error: None,
            diagnostic: None,
            result: None,
            unit: Some(Box::new(Prepared {
                origin: input.origin,
                execution: execution.clone(),
                placement: input.placement,
                tool_call_id,
                committed: None,
                abandoned: None,
                returned: None,
                terminal_receipt: None,
                settlement_ack: None,
                custody_acks: Vec::new(),
                reviews: Vec::new(),
                stopped: None,
                reference_release: None,
            })),
        };
        admissions::put(fleet.ledger, &execution.request_id, &attempt)?;
        Ok(execution)
    })
}

/// Read the record and check that it belongs to `execution`. It authorizes nobody.
fn correlate(ledger: &Ledger, execution: &ExecutionRef) -> Result<Attempt> {
    crate::jobs::validate_id(&execution.request_id)?;
    let attempt = admissions::get(ledger, &execution.request_id)?
        .ok_or_else(|| conflict("unknown prepared request"))?;
    let unit = attempt
        .unit
        .as_ref()
        .ok_or_else(|| conflict("not a unit request"))?;
    if unit.execution != *execution {
        return Err(conflict("execution does not match prepared request"));
    }
    Ok(attempt)
}

/// Commit and abandonment belong to the origin owner alone.
fn load(ledger: &Ledger, execution: &ExecutionRef) -> Result<Attempt> {
    check_owner(execution)?;
    correlate(ledger, execution)
}

fn check_owner(execution: &ExecutionRef) -> Result<()> {
    if execution.executor != "dogsled" || execution.owner_id != owner()? {
        return Err(conflict("execution owner does not match caller"));
    }
    Ok(())
}

/// The caller as custody knows it: its pane and its harness session.
fn caller(fleet: &Fleet) -> Result<(String, Option<String>)> {
    let pane = owner()?;
    let session = crate::probe::agent_list(fleet.shell)
        .ok()
        .and_then(|agents| agents.into_iter().find(|agent| agent.pane == pane))
        .and_then(|agent| agent.agent_session);
    Ok((pane, session))
}

/// The claim that makes the caller the custodian of `item`, when the custody moved to it.
/// An unclaimed custody stays with the origin owner and its own delivery path.
fn claim_of(
    custody: Option<&crate::custody::Custody>,
    pane: &str,
    session: Option<&str>,
) -> Option<(String, u64)> {
    let custody = custody?;
    let claim = custody.latest_claim()?;
    // A recorded custodian session must be readable now and equal. A reused pane with
    // another session, or an unreadable session, is not the custodian.
    let session_ok = match custody.custodian_session.as_deref() {
        Some(recorded) => session == Some(recorded),
        None => true,
    };
    (custody.host == crate::inbox::hostname() && custody.custodian_pane == pane && session_ok)
        .then(|| (claim.id.clone(), custody.revision))
}

pub fn commit(fleet: &Fleet, input: &CommitInput) -> Result<Value> {
    commit_using(fleet, input, crate::runtime::start_locked)
}

/// MCP commits durably; the service owns preparation and startup confirmation.
pub fn commit_queued(fleet: &Fleet, input: &CommitInput) -> Result<Value> {
    commit_using(fleet, input, crate::runtime::start_queued)
}

fn commit_using(
    fleet: &Fleet,
    input: &CommitInput,
    start: fn(&Fleet, Request) -> Result<Value>,
) -> Result<Value> {
    crate::jobs::validate_id(&input.execution.request_id)?;
    admissions::lock(fleet.ledger, &input.execution.request_id, || {
        let mut attempt = load(fleet.ledger, &input.execution)?;
        let unit = attempt
            .unit
            .as_mut()
            .ok_or_else(|| conflict("not a unit request"))?;
        if unit.reference_release.is_some() {
            return Err(conflict("execution references were permanently released"));
        }
        if unit.abandoned.is_some() {
            return Err(conflict(&format!(
                "request {} ended (not_started): prepared request was permanently abandoned; {NEW_REVISION}",
                input.execution.request_id
            )));
        }
        if let Some(committed) = &unit.committed {
            if committed != input {
                return Err(conflict("committed payload changed"));
            }
        } else {
            let profile = crate::unit_transport::validate_export(
                &input.exported,
                &input.binding,
                &unit.origin,
                &unit.execution,
            )?;
            let mut request: Request = serde_json::from_value(attempt.request.clone())?;
            request.action = crate::runtime::agent_action(
                fleet,
                "pi".into(),
                crate::unit_transport::agent_name(&unit.origin, &unit.execution)?,
                input.exported.brief.clone(),
                Some(profile.into()),
                request.host.as_deref(),
            )
            .map_err(|error| Error::Invalid(format!("PROFILE_INVALID: {error}")))?;
            attempt.request = serde_json::to_value(request)?;
            unit.committed = Some(input.clone());
            admissions::put(fleet.ledger, &input.execution.request_id, &attempt)?;
            crash_point("committed");
        }
        let request: Request = serde_json::from_value(attempt.request.clone())?;
        work::allow_admission(fleet.ledger, &request)?;
        if let Some(receipt) = receipt(fleet.ledger, &attempt)? {
            return Ok(receipt);
        }
        let request = serde_json::from_value(attempt.request.clone())?;
        // The synchronous CLI uses perform_locked; MCP only persists the ticket.
        let result = start(fleet, request);
        crash_point("started");
        let current = load(fleet.ledger, &input.execution)?;
        match result {
            Ok(_) => receipt(fleet.ledger, &current)?
                .ok_or_else(|| conflict("start produced no receipt")),
            Err(error) => Err(error),
        }
    })
}

pub(crate) fn crash_point(point: &str) {
    // Debug CLI fixtures terminate at real persistence boundaries. Release has no failpoint.
    #[cfg(debug_assertions)]
    if std::env::var("DOGSLED_TEST_UNIT_CRASH").as_deref() == Ok(point) {
        std::process::exit(86);
    }
    let _ = point;
}

fn receipt(ledger: &Ledger, attempt: &Attempt) -> Result<Option<Value>> {
    let unit = attempt
        .unit
        .as_ref()
        .ok_or_else(|| conflict("not a unit request"))?;
    let mut receipt = json!({"execution":unit.execution,"origin":unit.origin});
    if let Some(result) = &attempt.result {
        receipt["disposition"] = json!("launched");
        receipt["host"] = result["host"].clone();
        receipt["pane"] = result["pane"].clone();
        return Ok(Some(receipt));
    }
    if let Some(ticket) = work::queue(ledger)?
        .iter()
        .find(|t| t.request.id == unit.execution.request_id)
    {
        receipt["ticket"] = json!(ticket.id);
        if let Some(error) = &ticket.error {
            receipt["error"] = json!(error);
        }
        if let Some(diagnostic) = &ticket.diagnostic {
            receipt["diagnostic"] = json!(diagnostic);
        }
        receipt["disposition"] = json!(
            if matches!(ticket.state.as_str(), "pending" | "admitting") {
                "queued"
            } else {
                "unresolved"
            }
        );
        return Ok(Some(receipt));
    }
    Ok(None)
}

const NEW_REVISION: &str = "use spawn {unit, retry: true}";

#[derive(Clone, Copy)]
enum Phase<'a> {
    Prepared,
    Queued(&'a str),
    Launching,
    Running,
    Idle,
    Ended,
    Returned,
    Stopped,
    NotStarted,
    Unresolved,
}

impl Phase<'_> {
    fn observed(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::Queued(_) => "queued",
            Self::Launching => "launching",
            Self::Running => "running",
            // An idle or ended child still needs durable settlement evidence.
            Self::Idle | Self::Ended | Self::Unresolved => "unresolved",
            Self::Returned => "returned",
            Self::Stopped => "stopped",
            Self::NotStarted => "not_started",
        }
    }
}

fn phase<'a>(
    ledger: &Ledger,
    attempt: &Attempt,
    unit: &Prepared,
    receipt: Option<&'a Value>,
) -> Result<Phase<'a>> {
    Ok(if unit.returned.is_some() {
        Phase::Returned
    } else if unit.stopped.is_some() {
        Phase::Stopped
    } else if unit.abandoned.is_some() {
        Phase::NotStarted
    } else if unit.committed.is_none() {
        Phase::Prepared
    } else if attempt.result.is_some() {
        let item = crate::items::get(ledger, &unit.execution.request_id)?;
        // A captured reply is prose, not an execution seal or terminal acknowledgement.
        match item {
            Some(item) if item.closed_ms.is_some() => Phase::Ended,
            // A reply without a close is an idle child: its pane and checkout still exist.
            Some(item) if item.reply.is_some() => Phase::Idle,
            Some(_) => Phase::Running,
            None => Phase::Unresolved,
        }
    } else if let Some(receipt) = receipt {
        match receipt["ticket"].as_str() {
            Some(ticket) if receipt["disposition"] == "queued" => Phase::Queued(ticket),
            _ => Phase::Unresolved,
        }
    } else if attempt.host.is_none() {
        Phase::Launching
    } else {
        Phase::Unresolved
    })
}

fn placement_conflict(ledger: &Ledger, attempt: &Attempt, unit: &Prepared) -> Result<Error> {
    let id = &unit.execution.request_id;
    let receipt = receipt(ledger, attempt)?;
    let phase = phase(ledger, attempt, unit, receipt.as_ref())?;
    let next = match phase {
        Phase::Queued(ticket) => {
            format!("is queued on ticket {ticket}; {NEW_REVISION}")
        }
        Phase::Running => format!("is running as child {id}; send to {id} or close {id}"),
        Phase::Idle => {
            format!("has replied and is still open as child {id}; send to {id} or close {id}")
        }
        Phase::Ended => format!("ended; {NEW_REVISION}"),
        Phase::Returned | Phase::Stopped | Phase::NotStarted => {
            format!("ended ({}); {NEW_REVISION}", phase.observed())
        }
        Phase::Prepared => format!("is prepared; {NEW_REVISION}"),
        Phase::Launching | Phase::Unresolved => {
            format!(
                "is {}; check this request with dogsled unit observe",
                phase.observed()
            )
        }
    };
    Ok(conflict(&format!(
        "placement changed for this origin: request {id} {next}"
    )))
}

/// Reads the newest saved attempt for this owner's unit without probing its host.
fn latest(ledger: &Ledger, input: &crate::unit_transport::LatestInput) -> Result<Value> {
    if input.unit_id.is_empty() || input.session_id.is_empty() {
        return Err(conflict("unitId and sessionId must be nonempty"));
    }
    let Some(attempt) = admissions::owned(ledger, &owner()?)?
        .into_iter()
        .rfind(|attempt| {
            attempt.unit.as_ref().is_some_and(|unit| {
                unit.origin.unit_id == input.unit_id && unit.origin.session_id == input.session_id
            })
        })
    else {
        return Ok(Value::Null);
    };
    let unit = attempt
        .unit
        .as_ref()
        .ok_or_else(|| conflict("not a unit request"))?;
    let receipt = receipt(ledger, &attempt)?;
    let phase = phase(ledger, &attempt, unit, receipt.as_ref())?;
    let mut value =
        json!({"execution": unit.execution, "origin": unit.origin, "phase": phase.observed()});
    if let Phase::Queued(ticket) = phase {
        value["ticket"] = json!(ticket);
    }
    Ok(value)
}

pub fn observe(ledger: &Ledger, execution: &ExecutionRef) -> Result<Value> {
    let attempt = load(ledger, execution)?;
    let unit = attempt
        .unit
        .as_ref()
        .ok_or_else(|| conflict("not a unit request"))?;
    let receipt = receipt(ledger, &attempt)?;
    let phase = phase(ledger, &attempt, unit, receipt.as_ref())?.observed();
    let mut value = json!({"execution":execution,"origin":unit.origin,"phase":phase,"receipt":receipt,"settlement":settlement(unit)?});
    if let Some(release) = &unit.reference_release {
        value["referenceRelease"] = json!(release);
    }
    if let Some(error) = &attempt.error {
        value["error"] = json!(error);
    }
    if let Some(diagnostic) = &attempt.diagnostic {
        value["diagnostic"] = json!(diagnostic);
    }
    Ok(value)
}

pub fn abandon(ledger: &Ledger, execution: &ExecutionRef) -> Result<NotStarted> {
    crate::jobs::validate_id(&execution.request_id)?;
    admissions::lock(ledger, &execution.request_id, || {
        let mut attempt = load(ledger, execution)?;
        let unit = attempt
            .unit
            .as_mut()
            .ok_or_else(|| conflict("not a unit request"))?;
        if unit.committed.is_some() {
            return Err(conflict("committed requests cannot be abandoned"));
        }
        let event = unit
            .abandoned
            .get_or_insert_with(|| NotStarted {
                version: 1,
                event_id: format!("{}-not-started", execution.request_id),
                origin: unit.origin.clone(),
                execution: execution.clone(),
                result: NotStartedResult::NotStarted {
                    reason: "prepared request abandoned before commitment".into(),
                },
            })
            .clone();
        admissions::put(ledger, &execution.request_id, &attempt)?;
        Ok(event)
    })
}

/// Invoked by the existing admission service. Never abandons a prepared request based on
/// elapsed time, and never allocates another request or another ticket for a committed ID.
/// One record's failure holds that request alone: the admission lane continues.
pub fn recover(ledger: &Ledger, now: u64) -> Result<()> {
    for stored in admissions::units(ledger)? {
        let Some(unit) = stored.unit.as_ref() else {
            continue;
        };
        let id = unit.execution.request_id.clone();
        if let Err(error) = recover_one(ledger, &id, now) {
            eprintln!("dogsled unit recovery {id}: {error}");
        }
    }
    Ok(())
}

fn recover_one(ledger: &Ledger, id: &str, now: u64) -> Result<()> {
    crate::jobs::validate_id(id)?;
    {
        admissions::lock(ledger, id, || {
            let Some(attempt) = admissions::get(ledger, id)? else {
                return Ok(());
            };
            if attempt.unit.as_ref().is_some_and(|u| {
                u.committed.is_some()
                    && u.abandoned.is_none()
                    && u.returned.is_none()
                    && u.stopped.is_none()
                    && u.reference_release.is_none()
            }) && attempt.result.is_none()
            {
                let request = serde_json::from_value(attempt.request)?;
                match work::admission_prohibited(ledger, &request) {
                    // A refused enqueue, such as unprovable validity, holds this request.
                    Ok(false) => {
                        work::enqueue(ledger, request, false, now)?;
                    }
                    Ok(true) => (),
                    // Unreadable prohibition is a hold, never permission to dispatch.
                    // Admission projects its error onto this ticket without stopping peers.
                    Err(error) => eprintln!("dogsled unit recovery {id}: {error}"),
                }
            }
            Ok(())
        })
    }
}

fn settlement(unit: &Prepared) -> Result<Value> {
    Ok(if let Some(event) = &unit.returned {
        serde_json::to_value(event)?
    } else if let Some(event) = &unit.stopped {
        serde_json::to_value(event)?
    } else {
        serde_json::to_value(&unit.abandoned)?
    })
}

/// A committed unit with no result and no settlement event.
fn open(attempt: &Attempt) -> bool {
    attempt.result.is_none()
        && attempt.unit.as_ref().is_some_and(|unit| {
            unit.committed.is_some()
                && unit.abandoned.is_none()
                && unit.returned.is_none()
                && unit.stopped.is_none()
                && unit.terminal_receipt.is_none()
        })
}

/// Filter eligible terminal units. The caller must also validate a saved no-launch witness
/// and prohibition under admission; terminal ticket state alone proves nothing.
/// Whether the attempt alone still allows a not-started event. Every condition that
/// refuses only ever becomes true later, never false, except a missing commitment.
fn unsettled(attempt: &Attempt) -> bool {
    open(attempt) && attempt.launch.is_none()
}

/// A committed unit whose launch the origin saved, with no result and no settlement event.
/// Only its execution host can tell whether the worker started.
fn unconfirmed(attempt: &Attempt) -> bool {
    open(attempt) && attempt.launch.is_some()
}

/// The request's only ticket, when it ended without a launch result.
fn ended<'a>(tickets: &'a [work::Ticket], id: &str) -> Option<&'a work::Ticket> {
    let mut matching = tickets.iter().filter(|ticket| ticket.request.id == id);
    let ticket = matching.next()?;
    (matching.next().is_none() && matches!(ticket.state.as_str(), "failed" | "cancelled"))
        .then_some(ticket)
}

/// The committed units whose ticket ended after their launch was saved but without a result.
/// The service release schedule asks each execution host to confirm that nothing started.
pub(crate) fn unconfirmed_units<'a>(
    ledger: &Ledger,
    attempts: &'a [Attempt],
) -> Result<Vec<&'a Attempt>> {
    let open: Vec<_> = attempts.iter().filter(|a| unconfirmed(a)).collect();
    if open.is_empty() {
        return Ok(open);
    }
    let closed = resource_closed_items(ledger)?;
    let tickets = work::queue(ledger)?;
    Ok(open
        .into_iter()
        .filter(|attempt| {
            !resource_only(attempt, &closed)
                && attempt
                    .unit
                    .as_ref()
                    .is_some_and(|unit| ended(&tickets, &unit.execution.request_id).is_some())
        })
        .collect())
}

/// Settle a unit `not_started` on its execution host's proof. The host refuses while it
/// holds a launch, a job or a preparation claim for the request, or while its records may
/// be incomplete. Before it answers, it prohibits every future dispatch of the request.
/// The admission lock orders the fresh admission and ticket reads with the event, so a
/// changed request, launch or ticket settles nothing.
pub(crate) fn confirm_unstarted(fleet: &Fleet, attempt: &Attempt) -> Result<()> {
    let (Some(unit), Some(launch)) = (&attempt.unit, &attempt.launch) else {
        return Ok(());
    };
    let id = &unit.execution.request_id;
    if launch.id != *id
        || attempt
            .host
            .as_ref()
            .is_none_or(|host| host.id != launch.host)
    {
        return Err(conflict("unit launch does not match its selected host"));
    }
    let proof = crate::jobs::UnstartedRelease {
        id: id.clone(),
        validity: launch
            .validity
            .ok_or_else(|| conflict("unit launch has no request validity"))?,
        owner: launch.owner.clone(),
        owner_host: launch
            .owner_host
            .clone()
            .ok_or_else(|| conflict("unit launch has no origin host"))?,
    };
    let host = crate::hosts::request_host(fleet, id, &launch.host)?;
    if fleet.confirm_unstarted(&host, &proof)?.request != proof {
        return Err(conflict("unstarted confirmation changed"));
    }
    admissions::lock(fleet.ledger, id, || {
        let Some(mut current) = admissions::get(fleet.ledger, id)? else {
            return Ok(());
        };
        let tickets = work::queue(fleet.ledger)?;
        let Some(ticket) = ended(&tickets, id) else {
            return Ok(());
        };
        if !unconfirmed(&current)
            || current.launch != attempt.launch
            || current.host != attempt.host
            || current.request != attempt.request
            || serde_json::to_value(&ticket.request)? != current.request
        {
            return Ok(());
        }
        let reason = format!(
            "host {} confirmed that the launch never started: ticket {} {}: {}",
            host.label,
            ticket.id,
            ticket.state,
            ticket.error.as_deref().unwrap_or("no error recorded")
        );
        let Some(unit) = current.unit.as_mut() else {
            return Ok(());
        };
        unit.abandoned = Some(NotStarted {
            version: 1,
            event_id: format!("{}-not-started", unit.execution.request_id),
            origin: unit.origin.clone(),
            execution: unit.execution.clone(),
            result: NotStartedResult::NotStarted { reason },
        });
        admissions::put(fleet.ledger, id, &current)
    })
}

fn unlaunched(attempt: &Attempt, ticket: &work::Ticket) -> Option<String> {
    let unit = attempt.unit.as_ref()?;
    if !unsettled(attempt) || ticket.request.id != unit.execution.request_id {
        return None;
    }
    match ticket.state.as_str() {
        "failed" => Some(format!(
            "launch failed before the worker started: ticket {}: {}",
            ticket.id,
            ticket.error.as_deref().unwrap_or("no error recorded")
        )),
        "cancelled" => Some(format!(
            "launch cancelled before the worker started: ticket {}",
            ticket.id
        )),
        _ => None,
    }
}

/// Settle each committed unit whose ticket ended without a launch as `not_started`, so the
/// owner's provider releases its claim and can retry. Failed and cancelled tickets are final:
/// a saved cancellation witness prohibits future dispatch before this event is written.
/// The admission lock orders the fresh ticket read, witness, and event with commitment.
pub fn settle_unlaunched(ledger: &Ledger) -> Result<()> {
    let resource_closed = resource_closed_items(ledger)?;
    let tickets = work::queue(ledger)?;
    if !tickets
        .iter()
        .any(|t| matches!(t.state.as_str(), "failed" | "cancelled"))
    {
        return Ok(());
    }
    // Most failed or cancelled tickets were settled long ago. Only attempts that can still
    // get a not-started event reach the lock; the locked path rereads both records.
    let open: std::collections::BTreeSet<String> = admissions::units(ledger)?
        .into_iter()
        .filter(unsettled)
        .filter_map(|attempt| attempt.unit.map(|unit| unit.execution.request_id))
        .collect();
    for ticket in tickets.iter().filter(|t| {
        matches!(t.state.as_str(), "failed" | "cancelled") && open.contains(&t.request.id)
    }) {
        let id = &ticket.request.id;
        if crate::jobs::validate_id(id).is_err() {
            continue;
        }
        admissions::lock(ledger, id, || {
            let Some(mut attempt) = admissions::get(ledger, id)? else {
                return Ok(());
            };
            if resource_only(&attempt, &resource_closed) {
                return Ok(());
            }
            let Some(current) = work::queued(ledger, &ticket.id)? else {
                return Ok(());
            };
            if serde_json::to_value(&current.request)? != attempt.request
                || !work::no_launch_proof(ledger, &current)?
            {
                return Ok(());
            }
            let Some(reason) = unlaunched(&attempt, &current) else {
                return Ok(());
            };
            let Some(unit) = attempt.unit.as_mut() else {
                return Ok(());
            };
            unit.abandoned = Some(NotStarted {
                version: 1,
                event_id: format!("{}-not-started", unit.execution.request_id),
                origin: unit.origin.clone(),
                execution: unit.execution.clone(),
                result: NotStartedResult::NotStarted { reason },
            });
            admissions::put(ledger, id, &attempt)
        })?;
    }
    Ok(())
}

/// Which committed unit admissions a refresh asks hosts about.
#[derive(Clone, Copy)]
pub enum Scope<'a> {
    All,
    Owner(&'a str),
    Execution(&'a ExecutionRef),
}

impl Scope<'_> {
    /// The stored attempts this scope can include, read with one indexed query.
    fn attempts(self, ledger: &Ledger) -> Result<Vec<Attempt>> {
        match self {
            Self::All => admissions::units(ledger),
            Self::Owner(owner) => admissions::owned(ledger, owner),
            Self::Execution(execution) => Ok(admissions::get(ledger, &execution.request_id)?
                .into_iter()
                .collect()),
        }
    }

    fn includes(self, execution: &ExecutionRef) -> bool {
        match self {
            Self::All => true,
            Self::Owner(owner) => execution.owner_id == owner,
            Self::Execution(wanted) => execution == wanted,
        }
    }
}

/// Existing inbox/refresh lane imports immutable host evidence. Missing or unreachable
/// hosts prove nothing; this never manufactures stopped from owner-side probes or closed
/// items. Only the execution host proves a stop, and the owner imports that proof.
/// An acknowledged settlement needs no repair: the owner acknowledges only after
/// `settlements` ran a refresh, so such units are skipped in every scope. A saved stop or
/// not-started event is final, so its unit is skipped too.
/// Every in-scope remote unit on one host is read with one ssh call; units outside
/// the scope or already acknowledged never enter a host's batch.
fn resource_closed_items(ledger: &Ledger) -> Result<std::collections::BTreeSet<String>> {
    crate::store::read(ledger, crate::tables::resource_closed_item_ids)
}

fn resource_only(attempt: &Attempt, closed: &std::collections::BTreeSet<String>) -> bool {
    attempt.unit.as_ref().is_some_and(|unit| {
        attempt.request["id"].as_str() == Some(unit.execution.request_id.as_str())
            && closed.contains(&unit.execution.request_id)
    })
}

fn refreshable(
    attempt: &Attempt,
    closed: &std::collections::BTreeSet<String>,
    scope: Scope<'_>,
) -> bool {
    !resource_only(attempt, closed)
        && awaits_evidence(attempt)
        && attempt
            .unit
            .as_ref()
            .is_some_and(|unit| scope.includes(&unit.execution))
}

/// Whether a committed unit still waits for its host's terminal evidence.
fn awaits_evidence(attempt: &Attempt) -> bool {
    attempt.unit.as_ref().is_some_and(|unit| {
        unit.committed.is_some()
            && unit.reference_release.is_none()
            && unit.settlement_ack.is_none()
            && unit.stopped.is_none()
            && unit.abandoned.is_none()
    })
}

pub fn refresh(fleet: &Fleet, scope: Scope<'_>) -> Result<()> {
    retry_reference_releases(fleet, scope)?;
    settle_unlaunched(fleet.ledger)?;
    let resource_closed = resource_closed_items(fleet.ledger)?;
    let attempts = scope.attempts(fleet.ledger)?;
    import_evidence(
        fleet,
        attempts
            .iter()
            .filter(|attempt| refreshable(attempt, &resource_closed, scope)),
    )
}

/// Read each unit's terminal evidence from its execution host and import it. Every unit on
/// one remote host is read with one ssh call.
fn import_evidence<'a>(fleet: &Fleet, attempts: impl Iterator<Item = &'a Attempt>) -> Result<()> {
    let mut remote: Vec<(crate::hosts::Host, Vec<Pending>)> = Vec::new();
    for attempt in attempts {
        let Some(unit) = attempt.unit.as_ref() else {
            continue;
        };
        let Some(host) = attempt.host.as_ref() else {
            continue;
        };
        let pending = Pending {
            request: unit.execution.request_id.clone(),
            execution: unit.execution.clone(),
            saved: unit.terminal_receipt.clone(),
        };
        if host.is_local() {
            let receipt =
                crate::launch::unit_receipt(fleet.ledger, fleet.shell, &pending.execution);
            // A failed, timed-out or unparsable pane snapshot proves nothing and belongs to
            // this request, as a remote host's `failed` entry does.
            if let Err(error) = &receipt
                && matches!(
                    error.root(),
                    Error::Command { .. } | Error::Deadline(_) | Error::Parse { .. }
                )
            {
                eprintln!(
                    "dogsled unit evidence {}: host could not read evidence: {error}",
                    pending.execution.request_id
                );
                continue;
            }
            settle(fleet.ledger, &pending, receipt)?;
        } else if let Some((_, units)) = remote.iter_mut().find(|(known, _)| known == host) {
            units.push(pending);
        } else {
            remote.push((host.clone(), vec![pending]));
        }
    }
    for (host, units) in remote {
        let entries: Vec<crate::launch::ReceiptEntry> = match fleet.remote(
            &host,
            &[
                "unit-receipts".into(),
                "--input".into(),
                json!({ "executions": units.iter().map(|unit| &unit.execution).collect::<Vec<_>>() }).to_string(),
            ],
        ) {
            Ok(entries) => entries,
            // An unreachable host, or an old peer without `unit-receipts`, proves nothing.
            // Skip only this host; never fall back to a saved receipt or a per-unit read.
            Err(error)
                if matches!(
                    error.root(),
                    Error::Ssh { .. } | Error::Parse { .. } | Error::Deadline(_)
                ) =>
            {
                let ids: Vec<_> = units
                    .iter()
                    .map(|unit| unit.execution.request_id.as_str())
                    .collect();
                eprintln!("dogsled unit evidence {}: {error}", ids.join(" "));
                continue;
            }
            Err(error) => return Err(error),
        };
        for unit in &units {
            let id = &unit.execution.request_id;
            let Some(entry) = entries.iter().find(|entry| entry.request_id == *id) else {
                eprintln!("dogsled unit evidence {id}: ssh {}: no entry", host.label);
                continue;
            };
            let receipt = match (&entry.evidence, &entry.invalid, &entry.failed) {
                (evidence, None, None) => Ok(evidence.clone()),
                (None, Some(reason), None) => Err(Error::Invalid(reason.clone())),
                // Remote error text can carry secrets; log only the category.
                (None, None, Some(_)) => {
                    eprintln!(
                        "dogsled unit evidence {id}: ssh {}: host could not read evidence",
                        host.label
                    );
                    continue;
                }
                _ => {
                    eprintln!(
                        "dogsled unit evidence {id}: ssh {}: malformed entry",
                        host.label
                    );
                    continue;
                }
            };
            settle(fleet.ledger, unit, receipt)?;
        }
    }
    Ok(())
}

/// One committed unit whose host evidence `refresh` reads.
struct Pending {
    request: String,
    execution: ExecutionRef,
    saved: Option<crate::unit_reply::Receipt>,
}

/// Import one unit's host evidence. Rejection belongs to this request, not every
/// admission sharing refresh.
fn settle(
    ledger: &Ledger,
    unit: &Pending,
    receipt: Result<Option<crate::unit_reply::HostEvidence>>,
) -> Result<()> {
    let receipt: crate::unit_reply::HostEvidence = match receipt {
        Ok(Some(receipt)) => receipt,
        Ok(None) => match &unit.saved {
            Some(saved) => crate::unit_reply::HostEvidence::Returned(Box::new(saved.clone())),
            None => return Ok(()),
        },
        // Never use rejected/unknown host evidence to authorize a fallback import.
        Err(error) if matches!(error.root(), Error::Invalid(_)) => {
            eprintln!(
                "dogsled unit evidence {}: {error}",
                unit.execution.request_id
            );
            return Ok(());
        }
        // Local storage, serialization and lock failures remain operation failures.
        Err(error) => return Err(error),
    };
    let imported = match receipt {
        crate::unit_reply::HostEvidence::Returned(receipt) => {
            import_receipt(ledger, &unit.request, *receipt)
        }
        crate::unit_reply::HostEvidence::Refused(receipt) => {
            import_refusal(ledger, &unit.request, *receipt)
        }
        crate::unit_reply::HostEvidence::Stopped(stopped) => {
            import_stopped(ledger, &unit.request, *stopped)
        }
    };
    match imported {
        Ok(()) => Ok(()),
        Err(error) if matches!(error.root(), Error::Invalid(_)) => {
            eprintln!(
                "dogsled unit evidence {}: {error}",
                unit.execution.request_id
            );
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn import_refusal(
    ledger: &Ledger,
    request: &str,
    receipt: crate::unit_reply::Refusal,
) -> Result<()> {
    let id = &receipt.launch.id;
    crate::jobs::validate_id(id)?;
    if request != id.as_str() {
        return Err(conflict("refusal belongs to another admission"));
    }
    admissions::lock(ledger, id, || {
        let mut current =
            admissions::get(ledger, request)?.ok_or_else(|| conflict("admission disappeared"))?;
        if current.launch.as_ref() != Some(&receipt.launch)
            || current
                .host
                .as_ref()
                .is_none_or(|host| host.id != receipt.launch.host)
            || current.result.is_some()
            || receipt.failed.is_empty()
        {
            return Err(conflict("host refusal does not match selected launch"));
        }
        let unit = current
            .unit
            .as_mut()
            .ok_or_else(|| conflict("unit admission disappeared"))?;
        let committed = unit
            .committed
            .as_ref()
            .ok_or_else(|| conflict("unit is not committed"))?;
        let seed = receipt
            .launch
            .unit
            .as_ref()
            .ok_or_else(|| conflict("refusal seed missing"))?;
        crate::unit_transport::validate_seed(seed, &receipt.launch.id, &receipt.launch.owner)?;
        if seed != &crate::unit_transport::seed_from_commit(committed.clone())
            || seed.execution != unit.execution
            || seed.binding.contract != unit.origin
            || unit.returned.is_some()
            || unit.stopped.is_some()
            || unit.terminal_receipt.is_some()
        {
            return Err(conflict("contradictory or mismatched refusal evidence"));
        }
        let event = NotStarted {
            version: 1,
            event_id: format!("{}-not-started", unit.execution.request_id),
            origin: unit.origin.clone(),
            execution: unit.execution.clone(),
            result: NotStartedResult::NotStarted {
                reason: receipt.failed,
            },
        };
        if unit.abandoned.as_ref().is_some_and(|saved| saved != &event) {
            return Err(conflict("contradictory refusal evidence"));
        }
        if unit.abandoned.is_none() {
            unit.abandoned = Some(event);
            admissions::put(ledger, request, &current)?;
        }
        crash_point("refusal-settlement-persisted");
        Ok(())
    })
}

/// Import the host's proof that a confirmed worker stopped without a sealed reply. The checks
/// match `import_refusal`, except that the launch was confirmed, so the admission may hold a
/// result. Returned or refusal evidence already saved contradicts it.
fn import_stopped(
    ledger: &Ledger,
    request: &str,
    stopped: crate::unit_reply::Stopped,
) -> Result<()> {
    let id = &stopped.launch.id;
    crate::jobs::validate_id(id)?;
    if request != id.as_str() {
        return Err(conflict("stop belongs to another admission"));
    }
    admissions::lock(ledger, id, || {
        let mut current =
            admissions::get(ledger, request)?.ok_or_else(|| conflict("admission disappeared"))?;
        if current.launch.as_ref() != Some(&stopped.launch)
            || current
                .host
                .as_ref()
                .is_none_or(|host| host.id != stopped.launch.host)
            || stopped.reason.is_empty()
        {
            return Err(conflict("host stop does not match selected launch"));
        }
        let unit = current
            .unit
            .as_mut()
            .ok_or_else(|| conflict("unit admission disappeared"))?;
        let committed = unit
            .committed
            .as_ref()
            .ok_or_else(|| conflict("unit is not committed"))?;
        let seed = stopped
            .launch
            .unit
            .as_ref()
            .ok_or_else(|| conflict("stop seed missing"))?;
        crate::unit_transport::validate_seed(seed, &stopped.launch.id, &stopped.launch.owner)?;
        if seed != &crate::unit_transport::seed_from_commit(committed.clone())
            || seed.execution != unit.execution
            || seed.binding.contract != unit.origin
            || unit.abandoned.is_some()
            || unit.returned.is_some()
            || unit.terminal_receipt.is_some()
        {
            return Err(conflict("contradictory or mismatched stop evidence"));
        }
        let event = crate::unit_transport::Returned {
            version: 1,
            event_id: format!("{}-stopped", unit.execution.request_id),
            binding: committed.binding.clone(),
            result: crate::unit_transport::ReturnedResult::Stopped {
                evidence: None,
                reason: stopped.reason,
            },
        };
        if unit.stopped.as_ref().is_some_and(|saved| saved != &event) {
            return Err(conflict("contradictory stop evidence"));
        }
        if unit.stopped.is_none() {
            unit.stopped = Some(event);
            admissions::put(ledger, request, &current)?;
        }
        Ok(())
    })
}

fn import_receipt(
    ledger: &Ledger,
    request: &str,
    receipt: crate::unit_reply::Receipt,
) -> Result<()> {
    let id = receipt.ack.execution.request_id.clone();
    admissions::lock(ledger, &id, || {
        let mut current =
            admissions::get(ledger, request)?.ok_or_else(|| conflict("admission disappeared"))?;
        let unit = current
            .unit
            .as_mut()
            .ok_or_else(|| conflict("unit admission disappeared"))?;
        let committed = unit
            .committed
            .as_ref()
            .ok_or_else(|| conflict("unit is not committed"))?;
        if unit.abandoned.is_some()
            || unit.stopped.is_some()
            || receipt.ack.execution != unit.execution
            || receipt.ack.unit_ref != unit.origin
            || receipt.ack.digest != committed.exported.digest
            || receipt.session_id != unit.execution.request_id
        {
            return Err(conflict("host terminal evidence does not match commitment"));
        }
        let event = crate::unit_transport::Returned {
            version: 1,
            event_id: format!("{}-returned", unit.execution.request_id),
            binding: committed.binding.clone(),
            result: crate::unit_transport::ReturnedResult::Returned {
                evidence: crate::unit_transport::Evidence {
                    execution: unit.execution.clone(),
                    result_id: format!("{}-{}", unit.execution.request_id, receipt.reply_entry_id),
                    summary: receipt.text.chars().take(2048).collect(),
                },
            },
        };
        if unit.returned.as_ref().is_some_and(|saved| saved != &event)
            || unit
                .terminal_receipt
                .as_ref()
                .is_some_and(|saved| saved != &receipt)
        {
            return Err(conflict("contradictory terminal evidence"));
        }
        if unit.returned.is_none() || unit.terminal_receipt.is_none() {
            unit.returned = Some(event);
            unit.terminal_receipt = Some(receipt.clone());
            admissions::put(ledger, request, &current)?;
        }
        crash_point("settlement-persisted");
        // This projection is replayable even if finish() has not registered the item yet.
        // Identical replay preserves notification acknowledgement under the item lock.
        crate::items::set_reply(
            ledger,
            &receipt.ack.execution.request_id,
            crate::items::Reply {
                seq: 0,
                result_id: Some(format!(
                    "{}-{}",
                    receipt.ack.execution.request_id, receipt.reply_entry_id
                )),
                text: receipt.text,
                captured_ms: crate::ledger::now_ms(),
                reported_ms: None,
                // A terminal receipt is the child's own word that the unit returned.
                done: true,
            },
        )?;
        crash_point("reply-persisted");
        Ok(())
    })
}

pub fn managed_returned(ledger: &Ledger, id: &str) -> Result<Option<bool>> {
    crate::jobs::validate_id(id)?;
    Ok(admissions::get(ledger, id)?
        .and_then(|a| a.unit)
        .map(|u| u.returned.is_some()))
}

fn pending_preparations(ledger: &Ledger) -> Result<Value> {
    let owner = owner()?;
    let mut pending = Vec::new();
    for attempt in admissions::owned(ledger, &owner)? {
        if let Some(unit) = attempt.unit
            && unit.committed.is_none()
            && unit.abandoned.is_none()
        {
            pending.push(json!({"execution": unit.execution, "origin": unit.origin, "toolCallId": unit.tool_call_id}));
        }
    }
    Ok(json!(pending))
}

pub fn settlements(fleet: &Fleet) -> Result<Value> {
    let owner = owner()?;
    let (pane, session) = caller(fleet)?;
    refresh(fleet, Scope::Owner(&owner))?;
    let mut pending = Vec::new();
    let mut inherited = Vec::new();
    // A claimed item belongs to its custodian, never to the origin owner.
    let claimed: Vec<_> = crate::custody::list(fleet.ledger)?
        .into_iter()
        .filter(|custody| custody.latest_claim().is_some())
        .collect();
    for attempt in admissions::unsettled(fleet.ledger, &owner)? {
        if let Some(unit) = attempt.unit
            && !claimed
                .iter()
                .any(|custody| custody.item == unit.execution.request_id)
        {
            let event = settlement(&unit)?;
            if !event.is_null() {
                pending.push(event);
            }
        }
    }
    for custody in &claimed {
        if let Some((claim, revision)) = claim_of(Some(custody), &pane, session.as_deref())
            && let Some(unit) =
                admissions::get(fleet.ledger, &custody.item)?.and_then(|attempt| attempt.unit)
        {
            inherited.push((unit, claim, revision));
        }
    }
    // The custodian reads what the origin owner never acknowledged and what it did.
    for (unit, _, _) in &inherited {
        refresh(fleet, Scope::Execution(&unit.execution))?;
    }
    for (unit, claim, revision) in inherited {
        if unit.custody_acks.contains(&claim) {
            continue;
        }
        let unit = admissions::get(fleet.ledger, &unit.execution.request_id)?
            .and_then(|attempt| attempt.unit)
            .unwrap_or(unit);
        let event = settlement(&unit)?;
        if !event.is_null() {
            let delivery = crate::unit_transport::Delivery {
                version: 1,
                custody: crate::unit_transport::CustodyRef {
                    item_id: unit.execution.request_id.clone(),
                    claim_id: claim,
                    revision,
                    recipient: pane.clone(),
                },
                settlement: event,
            };
            pending.push(serde_json::to_value(delivery)?);
        }
    }
    Ok(json!(pending))
}

/// The owner's committed bindings without a saved release certificate. A provider whose
/// state no longer holds one of these bindings released it before release markers existed,
/// and can record that release. This read changes nothing and proves nothing by itself:
/// `unit release` still requires terminal evidence.
fn awaiting_release(ledger: &crate::ledger::Ledger, owner: &str) -> Result<Value> {
    let bindings: Vec<_> = admissions::owned(ledger, owner)?
        .into_iter()
        .filter_map(|attempt| attempt.unit)
        .filter(|unit| unit.reference_release.is_none())
        .filter_map(|unit| unit.committed.map(|committed| committed.binding))
        .collect();
    Ok(serde_json::to_value(bindings)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderRelease {
    version: u32,
    execution: ExecutionRef,
    binding: crate::unit_transport::Binding,
    // This is the provider's disposition, not proof of a worker's terminal state.
    #[serde(rename = "disposition")]
    _disposition: ReleaseDisposition,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReleaseDisposition {
    Returned,
    Stopped,
    Done,
    Dropped,
}

/// The owner's close of a lead, or of a vanished owner pane, disposes of every task that the
/// owner dispatched, and its provider can no longer release or settle them. The prune
/// therefore releases each launched unit request that `owner` made from `since` to `until`,
/// as the provider would, with `dropped`. Once the host acknowledges the release, the prune
/// also acknowledges the task's terminal event, as the provider would, and the request
/// finishes. A release still needs the host's terminal evidence, so a unit without it stays
/// pending. Returns why each unit that is not settled yet waits. A unit without a launch
/// holds nothing on a host.
pub(crate) fn release_closed_owner(
    fleet: &Fleet,
    owner: &str,
    since: u64,
    until: u64,
) -> Result<Vec<String>> {
    let mut left = Vec::new();
    if let Err(error) = import_resource_only(fleet, owner, since, until) {
        left.push(format!("terminal evidence: {error}"));
    }
    for (marker, released) in owner_tasks(fleet.ledger, owner, since, until)? {
        let id = &marker.execution.request_id;
        let waiting = if released {
            settle_closed_owner(fleet.ledger, &marker.execution)
        } else {
            match release_unit(fleet, &marker) {
                Ok(state) if state["state"] == "acknowledged" => {
                    settle_closed_owner(fleet.ledger, &marker.execution)
                }
                Ok(state) => Ok(Some(
                    state["reason"]
                        .as_str()
                        .unwrap_or("release pending")
                        .to_owned(),
                )),
                Err(error) => Err(error),
            }
        };
        match waiting {
            Ok(None) => {}
            Ok(Some(reason)) => left.push(format!("unit {id}: {reason}")),
            Err(error) => left.push(format!("unit {id}: {error}")),
        }
    }
    Ok(left)
}

/// A resource close is not the end of its task, so `refresh` leaves a task whose resource
/// alone was closed unresolved. The owner's close is the end of each task that the owner
/// dispatched, so its prune reads the execution host's terminal evidence for each such task
/// that `owner` made from `since` to `until`.
fn import_resource_only(fleet: &Fleet, owner: &str, since: u64, until: u64) -> Result<()> {
    let closed = resource_closed_items(fleet.ledger)?;
    if closed.is_empty() {
        return Ok(());
    }
    let attempts = admissions::owned(fleet.ledger, owner)?;
    import_evidence(
        fleet,
        attempts.iter().filter(|attempt| {
            resource_only(attempt, &closed)
                && awaits_evidence(attempt)
                && attempt.launch.is_some()
                && attempt.request["validity"]["created_ms"]
                    .as_u64()
                    .is_some_and(|created| (since..=until).contains(&created))
        }),
    )
}

/// The closed owner's acknowledgement of a released task's terminal event. The provider
/// acknowledges the event when it receives it; a closed owner has no provider left, so its
/// close stands for that acknowledgement. A claim moves the custody of the child, never its
/// task, so the close also ends a task whose child was claimed. Its custodian still reads
/// the event. Returns why the task still waits.
fn settle_closed_owner(
    ledger: &crate::ledger::Ledger,
    execution: &ExecutionRef,
) -> Result<Option<String>> {
    let id = &execution.request_id;
    admissions::lock(ledger, id, || {
        let mut attempt = correlate(ledger, execution)?;
        let unit = attempt
            .unit
            .as_mut()
            .ok_or_else(|| conflict("not a unit request"))?;
        if provider_settled(unit) {
            return Ok(None);
        }
        if unit
            .reference_release
            .as_ref()
            .is_none_or(|release| release.acknowledgement.is_none())
        {
            return Ok(Some("awaiting host release acknowledgement".into()));
        }
        let terminal = usize::from(unit.abandoned.is_some())
            + usize::from(unit.returned.is_some())
            + usize::from(unit.stopped.is_some());
        if terminal != 1 {
            return Ok(Some("no settlement event yet".into()));
        }
        let event = settlement(unit)?;
        let event_id = event["eventId"]
            .as_str()
            .ok_or_else(|| conflict("settlement event has no identity"))?;
        unit.settlement_ack = Some(event_id.to_owned());
        crate::jobs::finish_once(ledger, &mut attempt.finished_ms, None)?;
        admissions::put(ledger, id, &attempt)?;
        Ok(None)
    })
}

/// Whether the provider, or a custodian, acknowledged the task's terminal event.
fn provider_settled(unit: &Prepared) -> bool {
    unit.settlement_ack.is_some() || !unit.custody_acks.is_empty()
}

/// How many launched unit requests `owner` made up to `until` that are not released and
/// settled yet.
pub(crate) fn unsettled_count(
    ledger: &crate::ledger::Ledger,
    owner: &str,
    until: u64,
) -> Result<usize> {
    Ok(owner_tasks(ledger, owner, 0, until)?.len())
}

/// The provider's release of each launched unit request that `owner` made from `since` to
/// `until` and that is not settled yet, with whether the host already acknowledged its
/// release.
fn owner_tasks(
    ledger: &crate::ledger::Ledger,
    owner: &str,
    since: u64,
    until: u64,
) -> Result<Vec<(ProviderRelease, bool)>> {
    let mut markers = Vec::new();
    for attempt in admissions::owned(ledger, owner)? {
        let created = attempt.request["validity"]["created_ms"].as_u64();
        if !created.is_some_and(|created| (since..=until).contains(&created)) {
            continue;
        }
        let (Some(unit), Some(_)) = (attempt.unit, attempt.launch) else {
            continue;
        };
        let Some(committed) = &unit.committed else {
            continue;
        };
        let released = unit
            .reference_release
            .as_ref()
            .is_some_and(|release| release.acknowledgement.is_some());
        if released && provider_settled(&unit) {
            continue;
        }
        markers.push((
            ProviderRelease {
                version: 1,
                execution: unit.execution.clone(),
                binding: committed.binding.clone(),
                _disposition: ReleaseDisposition::Dropped,
            },
            released,
        ));
    }
    Ok(markers)
}

/// The provider's release: only the unit's origin owner sends it.
fn release(fleet: &Fleet, marker: &ProviderRelease) -> Result<Value> {
    check_owner(&marker.execution)?;
    release_unit(fleet, marker)
}

fn release_unit(fleet: &Fleet, marker: &ProviderRelease) -> Result<Value> {
    use crate::launch::{ReferenceRelease, ReleasedReference};

    if marker.version != 1 {
        return Err(conflict("unsupported provider release version"));
    }
    let ledger = fleet.ledger;
    let id = &marker.execution.request_id;
    crate::jobs::validate_id(id)?;
    let pending = admissions::lock(ledger, id, || {
        let mut attempt = correlate(ledger, &marker.execution)?;
        let origin_host = crate::inbox::hostname();
        let saved_origin = match &attempt.launch {
            Some(launch) => launch.owner_host.as_deref(),
            None => attempt.request["owner_host"].as_str(),
        };
        if saved_origin != Some(origin_host.as_str()) {
            return Err(conflict(
                "reference release does not belong to this origin host",
            ));
        }
        crate::custody::locked(ledger, id, |custody| {
            let unit = attempt
                .unit
                .as_mut()
                .ok_or_else(|| conflict("not a unit request"))?;
            let committed = unit
                .committed
                .as_ref()
                .filter(|input| input.binding == marker.binding)
                .ok_or_else(|| conflict("release binding does not match committed binding"))?;
            if let Some(saved) = &unit.reference_release {
                if saved.certificate.binding != committed.binding {
                    return Err(conflict("origin reference release binding changed"));
                }
                return Ok(None);
            }
            let Some(launch) = attempt.launch.as_ref() else {
                // A pre-dispatch abandonment has no launch to certify.
                let reason = if unit.abandoned.is_some() {
                    "no saved launch"
                } else {
                    "no terminal evidence yet"
                };
                return Ok(Some(reason));
            };
            let Some(evidence) = release_evidence(unit, launch)? else {
                return Ok(Some("no terminal evidence yet"));
            };
            if attempt.host.is_none() {
                return Ok(Some("no saved execution host"));
            }
            let certificate = ReferenceRelease {
                version: 1,
                origin_host,
                execution: unit.execution.clone(),
                binding: committed.binding.clone(),
                launch: launch.clone(),
                terminal_evidence: evidence,
                custody_revision: custody.map_or(0, |record| record.revision),
                released_references: [
                    ReleasedReference::Execution,
                    ReleasedReference::Recovery,
                    ReleasedReference::TaskBinding,
                    ReleasedReference::Custody,
                ]
                .into_iter()
                .collect(),
            };
            certificate.validate()?;
            unit.reference_release = Some(ReferenceReleaseIntent {
                certificate,
                acknowledgement: None,
                reason: Some("awaiting origin reference release".into()),
            });
            admissions::put(ledger, id, &attempt)?;
            Ok(None)
        })
    })?;
    if let Some(reason) = pending {
        return Ok(json!({"state":"pending","reason":reason}));
    }
    let intent = synchronize_release(fleet, &marker.execution)?;
    if intent.acknowledgement.is_some() {
        Ok(json!({"state":"acknowledged"}))
    } else {
        Ok(json!({"state":"pending","reason":"awaiting host release acknowledgement"}))
    }
}

fn release_evidence(
    unit: &Prepared,
    launch: &crate::work::Launch,
) -> Result<Option<crate::unit_reply::HostEvidence>> {
    use crate::unit_reply::{HostEvidence, Refusal, RefusalKind, Stopped, StoppedKind};
    use crate::unit_transport::ReturnedResult;

    let evidence = match (&unit.returned, &unit.stopped, &unit.abandoned) {
        (Some(_), None, None) => unit
            .terminal_receipt
            .as_ref()
            .map(|receipt| HostEvidence::Returned(Box::new(receipt.clone()))),
        (None, Some(event), None) => match &event.result {
            ReturnedResult::Stopped { reason, .. } => {
                Some(HostEvidence::Stopped(Box::new(Stopped {
                    kind: StoppedKind::Stopped,
                    launch: launch.clone(),
                    reason: reason.clone(),
                })))
            }
            ReturnedResult::Returned { .. } => {
                return Err(conflict("invalid saved stop evidence"));
            }
        },
        (None, None, Some(event)) => {
            let NotStartedResult::NotStarted { reason } = &event.result;
            Some(HostEvidence::Refused(Box::new(Refusal {
                kind: RefusalKind::Refused,
                launch: launch.clone(),
                failed: reason.clone(),
            })))
        }
        (None, None, None) => None,
        _ => return Err(conflict("contradictory origin terminal evidence")),
    };
    Ok(evidence)
}

/// Only an explicit release envelope can release the task binding. Settlement delivery
/// does not enter this path. Capture the immutable expectation before contacting the host.
fn release_references(
    fleet: &Fleet,
    certificate: &crate::launch::ReferenceRelease,
) -> Result<Value> {
    certificate.validate()?;
    if certificate.origin_host != crate::inbox::hostname() {
        return Err(conflict("reference release belongs to another origin host"));
    }
    let execution = &certificate.execution;
    admissions::lock(fleet.ledger, &execution.request_id, || {
        let mut attempt = load(fleet.ledger, execution)?;
        if attempt.launch.as_ref() != Some(&certificate.launch) || attempt.host.is_none() {
            return Err(conflict("release does not match origin launch"));
        }
        crate::custody::locked(fleet.ledger, &execution.request_id, |custody| {
            let unit = attempt
                .unit
                .as_mut()
                .ok_or_else(|| conflict("not a unit request"))?;
            if let Some(saved) = &unit.reference_release {
                return if saved.certificate == *certificate {
                    Ok(())
                } else {
                    Err(conflict("origin reference release changed"))
                };
            }
            if custody.map_or(0, |record| record.revision) != certificate.custody_revision
                || unit.committed.as_ref().map(|input| &input.binding) != Some(&certificate.binding)
            {
                return Err(conflict("release binding or custody revision changed"));
            }
            let expected = match &certificate.terminal_evidence {
                crate::unit_reply::HostEvidence::Returned(receipt) => {
                    unit.returned.is_some() && unit.stopped.is_none() && unit.abandoned.is_none()
                        && unit.terminal_receipt.as_ref() == Some(receipt.as_ref())
                }
                crate::unit_reply::HostEvidence::Stopped(stopped) => {
                    stopped.launch == certificate.launch && unit.returned.is_none() && unit.abandoned.is_none()
                        && unit.stopped.as_ref().is_some_and(|event| {
                            matches!(&event.result, crate::unit_transport::ReturnedResult::Stopped { reason, .. } if reason == &stopped.reason)
                        })
                }
                crate::unit_reply::HostEvidence::Refused(refusal) => {
                    refusal.launch == certificate.launch && unit.returned.is_none() && unit.stopped.is_none()
                        && unit.abandoned.as_ref().is_some_and(|event| {
                            matches!(&event.result, NotStartedResult::NotStarted { reason } if reason == &refusal.failed)
                        })
                }
            };
            if !expected {
                return Err(conflict("release does not match origin terminal evidence"));
            }
            unit.reference_release = Some(ReferenceReleaseIntent {
                certificate: certificate.clone(),
                acknowledgement: None,
                reason: Some("awaiting origin reference release".into()),
            });
            admissions::put(fleet.ledger, &execution.request_id, &attempt)
        })
    })?;
    Ok(json!(synchronize_release(fleet, execution)?))
}

/// The RPC holds no admission, custody, or items lock. A lost reply leaves the exact
/// intent durable, and a retry sends it unchanged without reopening any reference.
fn synchronize_release(fleet: &Fleet, execution: &ExecutionRef) -> Result<ReferenceReleaseIntent> {
    let (host, intent) = admissions::lock(fleet.ledger, &execution.request_id, || {
        let attempt = correlate(fleet.ledger, execution)?;
        let intent = attempt
            .unit
            .as_ref()
            .and_then(|unit| unit.reference_release.as_ref())
            .ok_or_else(|| conflict("missing origin reference release intent"))?
            .clone();
        let host = attempt
            .host
            .ok_or_else(|| conflict("missing execution host"))?;
        Ok((host, intent))
    })?;
    if intent.acknowledgement.is_some() {
        return Ok(intent);
    }
    let response = fleet.release_references(&host, &intent.certificate);
    admissions::lock(fleet.ledger, &execution.request_id, || {
        let mut attempt = correlate(fleet.ledger, execution)?;
        let saved = attempt
            .unit
            .as_mut()
            .and_then(|unit| unit.reference_release.as_mut())
            .ok_or_else(|| conflict("origin reference release intent disappeared"))?;
        if saved.certificate != intent.certificate {
            return Err(conflict("origin reference release intent changed"));
        }
        let before = saved.clone();
        match response {
            Ok(acknowledgement) => {
                if acknowledgement.certificate != saved.certificate {
                    return Err(conflict(
                        "host reference release acknowledgement changed identity",
                    ));
                }
                if let Some(previous) = &saved.acknowledgement {
                    if *previous != acknowledgement {
                        return Err(conflict("host reference release acknowledgement changed"));
                    }
                } else {
                    saved.acknowledgement = Some(acknowledgement);
                }
                saved.reason = None;
            }
            Err(_) if saved.acknowledgement.is_none() => {
                // Transport text can contain secrets; retain a fixed, actionable reason.
                saved.reason = Some("awaiting origin reference release".into());
            }
            Err(_) => (),
        }
        let result = saved.clone();
        // A retry that changed nothing must not commit: every commit wakes observation.
        if result != before {
            admissions::put(fleet.ledger, &execution.request_id, &attempt)?;
        }
        Ok(result)
    })
}

fn retry_reference_releases(fleet: &Fleet, scope: Scope<'_>) -> Result<Value> {
    let mut results = Vec::new();
    for attempt in scope.attempts(fleet.ledger)? {
        let Some(unit) = attempt.unit.as_ref() else {
            continue;
        };
        if !scope.includes(&unit.execution)
            || unit
                .reference_release
                .as_ref()
                .is_none_or(|intent| intent.acknowledgement.is_some())
        {
            continue;
        }
        match synchronize_release(fleet, &unit.execution) {
            Ok(result) => results.push(result),
            Err(error) => eprintln!(
                "dogsled reference release {}: {error}",
                unit.execution.request_id
            ),
        }
    }
    Ok(json!(results))
}

fn ack_settlement(fleet: &Fleet, input: &crate::unit_transport::SettlementAck) -> Result<Value> {
    crate::jobs::validate_id(&input.execution.request_id)?;
    let Some(reference) = &input.custody else {
        // A legacy acknowledgement carries no custody reference, so it may only speak for
        // an item whose custody never moved. The check and the write hold the custody
        // lock, so a claim cannot slip in between them.
        return admissions::lock(fleet.ledger, &input.execution.request_id, || {
            crate::custody::locked(fleet.ledger, &input.execution.request_id, |custody| {
                if custody.is_some_and(|record| !record.is_unclaimed()) {
                    return Err(conflict(
                        "custody was claimed; the acknowledgement must carry the custody reference",
                    ));
                }
                let mut attempt = load(fleet.ledger, &input.execution)?;
                let unit = attempt
                    .unit
                    .as_mut()
                    .ok_or_else(|| conflict("not a unit request"))?;
                let event = settlement(unit)?;
                if event["eventId"].as_str() != Some(input.event_id.as_str()) {
                    return Err(conflict(
                        "settlement acknowledgement does not match pending event",
                    ));
                }
                let applied = unit.settlement_ack.is_none();
                unit.settlement_ack = Some(input.event_id.clone());
                if applied {
                    crate::jobs::finish_once(fleet.ledger, &mut attempt.finished_ms, None)?;
                }
                admissions::put(fleet.ledger, &input.execution.request_id, &attempt)?;
                Ok(json!({"applied":applied}))
            })
        });
    };
    let (pane, session) = caller(fleet)?;
    admissions::lock(fleet.ledger, &input.execution.request_id, || {
        let mut attempt = correlate(fleet.ledger, &input.execution)?;
        let event = settlement(
            attempt
                .unit
                .as_ref()
                .ok_or_else(|| conflict("not a unit request"))?,
        )?;
        if event["eventId"].as_str() != Some(input.event_id.as_str()) {
            return Err(conflict(
                "settlement acknowledgement does not match pending event",
            ));
        }
        // The reference is checked against live custody under the custody lock, and the
        // acknowledgement is written inside it, so a claim cannot slip in between.
        crate::custody::locked(fleet.ledger, &input.execution.request_id, |custody| {
            let live = claim_of(custody, &pane, session.as_deref());
            if live
                .as_ref()
                .map(|(claim, revision)| (claim.as_str(), *revision))
                != Some((reference.claim_id.as_str(), reference.revision))
                || reference.item_id != input.execution.request_id
                || reference.recipient != pane
            {
                return Err(conflict("custody reference does not match live custody"));
            }
            let unit = attempt
                .unit
                .as_mut()
                .ok_or_else(|| conflict("not a unit request"))?;
            let applied = !unit.custody_acks.contains(&reference.claim_id);
            if applied {
                unit.custody_acks.push(reference.claim_id.clone());
                crate::jobs::finish_once(fleet.ledger, &mut attempt.finished_ms, None)?;
                admissions::put(fleet.ledger, &input.execution.request_id, &attempt)?;
            }
            Ok(json!({"applied":applied}))
        })
    })
}

/// Record that the current custodian accepted the exact returned result.
///
/// The reviewer is the live custodian, never caller-supplied identity. Stopped and
/// not-started outcomes are not results. A matching replay changes nothing and a
/// conflicting one for the same claim is refused. Task state is never touched.
// The command surface for a fresh claimant arrives with O4.
#[allow(dead_code)]
pub fn record_review(fleet: &Fleet, input: &crate::unit_transport::Review) -> Result<Value> {
    let (pane, session) = caller(fleet)?;
    refresh(fleet, Scope::Execution(&input.execution))?;
    record_review_as(fleet, &pane, session.as_deref(), input)
}

fn record_review_as(
    fleet: &Fleet,
    pane: &str,
    session: Option<&str>,
    input: &crate::unit_transport::Review,
) -> Result<Value> {
    use crate::unit_transport::ReturnedResult;
    crate::jobs::validate_id(&input.execution.request_id)?;
    admissions::lock(fleet.ledger, &input.execution.request_id, || {
        let mut attempt = correlate(fleet.ledger, &input.execution)?;
        let unit = attempt
            .unit
            .as_ref()
            .ok_or_else(|| conflict("not a unit request"))?;
        let accepted = match unit.returned.as_ref().map(|event| &event.result) {
            Some(ReturnedResult::Returned { evidence }) => evidence.result_id == input.result_id,
            _ => false,
        };
        if !accepted {
            return Err(conflict("no saved returned result matches the review"));
        }
        crate::custody::locked(fleet.ledger, &input.execution.request_id, |custody| {
            let live = claim_of(custody, pane, session);
            if live
                .as_ref()
                .map(|(claim, revision)| (claim.as_str(), *revision))
                != Some((input.claim_id.as_str(), input.revision))
                || input.reviewer != pane
            {
                return Err(conflict("review does not match live custody"));
            }
            let unit = attempt
                .unit
                .as_mut()
                .ok_or_else(|| conflict("not a unit request"))?;
            if let Some(saved) = unit.reviews.iter().find(|r| r.claim_id == input.claim_id) {
                if saved == input {
                    return Ok(json!({"applied":false}));
                }
                return Err(conflict("a different review is already recorded"));
            }
            unit.reviews.push(input.clone());
            admissions::put(fleet.ledger, &input.execution.request_id, &attempt)?;
            Ok(json!({"applied":true}))
        })
    })
}

fn decode<T: serde::de::DeserializeOwned>(input: &str) -> Result<T> {
    serde_json::from_str(input)
        .map_err(|error| conflict(&format!("invalid unit envelope: {error}")))
}

pub fn run(fleet: &Fleet, command: crate::cli::UnitCommand) -> Result<std::process::ExitCode> {
    match dispatch(fleet, command) {
        Ok(value) => {
            crate::print(true, &value, String::new)?;
            Ok(std::process::ExitCode::SUCCESS)
        }
        Err(error) => {
            let message = error.to_string();
            let code = ["REQUEST_CONFLICT", "PROFILE_INVALID", "LAUNCH_UNRESOLVED"]
                .into_iter()
                .find(|code| message.starts_with(code))
                .unwrap_or("LAUNCH_UNRESOLVED");
            let mut body = json!({"error":{"code":code,"message":message}});
            if let Some(diagnostic) = error.diagnostic() {
                body["error"]["diagnostic"] = json!(diagnostic);
            }
            crate::print(true, &body, String::new)?;
            Ok(error.exit_code())
        }
    }
}

fn dispatch(fleet: &Fleet, command: crate::cli::UnitCommand) -> Result<Value> {
    use crate::cli::UnitCommand;
    match command {
        UnitCommand::Prepared => pending_preparations(fleet.ledger),
        UnitCommand::Prepare {
            input,
            tool_call_id,
        } => Ok(serde_json::to_value(prepare(
            fleet,
            decode(&input)?,
            tool_call_id,
        )?)?),
        UnitCommand::Commit { input } => commit(fleet, &decode(&input)?),
        UnitCommand::Observe { input } => {
            let input = decode::<crate::unit_transport::ExecutionInput>(&input)?;
            refresh(fleet, Scope::Execution(&input.execution))?;
            observe(fleet.ledger, &input.execution)
        }
        UnitCommand::Latest { input } => latest(fleet.ledger, &decode(&input)?),
        UnitCommand::TerminalAck { input } => Ok(serde_json::to_value(
            crate::launch::terminal_ack(fleet.ledger, fleet.shell, &decode(&input)?)?,
        )?),
        UnitCommand::ReleaseReferences { input } => release_references(fleet, &decode(&input)?),
        UnitCommand::Release { input } => release(fleet, &decode(&input)?),
        UnitCommand::RetryReferenceReleases => {
            retry_reference_releases(fleet, Scope::Owner(&owner()?))
        }
        UnitCommand::Settlements => settlements(fleet),
        UnitCommand::AwaitingRelease => awaiting_release(fleet.ledger, &owner()?),
        UnitCommand::AckSettlement { input } => ack_settlement(fleet, &decode(&input)?),
        UnitCommand::AbandonPrepared { input } => Ok(serde_json::to_value(abandon(
            fleet.ledger,
            &decode::<crate::unit_transport::ExecutionInput>(&input)?.execution,
        )?)?),
    }
}

#[cfg(test)]
mod stopped_tests {
    use super::*;

    const ID: &str = "r-1792657889925-39225-0";

    #[test]
    fn provider_release_decodes_camel_case_execution_and_binding() {
        let marker: ProviderRelease = decode(
            r#"{
                "version": 1,
                "execution": {"executor":"dogsled","ownerId":"w1:p1","requestId":"r-1792657889925-39225-0"},
                "binding": {
                    "contract": {"sessionId":"owner","unitId":"unit","revision":1,"contractEntryId":"entry"},
                    "execution": {"executor":"dogsled","ownerId":"w1:p1","requestId":"r-1792657889925-39225-0"},
                    "exportDigest": "digest"
                },
                "disposition": "dropped"
            }"#,
        )
        .unwrap();
        assert_eq!(marker.version, 1);
        assert_eq!(marker.execution.request_id, ID);
        assert_eq!(marker.binding.execution, marker.execution);
        assert_eq!(marker.binding.contract.contract_entry_id, "entry");
        assert_eq!(marker.binding.export_digest, "digest");
    }

    fn export() -> Value {
        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../crates/todo-core/tests/fixtures/unit-exports.json"
        ))
        .unwrap();
        let mut export: Value =
            serde_json::from_str(fixtures[0]["canonical"].as_str().unwrap()).unwrap();
        export["digest"] = fixtures[0]["digest"].clone();
        export
    }

    /// A committed admission, with a saved `stopped` settlement when `stopped` is set, and
    /// the host receipt that would otherwise import as `returned`.
    fn admission(stopped: bool) -> (Ledger, crate::unit_reply::Receipt) {
        let ledger = Ledger::temporary();
        let export = export();
        let execution = json!({"executor":"dogsled","ownerId":"w1:p1","requestId":ID});
        let binding = json!({"contract":export["contract"]["ref"],"execution":execution,"exportDigest":export["digest"]});
        let mut unit = json!({
            "origin":export["contract"]["ref"],"execution":execution,"placement":{},
            "tool_call_id":"call-1","abandoned":null,
            "committed":{"execution":execution,"binding":binding,"exported":export},
        });
        if stopped {
            unit["stopped"] = json!({"version":1,"eventId":format!("{ID}-stopped"),"binding":binding,
                "result":{"kind":"stopped","reason":"worker pane closed without a final reply"}});
        }
        let attempt: Attempt = serde_json::from_value(
            json!({"request":crate::admissions::fixtures::request(ID, "w1:p1", None),
                "launch":null,"error":null,"unit":unit}),
        )
        .unwrap();
        admissions::put(&ledger, ID, &attempt).unwrap();
        let receipt = crate::unit_reply::Receipt {
            ack: crate::unit_transport::TerminalAck {
                execution: serde_json::from_value(execution).unwrap(),
                unit_ref: serde_json::from_value(export["contract"]["ref"].clone()).unwrap(),
                digest: export["digest"].as_str().unwrap().into(),
                seal_entry_id: "seal".into(),
                session_leaf_id: "leaf".into(),
            },
            session_id: ID.into(),
            reply_entry_id: "reply".into(),
            text: "FINAL".into(),
        };
        (ledger, receipt)
    }

    #[test]
    fn repeat_dispatch_names_the_queued_ticket_and_ended_request() {
        let (ledger, _) = admission(false);
        let mut attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let unit = attempt.unit.as_ref().unwrap();
        let mut request: work::Request = serde_json::from_value(attempt.request.clone()).unwrap();
        // A request without recorded validity never queues.
        let validity = crate::jobs::origin_validity(&ledger).unwrap();
        crate::jobs::record_request_validity(&ledger, ID, Some(validity)).unwrap();
        request.validity = Some(validity);
        let ticket = work::enqueue(&ledger, request, false, 1).unwrap();
        let error = placement_conflict(&ledger, &attempt, unit).unwrap();
        assert_eq!(
            error.root().to_string(),
            format!(
                "REQUEST_CONFLICT: placement changed for this origin: request {ID} is queued on ticket {ticket}; use spawn {{unit, retry: true}}"
            )
        );

        crate::items::record(
            &ledger,
            crate::items::Item {
                id: ID.into(),
                kind: "agent".into(),
                host: "local".into(),
                pane: "w1:p2".into(),
                owner_pane: "w1:p1".into(),
                closed_ms: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        attempt.result = Some(json!({"host":"local","pane":"w1:p2"}));
        let error = placement_conflict(&ledger, &attempt, unit).unwrap();
        assert_eq!(
            error.root().to_string(),
            format!(
                "REQUEST_CONFLICT: placement changed for this origin: request {ID} ended; use spawn {{unit, retry: true}}"
            )
        );
        std::fs::remove_dir_all(&ledger.dir).unwrap();
    }

    #[test]
    fn repeat_dispatch_sends_the_caller_to_a_child_that_replied_and_is_still_open() {
        let (ledger, _) = admission(false);
        let mut attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        crate::items::record(
            &ledger,
            crate::items::Item {
                id: ID.into(),
                kind: "agent".into(),
                host: "local".into(),
                pane: "w1:p2".into(),
                owner_pane: "w1:p1".into(),
                reply: Some(crate::items::Reply {
                    text: "partial".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
        attempt.result = Some(json!({"host":"local","pane":"w1:p2"}));
        let unit = attempt.unit.as_ref().unwrap();
        let error = placement_conflict(&ledger, &attempt, unit).unwrap();
        assert_eq!(
            error.root().to_string(),
            format!(
                "REQUEST_CONFLICT: placement changed for this origin: request {ID} has replied and is still open as child {ID}; send to {ID} or close {ID}"
            )
        );
        std::fs::remove_dir_all(&ledger.dir).unwrap();
    }

    #[test]
    fn returned_receipt_after_stop_is_rejected_and_the_record_is_unchanged() {
        // Control: the same receipt imports when no stop is saved.
        let (ledger, receipt) = admission(false);
        import_receipt(&ledger, ID, receipt).unwrap();
        let attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        assert!(attempt.unit.unwrap().returned.is_some());
        std::fs::remove_dir_all(&ledger.dir).ok();

        let (ledger, receipt) = admission(true);
        let before = admissions::value(&ledger, ID).unwrap();
        let error = import_receipt(&ledger, ID, receipt).unwrap_err();
        assert!(matches!(error.root(), Error::Invalid(_)), "{error}");
        assert_eq!(admissions::value(&ledger, ID).unwrap(), before);
        let attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let unit = attempt.unit.unwrap();
        assert!(unit.returned.is_none() && unit.terminal_receipt.is_none());
        assert_eq!(
            settlement(&unit).unwrap()["eventId"],
            format!("{ID}-stopped")
        );
        std::fs::remove_dir_all(&ledger.dir).ok();
    }

    /// The request, made at 150, of the lead in pane `w1:p1`, launched when `launched`.
    fn lead_request(stopped: bool, launched: bool) -> Ledger {
        let (ledger, _) = admission(stopped);
        let mut attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let origin = crate::inbox::hostname();
        attempt.request["owner_host"] = json!(origin);
        attempt.request["validity"] = json!({"version":1,"created_ms":150});
        if launched {
            let committed = attempt.unit.as_ref().unwrap().committed.clone().unwrap();
            let mut launch: work::Launch =
                serde_json::from_value(json!({"id":ID,"host":"local","cwd":"/",
                    "action":{"type":"agent","kind":"pi","name":"n","message":"m"},
                    "pane":"w1:p2","workspace":null,"workspace_name":null,
                    "owner":"w1:p1","owner_host":origin}))
                .unwrap();
            launch.unit = Some(crate::unit_transport::seed_from_commit(committed));
            attempt.host = Some(crate::hosts::Host::local());
            attempt.launch = Some(launch);
        }
        admissions::put(&ledger, ID, &attempt).unwrap();
        ledger
    }

    #[test]
    fn a_closed_leads_prune_releases_its_ended_units_as_their_provider() {
        let shell = crate::shell::Fake::new();
        let policy = crate::config::Policy::default();
        let released = |ledger: &Ledger| {
            let attempt = admissions::get(ledger, ID).unwrap().unwrap();
            attempt.unit.unwrap().reference_release
        };
        let none = Vec::<String>::new();
        // A unit without a launch holds nothing on a host.
        let ledger = lead_request(true, false);
        let origin = fleet(&ledger, &shell, &policy);
        assert_eq!(
            release_closed_owner(&origin, "w1:p1", 100, 200).unwrap(),
            none
        );
        std::fs::remove_dir_all(&ledger.dir).ok();
        // A running unit has no terminal evidence: nothing is released.
        let ledger = lead_request(false, true);
        let origin = fleet(&ledger, &shell, &policy);
        assert_eq!(
            release_closed_owner(&origin, "w1:p1", 100, 200).unwrap(),
            vec![format!("unit {ID}: no terminal evidence yet")]
        );
        assert!(released(&ledger).is_none());
        std::fs::remove_dir_all(&ledger.dir).ok();

        let ledger = lead_request(true, true);
        let origin = fleet(&ledger, &shell, &policy);
        // Another lead that ran in the same pane, before or after, made no such request.
        for (since, until) in [(151, 200), (100, 149)] {
            assert_eq!(
                release_closed_owner(&origin, "w1:p1", since, until).unwrap(),
                none
            );
        }
        assert!(released(&ledger).is_none());
        // The lead's stopped unit gets its provider's release, with the stop as evidence.
        let left = release_closed_owner(&origin, "w1:p1", 100, 200).unwrap();
        assert_eq!(left.len(), 1, "{left:?}");
        let intent = released(&ledger).unwrap_or_else(|| panic!("{left:?}"));
        assert!(matches!(
            intent.certificate.terminal_evidence,
            crate::unit_reply::HostEvidence::Stopped(_)
        ));
        assert_eq!(intent.certificate.execution.request_id, ID);
        std::fs::remove_dir_all(&ledger.dir).ok();
    }

    /// The closed owner's provider can no longer acknowledge the task's terminal event, so
    /// the request never finished and its validity stayed held. Once the host acknowledges
    /// the release, the prune acknowledges the event in the provider's place.
    #[test]
    fn a_closed_owners_prune_settles_each_released_task() {
        use crate::work::Settlement::Pending;

        let shell = crate::shell::Fake::new();
        let policy = crate::config::Policy::default();
        let ledger = lead_request(true, true);
        let origin = fleet(&ledger, &shell, &policy);
        let left = release_closed_owner(&origin, "w1:p1", 100, 200).unwrap();
        let unacknowledged = release_closed_owner(&origin, "w1:p1", 100, 200).unwrap();
        let mut attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let intent = attempt
            .unit
            .as_mut()
            .unwrap()
            .reference_release
            .as_mut()
            .unwrap();
        intent.acknowledgement = Some(crate::launch::ReferenceReleaseAck {
            certificate: intent.certificate.clone(),
            accepted_ms: 300,
        });
        intent.reason = None;
        admissions::put(&ledger, ID, &attempt).unwrap();
        let unsettled = (
            unsettled_count(&ledger, "w1:p1", 200).unwrap(),
            crate::work::settlement(&ledger, ID, crate::ledger::now_ms()).unwrap(),
        );

        let settled = release_closed_owner(&origin, "w1:p1", 100, 200).unwrap();
        let attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let replayed = release_closed_owner(&origin, "w1:p1", 100, 200).unwrap();
        let after = (
            unsettled_count(&ledger, "w1:p1", 200).unwrap(),
            crate::work::settlement(&ledger, ID, crate::ledger::now_ms()).unwrap(),
            admissions::get(&ledger, ID).unwrap().unwrap().finished_ms,
        );
        std::fs::remove_dir_all(&ledger.dir).ok();

        let waiting = vec![format!("unit {ID}: awaiting host release acknowledgement")];
        assert_eq!((left, unacknowledged), (waiting.clone(), waiting));
        assert_eq!(unsettled, (1, Pending("missing origin completion proof")));
        assert_eq!(settled, Vec::<String>::new());
        let unit = attempt.unit.unwrap();
        assert_eq!(unit.settlement_ack, Some(format!("{ID}-stopped")));
        assert!(attempt.finished_ms.is_some());
        assert_eq!(replayed, Vec::<String>::new());
        assert_eq!(after.0, 0);
        assert_ne!(after.1, Pending("missing origin completion proof"));
        assert_eq!(after.2, attempt.finished_ms, "the request finishes once");
    }

    /// An older service ran on the store after an update and finished each closed lead's
    /// prune once nothing was unreleased, so a released task never settled. Each later pass
    /// settles the task, and the prune stays finished.
    #[test]
    fn a_finished_prune_settles_the_task_that_it_left() {
        let shell = crate::shell::Fake::new();
        let policy = crate::config::Policy::default();
        let ledger = lead_request(true, true);
        let origin = fleet(&ledger, &shell, &policy);
        release_closed_owner(&origin, "w1:p1", 100, 200).unwrap();
        let mut attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let intent = attempt
            .unit
            .as_mut()
            .unwrap()
            .reference_release
            .as_mut()
            .unwrap();
        intent.acknowledgement = Some(crate::launch::ReferenceReleaseAck {
            certificate: intent.certificate.clone(),
            accepted_ms: 300,
        });
        intent.reason = None;
        admissions::put(&ledger, ID, &attempt).unwrap();
        let lead = crate::leads::Record {
            id: "lead".into(),
            name: "tidy-lead".into(),
            repository: crate::checkout::Repository {
                path: "/home/repo".into(),
                origin: "https://github.com/oisin-ee/dogsled".into(),
                relative: "repo".into(),
                working_root: "/home/repo".into(),
            },
            prompt: "go\n".into(),
            validity: crate::jobs::Validity::new(100),
            created_ms: 100,
            phase: crate::leads::Phase::Ready,
            pane: Some("w1:p1".into()),
            terminal: Some("lead-terminal".into()),
            workspace: Some("w1".into()),
            updated_ms: 100,
            error: None,
            close_requested_ms: Some(200),
            closed_ms: Some(200),
        };
        crate::lead_store::insert(&ledger, &lead).unwrap();
        crate::lead_prune::request(&ledger, "lead", 200).unwrap();
        crate::store::write(&ledger, |tx| {
            tx.execute("UPDATE lead_prunes SET finished_ms = 250", [])?;
            Ok(())
        })
        .unwrap();

        crate::lead_prune::pass(&origin, &[], 400).unwrap();

        let attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let state = crate::lead_prune::state(&ledger, "lead").unwrap();
        std::fs::remove_dir_all(&ledger.dir).ok();
        assert_eq!(
            attempt.unit.unwrap().settlement_ack,
            Some(format!("{ID}-stopped"))
        );
        assert!(attempt.finished_ms.is_some());
        assert_eq!(state, Some((true, None)));
    }

    /// Another session claimed the custody of the stopped child. Its provider never holds the
    /// task, so it never acknowledges the event. The owner's close ends the task anyway.
    #[test]
    fn a_closed_owners_prune_settles_a_task_whose_child_was_claimed() {
        let shell = crate::shell::Fake::new();
        let policy = crate::config::Policy::default();
        let ledger = lead_request(true, true);
        let origin = fleet(&ledger, &shell, &policy);
        release_closed_owner(&origin, "w1:p1", 100, 200).unwrap();
        let mut attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let intent = attempt
            .unit
            .as_mut()
            .unwrap()
            .reference_release
            .as_mut()
            .unwrap();
        intent.acknowledgement = Some(crate::launch::ReferenceReleaseAck {
            certificate: intent.certificate.clone(),
            accepted_ms: 300,
        });
        intent.reason = None;
        admissions::put(&ledger, ID, &attempt).unwrap();
        let custody = crate::custody::Custody {
            item: ID.into(),
            host: crate::inbox::hostname(),
            owner_pane: "w1:p1".into(),
            owner_session: Some("origin-session".into()),
            custodian_pane: "w9:p9".into(),
            custodian_session: Some("operator-session".into()),
            revision: 1,
            claims: vec![crate::custody::Claim {
                id: "claim-1".into(),
                claimant_pane: "w9:p9".into(),
                claimant_session: Some("operator-session".into()),
                claimed_ms: 250,
                previous_custodian: Some("w1:p1".into()),
                revision: 1,
            }],
        };
        crate::store::write(&ledger, |tx| {
            crate::host_store::replace_custodies(tx, std::slice::from_ref(&custody))
        })
        .unwrap();

        let left = release_closed_owner(&origin, "w1:p1", 100, 200).unwrap();

        let attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let kept = crate::custody::get(&ledger, ID).unwrap();
        std::fs::remove_dir_all(&ledger.dir).ok();
        assert_eq!(left, Vec::<String>::new());
        let unit = attempt.unit.unwrap();
        assert_eq!(unit.settlement_ack, Some(format!("{ID}-stopped")));
        assert_eq!(unit.custody_acks, Vec::<String>::new());
        assert!(attempt.finished_ms.is_some());
        assert_eq!(kept, Some(custody), "the claim keeps the child");
    }

    #[test]
    fn the_owners_close_of_a_vanished_pane_releases_its_ended_units() {
        use crate::runtime::CloseTarget;

        let shell = crate::shell::Fake::new();
        let policy = crate::config::Policy::default();
        let ledger = lead_request(true, true);
        let origin = fleet(&ledger, &shell, &policy);
        let target = |caller: &crate::close::Caller| {
            crate::runtime::close_target(&origin, "w1:p1", None, caller).unwrap()
        };
        let operator = crate::close::Caller::default();
        let panes = |panes: serde_json::Value| {
            shell.on(
                "herdr pane list",
                &json!({"result":{"panes":panes}}).to_string(),
            );
        };
        // The owner pane still runs: its own session is the provider.
        panes(json!([{"pane_id":"w1:p1"},{"pane_id":"w1:p3","agent":"pi"}]));
        assert!(matches!(target(&operator), CloseTarget::Pane { .. }));
        panes(json!([{"pane_id":"w1:p3","agent":"pi"}]));
        // An agent never releases an owner's tasks, in its pane or from outside Herdr.
        let agent = crate::close::Caller {
            pane: Some("w1:p3".into()),
            ..crate::close::Caller::default()
        };
        assert!(matches!(target(&agent), CloseTarget::Pane { .. }));
        assert!(matches!(
            target(&operator).for_agent(),
            CloseTarget::Pane { .. }
        ));

        let closing = target(&operator).run(&origin, &operator, false).unwrap();
        assert_eq!(closing.released.unwrap().tasks, 1);
        assert_eq!(
            crate::owner_prune::state(&ledger, "w1:p1").unwrap(),
            Some((false, None))
        );
        // The sweep releases the stopped unit as its provider would.
        crate::owner_prune::pass(&origin, crate::ledger::now_ms()).unwrap();
        let attempt = admissions::get(&ledger, ID).unwrap().unwrap();
        let intent = attempt.unit.unwrap().reference_release.unwrap();
        assert!(matches!(
            intent.certificate.terminal_evidence,
            crate::unit_reply::HostEvidence::Stopped(_)
        ));
        // The prune waits for the host's acknowledgement.
        let (finished, detail) = crate::owner_prune::state(&ledger, "w1:p1")
            .unwrap()
            .unwrap();
        assert!(!finished);
        assert!(detail.unwrap().contains(ID));
        std::fs::remove_dir_all(&ledger.dir).ok();
    }

    /// The sweep closed only the resource of a stopped orphan, so its task stays unresolved
    /// and `refresh` never reads the host's terminal evidence. The owner's close ends the
    /// task: its prune reads that evidence, releases the task as the provider would, and
    /// settles it.
    #[test]
    fn a_closed_owners_prune_reads_the_evidence_of_a_resource_closed_task() {
        let shell = crate::shell::Fake::new();
        let policy = crate::config::Policy::default();
        let ledger = lead_request(false, true);
        let origin = fleet(&ledger, &shell, &policy);
        let launch = admissions::get(&ledger, ID)
            .unwrap()
            .unwrap()
            .launch
            .unwrap();
        let progress: crate::launch::Progress = serde_json::from_value(json!({
            "request":launch,"pane":"w1:p2","terminal":"term_child",
            "attempted":true,"confirmed":true,"result":{},"error":null
        }))
        .unwrap();
        crate::launch_store::put_progress(&ledger, ID, &progress).unwrap();
        crate::items::record(
            &ledger,
            crate::items::Item {
                id: ID.into(),
                kind: "agent".into(),
                host: "local".into(),
                pane: "w1:p2".into(),
                owner_pane: "w1:p1".into(),
                created_ms: 150,
                closed_ms: Some(180),
                resource_closed_ms: Some(180),
                ..crate::items::Item::default()
            },
        )
        .unwrap();
        // The worker's pane is gone from its host.
        shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);

        refresh(&origin, Scope::All).unwrap();
        let unresolved = admissions::get(&ledger, ID).unwrap().unwrap().unit.unwrap();
        let left = release_closed_owner(&origin, "w1:p1", 100, 200).unwrap();
        let unit = admissions::get(&ledger, ID).unwrap().unwrap().unit.unwrap();
        std::fs::remove_dir_all(&ledger.dir).ok();

        assert!(unresolved.stopped.is_none() && unresolved.reference_release.is_none());
        // The host proved the stop and acknowledged the release, so the task settles.
        assert_eq!(left, Vec::<String>::new());
        assert_eq!(unit.stopped.unwrap().event_id, format!("{ID}-stopped"));
        let release = unit.reference_release.unwrap();
        assert!(matches!(
            release.certificate.terminal_evidence,
            crate::unit_reply::HostEvidence::Stopped(_)
        ));
        assert!(release.acknowledgement.is_some());
        assert_eq!(unit.settlement_ack, Some(format!("{ID}-stopped")));
    }

    fn fleet<'a>(
        ledger: &'a Ledger,
        shell: &'a crate::shell::Fake,
        policy: &'a crate::config::Policy,
    ) -> Fleet<'a> {
        Fleet::cold(
            shell,
            ledger,
            policy,
            "/".into(),
            vec![crate::hosts::Host::local()],
        )
    }

    fn claimed(ledger: &Ledger, host: &str, session: &str, revision: u64) {
        crate::host_store::put_custodies(
            ledger,
            &serde_json::from_value::<Vec<crate::custody::Custody>>(
                json!([{"item":ID,"host":host,"owner_pane":"w1:p1","custodian_pane":"w2:p1",
                    "custodian_session":session,"revision":revision,
                    "claims":[{"id":format!("claim-{revision}"),"claimant_pane":"w2:p1",
                        "claimed_ms":1,"revision":revision}]}]),
            )
            .unwrap(),
        )
        .unwrap();
    }

    fn review(ledger: &Ledger, evidence: &str) -> crate::unit_transport::Review {
        let attempt = admissions::get(ledger, ID).unwrap().unwrap();
        let unit = attempt.unit.unwrap();
        let Some(crate::unit_transport::ReturnedResult::Returned { evidence: saved }) =
            unit.returned.map(|event| event.result)
        else {
            panic!("no returned result")
        };
        crate::unit_transport::Review {
            claim_id: "claim-1".into(),
            revision: 1,
            execution: unit.execution,
            result_id: saved.result_id,
            review_id: "review-1".into(),
            evidence: evidence.into(),
            reviewer: "w2:p1".into(),
        }
    }

    #[test]
    fn a_review_is_idempotent_conflicts_are_refused_and_it_survives_restart() {
        let (ledger, receipt) = admission(false);
        import_receipt(&ledger, ID, receipt).unwrap();
        claimed(&ledger, &crate::inbox::hostname(), "s2", 1);
        let (shell, policy) = (crate::shell::Fake::new(), crate::config::Policy::default());
        let fleet = fleet(&ledger, &shell, &policy);
        let before = admissions::get(&ledger, ID).unwrap().unwrap();
        let first = review(&ledger, "accepted");
        let record = |input| record_review_as(&fleet, "w2:p1", Some("s2"), input);
        assert_eq!(record(&first).unwrap()["applied"], true);
        assert_eq!(record(&first).unwrap()["applied"], false);
        let saved = admissions::value(&ledger, ID).unwrap();
        assert!(record(&review(&ledger, "different")).is_err());
        assert_eq!(admissions::value(&ledger, ID).unwrap(), saved);
        // A new read of the ledger, as after a restart, holds the receipt and nothing else.
        let after = Ledger::new(ledger.dir.clone());
        let attempt = admissions::get(&after, ID).unwrap().unwrap();
        let unit = attempt.unit.unwrap();
        assert_eq!(unit.reviews, vec![first]);
        let old = before.unit.unwrap();
        assert_eq!(unit.returned, old.returned);
        assert!(unit.settlement_ack.is_none() && unit.custody_acks.is_empty());
        std::fs::remove_dir_all(&ledger.dir).ok();
    }

    #[test]
    fn a_review_is_refused_without_a_returned_result_or_live_custody() {
        let (shell, policy) = (crate::shell::Fake::new(), crate::config::Policy::default());
        // A stopped outcome is not a returned result.
        let (ledger, receipt) = admission(true);
        let fleet_stopped = fleet(&ledger, &shell, &policy);
        claimed(&ledger, &crate::inbox::hostname(), "s2", 1);
        let (_, other) = admission(false);
        std::fs::remove_dir_all(&other.ack.execution.request_id).ok();
        let mut input = crate::unit_transport::Review {
            claim_id: "claim-1".into(),
            revision: 1,
            execution: receipt.ack.execution.clone(),
            result_id: "FINAL".into(),
            review_id: "review-1".into(),
            evidence: "x".into(),
            reviewer: "w2:p1".into(),
        };
        assert!(record_review_as(&fleet_stopped, "w2:p1", Some("s2"), &input).is_err());
        std::fs::remove_dir_all(&ledger.dir).ok();

        let (ledger, receipt) = admission(false);
        import_receipt(&ledger, ID, receipt).unwrap();
        let fleet = fleet(&ledger, &shell, &policy);
        input = review(&ledger, "x");
        let attempt = |pane: &str, session: Option<&str>, input: &crate::unit_transport::Review| {
            record_review_as(&fleet, pane, session, input).is_err()
        };
        // A foreign host, a session mismatch and an unreadable session are refused.
        claimed(&ledger, "elsewhere", "s2", 1);
        assert!(attempt("w2:p1", Some("s2"), &input));
        claimed(&ledger, &crate::inbox::hostname(), "s2", 1);
        assert!(attempt("w2:p1", Some("other"), &input));
        assert!(attempt("w2:p1", None, &input));
        // The previous custodian, a stale revision and a wrong result are refused.
        assert!(attempt("w1:p1", Some("s2"), &input));
        let mut stale = input.clone();
        stale.revision = 0;
        assert!(attempt("w2:p1", Some("s2"), &stale));
        let mut wrong = input.clone();
        wrong.result_id = "other".into();
        assert!(attempt("w2:p1", Some("s2"), &wrong));
        // Control: the live custodian is accepted.
        assert!(!attempt("w2:p1", Some("s2"), &input));
        std::fs::remove_dir_all(&ledger.dir).ok();
    }
}
