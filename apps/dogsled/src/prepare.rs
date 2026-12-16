//! Prepare work in the repository checkout, never in the caller's worktree.

pub mod disposition;

use crate::diagnostic::{Cause, Context, Diagnostic, Occupancy, Operation};
use crate::error::{Error, Result};
use crate::hosts::{Fleet, Host};
use crate::repository::Values;
use crate::shell::Shell;
use crate::worktree::{self, AGENT_LOCK};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prepared {
    /// Host-captured authority. Receipt snapshots omit this to avoid recursive authority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<Box<disposition::Binding>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Pending {
    #[serde(flatten)]
    pub(crate) tree: crate::cleanup::Tree,
    pub(crate) request_id: String,
}

/// Refuse changed or missing authority before ingress can publish validity or dispatch.
/// Capture once under the preparation gate. Callers retain it for their decision.
pub struct LaunchAuthority {
    pub binding: Option<Box<disposition::Binding>>,
    pub historical: bool,
    pub legacy_final: bool,
}

pub fn validate_launch_binding(
    ledger: &crate::ledger::Ledger,
    launch: &crate::work::Launch,
) -> Result<LaunchAuthority> {
    if launch.preparation.is_some() || launch.preparation_protocol.is_some() {
        require_protocol(launch.preparation_protocol)?;
    }
    let receipt = crate::preparation_store::receipts::get(ledger, &launch.id)?;
    if receipt
        .as_ref()
        .is_some_and(|r| r.version.is_some() && r.binding.is_none())
    {
        return Err(worktree::refuse(
            "preparation receipt is missing its binding; claim remains held",
        )
        .because(Cause::PreparationBindingMissing));
    }
    let historical = receipt
        .as_ref()
        .is_some_and(|r| r.version.is_none() && r.binding.is_none());
    if let Some(receipt) = &receipt {
        if !historical {
            require_protocol(receipt.version)?;
        }
        if let Some(binding) = &receipt.binding
            && (binding.request != receipt.request
                || binding.prepared != receipt.prepared
                || receipt.prepared.is_none()
                || receipt.failure.is_some())
        {
            return Err(worktree::refuse(
                "preparation binding no longer matches its immutable outcome",
            )
            .because(Cause::PreparationBindingMismatch));
        }
    }
    let expected = receipt.as_ref().and_then(|r| r.binding.as_ref());
    let legacy_final = if launch.preparation.as_deref() == expected {
        false
    } else if let Some(binding) = expected {
        legacy_bound_final(ledger, launch, binding)?
    } else {
        false
    };
    if launch.preparation.as_deref() != expected && !legacy_final {
        return Err(
            worktree::refuse("preparation binding changed; ownership remains unresolved")
                .because(Cause::PreparationBindingMismatch),
        );
    }
    Ok(LaunchAuthority {
        binding: expected.cloned().map(Box::new),
        historical,
        legacy_final,
    })
}

/// C3a saved no launch protocol/binding fields. Correlate its final native receipt
/// format and any transfer proof without changing either or granting fresh dispatch.
fn legacy_bound_final(
    ledger: &crate::ledger::Ledger,
    launch: &crate::work::Launch,
    binding: &disposition::Binding,
) -> Result<bool> {
    let Some(claim) = &binding.claim else {
        return Ok(false);
    };
    if launch.preparation.is_some()
        || launch.preparation_protocol.is_some()
        || binding.request_id != launch.id
        || claim.request_id != launch.id
        || claim.tree.identity.is_none()
        || !worktree::same(&launch.cwd, &claim.tree.path)
    {
        return Ok(false);
    }
    let Some(result) = crate::launch_store::receipt(ledger, &launch.id)? else {
        return Ok(false);
    };
    if result["host"].as_str() != Some(&launch.host) {
        return Ok(false);
    }
    let checkout = result
        .get("checkout")
        .cloned()
        .map(serde_json::from_value::<crate::cleanup::Tree>)
        .transpose()?;
    if checkout
        .as_ref()
        .is_none_or(|tree| claim.tree.drift(tree) == crate::cleanup::Drift::Identity)
    {
        return Ok(false);
    }
    if let Some(receipt) = crate::preparation_store::dispositions::get(ledger, &launch.id)? {
        let disposition::Policy::Transfer {
            launch: saved,
            pane,
            job,
        } = &receipt.request.policy
        else {
            return Ok(false);
        };
        if receipt.request.version != disposition::VERSION
            || receipt.request.binding != *binding
            || receipt.request.outcome != disposition::Outcome::PossiblyExecuted
            || **saved != *launch
            || result["pane"].as_str() != Some(pane)
            || !matching_transfer_owner(launch, pane, job.as_deref(), binding)
        {
            return Ok(false);
        }
    }
    let Some(prepared) = binding.prepared.as_ref() else {
        return Ok(false);
    };
    match &launch.action {
        crate::work::Action::Agent { .. } => {
            let saved = crate::launch_store::progress_value(ledger, &launch.id)?;
            if saved.as_ref().is_none_or(|saved| {
                saved["request"].get("preparation_protocol").is_some()
                    || saved["request"].get("preparation").is_some()
            }) {
                return Ok(false);
            }
            Ok(launch.pane == prepared.pane_id
                && launch.terminal == prepared.terminal_id
                && crate::launch::replay(ledger, launch)?.as_ref() == Some(&result))
        }
        crate::work::Action::Job {
            cmd,
            timeout_ms,
            idle_timeout_ms,
            ..
        } => {
            if result["request"].get("preparation_protocol").is_some() {
                return Ok(false);
            }
            crate::work::correlate(ledger, launch, cmd, *timeout_ms, *idle_timeout_ms, &result)?;
            Ok(true)
        }
        crate::work::Action::Place => Ok(false),
    }
}

/// Retry only this exact transaction. Transport failure never supplies execution evidence.
pub fn dispose(
    fleet: &Fleet,
    host: &Host,
    request: &disposition::Request,
) -> Result<disposition::Acknowledgement> {
    let ack = if host.is_local() {
        disposition::dispose(fleet.ledger, fleet.shell, request)?
    } else {
        fleet.remote_setup(
            host,
            &[
                "prepared".into(),
                "--preparation-protocol".into(),
                disposition::VERSION.to_string(),
                "--input".into(),
                serde_json::to_string(request)?,
            ],
        )?
    };
    validate_ack(request, &ack)?;
    Ok(ack)
}

pub fn validate_ack(
    request: &disposition::Request,
    ack: &disposition::Acknowledgement,
) -> Result<()> {
    if request.version != disposition::VERSION
        || ack.version != request.version
        || ack.binding != request.binding
        || ack.policy != request.policy
        || ack.outcome != request.outcome
        || !ack.released
    {
        return Err(worktree::refuse(
            "unproven preparation disposition acknowledgement; ownership remains unresolved",
        )
        .because(Cause::PreparationBindingMismatch));
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct LaunchResponse {
    result: serde_json::Value,
    disposition: disposition::Request,
}

/// The wire carries host-produced disposition proof separately from the immutable result.
/// Neither a transport envelope nor its acknowledgement rewrites the launch receipt.
pub fn launch_response(
    ledger: &crate::ledger::Ledger,
    launch: &crate::work::Launch,
    result: serde_json::Value,
) -> Result<serde_json::Value> {
    if launch.preparation.is_none() {
        return Ok(result);
    }
    let receipt =
        crate::preparation_store::dispositions::get(ledger, &launch.id)?.ok_or_else(|| {
            worktree::refuse("launch has no disposition proof; execution remains unresolved")
                .because(Cause::PreparationBindingMissing)
        })?;
    if receipt.progress != disposition::Progress::Released {
        return Err(
            worktree::refuse("launch disposition remains held").because(Cause::PreparationHeld)
        );
    }
    validate_transfer(launch, &result, &receipt.request)?;
    Ok(serde_json::to_value(LaunchResponse {
        result,
        disposition: receipt.request,
    })?)
}

fn validate_transfer(
    launch: &crate::work::Launch,
    result: &serde_json::Value,
    request: &disposition::Request,
) -> Result<()> {
    if request.version != disposition::VERSION
        || launch.preparation.as_deref() != Some(&request.binding)
        || request.outcome != disposition::Outcome::PossiblyExecuted
    {
        return Err(worktree::refuse(
            "launch disposition binding changed; execution remains unresolved",
        )
        .because(Cause::PreparationBindingMismatch));
    }
    match &request.policy {
        disposition::Policy::Transfer {
            launch: saved,
            pane,
            job,
        } if **saved == *launch
            && result["pane"].as_str() == Some(pane)
            && matching_transfer_owner(launch, pane, job.as_deref(), &request.binding) =>
        {
            Ok(())
        }
        _ => Err(worktree::refuse(
            "launch disposition owner changed; execution remains unresolved",
        )
        .because(Cause::PreparationBindingMismatch)),
    }
}

/// Dynamic host evidence may vary, but the transferred owner must name this launch.
fn matching_transfer_owner(
    launch: &crate::work::Launch,
    pane: &str,
    job: Option<&crate::jobs::Job>,
    binding: &disposition::Binding,
) -> bool {
    match (&launch.action, job) {
        (crate::work::Action::Agent { .. }, None) => true,
        (
            crate::work::Action::Job {
                cmd,
                timeout_ms,
                idle_timeout_ms,
                validity,
            },
            Some(job),
        ) => {
            job.id == launch.id
                && job.cwd == launch.cwd
                && job.host == launch.host
                && job.owner == launch.owner
                && job.pane == pane
                && job.cmd == *cmd
                && job.timeout_ms == *timeout_ms
                && job.idle_timeout_ms == *idle_timeout_ms
                && job.validity == *validity
                && job.startup.as_ref().is_some_and(|startup| {
                    startup.version == 1
                        && startup.preparation.as_ref() == Some(binding)
                        && matches!(&startup.scope, crate::jobs::ExecutionScope::Git { checkout }
                        if binding.claim.as_ref().is_some_and(|claim| claim.tree.drift(checkout) != crate::cleanup::Drift::Identity))
                })
        }
        _ => false,
    }
}

pub fn accept_launch(
    fleet: &Fleet,
    host: &Host,
    launch: &crate::work::Launch,
    response: serde_json::Value,
) -> Result<serde_json::Value> {
    let response: LaunchResponse = serde_json::from_value(response)?;
    validate_transfer(launch, &response.result, &response.disposition)?;
    dispose(fleet, host, &response.disposition)?;
    Ok(response.result)
}

pub fn main_checkout(shell: &dyn Shell, repo: &str) -> Result<PathBuf> {
    let out = shell.run_ok(
        "git",
        &[
            "-C".into(),
            repo.into(),
            "rev-parse".into(),
            "--path-format=absolute".into(),
            "--git-common-dir".into(),
        ],
    )?;
    let path = Path::new(out.stdout.trim());
    if path.as_os_str().is_empty() {
        return Err(
            Error::Invalid("git returned no checkout".into()).because(Cause::CheckoutUnavailable)
        );
    }
    Ok(if path.file_name().is_some_and(|name| name == ".git") {
        path.parent()
            .ok_or_else(|| {
                Error::Invalid("git returned no checkout parent".into())
                    .because(Cause::CheckoutUnavailable)
            })?
            .to_path_buf()
    } else {
        path.to_path_buf()
    })
}

pub fn run(
    fleet: &Fleet,
    host: &Host,
    repo: &crate::checkout::Repository,
    branch: &str,
    base: Option<&str>,
    request_id: &str,
) -> Result<Prepared> {
    let envelope = envelope(fleet, host, repo, branch, base, request_id)?;
    deliver(fleet, host, &envelope)
}

/// Validity-aware preparation transport; disposition and release keep their own version.
pub const ENVELOPE_VERSION: u32 = 2;

#[derive(Clone, Copy)]
struct Delivery<'a> {
    validity: Option<crate::jobs::Validity>,
    placement: Option<(&'a crate::node::PlacementReplay, &'a str)>,
}

/// The exact preparation transport is captured before delivery and never rediscovered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validity: Option<crate::jobs::Validity>,
    pub request_id: String,
    pub repo: String,
    pub branch: String,
    pub base: Option<String>,
}

/// A local envelope names the main checkout. A remote one names the path the request froze
/// for peers, `Repository::relative`, so every record of one request agrees on it.
pub fn envelope(
    fleet: &Fleet,
    host: &Host,
    repo: &crate::checkout::Repository,
    branch: &str,
    base: Option<&str>,
    request_id: &str,
) -> Result<Envelope> {
    crate::jobs::validate_id(request_id)?;
    if host.is_local() {
        let checkout = main_checkout(fleet.shell, &repo.path)?;
        return Ok(Envelope {
            version: ENVELOPE_VERSION,
            validity: crate::jobs::request_validity(fleet.ledger, request_id)?,
            request_id: request_id.into(),
            repo: checkout.display().to_string(),
            branch: branch.into(),
            base: base.map(str::to_owned),
        });
    }
    Ok(Envelope {
        version: ENVELOPE_VERSION,
        validity: crate::jobs::request_validity(fleet.ledger, request_id)?,
        request_id: request_id.into(),
        repo: repo.relative.clone(),
        branch: branch.into(),
        base: base.map(str::to_owned),
    })
}

pub fn deliver(fleet: &Fleet, host: &Host, envelope: &Envelope) -> Result<Prepared> {
    deliver_with(fleet, host, envelope, None)
}

pub fn deliver_placement(
    fleet: &Fleet,
    host: &Host,
    envelope: &Envelope,
    placement: &crate::node::PlacementReplay,
) -> Result<Prepared> {
    if placement.envelope.host != *host {
        return Err(crate::unit_transport::conflict(
            "preparation delivery host changed",
        ));
    }
    deliver_with(fleet, host, envelope, Some(placement))
}

fn deliver_with(
    fleet: &Fleet,
    host: &Host,
    envelope: &Envelope,
    placement: Option<&crate::node::PlacementReplay>,
) -> Result<Prepared> {
    if envelope.version != ENVELOPE_VERSION {
        return Err(
            worktree::refuse("unsupported preparation validity envelope")
                .because(Cause::ProtocolUnsupported),
        );
    }
    crate::jobs::validate_id(&envelope.request_id)?;
    if envelope
        .validity
        .is_some_and(|validity| validity.version != crate::jobs::Validity::VERSION)
    {
        return Err(worktree::refuse("unsupported preparation validity stamp")
            .because(Cause::ProtocolUnsupported));
    }
    if host.is_local() {
        if placement.is_none() {
            return local(
                fleet.shell,
                fleet.ledger,
                &envelope.repo,
                &envelope.branch,
                envelope.base.as_deref(),
                Some(&envelope.request_id),
                envelope.validity,
            );
        }
        return local_with(
            fleet.shell,
            fleet.ledger,
            &envelope.repo,
            &envelope.branch,
            envelope.base.as_deref(),
            Some(&envelope.request_id),
            Delivery {
                validity: envelope.validity,
                placement: placement.map(|p| (p, envelope.repo.as_str())),
            },
        );
    }
    let mut args = vec![
        "prepare".into(),
        "--preparation-envelope-version".into(),
        ENVELOPE_VERSION.to_string(),
        "--request-created-ms".into(),
        envelope
            .validity
            .ok_or_else(|| {
                worktree::refuse("request validity is unprovable")
                    .because(Cause::ValidityUnprovable)
            })?
            .created_ms
            .to_string(),
        "--preparation-protocol".into(),
        disposition::VERSION.to_string(),
        "--repo".into(),
        envelope.repo.clone(),
        "--branch".into(),
        envelope.branch.clone(),
        "--request-id".into(),
        envelope.request_id.clone(),
    ];
    if let Some(base) = &envelope.base {
        args.extend(["--base".into(), base.clone()]);
    }
    if let Some(placement) = placement {
        args.extend([
            "--placement-replay".into(),
            serde_json::to_string(placement)?,
        ]);
    }
    let prepared: Prepared = fleet.remote_setup(host, &args)?;
    validate_prepared(&prepared, &envelope.request_id)?;
    let binding = prepared.binding.as_deref().ok_or_else(|| {
        worktree::refuse("preparation binding disappeared")
            .because(Cause::PreparationBindingMissing)
    })?;
    if binding.request.1 != envelope.branch || binding.request.2 != envelope.base {
        return Err(worktree::refuse(
            "peer returned a different preparation request; ownership remains unresolved",
        )
        .because(Cause::PreparationBindingMismatch));
    }
    Ok(prepared)
}

/// Read-only lookup authority includes the acknowledged host grant and exact transport.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookupRequest {
    pub version: u32,
    pub placement: crate::node::PlacementReplay,
    pub preparation: Envelope,
    pub binding: Option<disposition::Binding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LookupState {
    Absent,
    ReceiptOnly {
        outcome: LookupOutcome,
    },
    Disposition {
        outcome: LookupOutcome,
        receipt: Box<disposition::Receipt>,
    },
    UnsupportedVersion,
    Mismatch,
    Unresolved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum LookupOutcome {
    Incomplete,
    Prepared {
        prepared: Prepared,
    },
    Failed {
        failure: crate::error::RetainedFailure,
        binding: Option<Box<disposition::Binding>>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookupReply {
    pub version: u32,
    pub query: LookupRequest,
    pub result: LookupState,
}

pub fn lookup(fleet: &Fleet, query: &LookupRequest) -> Result<LookupState> {
    let host = &query.placement.envelope.host;
    if crate::hosts::command_host(fleet, &host.id)? != *host {
        return Err(crate::unit_transport::conflict(
            "preparation lookup host changed",
        ));
    }
    let reply: LookupReply = if host.is_local() {
        lookup_on_host(fleet.ledger, &fleet.home, query)
    } else {
        fleet.remote(
            host,
            &[
                "preparation-lookup".into(),
                "--preparation-protocol".into(),
                disposition::VERSION.to_string(),
                "--input".into(),
                serde_json::to_string(query)?,
            ],
        )?
    };
    require_protocol(Some(reply.version))?;
    if serde_json::to_value(&reply.query)? != serde_json::to_value(query)? {
        return Err(crate::unit_transport::conflict(
            "preparation lookup correlation changed",
        ));
    }
    Ok(reply.result)
}

/// Only immutable record reads. No locks, path discovery, writes, repair, or release.
pub fn lookup_on_host(
    ledger: &crate::ledger::Ledger,
    home: &str,
    query: &LookupRequest,
) -> LookupReply {
    let id = &query.preparation.request_id;
    let result = if crate::jobs::validate_id(id).is_err() {
        LookupState::Mismatch
    } else if query.version != disposition::VERSION || query.preparation.version != ENVELOPE_VERSION
    {
        LookupState::UnsupportedVersion
    } else if query.placement.validate(id).is_err() {
        LookupState::Mismatch
    } else {
        lookup_guarded(ledger, home, query).unwrap_or(LookupState::Unresolved)
    };
    LookupReply {
        version: disposition::VERSION,
        query: query.clone(),
        result,
    }
}

fn lookup_guarded(
    ledger: &crate::ledger::Ledger,
    home: &str,
    query: &LookupRequest,
) -> Result<LookupState> {
    // Reserve created this gate. Opening read-only cannot create or repair it.
    let gate = std::fs::File::open(
        ledger
            .child("preparation-receipts")
            .dir
            .join(format!("{}.lock", query.preparation.request_id)),
    )?;
    if gate.try_lock().is_err() {
        return Ok(LookupState::Unresolved);
    }
    lookup_records(ledger, home, query)
}

fn validate_placement_delivery(
    ledger: &crate::ledger::Ledger,
    id: &str,
    request: &(PathBuf, String, Option<String>),
    delivery: (&crate::node::PlacementReplay, &str),
) -> Result<()> {
    let (placement, repo) = delivery;
    let envelope = Envelope {
        version: ENVELOPE_VERSION,
        validity: crate::jobs::request_validity(ledger, id)?,
        request_id: id.into(),
        repo: repo.into(),
        branch: request.1.clone(),
        base: request.2.clone(),
    };
    placement.validate(&envelope.request_id)?;
    let request: crate::work::Request = serde_json::from_value(placement.envelope.request.clone())?;
    let grant = crate::preparation_store::grants::get(ledger, &envelope.request_id)?;
    let query = LookupRequest {
        version: disposition::VERSION,
        placement: placement.clone(),
        preparation: envelope.clone(),
        binding: None,
    };
    if !matching_lookup(&query, &request, grant.as_ref()) {
        return Err(crate::unit_transport::conflict(
            "preparation delivery grant changed; no new capacity",
        ));
    }
    Ok(())
}

fn matching_lookup(
    query: &LookupRequest,
    request: &crate::work::Request,
    grant: Option<&crate::node::PlacementGrant>,
) -> bool {
    query.placement.expected_grant.is_some()
        && grant == query.placement.expected_grant.as_ref()
        && request.branch.as_deref() == Some(query.preparation.branch.as_str())
        && request.base == query.preparation.base
        && request.repository.as_ref().is_some_and(|repo| {
            if query.placement.envelope.host.is_local() {
                worktree::same(&repo.path, &query.preparation.repo)
            } else {
                repo.relative == query.preparation.repo
            }
        })
}

fn lookup_outcome(receipt: &PreparationReceipt, id: &str) -> Result<LookupOutcome> {
    let outcome = match (receipt.prepared.clone(), receipt.failure.clone()) {
        (Some(mut prepared), None) => {
            prepared.binding = receipt.binding.clone().map(Box::new);
            validate_prepared(&prepared, id)?;
            LookupOutcome::Prepared { prepared }
        }
        (None, Some(failure)) if failure.request_id.as_deref() == Some(id) => {
            LookupOutcome::Failed {
                failure,
                binding: receipt.binding.clone().map(Box::new),
            }
        }
        (None, None) => LookupOutcome::Incomplete,
        _ => {
            return Err(crate::unit_transport::conflict(
                "unresolved preparation outcome",
            ));
        }
    };
    Ok(outcome)
}

/// Non-placement preparation identity, captured before transport, never reconstructed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparationLookup {
    pub version: u32,
    pub request: crate::work::Request,
    pub host: Host,
    pub preparation: Envelope,
    pub binding: Option<disposition::Binding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreparationLookupReply {
    pub version: u32,
    pub query: PreparationLookup,
    pub result: LookupState,
}

/// Untagged only to retain the existing placement wire envelope unchanged.
/// A non-placement query cannot deserialize as the older required-grant envelope.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum LookupQuery {
    Historical(HistoricalQuery),
    Placement(LookupRequest),
    Preparation(PreparationLookup),
}

/// A read-only retirement capture never prepares or allocates a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoricalQuery {
    pub version: u32,
    pub retirement: String,
    pub host: Host,
    /// The preparation that the origin sent or would send. A host with no record of the
    /// request binds the retirement to it. Older hosts refuse a query with this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparation: Option<Envelope>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoricalReply {
    pub version: u32,
    pub query: HistoricalQuery,
    pub historical: disposition::Historical,
}

pub fn historical_on_host(
    ledger: &crate::ledger::Ledger,
    shell: &dyn Shell,
    home: &str,
    query: &HistoricalQuery,
) -> Result<HistoricalReply> {
    require_protocol(Some(query.version))?;
    // Resolved like `on_host` resolves a preparation, and only when the host has no record.
    let offered = || {
        query
            .preparation
            .as_ref()
            .map(|envelope| {
                if envelope.version != ENVELOPE_VERSION || envelope.request_id != query.retirement {
                    return Err(crate::unit_transport::conflict(
                        "retirement preparation changed",
                    ));
                }
                let repo = Path::new(home).join(&envelope.repo);
                Ok((
                    main_checkout(shell, &repo.display().to_string())?,
                    envelope.branch.clone(),
                    envelope.base.clone(),
                ))
            })
            .transpose()
    };
    Ok(HistoricalReply {
        version: disposition::VERSION,
        query: query.clone(),
        historical: disposition::historical(ledger, &query.retirement, offered)?,
    })
}

pub fn lookup_historical(
    fleet: &Fleet,
    host: &Host,
    id: &str,
    preparation: Option<Envelope>,
) -> Result<disposition::Historical> {
    if crate::hosts::command_host(fleet, &host.id)? != *host {
        return Err(worktree::refuse("retirement host changed"));
    }
    let query = HistoricalQuery {
        version: disposition::VERSION,
        retirement: id.into(),
        host: host.clone(),
        preparation,
    };
    let reply: HistoricalReply = if host.is_local() {
        historical_on_host(fleet.ledger, fleet.shell, &fleet.home, &query)?
    } else {
        fleet.remote_setup(
            host,
            &[
                "preparation-lookup".into(),
                "--preparation-protocol".into(),
                disposition::VERSION.to_string(),
                "--input".into(),
                serde_json::to_string(&query)?,
            ],
        )?
    };
    require_protocol(Some(reply.version))?;
    if reply.query != query
        || reply.historical.binding.request_id != id
        || reply
            .historical
            .binding
            .claim
            .as_ref()
            .is_some_and(|claim| claim.request_id != id)
    {
        return Err(worktree::refuse("retirement lookup correlation changed"));
    }
    Ok(reply.historical)
}

pub fn lookup_preparation(fleet: &Fleet, query: &PreparationLookup) -> Result<LookupState> {
    if crate::hosts::command_host(fleet, &query.host.id)? != query.host {
        return Err(crate::unit_transport::conflict(
            "preparation lookup host changed",
        ));
    }
    let reply: PreparationLookupReply = if query.host.is_local() {
        lookup_preparation_on_host(fleet.ledger, &fleet.home, query)
    } else {
        fleet.remote(
            &query.host,
            &[
                "preparation-lookup".into(),
                "--preparation-protocol".into(),
                disposition::VERSION.to_string(),
                "--input".into(),
                serde_json::to_string(query)?,
            ],
        )?
    };
    require_protocol(Some(reply.version))?;
    if serde_json::to_value(&reply.query)? != serde_json::to_value(query)? {
        return Err(crate::unit_transport::conflict(
            "preparation lookup correlation changed",
        ));
    }
    Ok(reply.result)
}

pub fn lookup_preparation_on_host(
    ledger: &crate::ledger::Ledger,
    home: &str,
    query: &PreparationLookup,
) -> PreparationLookupReply {
    let id = &query.preparation.request_id;
    let result =
        if query.version != disposition::VERSION || query.preparation.version != ENVELOPE_VERSION {
            LookupState::UnsupportedVersion
        } else if crate::jobs::validate_id(id).is_err()
            || query.request.id != *id
            || !matches!(
                query.request.action,
                crate::work::Action::Agent { .. } | crate::work::Action::Job { .. }
            )
            || query.request.branch.as_ref() != Some(&query.preparation.branch)
            || query.request.base != query.preparation.base
            || query.request.repository.as_ref().is_none_or(|repo| {
                if query.host.is_local() {
                    !worktree::same(&repo.path, &query.preparation.repo)
                } else {
                    repo.relative != query.preparation.repo
                }
            })
        {
            LookupState::Mismatch
        } else {
            (|| {
                let gate = std::fs::File::open(
                    ledger
                        .child("preparation-receipts")
                        .dir
                        .join(format!("{id}.lock")),
                )?;
                if gate.try_lock().is_err() {
                    return Ok(LookupState::Unresolved);
                }
                lookup_receipt(ledger, home, &query.preparation, query.binding.as_ref())
            })()
            .unwrap_or(LookupState::Unresolved)
        };
    PreparationLookupReply {
        version: disposition::VERSION,
        query: query.clone(),
        result,
    }
}

fn lookup_records(
    ledger: &crate::ledger::Ledger,
    home: &str,
    query: &LookupRequest,
) -> Result<LookupState> {
    let id = &query.preparation.request_id;
    let request: crate::work::Request =
        serde_json::from_value(query.placement.envelope.request.clone())?;
    let grant = crate::preparation_store::grants::get(ledger, id)?;
    if !matching_lookup(query, &request, grant.as_ref()) {
        return Ok(LookupState::Mismatch);
    }
    let holds = crate::job_store::reservations(ledger)?;
    if let Some(grant) = &grant
        && holds
            .iter()
            .any(|hold| hold.id == *id && *hold != grant.reservation)
    {
        return Ok(LookupState::Mismatch);
    }
    lookup_receipt(ledger, home, &query.preparation, query.binding.as_ref())
}

fn lookup_receipt(
    ledger: &crate::ledger::Ledger,
    home: &str,
    preparation: &Envelope,
    expected_binding: Option<&disposition::Binding>,
) -> Result<LookupState> {
    let id = &preparation.request_id;
    let raw = crate::preparation_store::receipts::value(ledger, id)?;
    let raw_disposition = crate::preparation_store::dispositions::value(ledger, id)?;
    let claims = crate::preparation_store::pending_for(ledger, id)?;
    let held: Vec<_> = claims.iter().filter(|p| p.request_id == *id).collect();
    let Some(raw) = raw else {
        return Ok(
            if raw_disposition.is_some() || !held.is_empty() || expected_binding.is_some() {
                LookupState::Unresolved
            } else {
                LookupState::Absent
            },
        );
    };
    match raw.get("version").and_then(serde_json::Value::as_u64) {
        Some(version) if version == u64::from(disposition::VERSION) => {}
        Some(_) => return Ok(LookupState::UnsupportedVersion),
        None => return Ok(LookupState::Unresolved),
    }
    let receipt: PreparationReceipt = serde_json::from_value(raw)?;
    let expected = (
        Path::new(home).join(&preparation.repo),
        preparation.branch.clone(),
        preparation.base.clone(),
    );
    if !worktree::same(
        &receipt.request.0.display().to_string(),
        &expected.0.display().to_string(),
    ) || receipt.request.1 != expected.1
        || receipt.request.2 != expected.2
    {
        return Ok(LookupState::Mismatch);
    }
    if let Some(binding) = &receipt.binding {
        if binding.request_id != *id
            || binding.claim.as_ref().is_none_or(|claim| {
                claim.request_id != *id
                    || claim.tree.identity.is_none()
                    || held.iter().any(|p| p.tree != claim.tree)
            })
            || binding.request != receipt.request
            || binding.prepared != receipt.prepared
            || expected_binding.is_some_and(|b| b != binding)
        {
            return Ok(LookupState::Mismatch);
        }
    } else if receipt.prepared.is_some()
        || expected_binding.is_some()
        || (!held.is_empty() && receipt.failure.is_some())
    {
        return Ok(LookupState::Unresolved);
    }
    if held.len() > 1 || (raw_disposition.is_none() && receipt.binding.is_some() && held.is_empty())
    {
        return Ok(LookupState::Unresolved);
    }
    let outcome = lookup_outcome(&receipt, id)?;
    if let Some(raw) = raw_disposition {
        match raw
            .pointer("/request/version")
            .and_then(serde_json::Value::as_u64)
        {
            Some(version) if version == u64::from(disposition::VERSION) => {}
            Some(_) => return Ok(LookupState::UnsupportedVersion),
            None => return Ok(LookupState::Unresolved),
        }
        let saved: disposition::Receipt = serde_json::from_value(raw)?;
        // A retired intent-only receipt keeps no binding; its disposition names the
        // unclaimed one.
        let bound = receipt
            .binding
            .clone()
            .unwrap_or_else(|| disposition::Binding::unclaimed(id, receipt.request.clone()));
        if bound != saved.request.binding {
            return Ok(LookupState::Mismatch);
        }
        return Ok(LookupState::Disposition {
            outcome,
            receipt: Box::new(saved),
        });
    }
    Ok(LookupState::ReceiptOnly { outcome })
}

/// The caller retains the exact host capture, never a newly observed checkout identity.
pub fn validate_prepared(prepared: &Prepared, id: &str) -> Result<()> {
    let binding = prepared.binding.as_deref().ok_or_else(|| {
        worktree::refuse("peer returned no preparation binding; ownership remains unresolved")
            .because(Cause::PreparationBindingMissing)
    })?;
    let mut snapshot = prepared.clone();
    snapshot.binding = None;
    if binding.request_id != id
        || binding.claim.as_ref().is_none_or(|claim| {
            claim.request_id != id
                || claim.tree.identity.is_none()
                || binding.request.0 != Path::new(&claim.tree.repo)
                || binding.request.1 != claim.tree.branch
        })
        || prepared.pane_id.as_deref().is_none_or(str::is_empty)
        || prepared.terminal_id.as_deref().is_none_or(str::is_empty)
        || binding.prepared.as_ref() != Some(&snapshot)
        || prepared.path.is_none()
    {
        return Err(worktree::refuse(
            "peer returned a mismatched preparation binding; ownership remains unresolved",
        )
        .because(Cause::PreparationBindingMismatch));
    }
    Ok(())
}

/// Path equivalence can be established only where the checkout actually lives.
fn validate_prepared_host(prepared: &Prepared, id: &str) -> Result<()> {
    validate_prepared(prepared, id)?;
    let binding = prepared.binding.as_deref().ok_or_else(|| {
        worktree::refuse("missing preparation binding").because(Cause::PreparationBindingMissing)
    })?;
    let claim = binding.claimed()?;
    if prepared
        .path
        .as_deref()
        .is_none_or(|path| !worktree::same(path, &claim.tree.path))
    {
        return Err(
            worktree::refuse("prepared path does not name the captured checkout")
                .because(Cause::CheckoutIdentityMismatch),
        );
    }
    Ok(())
}

/// Required at every caller mutation boundary. Never retry without the argument.
pub fn require_protocol(version: Option<u32>) -> Result<()> {
    if version != Some(disposition::VERSION) {
        return Err(worktree::refuse(
            "unsupported preparation disposition protocol; ownership remains held",
        )
        .because(Cause::ProtocolUnsupported));
    }
    Ok(())
}

/// Create or reuse the branch's linked worktree in the main checkout of `repo`, lock it as an
/// agent worktree, run the repository's `setup` in a new one, and open it as a Herdr workspace
/// linked to the repository. Records the main checkout's workspace as the anchor when the
/// repository had none open.
pub fn local(
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    repo: &str,
    branch: &str,
    base: Option<&str>,
    request_id: Option<&str>,
    validity: Option<crate::jobs::Validity>,
) -> Result<Prepared> {
    local_with(
        shell,
        ledger,
        repo,
        branch,
        base,
        request_id,
        Delivery {
            validity,
            placement: None,
        },
    )
}

fn local_with(
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    repo: &str,
    branch: &str,
    base: Option<&str>,
    request_id: Option<&str>,
    delivery: Delivery<'_>,
) -> Result<Prepared> {
    let id = claim_id(request_id)?;
    let placement = delivery.placement;
    crate::jobs::validate_id(id)?;
    let receipts = ledger.child("preparation-receipts");
    receipts.with_lock(id, || {
        let request = (
            main_checkout(shell, repo)?,
            branch.to_owned(),
            base.map(str::to_owned),
        );
        if let Some(placement) = placement {
            validate_placement_delivery(ledger, id, &request, placement)?;
        }
        if let Some(receipt) = crate::preparation_store::receipts::get(ledger, id)? {
            retention_completion(ledger, id)?;
            if receipt.request != request || receipt.validity != delivery.validity {
                return Err(crate::unit_transport::conflict(
                    "preparation request changed",
                ));
            }
            return replay_guarded(shell, ledger, id, &receipt);
        }
        disposition::allow_fresh(ledger, id)?;
        crate::jobs::receive_request_validity(ledger, id, delivery.validity)?;
        crate::jobs::check_validity(ledger, delivery.validity.as_ref())?;
        // Persist intent before setup, worktree creation, or Herdr can change host state.
        // Without a completed receipt, a later call cannot prove those effects finished.
        let mut intent = PreparationReceipt::intent(request.clone());
        intent.validity = delivery.validity;
        crate::preparation_store::receipts::put(ledger, id, &intent)?;
        let repository = request.0.clone();
        let settle = Settle::new(ledger, id, &request, delivery.validity, branch, base);
        let mut captured = Capture::default();
        let mut entered = false;
        let made = worktree::with_lifecycle(shell, ledger, &repository, |guard| {
            entered = true;
            let result = (|| {
                check_delivery(ledger, id, delivery.validity)?;
                let settings = crate::repository::load(&repository)?;
                local_guarded(
                    &mut Preparation {
                        guard,
                        shell,
                        ledger,
                        checkout: &repository,
                        settings: &settings,
                        request_id: Some(id),
                        captured: &mut captured,
                    },
                    branch,
                    base,
                )
            })();
            let result = match result {
                Ok(Made::Unset(unset)) => return Ok(Made::Unset(unset)),
                Ok(Made::Ready(prepared)) => Ok(prepared),
                Err(error) => Err(error),
            };
            settle
                .outcome(Some(guard), std::mem::take(&mut captured), result)
                .map(Made::Ready)
        });
        let unset = match made {
            // The lifecycle gate was never acquired, so setup changed nothing, and this
            // failure is the whole outcome. If it cannot be recorded, the intent stays
            // uncertain, and the original cause is still the accurate report.
            Err(error) if !entered => {
                let error = error.correlate(Some(id));
                let _ = retain_failure(
                    &settle.ledger,
                    id,
                    &request,
                    delivery.validity,
                    None,
                    &error,
                );
                return Err(error);
            }
            Err(error) => return Err(error),
            Ok(Made::Ready(prepared)) => return Ok(prepared),
            Ok(Made::Unset(unset)) => unset,
        };
        // Setup runs without the repository lifecycle lock, so other work in the repository
        // goes on. This request's receipt gate stays held. Its claim and the agent's Git lock
        // keep cleanup and other preparations away from the worktree meanwhile.
        let passed = unset.setup(shell);
        // What follows settles the outcome, so it has the settling limits, not the command's.
        let (shell, ledger) = (&settle.shell, &settle.ledger);
        let mut resumed = false;
        let finished = worktree::with_lifecycle(shell, ledger, &repository, |guard| {
            resumed = true;
            let result = unset.finish(guard, shell, ledger, Some(id), passed);
            settle.outcome(Some(guard), std::mem::take(&mut captured), result)
        });
        match finished {
            // Without the lock, the worktree stays as setup left it. The failure is recorded
            // with its claim, and the claim stays until release settles it.
            Err(error) if !resumed => settle.outcome(None, captured, Err(error)),
            finished => finished,
        }
    })
}

/// Records the final outcome of one preparation request. Its steps have the default limits
/// of each lock wait and command, never the command's deadline, as close failure recording
/// does. Setup can outlast the caller's deadline. The new worktree is then still removed or
/// opened, and the outcome is recorded. Otherwise an intent-only receipt and its claim stay,
/// and no lookup or release can settle them.
struct Settle<'a> {
    shell: crate::shell::System,
    ledger: crate::ledger::Ledger,
    id: &'a str,
    request: &'a (PathBuf, String, Option<String>),
    validity: Option<crate::jobs::Validity>,
    branch: &'a str,
    base: Option<&'a str>,
}

impl<'a> Settle<'a> {
    fn new(
        ledger: &crate::ledger::Ledger,
        id: &'a str,
        request: &'a (PathBuf, String, Option<String>),
        validity: Option<crate::jobs::Validity>,
        branch: &'a str,
        base: Option<&'a str>,
    ) -> Self {
        let mut ledger = ledger.clone();
        ledger.budget = crate::budget::Budget::default();
        Self {
            shell: crate::shell::System::default(),
            ledger,
            id,
            request,
            validity,
            branch,
            base,
        }
    }

    /// Record the outcome. With the lifecycle lock, a failed preparation's checkout is
    /// settled now. Without it, the claim stays for the release to settle.
    fn outcome(
        &self,
        guard: Option<&worktree::Guard>,
        captured: Capture,
        result: Result<Prepared>,
    ) -> Result<Prepared> {
        let Self {
            ref shell,
            ref ledger,
            id,
            request,
            validity,
            branch,
            base,
        } = *self;
        let binding = preparation_binding(id, request, captured, &result);
        match result {
            Ok(prepared) => retain_prepared(ledger, id, request, validity, binding, prepared),
            Err(error) => {
                // A returned failure is a final outcome. Record it, so a later call replays
                // the original cause instead of preparing the branch again.
                let error = error.correlate(Some(id));
                if retain_failure(ledger, id, request, validity, binding.clone(), &error).is_err() {
                    // The outcome is not retained. The intent stays uncertain, and the report
                    // says so instead of claiming a durable cause.
                    return Err(unretained(branch, base, id));
                }
                crate::unit_request::crash_point("preparation-failure-recorded");
                if let Some(guard) = guard
                    && let Some(binding) = binding.filter(|b| {
                        b.claim
                            .as_ref()
                            .is_some_and(|claim| claim.tree.identity.is_some())
                    })
                {
                    disposition::failure_guarded(ledger, shell, guard, binding)?;
                }
                Err(error)
            }
        }
    }
}

/// Record a prepared checkout as the preparation's final outcome, and return it with its
/// binding for the caller.
fn retain_prepared(
    ledger: &crate::ledger::Ledger,
    id: &str,
    request: &(PathBuf, String, Option<String>),
    validity: Option<crate::jobs::Validity>,
    binding: Option<disposition::Binding>,
    prepared: Prepared,
) -> Result<Prepared> {
    let mut wire = prepared.clone();
    wire.binding = binding.clone().map(Box::new);
    validate_prepared_host(&wire, id)?;
    crate::preparation_store::receipts::put(
        ledger,
        id,
        &PreparationReceipt {
            version: Some(disposition::VERSION),
            request: request.clone(),
            finished_ms: None,
            validity,
            prepared: Some(prepared),
            failure: None,
            binding,
        },
    )?;
    Ok(wire)
}

/// Record a returned failure as the preparation's final outcome, so a later call replays
/// the original cause instead of preparing the branch again.
fn retain_failure(
    ledger: &crate::ledger::Ledger,
    id: &str,
    request: &(PathBuf, String, Option<String>),
    validity: Option<crate::jobs::Validity>,
    binding: Option<disposition::Binding>,
    error: &Error,
) -> Result<()> {
    crate::preparation_store::receipts::put(
        ledger,
        id,
        &PreparationReceipt {
            version: Some(disposition::VERSION),
            request: request.clone(),
            finished_ms: None,
            validity,
            prepared: None,
            failure: Some(error.retained(Operation::Prepare, Some(id))),
            binding,
        },
    )
}

fn preparation_binding(
    id: &str,
    request: &(PathBuf, String, Option<String>),
    captured: Capture,
    result: &Result<Prepared>,
) -> Option<disposition::Binding> {
    captured
        .checkout
        .or(captured.intended)
        .map(|pending| disposition::Binding {
            request_id: id.into(),
            request: request.clone(),
            claim: Some(disposition::Claim {
                tree: pending.tree,
                request_id: id.into(),
            }),
            prepared: result.as_ref().ok().cloned(),
        })
}

/// A preparation receipt holds the outcome of one request. `prepared` and `failure` are
/// outcomes: only one of them can be set. A receipt without either outcome is an uncertain
/// interruption, and stays uncertain.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PreparationReceipt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) finished_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) validity: Option<crate::jobs::Validity>,
    #[serde(
        default,
        deserialize_with = "receipt_version",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) binding: Option<disposition::Binding>,
    pub(crate) request: (PathBuf, String, Option<String>),
    pub(crate) prepared: Option<Prepared>,
    /// The safe record of a returned failure. Absent in receipts written before failures
    /// were retained, and in receipts of an interrupted preparation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) failure: Option<crate::error::RetainedFailure>,
}

/// A receipt whose preparation failed before it claimed a checkout: there is no claim and
/// no disposition. The failure is final, because a replay returns it without preparing.
/// The caller holds the preparation gate.
pub(crate) fn failed_before_claim(ledger: &crate::ledger::Ledger, id: &str) -> Result<bool> {
    let Some(receipt) = crate::preparation_store::receipts::get(ledger, id)? else {
        return Ok(false);
    };
    Ok(receipt.version == Some(disposition::VERSION)
        && receipt.failure.is_some()
        && receipt.binding.is_none()
        && receipt.prepared.is_none()
        && !held(ledger, id)?
        && crate::preparation_store::dispositions::get(ledger, id)?.is_none())
}

/// The completion of a receipt that failed before its claim, from its grant completion.
/// Only the first completion is saved. The caller holds the preparation gate.
pub(crate) fn finish_failed_receipt(
    ledger: &crate::ledger::Ledger,
    id: &str,
    finished: u64,
) -> Result<()> {
    let Some(mut receipt) = crate::preparation_store::receipts::get(ledger, id)? else {
        return Ok(());
    };
    if receipt.finished_ms.is_none() {
        receipt.finished_ms = Some(finished);
        crate::preparation_store::receipts::put(ledger, id, &receipt)?;
    }
    Ok(())
}

/// Retention requires the exact acknowledged disposition, not a prepared worktree. A receipt
/// that failed before its claim has no disposition; its grant completion is its completion.
pub(crate) fn retention_completion(
    ledger: &crate::ledger::Ledger,
    id: &str,
) -> Result<Option<u64>> {
    crate::jobs::validate_id(id)?;
    let Some(receipt) = crate::preparation_store::receipts::get(ledger, id)? else {
        return Ok(None);
    };
    let Some(finished) = receipt.finished_ms else {
        return Ok(None);
    };
    let undisposed = crate::preparation_store::dispositions::get(ledger, id)?.is_none()
        && receipt.failure.is_some()
        && receipt.binding.is_none()
        && receipt.prepared.is_none();
    if !undisposed && disposition::retention_completion(ledger, id)? != Some(finished) {
        return Err(
            worktree::refuse("preparation completion provenance changed")
                .because(Cause::RequestChanged),
        );
    }
    crate::jobs::completion_time(
        ledger,
        Some(finished),
        receipt.validity.map(|v| v.created_ms),
        true,
    )
}

pub(crate) fn held(ledger: &crate::ledger::Ledger, id: &str) -> Result<bool> {
    let pending = crate::preparation_store::pending_for(ledger, id)?;
    Ok(pending.iter().any(|claim| claim.request_id == id))
}

/// The preparation gate is held by the admission or host expiry owner. An absent
/// outcome is harmless only when no exact preparation claim remains.
pub(crate) fn retention_ready(ledger: &crate::ledger::Ledger, id: &str, now: u64) -> Result<bool> {
    let pending = crate::preparation_store::pending_for(ledger, id)?;
    if pending.iter().any(|claim| claim.request_id == id) {
        return Ok(false);
    }
    if crate::preparation_store::receipts::get(ledger, id)?.is_none() {
        return Ok(crate::preparation_store::dispositions::get(ledger, id)?.is_none());
    }
    Ok(retention_completion(ledger, id)?
        .is_some_and(|finished| now.saturating_sub(finished) > crate::jobs::RECORD_KEEP_MS))
}

pub(crate) fn expire_record(ledger: &crate::ledger::Ledger, id: &str, now: u64) -> Result<()> {
    if !retention_ready(ledger, id, now)? {
        return Ok(());
    }
    crate::preparation_store::dispositions::remove(ledger, id)?;
    crate::preparation_store::receipts::remove(ledger, id)?;
    crate::preparation_store::expectations::remove(ledger, id)
}

// Absence alone identifies the historical format; an explicit null is not a version.
pub(crate) fn receipt_version<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<Option<u32>, D::Error> {
    u32::deserialize(decoder).map(Some)
}

impl PreparationReceipt {
    fn intent(request: (PathBuf, String, Option<String>)) -> Self {
        Self {
            finished_ms: None,
            validity: None,
            version: Some(disposition::VERSION),
            request,
            prepared: None,
            failure: None,
            binding: None,
        }
    }
}

/// Replay a recorded outcome for the same request. A recorded failure returns its original
/// safe cause without preparing again. An old receipt without an outcome proves nothing,
/// so it stays uncertain.
fn replay_guarded(
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    id: &str,
    receipt: &PreparationReceipt,
) -> Result<Prepared> {
    if receipt.failure.is_some() && receipt.prepared.is_some() {
        return replay(id, receipt);
    }
    if receipt.failure.is_some() && receipt.prepared.is_none() {
        if let Some(binding) = receipt.binding.clone().filter(|binding| {
            binding
                .claim
                .as_ref()
                .is_some_and(|claim| claim.tree.identity.is_some())
        }) {
            worktree::with_lifecycle(shell, ledger, &receipt.request.0, |guard| {
                disposition::failure_guarded(ledger, shell, guard, binding)
            })?;
        }
    } else {
        disposition::allow_preparation(ledger, id)?;
        if receipt.prepared.is_some() {
            disposition::require_binding(ledger, id)?;
        }
    }
    let mut prepared = replay(id, receipt)?;
    prepared.binding = receipt.binding.clone().map(Box::new);
    validate_prepared_host(&prepared, id)?;
    Ok(prepared)
}

fn replay(id: &str, receipt: &PreparationReceipt) -> Result<Prepared> {
    match (&receipt.prepared, &receipt.failure) {
        (Some(_), Some(_)) => Err(Error::Invalid(format!(
            "request {id} has a contradictory preparation receipt; inspect this host"
        ))
        .because(Cause::PreparationContradictory)),
        (Some(prepared), None) => Ok(prepared.clone()),
        (None, Some(failure)) => Err(failure.restore()),
        (None, None) => Err(Error::Invalid(format!(
            "request {id} stopped during preparation; inspect this host before resubmitting"
        ))
        .because(Cause::PreparationInterrupted)),
    }
}

/// The preparation failed and its outcome could not be recorded. The intent stays uncertain,
/// so the report must not claim that the original cause is retained, and it must not carry
/// the write error's text or the discarded preparation cause. It reports its own cause, so a
/// caller on the other side of the peer boundary sees the persistence failure itself.
fn unretained(branch: &str, base: Option<&str>, request_id: &str) -> Error {
    let diagnostic = Diagnostic::new(
        Operation::Prepare,
        Cause::OutcomeUnrecorded,
        Context::new(Some(branch), base, None),
    )
    .request(Some(request_id));
    Error::Invalid(
        "the preparation failed and its cause was not recorded; \
         inspect this host before resubmitting"
            .into(),
    )
    .with_diagnostic(diagnostic)
}

#[cfg(test)]
fn local_once(
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    repo: &str,
    branch: &str,
    base: Option<&str>,
    request_id: Option<&str>,
) -> Result<Prepared> {
    let checkout = main_checkout(shell, repo)?;
    let made = worktree::with_lifecycle(shell, ledger, &checkout, |guard| {
        let settings = crate::repository::load(&checkout)?;
        local_guarded(
            &mut Preparation {
                guard,
                shell,
                ledger,
                checkout: &checkout,
                settings: &settings,
                request_id,
                captured: &mut Capture::default(),
            },
            branch,
            base,
        )
    })?;
    match made {
        Made::Ready(prepared) => Ok(prepared),
        Made::Unset(unset) => {
            let passed = unset.setup(shell);
            worktree::with_lifecycle(shell, ledger, &checkout, |guard| {
                unset.finish(guard, shell, ledger, request_id, passed)
            })
        }
    }
}

fn validate_branch(shell: &dyn Shell, branch: &str) -> Result<()> {
    if branch.is_empty()
        || branch.starts_with('-')
        || !shell
            .run(
                "git",
                &["check-ref-format".into(), "--branch".into(), branch.into()],
            )?
            .ok()
    {
        return Err(
            Error::Invalid(format!("{branch} is not a valid branch name"))
                .because(Cause::BranchInvalid),
        );
    }
    Ok(())
}

#[derive(Default)]
struct Capture {
    intended: Option<Pending>,
    checkout: Option<Pending>,
}

fn local_guarded(
    preparation: &mut Preparation<'_>,
    branch: &str,
    base: Option<&str>,
) -> Result<Made> {
    let Preparation {
        shell,
        ledger,
        checkout,
        settings,
        request_id,
        captured,
        ..
    } = preparation;
    let (shell, ledger, checkout, settings, request_id) =
        (*shell, *ledger, *checkout, *settings, *request_id);
    validate_branch(shell, branch)?;
    shell
        .run_ok("herdr", &["workspace".into(), "list".into()])
        .map_err(|e| {
            Error::Invalid(format!("no Herdr server is reachable on this host: {e}"))
                .because(Cause::HerdrUnavailable)
        })?;
    let existing = worktree::list(shell, checkout)?
        .into_iter()
        .find(|w| w.branch.as_deref() == Some(branch));
    let has_branch = existing.is_some()
        || git(
            checkout,
            &[
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ],
        )
        .run(shell)?
        .ok();
    if has_branch && base.is_some() {
        return Err(
            Error::Invalid(format!("branch {branch} exists; omit --base")).with_diagnostic(
                Diagnostic::new(
                    Operation::Prepare,
                    Cause::BranchExists,
                    Context::new(Some(branch), base, None),
                )
                .request(request_id),
            ),
        );
    }
    let start = if has_branch {
        None
    } else {
        Some(branch_start(
            shell, ledger, checkout, request_id, branch, base,
        )?)
    };
    // Publish the intended path before creating or reusing it. Cleanup must not race setup
    // or the transport gap before launch has recorded its receipt.
    let pending = crate::cleanup::Tree {
        repo: checkout.display().to_string(),
        path: existing.as_ref().map_or_else(
            || {
                checkout
                    .join(&settings.worktree.dir)
                    .join(branch.replace(['/', '\\'], "-"))
                    .display()
                    .to_string()
            },
            |tree| tree.path.clone(),
        ),
        branch: branch.into(),
        head: String::new(),
        identity: None,
    };
    let id = check_effect(ledger, request_id)?;
    record(ledger, pending.clone(), id)?;
    captured.intended = Some(Pending {
        tree: pending,
        request_id: id.into(),
    });
    make(preparation, existing, branch, base, start.as_ref())
}

fn check_delivery(
    ledger: &crate::ledger::Ledger,
    id: &str,
    validity: Option<crate::jobs::Validity>,
) -> Result<()> {
    crate::jobs::match_request_validity(crate::jobs::request_validity(ledger, id)?, validity)?;
    crate::jobs::check_validity(ledger, validity.as_ref())
}

/// Returns the request id: every preparation effect and claim belongs to one request.
fn check_effect<'a>(
    ledger: &crate::ledger::Ledger,
    request_id: Option<&'a str>,
) -> Result<&'a str> {
    let id = claim_id(request_id)?;
    crate::jobs::check_validity(ledger, crate::jobs::request_validity(ledger, id)?.as_ref())?;
    Ok(id)
}

fn claim_id(request_id: Option<&str>) -> Result<&str> {
    request_id.ok_or_else(|| {
        worktree::refuse("request validity is unprovable; requestless preparation refused")
            .because(Cause::ValidityUnprovable)
    })
}

struct Preparation<'a> {
    guard: &'a worktree::Guard,
    shell: &'a dyn Shell,
    ledger: &'a crate::ledger::Ledger,
    checkout: &'a Path,
    settings: &'a crate::repository::Settings,
    request_id: Option<&'a str>,
    captured: &'a mut Capture,
}

/// What `make` leaves for its caller.
enum Made {
    /// The worktree is open in Herdr.
    Ready(Prepared),
    /// The worktree is new, and its setup has not run.
    Unset(Unset),
}

/// A new worktree, created under the repository lifecycle lock, that still needs setup.
struct Unset {
    linked: worktree::Linked,
    checkout: PathBuf,
    path: String,
    branch: String,
    base: Option<String>,
    /// This preparation created the branch, so a failed setup deletes it with the worktree.
    created_branch: bool,
}

impl Unset {
    /// Run the repository's setup in the worktree and report whether it passed. The caller
    /// does not hold the repository lifecycle lock.
    fn setup(&self, shell: &dyn Shell) -> bool {
        let values = Values {
            main: &self.checkout,
            path: &self.path,
            branch: &self.branch,
        };
        crate::repository::load(Path::new(&self.path))
            .and_then(|settings| {
                crate::repository::run(shell, "setup", &settings.worktree.setup, values)
            })
            .is_ok()
    }

    /// With the lifecycle lock again: remove the worktree when setup failed, or open it.
    fn finish(
        self,
        guard: &worktree::Guard,
        shell: &dyn Shell,
        ledger: &crate::ledger::Ledger,
        request_id: Option<&str>,
        passed: bool,
    ) -> Result<Prepared> {
        let context = || Context::new(Some(&self.branch), self.base.as_deref(), Some(&self.path));
        if passed {
            return ready(
                shell,
                ledger,
                request_id,
                &self.checkout,
                &self.linked,
                &self.path,
            );
        }
        let branch = self.created_branch.then_some(self.branch.as_str());
        discard(guard, shell, &self.linked, branch).map_err(|error| {
            error.with_diagnostic(Diagnostic::new(
                Operation::Prepare,
                Cause::SetupFailed,
                context(),
            ))
        })?;
        Err(
            Error::Invalid("setup command failed; the new worktree was removed".into())
                .with_diagnostic(Diagnostic::new(
                    Operation::Prepare,
                    Cause::SetupFailed,
                    context().removed(),
                )),
        )
    }
}

/// Check the worktree's identity, open it in Herdr, and remember it for cleanup.
fn ready(
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    request_id: Option<&str>,
    checkout: &Path,
    linked: &worktree::Linked,
    path: &str,
) -> Result<Prepared> {
    worktree::validate_identity(shell, linked)?;
    check_effect(ledger, request_id)?;
    let prepared = open(shell, checkout, path)?;
    crate::cleanup::remember(ledger, linked.tree())?;
    Ok(prepared)
}

/// Create or reuse the worktree. A reused worktree is opened in Herdr. A new one is returned
/// for setup, which runs without the repository lifecycle lock.
fn make(
    preparation: &mut Preparation<'_>,
    existing: Option<worktree::Listed>,
    branch: &str,
    base: Option<&str>,
    start: Option<&BranchStart>,
) -> Result<Made> {
    let Preparation {
        guard,
        shell,
        ledger,
        checkout,
        settings,
        request_id,
        captured,
    } = preparation;
    let (guard, shell, ledger, checkout, settings, request_id) =
        (*guard, *shell, *ledger, *checkout, *settings, *request_id);
    let (path, created) = if let Some(found) = existing {
        (
            reuse(guard, shell, ledger, checkout, found, request_id)?,
            false,
        )
    } else {
        let path = checkout
            .join(&settings.worktree.dir)
            .join(branch.replace(['/', '\\'], "-"))
            .display()
            .to_string();
        let mut args = vec!["worktree", "add", "--lock", "--reason", AGENT_LOCK];
        if let Some(start) = start {
            args.extend(start.tracking);
            args.extend(["-b", branch, path.as_str(), &start.reference]);
        } else {
            args.extend([path.as_str(), branch]);
        }
        if Path::new(&path).exists() {
            return Err(
                Error::Invalid("workspace path is occupied".into()).with_diagnostic(
                    Diagnostic::new(
                        Operation::Prepare,
                        Cause::WorkspaceOccupied,
                        Context::new(Some(branch), base, Some(&path)).occupied(Occupancy::Path),
                    ),
                ),
            );
        }
        check_effect(ledger, request_id)?;
        git(checkout, &args).setup_ok(shell).map_err(|error| {
            error.with_diagnostic(Diagnostic::new(
                Operation::Prepare,
                Cause::SetupFailed,
                Context::new(Some(branch), base, Some(&path)),
            ))
        })?;
        (path, true)
    };
    let linked = guard.discover(shell, &path)?.ok_or_else(|| {
        worktree::refuse("prepared checkout disappeared").because(Cause::CheckoutUnavailable)
    })?;
    let id = claim_id(request_id)?;
    let pending = Pending {
        tree: linked.tree(),
        request_id: id.into(),
    };
    record(ledger, pending.tree.clone(), id)?;
    captured.checkout = Some(pending);
    crate::cleanup::remember(ledger, linked.tree())?;
    if !created {
        return ready(shell, ledger, request_id, checkout, &linked, &path).map(Made::Ready);
    }
    check_effect(ledger, request_id)?;
    Ok(Made::Unset(Unset {
        linked,
        checkout: checkout.to_path_buf(),
        path,
        branch: branch.into(),
        base: base.map(Into::into),
        created_branch: start.is_some(),
    }))
}

fn record(
    ledger: &crate::ledger::Ledger,
    pending: crate::cleanup::Tree,
    request_id: &str,
) -> Result<()> {
    crate::preparation_store::record_pending(
        ledger,
        &Pending {
            tree: pending,
            request_id: request_id.into(),
        },
    )
}

/// Internal remote preparation applies host-relative checkout routing and remembers cleanup.
pub fn on_host(
    node: &crate::node::Node<'_>,
    envelope: &Envelope,
    placement: Option<&crate::node::PlacementReplay>,
) -> Result<Prepared> {
    if envelope.version != ENVELOPE_VERSION {
        return Err(
            worktree::refuse("unsupported preparation validity envelope")
                .because(Cause::ProtocolUnsupported),
        );
    }
    let repo = Path::new(node.home)
        .join(&envelope.repo)
        .display()
        .to_string();
    local_with(
        node.shell,
        node.ledger,
        &repo,
        &envelope.branch,
        envelope.base.as_deref(),
        Some(&envelope.request_id),
        Delivery {
            validity: envelope.validity,
            placement: placement.map(|p| (p, envelope.repo.as_str())),
        },
    )
    .map_err(|error| error.correlate(Some(&envelope.request_id)))
}

/// Only an exact disposition transaction removes a preparation hold. Admission failures,
/// final-launch surveys, and disappeared panes are not persisted release authority.
pub fn pending_trees(
    ledger: &crate::ledger::Ledger,
    _launches: &crate::launch::Survey,
) -> Result<Vec<crate::cleanup::Tree>> {
    let records = crate::preparation_store::pending(ledger)?;
    Ok(records.into_iter().map(|record| record.tree).collect())
}

/// The captured checkout of a preparation, never rebound from a stale path.
pub fn saved_tree(
    ledger: &crate::ledger::Ledger,
    path: &str,
    request: Option<&str>,
) -> Result<Option<crate::cleanup::Tree>> {
    let records = crate::preparation_store::pending(ledger)?;
    Ok(records
        .into_iter()
        .find(|p| worktree::same(&p.tree.path, path) && request.is_none_or(|id| p.request_id == id))
        .map(|p| p.tree))
}

/// Exact-match leaf. The caller owns the outer gates and a persisted disposition fence.
fn used(ledger: &crate::ledger::Ledger, claim: &disposition::Claim, resume: bool) -> Result<()> {
    crate::preparation_store::release_pending(ledger, claim, resume)
}

/// The branch's existing linked worktree, locked as an agent worktree. Another lock, or the
/// main checkout, is someone else's. So is a worktree that another request has not finished
/// preparing: its setup may still be running.
fn reuse(
    guard: &worktree::Guard,
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    checkout: &Path,
    found: worktree::Listed,
    request_id: Option<&str>,
) -> Result<String> {
    if worktree::same(&found.path, &checkout.display().to_string()) {
        return Err(Error::Invalid(format!(
            "branch {} is checked out in the main checkout {}",
            found.branch.as_deref().unwrap_or_default(),
            found.path
        ))
        .with_diagnostic(Diagnostic::new(
            Operation::Prepare,
            Cause::WorkspaceOccupied,
            Context::new(found.branch.as_deref(), None, Some(&found.path))
                .occupied(Occupancy::MainCheckout),
        )));
    }
    if let Some(other) = unfinished(ledger, &found.path, request_id)? {
        return Err(Error::Invalid(format!(
            "{} is still being prepared by request {other}",
            found.path
        ))
        .with_diagnostic(Diagnostic::new(
            Operation::Prepare,
            Cause::WorkspaceOccupied,
            Context::new(found.branch.as_deref(), None, Some(&found.path))
                .occupied(Occupancy::Path),
        )));
    }
    let lock = match found.lock.as_deref() {
        Some(reason) if worktree::removing(reason) => {
            guard.lock_reason(shell, checkout, &found.path)?
        }
        _ => found.lock.clone(),
    };
    match lock.as_deref() {
        None => git(
            checkout,
            &["worktree", "lock", "--reason", AGENT_LOCK, &found.path],
        )
        .run_ok(shell)?,
        Some(AGENT_LOCK) => (),
        Some(reason) if worktree::removing(reason) => {
            return Err(Error::Invalid(format!(
                "{} is being removed; its teardown runs",
                found.path
            ))
            .with_diagnostic(Diagnostic::new(
                Operation::Prepare,
                Cause::WorkspaceOccupied,
                Context::new(found.branch.as_deref(), None, Some(&found.path))
                    .occupied(Occupancy::Path),
            )));
        }
        Some(other) => {
            return Err(Error::Invalid(format!(
                "{} is locked ({other}); it is not an agent worktree",
                found.path
            ))
            .with_diagnostic(Diagnostic::new(
                Operation::Prepare,
                Cause::WorkspaceOccupied,
                Context::new(found.branch.as_deref(), None, Some(&found.path))
                    .occupied(Occupancy::Locked),
            )));
        }
    }
    Ok(found.path)
}

/// Another request that claims `path` and has recorded no outcome. Its setup may still be
/// running, or it stopped before it finished, so the worktree is not ready to share.
fn unfinished(
    ledger: &crate::ledger::Ledger,
    path: &str,
    request_id: Option<&str>,
) -> Result<Option<String>> {
    for claim in crate::preparation_store::pending(ledger)? {
        if request_id != Some(claim.request_id.as_str())
            && worktree::same(&claim.tree.path, path)
            && crate::preparation_store::receipts::get(ledger, &claim.request_id)?
                .is_some_and(|receipt| receipt.prepared.is_none() && receipt.failure.is_none())
        {
            return Ok(Some(claim.request_id));
        }
    }
    Ok(None)
}

/// Whether the base resolves to a commit on this host.
fn resolve_base(shell: &dyn Shell, checkout: &Path, base: &str) -> Result<bool> {
    Ok(git(
        checkout,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{base}^{{commit}}"),
        ],
    )
    .run(shell)?
    .ok())
}

/// The remote branch of an `origin/<branch>` base, when this host may fetch that name.
/// A name that could be read as an option, or that carries a path, is not fetched.
fn remote_branch(base: &str) -> Option<&str> {
    let branch = base.strip_prefix("origin/")?;
    if branch.is_empty()
        || branch.starts_with('-')
        || branch.contains("..")
        || !branch
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/_-.".contains(&c))
    {
        return None;
    }
    Some(branch)
}

struct BranchStart {
    reference: String,
    tracking: Option<&'static str>,
}

/// Pick the start before recording any checkout intent. Fetch the selected origin branch
/// exactly once, with an explicit destination. Never resolve a cached ref after a failed fetch.
fn branch_start(
    shell: &dyn Shell,
    ledger: &crate::ledger::Ledger,
    checkout: &Path,
    request_id: Option<&str>,
    branch: &str,
    base: Option<&str>,
) -> Result<BranchStart> {
    let unavailable = |base: &str| {
        Error::Invalid("requested base unavailable on this host".into()).with_diagnostic(
            Diagnostic::new(
                Operation::Prepare,
                Cause::BaseUnavailable,
                Context::new(Some(branch), Some(base), None),
            )
            .request(request_id),
        )
    };
    let (reference, remote, tracking) = if let Some(base) = base {
        (
            base.to_owned(),
            remote_branch(base).map(str::to_owned),
            None,
        )
    } else {
        let requested = format!("origin/{branch}");
        let remotes = git(checkout, &["remote"]).run(shell)?;
        if !remotes.ok() {
            return Err(unavailable(&requested));
        }
        if !remotes.stdout.lines().any(|name| name == "origin") {
            return Ok(BranchStart {
                reference: default_branch(shell, checkout)?,
                tracking: None,
            });
        }
        check_effect(ledger, request_id)?;
        let head = format!("refs/heads/{branch}");
        let advertised = git(
            checkout,
            &["ls-remote", "--symref", "--", "origin", "HEAD", &head],
        )
        .run(shell)?;
        if !advertised.ok() {
            return Err(unavailable(&requested));
        }
        let mut refs = advertised
            .stdout
            .lines()
            .filter_map(|line| line.split_once('\t'));
        let (remote, tracking) = if refs.clone().any(|(_, name)| name == head) {
            (branch, "--track")
        } else {
            let default = refs
                .find_map(|(target, name)| {
                    (name == "HEAD")
                        .then(|| target.strip_prefix("ref: refs/heads/"))
                        .flatten()
                })
                .ok_or_else(|| unavailable("origin/HEAD"))?;
            (default, "--no-track")
        };
        (
            format!("refs/remotes/origin/{remote}"),
            Some(remote.to_owned()),
            Some(tracking),
        )
    };
    if let Some(remote) = remote {
        let refspec = format!("+refs/heads/{remote}:refs/remotes/origin/{remote}");
        check_effect(ledger, request_id)?;
        if !git(checkout, &["fetch", "--no-tags", "--", "origin", &refspec])
            .run(shell)?
            .ok()
        {
            return Err(unavailable(&reference));
        }
    }
    if !resolve_base(shell, checkout, &reference)? {
        return Err(unavailable(&reference));
    }
    Ok(BranchStart {
        reference,
        tracking,
    })
}

/// The previous local default when this repository has no origin.
fn default_branch(shell: &dyn Shell, checkout: &Path) -> Result<String> {
    let base = crate::integration::base(shell, &checkout.display().to_string())?;
    Ok(base
        .strip_prefix("refs/remotes/origin/")
        .or_else(|| base.strip_prefix("refs/heads/"))
        .unwrap_or(&base)
        .to_string())
}

/// Remove a worktree that `place` just made and whose setup failed. It holds nothing yet, so
/// the removal is forced through the agent lock, and a branch made for it goes too.
fn discard(
    guard: &worktree::Guard,
    shell: &dyn Shell,
    tree: &worktree::Linked,
    branch: Option<&str>,
) -> Result<()> {
    guard.check_repository(shell, &tree.checkout)?;
    worktree::validate_identity(shell, tree)?;
    git(
        &tree.checkout,
        &["worktree", "remove", "-f", "-f", &tree.path],
    )
    .setup_ok(shell)?;
    if let Some(branch) = branch {
        git(&tree.checkout, &["branch", "-D", branch]).run_ok(shell)?;
    }
    Ok(())
}

/// Open `path` as a Herdr workspace without focus, and record the anchor when Herdr opened the
/// main checkout's workspace for it. A workspace that already showed the path may belong to a
/// running child, so that is an error.
fn open(shell: &dyn Shell, checkout: &Path, path: &str) -> Result<Prepared> {
    let main = checkout.display().to_string();
    let before = worktree::workspace(shell, checkout, &main)?;
    let out = shell.run_ok(
        "herdr",
        &[
            "worktree".into(),
            "open".into(),
            "--cwd".into(),
            main.clone(),
            "--path".into(),
            path.into(),
            "--no-focus".into(),
        ],
    )?;
    let opened: serde_json::Value = serde_json::from_str(&out.stdout)?;
    if before.is_none()
        && let Some(anchor) = worktree::workspace(shell, checkout, &main)?
    {
        worktree::record_anchor(shell, checkout, &anchor)?;
    }
    let workspace_id = opened
        .pointer("/result/workspace/workspace_id")
        .and_then(serde_json::Value::as_str)
        .map(ToString::to_string);
    if opened.pointer("/result/already_open") == Some(&serde_json::Value::Bool(true)) {
        return Err(Error::Invalid(format!(
            "Herdr workspace {} already shows {path}; a child may own it",
            workspace_id.as_deref().unwrap_or("?")
        ))
        .with_diagnostic(Diagnostic::new(
            Operation::Prepare,
            Cause::WorkspaceOccupied,
            Context::new(None, None, Some(path)).occupied(Occupancy::OpenWorkspace),
        )));
    }
    let pane_id = opened
        .pointer("/result/root_pane/pane_id")
        .and_then(serde_json::Value::as_str)
        .map(ToString::to_string);
    if pane_id.is_none() {
        return Err(Error::Parse {
            origin: "herdr worktree open".into(),
            detail: out.stdout.trim().into(),
        });
    }
    let terminal_id = opened
        .pointer("/result/root_pane/terminal_id")
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| Error::Parse {
            origin: "herdr worktree open".into(),
            detail: "created pane has no terminal identity".into(),
        })?
        .to_owned();
    Ok(Prepared {
        binding: None,
        pane_id,
        terminal_id: Some(terminal_id),
        workspace_id,
        path: Some(
            opened
                .pointer("/result/worktree/path")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(path)
                .to_string(),
        ),
    })
}

/// One Git invocation in `dir`.
struct Git(Vec<String>);

fn git(dir: &Path, args: &[&str]) -> Git {
    Git(["-C".to_string(), dir.display().to_string()]
        .into_iter()
        .chain(args.iter().map(ToString::to_string))
        .collect())
}

impl Git {
    fn run(&self, shell: &dyn Shell) -> Result<crate::shell::Output> {
        shell.run("git", &self.0)
    }

    fn run_ok(&self, shell: &dyn Shell) -> Result<()> {
        shell.run_ok("git", &self.0).map(drop)
    }

    /// Making or removing a checkout can take longer than an ordinary call.
    fn setup_ok(&self, shell: &dyn Shell) -> Result<()> {
        shell.run_setup_ok("git", &self.0).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{Refusal, RetainedKind};
    use crate::hosts::Failure;
    use crate::shell::Fake;

    #[test]
    fn transferred_job_wire_requires_the_exact_execution_owner() {
        use serde_json::json;
        let tree = json!({"repo":"/repo","path":"/repo/tree","branch":"worker","head":"head",
            "identity":{"common":"/repo/.git","gitdir":"/repo/.git/worktrees/worker","generation":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}});
        let binding = json!({"request_id":"a","request":["/repo","worker",null],
            "claim":{"tree":tree,"request_id":"a"},
            "prepared":{"pane_id":"prepared-pane","terminal_id":"prepared-terminal","path":"/repo/tree"}});
        let validity = json!({"version":2,"created_ms":1});
        let launch = json!({"id":"a","preparation":binding,"action":{"type":"job","cmd":["true"],"timeout_ms":10,"idle_timeout_ms":20,"validity":validity},
            "host":"local","cwd":"/repo/tree","pane":null,"terminal":null,"workspace":null,"workspace_name":null,"owner":"owner"});
        let owner = json!({"id":"a","cmd":["true"],"cwd":"/repo/tree","host":"local","owner":"owner","pane":"job-pane","state":"pending",
            "timeout_ms":10,"idle_timeout_ms":20,"validity":validity,
            "startup":{"version":1,"preparation":binding,"scope":"git","checkout":tree}});
        let request = json!({"version":1,"binding":binding,"policy":{"kind":"transfer","launch":launch,"pane":"job-pane","job":owner},"outcome":"possibly_executed"});
        let launch = serde_json::from_value(launch).unwrap();
        let result = json!({"pane":"job-pane"});
        assert!(
            validate_transfer(
                &launch,
                &result,
                &serde_json::from_value(request.clone()).unwrap()
            )
            .is_ok()
        );
        for (field, different) in [
            ("id", json!("other")),
            ("cmd", json!(["false"])),
            ("cwd", json!("/other")),
            ("host", json!("other")),
            ("owner", json!("other")),
            ("pane", json!("other")),
            ("timeout_ms", json!(11)),
            ("idle_timeout_ms", json!(21)),
            ("validity", json!(null)),
            (
                "startup",
                json!({"version":99,"scope":"non_repository","cwd":"/repo/tree"}),
            ),
        ] {
            let mut changed = request.clone();
            changed["policy"]["job"][field] = different;
            assert!(
                validate_transfer(&launch, &result, &serde_json::from_value(changed).unwrap())
                    .is_err(),
                "{field}"
            );
        }
    }

    /// A shell that ends the base fetch at its deadline, and runs every other command
    /// from the scripted fake.
    #[derive(Debug)]
    struct DeadlineFetch(Fake);

    impl Shell for DeadlineFetch {
        fn run(&self, program: &str, args: &[String]) -> Result<crate::shell::Output> {
            let key = std::iter::once(program.to_string())
                .chain(args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ");
            if key.contains(" fetch ") {
                return Err(Error::Deadline("git".into()));
            }
            self.0.run(program, args)
        }
    }

    /// A fetch that hits the command deadline reports the deadline. The cause is not an
    /// unavailable base, because the base never got its chance to resolve.
    #[test]
    fn a_base_fetch_that_hits_the_deadline_reports_the_deadline() {
        let root = crate::temporary::Directory::new().unwrap();
        let repo = root.join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let git = |args: &str| format!("git -C {} {args}", repo.display());
        let fake = Fake::new();
        fake.on("git check-ref-format --branch worker", "");
        fake.on("herdr workspace list", "");
        fake.on(
            &git("rev-parse --path-format=absolute --git-common-dir"),
            &format!("{}/.git", repo.display()),
        );
        fake.on(&git("worktree list --porcelain"), "");
        fake.on_output(
            &git("show-ref --verify --quiet refs/heads/worker"),
            crate::shell::Output {
                status: 1,
                stdout: String::new(),
                stderr: String::new(),
            },
        );
        let shell = DeadlineFetch(fake);
        let ledger = crate::ledger::Ledger::new(root.join("state"));
        crate::jobs::record_request_validity(
            &ledger,
            "deadline",
            Some(crate::jobs::origin_validity(&ledger).unwrap()),
        )
        .unwrap();
        let error = local_once(
            &shell,
            &ledger,
            repo.to_str().unwrap(),
            "worker",
            Some("origin/feature"),
            Some("deadline"),
        )
        .unwrap_err();
        assert!(
            matches!(error.root(), Error::Deadline(_)),
            "the fetch deadline is reported as itself: {error}"
        );
        assert_ne!(
            error.diagnostic().map(|diagnostic| diagnostic.cause),
            Some(Cause::BaseUnavailable),
            "the deadline is not an unavailable base: {error}"
        );
        // The retained record keeps the deadline classification, so a replay of the same
        // request reports the deadline too.
        let retained = error.retained(Operation::Prepare, Some("deadline"));
        assert_eq!(retained.kind, RetainedKind::Deadline);
        assert!(matches!(retained.restore().root(), Error::Deadline(_)));
    }

    /// Only an `origin/<branch>` base names a remote branch this host may fetch, and the
    /// name must not read as an option or carry a path.
    #[test]
    fn only_an_origin_branch_base_names_a_fetchable_branch() {
        assert_eq!(remote_branch("origin/feature"), Some("feature"));
        assert_eq!(remote_branch("origin/feature/sub"), Some("feature/sub"));
        for base in [
            "main",
            "origin/",
            "origin/-x",
            "origin/a..b",
            "origin/a b",
            "origin/a^b",
            "upstream/feature",
            "origin/feature^{commit}",
        ] {
            assert_eq!(remote_branch(base), None, "{base}");
        }
    }

    /// A retained failure keeps its classification, so a replay is still a deadline, a
    /// refusal, or a transport failure, and not an opaque error.
    #[test]
    fn a_retained_failure_keeps_its_classification() {
        let deadline = Error::Deadline("ssh netcup: remote deadline".into()).with_diagnostic(
            Diagnostic::new(Operation::Prepare, Cause::SetupFailed, Context::default()),
        );
        let retained = deadline.retained(Operation::Prepare, Some("request-1"));
        assert_eq!(retained.kind, RetainedKind::Deadline);
        assert_eq!(retained.request_id.as_deref(), Some("request-1"));
        assert!(matches!(
            retained.restore().root(),
            Error::Deadline(_) | Error::Diagnostic { .. }
        ));
        let refusal = Error::Refused {
            code: Refusal::CloneFailed,
            detail: "the peer could not clone the repository".into(),
        };
        let retained = refusal.retained(Operation::Prepare, None);
        assert_eq!(retained.kind, RetainedKind::Refused);
        assert_eq!(retained.refusal, Some(Refusal::CloneFailed));
        assert!(matches!(
            retained.restore().root(),
            Error::Refused { code, .. } if *code == Refusal::CloneFailed
        ));
        let transport = Error::Ssh {
            target: "netcup".into(),
            failure: Failure::Timeout,
            refusal: None,
        };
        let retained = transport.retained(Operation::Prepare, None);
        assert_eq!(retained.kind, RetainedKind::Transport);
        assert_eq!(retained.transport, Some(Failure::Timeout));
        assert!(matches!(
            retained.restore().root(),
            Error::Ssh { failure, .. } if *failure == Failure::Timeout
        ));
    }

    /// The retained record never holds the original error text.
    #[test]
    fn a_retained_failure_never_holds_the_original_text() {
        let error = Error::Invalid("command argv with SECRET_TOKEN failed".into());
        let retained = error.retained(Operation::Prepare, Some("request-2"));
        let text = serde_json::to_string(&retained).unwrap();
        assert!(!text.contains("SECRET_TOKEN"), "{text}");
        assert!(retained.detail_withheld, "{text}");
        assert!(
            retained.restore().to_string().contains("withheld"),
            "{text}"
        );
    }

    /// A receipt holds one outcome. A receipt with both is refused, and a receipt with
    /// neither stays uncertain.
    #[test]
    fn a_receipt_holds_exactly_one_outcome() {
        let request = (PathBuf::from("/repo"), "worker".to_owned(), None);
        let prepared = Prepared {
            binding: None,
            pane_id: Some("w8:p1".into()),
            terminal_id: Some("term_tree".into()),
            workspace_id: None,
            path: Some("/repo/.worktrees/worker".into()),
        };
        let success = PreparationReceipt {
            finished_ms: None,
            validity: None,
            version: None,
            binding: None,
            request: request.clone(),
            prepared: Some(prepared.clone()),
            failure: None,
        };
        assert_eq!(replay("r", &success).unwrap(), prepared);
        let failure = crate::error::RetainedFailure {
            operation: Operation::Prepare,
            diagnostic: None,
            kind: RetainedKind::Other,
            transport: None,
            refusal: None,
            request_id: Some("r".into()),
            detail_withheld: true,
        };
        let recorded = PreparationReceipt {
            finished_ms: None,
            validity: None,
            version: None,
            binding: None,
            request: request.clone(),
            prepared: None,
            failure: Some(failure.clone()),
        };
        let error = replay("r", &recorded).unwrap_err();
        assert!(error.to_string().contains("withheld"), "{error}");
        let contradictory = PreparationReceipt {
            finished_ms: None,
            validity: None,
            version: None,
            binding: None,
            request,
            prepared: Some(prepared),
            failure: Some(failure),
        };
        assert!(
            replay("r", &contradictory)
                .unwrap_err()
                .to_string()
                .contains("contradictory preparation receipt")
        );
        let uncertain = PreparationReceipt {
            finished_ms: None,
            validity: None,
            version: None,
            binding: None,
            request: (PathBuf::from("/repo"), "worker".to_owned(), None),
            prepared: None,
            failure: None,
        };
        assert!(
            replay("r", &uncertain)
                .unwrap_err()
                .to_string()
                .contains("stopped during preparation")
        );
    }
}
