//! Request-scoped preparation ownership retirement, independent of execution evidence.

use crate::error::Result;
use crate::hosts::{Fleet, Host};
use crate::ledger::{Ledger, new_id, now_ms};
use crate::prepare::disposition::{self, Basis, Outcome, Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub host: String,
    pub user: String,
    pub pane: Option<String>,
    pub session: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Authority {
    Cleanup,
    Custody { record: crate::custody::Custody },
    Owner { item: Value },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audit {
    pub operation_id: String,
    pub request_id: String,
    pub host: Host,
    pub actor: Actor,
    pub authority: Authority,
    pub reason: String,
    pub recorded_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Intent {
    pub(crate) version: u32,
    pub(crate) request: Option<Value>,
    pub(crate) disposition: disposition::Request,
    pub(crate) acknowledgement: Option<disposition::Acknowledgement>,
    pub(crate) error: Option<String>,
    /// The host that holds the disposition, as this origin names it. An adopted audit names
    /// that host as its own operator did: `local` when the retirement ran on the host itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) host: Option<Host>,
}

/// The host that holds the intent's disposition. An intent saved before origins kept that
/// host names it only in its audit. Such an audit says `local` for a retirement that ran on
/// the host itself, and the request's admission still names the host that holds it.
fn holder(fleet: &Fleet, intent: &Intent) -> Result<Host> {
    if let Some(host) = &intent.host {
        return Ok(host.clone());
    }
    let captured = audit(intent)?;
    if captured.host.is_local()
        && let Some(admission) = crate::admissions::value(fleet.ledger, &captured.request_id)?
    {
        return select_host(fleet, Some(&admission), None);
    }
    Ok(captured.host.clone())
}

fn conflict(message: &str) -> crate::error::Error {
    crate::unit_transport::conflict(message)
}

fn audit(intent: &Intent) -> Result<&Audit> {
    let Policy::Prohibit {
        basis: Basis::Retired { audit, .. },
    } = &intent.disposition.policy
    else {
        return Err(conflict("not a retirement intent"));
    };
    if intent.version != 1
        || intent.disposition.version != disposition::VERSION
        || intent.disposition.outcome != Outcome::Unknown
        || audit.request_id != intent.disposition.binding.request_id
        || intent
            .disposition
            .binding
            .claim
            .as_ref()
            .is_some_and(|claim| claim.request_id != audit.request_id)
    {
        return Err(conflict("unsupported or mismatched retirement intent"));
    }
    crate::jobs::validate_id(&audit.request_id)?;
    crate::jobs::validate_id(&audit.operation_id)?;
    Ok(audit)
}

pub fn validate(audit: &Audit, request: &disposition::Request) -> Result<()> {
    crate::jobs::validate_id(&audit.operation_id)?;
    if request.outcome != Outcome::Unknown
        || audit.reason.trim().is_empty()
        || audit.actor.host.is_empty()
        || audit.actor.user.is_empty()
        || audit.request_id != request.binding.request_id
    {
        return Err(conflict("retirement audit correlation changed"));
    }
    Ok(())
}

fn actor(fleet: &Fleet) -> Actor {
    let pane = std::env::var("HERDR_PANE_ID").ok();
    let session = pane.as_ref().and_then(|pane| {
        crate::probe::agent_list(fleet.shell)
            .ok()?
            .into_iter()
            .find(|agent| &agent.pane == pane)?
            .agent_session
    });
    Actor {
        host: crate::inbox::hostname(),
        user: nix::unistd::geteuid().to_string(),
        pane,
        session,
    }
}

/// Called only under admission → custody. A pane without historical session provenance
/// is not proof: cleanup authority must be explicit in that case.
fn authority(
    ledger: &Ledger,
    id: &str,
    actor: &Actor,
    cleanup: bool,
    custody: Option<&crate::custody::Custody>,
) -> Result<Authority> {
    if cleanup {
        return Ok(Authority::Cleanup);
    }
    let pane = actor
        .pane
        .as_deref()
        .ok_or_else(|| conflict("retirement requires a live caller"))?;
    let session = actor
        .session
        .as_deref()
        .ok_or_else(|| conflict("missing caller session; use explicit CLI cleanup authority"))?;
    if let Some(record) = custody {
        if record.host != actor.host
            || record.custodian_session.as_deref() != Some(session)
            || !record.held_by(pane, Some(session))
        {
            return Err(conflict("retirement caller is not the current custodian"));
        }
        return Ok(Authority::Custody {
            record: record.clone(),
        });
    }
    let item = crate::items::list(ledger)?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| conflict("missing owner provenance; use explicit CLI cleanup authority"))?;
    // A job records its owner session for attribution, not retirement authority.
    if item.kind != "agent"
        || item.owner_pane != pane
        || item.owner_session.as_deref() != Some(session)
    {
        return Err(conflict("retirement caller is not the recorded owner"));
    }
    let admission = crate::admissions::get_as::<Value>(ledger, id)?
        .ok_or_else(|| conflict("missing origin host provenance"))?;
    if admission["request"]["owner_host"].as_str() != Some(actor.host.as_str()) {
        return Err(conflict("retirement owner host changed"));
    }
    Ok(Authority::Owner {
        item: serde_json::to_value(item)?,
    })
}

#[cfg(test)]
pub(crate) fn assert_session_does_not_authorize_job_retirement(
    ledger: &Ledger,
    job: &crate::items::Item,
) -> Result<()> {
    let actor = Actor {
        host: crate::inbox::hostname(),
        user: nix::unistd::geteuid().to_string(),
        pane: Some(job.owner_pane.clone()),
        session: job.owner_session.clone(),
    };
    let error = authority(ledger, &job.id, &actor, false, None).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("retirement caller is not the recorded owner"),
        "{error}"
    );
    assert_eq!(
        authority(ledger, &job.id, &actor, true, None)?,
        Authority::Cleanup
    );
    Ok(())
}

/// The origin intent, not a terminal ticket, fences every new caller dispatch.
/// This function never supplies execution or no-launch evidence.
pub fn prohibited(ledger: &Ledger, request: &crate::work::Request) -> Result<bool> {
    let Some(intent) = crate::preparation_store::retirements::get(ledger, &request.id)? else {
        return Ok(false);
    };
    let captured = audit(&intent)?;
    if captured.request_id != request.id
        || intent
            .request
            .as_ref()
            .is_some_and(|saved| serde_json::to_value(request).as_ref().ok() != Some(saved))
    {
        return Err(conflict("retirement originating request changed"));
    }
    Ok(true)
}

/// Whether the host acknowledged this request's retirement, which releases its
/// preparation ownership. A changed request is a conflict, never a release.
pub fn released(ledger: &Ledger, request: &crate::work::Request) -> Result<bool> {
    Ok(acknowledged(ledger, request)?.is_some())
}

/// The retirement disposition and the host's acknowledgement of it, once the host
/// acknowledged this request's retirement. A changed request is a conflict, never a release.
pub(crate) fn acknowledged(
    ledger: &Ledger,
    request: &crate::work::Request,
) -> Result<Option<(disposition::Request, disposition::Acknowledgement)>> {
    if !prohibited(ledger, request)? {
        return Ok(None);
    }
    let intent = crate::preparation_store::retirements::get(ledger, &request.id)?
        .ok_or_else(|| conflict("retirement record disappeared"))?;
    let Some(ack) = intent.acknowledgement else {
        return Ok(None);
    };
    crate::prepare::validate_ack(&intent.disposition, &ack)?;
    Ok(Some((intent.disposition, ack)))
}

/// The retirement that the request's host already holds, adopted when it has the same reason.
/// The disposition lives on that host, whatever its audit calls that host: a retirement run
/// on the host itself says `local`, and one run from another host uses that host's name
/// for it. The intent keeps the host it asked, for transport.
fn adopted(
    existing: disposition::Receipt,
    reason: &str,
    cleanup: bool,
) -> Result<disposition::Request> {
    let Policy::Prohibit {
        basis: Basis::Retired { audit, .. },
    } = &existing.request.policy
    else {
        return Err(conflict(
            "historical preparation already has a conflicting disposition",
        ));
    };
    if !cleanup {
        return Err(conflict(
            "historical preparation already has a conflicting disposition",
        ));
    }
    if audit.reason != reason {
        return Err(conflict("saved retirement reason changed"));
    }
    Ok(existing.request)
}

/// CLI alone may pass cleanup=true. MCP deliberately has no override argument.
pub fn retire(
    fleet: &Fleet,
    id: &str,
    selected: Option<&str>,
    reason: &str,
    cleanup: bool,
) -> Result<Value> {
    crate::jobs::validate_id(id)?;
    if reason.trim().is_empty() {
        return Err(conflict("retirement requires a nonempty reason"));
    }
    crate::admissions::lock(fleet.ledger, id, || {
        let mut intent = if let Some(saved) =
            crate::preparation_store::retirements::get(fleet.ledger, id)?
        {
            let captured = audit(&saved)?;
            let host = holder(fleet, &saved)?;
            if captured.request_id != id
                || captured.reason != reason
                || selected.is_some_and(|selected| {
                    crate::hosts::command_host(fleet, selected).ok().as_ref() != Some(&host)
                })
            {
                return Err(conflict(
                    "retirement expectation changed; replay the saved operation",
                ));
            }
            saved
        } else {
            let admission = crate::admissions::value(fleet.ledger, id)?;
            let expected_request = admission.as_ref().and_then(|a| a.get("request")).cloned();
            let host = select_host(fleet, admission.as_ref(), selected)?;
            let (actor, captured_authority) =
                crate::custody::locked(fleet.ledger, id, |custody| {
                    let actor = actor(fleet);
                    let authority = authority(fleet.ledger, id, &actor, cleanup, custody)?;
                    Ok((actor, authority))
                })?;
            // Custody is never held over host RPC. Compare the original authority again
            // when saving the intent; never replace it with newly observed custody.
            crate::work::launch_test_barrier("RETIREMENT_CAPTURED")?;
            let offered = offered(fleet, admission.as_ref(), &host)?;
            let historical = crate::prepare::lookup_historical(fleet, &host, id, offered)?;
            validate_origin(fleet, admission.as_ref(), &host, &historical.binding)?;
            let disposition = if let Some(existing) = historical.disposition {
                adopted(existing, reason, cleanup)?
            } else {
                disposition::Request {
                    version: disposition::VERSION,
                    binding: historical.binding,
                    policy: Policy::Prohibit {
                        basis: Basis::Retired {
                            audit: Box::new(Audit {
                                operation_id: new_id(),
                                request_id: id.into(),
                                host: host.clone(),
                                actor: actor.clone(),
                                authority: captured_authority.clone(),
                                reason: reason.into(),
                                recorded_ms: now_ms(),
                            }),
                            provenance: historical.provenance,
                        },
                    },
                    outcome: Outcome::Unknown,
                }
            };
            let saved = Intent {
                version: 1,
                request: expected_request,
                disposition,
                acknowledgement: None,
                error: None,
                host: Some(host),
            };
            crate::custody::locked(fleet.ledger, id, |custody| {
                if self::actor(fleet) != actor
                    || authority(fleet.ledger, id, &actor, cleanup, custody)? != captured_authority
                {
                    return Err(conflict("retirement custody changed during capture"));
                }
                crate::preparation_store::retirements::put(fleet.ledger, id, &saved)
            })?;
            crate::unit_request::crash_point("retirement-intent-saved");
            saved
        };
        crate::work::launch_test_barrier("RETIREMENT_BEFORE_DISPOSE")?;
        finish(fleet, &mut intent)?;
        result(&intent, &holder(fleet, &intent)?)
    })
}

fn select_host(fleet: &Fleet, admission: Option<&Value>, selected: Option<&str>) -> Result<Host> {
    let attempt = admission
        .cloned()
        .map(serde_json::from_value::<crate::work::Attempt>)
        .transpose()?;
    let mut recorded = attempt.as_ref().and_then(|a| a.host.clone());
    if let Some(attempt) = &attempt
        && let Some(progress) = &attempt.placement
    {
        let request = serde_json::from_value(attempt.request.clone())?;
        if let Some(placement) = progress.expectation(&request)? {
            if recorded
                .as_ref()
                .is_some_and(|host| *host != placement.envelope.host)
            {
                return Err(conflict("placement retirement host changed"));
            }
            recorded = Some(placement.envelope.host);
        }
    }
    let host = if let Some(selected) = selected {
        crate::hosts::command_host(fleet, selected)?
    } else {
        recorded.clone().unwrap_or_else(Host::local)
    };
    if recorded.as_ref().is_some_and(|recorded| recorded != &host)
        || crate::hosts::command_host(fleet, &host.id)? != host
    {
        return Err(conflict("retirement selected host changed"));
    }
    Ok(host)
}

/// The preparation that the origin sent the host, or would send it. A request that failed
/// before its preparation, for example at reservation, has only its admission.
fn offered(
    fleet: &Fleet,
    admission: Option<&Value>,
    host: &Host,
) -> Result<Option<crate::prepare::Envelope>> {
    let Some(admission) = admission else {
        return Ok(None);
    };
    let attempt: crate::work::Attempt = serde_json::from_value(admission.clone())?;
    let request: crate::work::Request = serde_json::from_value(attempt.request)?;
    if let Some(saved) = crate::preparation_store::expectations::get(fleet.ledger, &request.id)? {
        return Ok(Some(saved.preparation));
    }
    let (Some(branch), Some(repo)) = (&request.branch, &request.repository) else {
        return Ok(None);
    };
    crate::prepare::envelope(
        fleet,
        host,
        repo,
        branch,
        request.base.as_deref(),
        &request.id,
    )
    .map(Some)
}

fn validate_origin(
    fleet: &Fleet,
    admission: Option<&Value>,
    host: &Host,
    binding: &disposition::Binding,
) -> Result<()> {
    let Some(admission) = admission else {
        return Ok(());
    };
    let attempt: crate::work::Attempt = serde_json::from_value(admission.clone())?;
    let request: crate::work::Request = serde_json::from_value(attempt.request)?;
    if request.id != binding.request_id
        || request.branch.as_ref() != Some(&binding.request.1)
        || request.base != binding.request.2
        || request.repository.as_ref().is_some_and(|repo| {
            host.is_local()
                && !crate::worktree::same(&repo.path, &binding.request.0.to_string_lossy())
        })
        || attempt
            .launch
            .as_ref()
            .and_then(|launch| launch.preparation.as_deref())
            .is_some_and(|saved| saved != binding)
    {
        return Err(conflict(
            "retirement historical preparation does not match its origin",
        ));
    }
    if let Some(query) = crate::preparation_store::expectations::get(fleet.ledger, &request.id)?
        && (serde_json::to_value(query.request)? != serde_json::to_value(request)?
            || query.host != *host
            || query.binding.as_ref().is_some_and(|saved| saved != binding))
    {
        return Err(conflict("retirement preparation expectation changed"));
    }
    Ok(())
}

fn finish(fleet: &Fleet, intent: &mut Intent) -> Result<()> {
    let captured = audit(intent)?.clone();
    let current = crate::admissions::value(fleet.ledger, &captured.request_id)?
        .and_then(|a| a.get("request").cloned());
    if let Some(ack) = &intent.acknowledgement {
        // The host released the preparation, so nothing is sent again. The retirement fences
        // the request for good, but its admission expires with other job records.
        if current.is_some() && current != intent.request {
            return Err(conflict("retirement originating request changed"));
        }
        return crate::prepare::validate_ack(&intent.disposition, ack);
    }
    if current != intent.request {
        return Err(conflict("retirement originating request changed"));
    }
    let host = holder(fleet, intent)?;
    if host != crate::hosts::command_host(fleet, &host.id)? {
        return Err(conflict("retirement transport host changed"));
    }
    match crate::prepare::dispose(fleet, &host, &intent.disposition) {
        Ok(ack) => {
            intent.acknowledgement = Some(ack);
            intent.error = None;
        }
        Err(error) => {
            intent.error = Some(error.to_string());
        }
    }
    crate::preparation_store::retirements::put(fleet.ledger, &captured.request_id, intent)?;
    crate::unit_request::crash_point("retirement-acknowledgement-saved");
    Ok(())
}

fn result(intent: &Intent, host: &Host) -> Result<Value> {
    let captured = audit(intent)?;
    let released = intent.acknowledgement.is_some();
    Ok(json!({
        "resource":"preparation", "status":if released { "retired" } else { "pending" },
        "outcome":"unknown", "future_dispatch":"prohibited",
        "ownership":if released { "released" } else { "pending" }, "task":"unresolved",
        "request_id":captured.request_id, "host":host,
        "receipt_id":captured.operation_id, "audit":captured, "error":intent.error,
    }))
}

/// Service replay uses only saved authority and exact envelopes. One damaged operation
/// never blocks unrelated requests; its durable fence and visible error remain.
pub fn recover(fleet: &Fleet) -> Result<()> {
    for id in crate::preparation_store::retirements::ids(fleet.ledger)? {
        if let Err(error) = replay(fleet, &id) {
            eprintln!("preparation retirement {id} remains pending: {error}");
        }
    }
    Ok(())
}

/// Replay one saved retirement.
pub(crate) fn replay(fleet: &Fleet, id: &str) -> Result<()> {
    crate::admissions::lock(fleet.ledger, id, || {
        let Some(mut saved) = crate::preparation_store::retirements::get(fleet.ledger, id)? else {
            return Ok(());
        };
        if audit(&saved)?.request_id != id {
            return Err(conflict("retirement record identity changed"));
        }
        finish(fleet, &mut saved)
    })
}
