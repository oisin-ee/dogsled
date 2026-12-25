//! CLI orchestration and bounded waits, separate from persisted action policy.

use crate::cli::{Command, WorkArgs};
use crate::error::{Error, Refusal, Result};
use crate::hosts::{ActionFleet, Fleet};
use crate::items::{self, Item};
use crate::jobs::{self, Job};
use crate::ledger::{new_id, now_ms};
use crate::work::{self, Action, Request};
use serde_json::{Value, json};
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

/// One owner for CLI, MCP and explicit-host recovery operations.
pub fn recovery_local(
    shell: &dyn crate::shell::Shell,
    ledger: &crate::ledger::Ledger,
    command: &crate::cli::RecoveryCommand,
) -> Result<Value> {
    use crate::cli::RecoveryCommand;
    use crate::preservation;
    let value = match command {
        RecoveryCommand::List { repo } => serde_json::to_value(
            preservation::list(shell, std::path::Path::new(repo))
                .map_err(|e| Error::Invalid(e.to_string()))?,
        )?,
        RecoveryCommand::Show { id, repo } => serde_json::to_value(
            preservation::show(shell, std::path::Path::new(repo), id)
                .map_err(|e| Error::Invalid(e.to_string()))?,
        )?,
        RecoveryCommand::Restore {
            id,
            repo,
            to,
            branch,
        } => serde_json::to_value(preservation::restore(
            shell,
            ledger,
            std::path::Path::new(repo),
            id,
            std::path::Path::new(to),
            branch.as_deref(),
        )?)?,
    };
    Ok(value)
}

pub fn recovery(
    shell: &dyn crate::shell::Shell,
    ledger: &crate::ledger::Ledger,
    policy: &crate::config::Policy,
    home: &str,
    host: Option<&str>,
    command: &crate::cli::RecoveryCommand,
) -> Result<Value> {
    use crate::cli::RecoveryCommand;
    let Some(host) = host.filter(|host| *host != crate::hosts::LOCAL) else {
        return recovery_local(shell, ledger, command);
    };
    let fleet = ActionFleet::current(shell, ledger, policy, home.into())?;
    let host = fleet.find(host)?;
    if host.is_local() {
        return recovery_local(shell, ledger, command);
    }
    let mut args = vec!["recovery".into()];
    match command {
        RecoveryCommand::List { repo } => {
            args.extend(["list".into(), "--repo".into(), repo.clone()]);
        }
        RecoveryCommand::Show { id, repo } => {
            args.extend(["show".into(), id.clone(), "--repo".into(), repo.clone()]);
        }
        RecoveryCommand::Restore {
            id,
            repo,
            to,
            branch,
        } => {
            args.extend([
                "restore".into(),
                id.clone(),
                "--repo".into(),
                repo.clone(),
                "--to".into(),
                to.clone(),
            ]);
            if let Some(branch) = branch {
                args.extend(["--branch".into(), branch.clone()]);
            }
        }
    }
    fleet.remote(host, &args).map_err(|error| {
        if matches!(error.root(), Error::Parse { .. } | Error::Ssh { failure: crate::hosts::Failure::RemoteCommandFailed | crate::hosts::Failure::UnexpectedOutput, .. }) {
            Error::Invalid(format!("recovery on selected host {} failed: {error}; no local or fleet fallback; ensure the peer supports host recovery", host.label))
        } else { error }
    })
}

pub fn repo_open(
    shell: &dyn crate::shell::Shell,
    ledger: &crate::ledger::Ledger,
    policy: &crate::config::Policy,
    home: &str,
    host: Option<&str>,
    slug: &str,
) -> Result<Value> {
    crate::checkout::slug_origin(slug)?;
    let Some(host) = host.filter(|host| *host != crate::hosts::LOCAL) else {
        return Ok(serde_json::to_value(crate::checkout::open(
            shell,
            ledger,
            home,
            crate::hosts::LOCAL,
            slug,
        )?)?);
    };
    let fleet = ActionFleet::current(shell, ledger, policy, home.into())?;
    let host = fleet.find(host)?;
    if host.is_local() {
        return Ok(serde_json::to_value(crate::checkout::open(
            shell,
            ledger,
            home,
            &host.label,
            slug,
        )?)?);
    }
    // An older peer has no `host repo-open`. Refuse before the call, with a clear reason.
    let capability: crate::node::SnapshotReport = fleet.remote(host, &["snapshot".into()])?;
    if capability.repo_open != Some(crate::checkout::OPEN_VERSION) {
        return Err(Error::Invalid(format!(
            "{} runs a dogsled without `repo open`; nothing was changed there",
            host.label
        )));
    }
    let mut opened: crate::checkout::Opened =
        fleet.remote_setup(host, &["repo-open".into(), "--repo".into(), slug.into()])?;
    opened.host.clone_from(&host.label);
    Ok(serde_json::to_value(opened)?)
}

fn caller() -> Result<String> {
    std::env::var("HERDR_PANE_ID").map_err(|_| Error::Invalid("HERDR_PANE_ID is required".into()))
}

pub fn request(fleet: &Fleet, args: &WorkArgs, action: Action) -> Result<Request> {
    request_with_id(fleet, args, action, new_id())
}

pub(crate) fn request_with_files(
    fleet: &Fleet,
    args: &WorkArgs,
    action: Action,
    files: &[PathBuf],
) -> Result<Request> {
    let inputs = crate::launch_files::Inputs::read(files)?;
    let request = request(fleet, args, action)?;
    inputs.store(fleet.ledger, &request.id)?;
    Ok(request)
}

pub(crate) fn request_with_id(
    fleet: &Fleet,
    args: &WorkArgs,
    action: Action,
    id: String,
) -> Result<Request> {
    // A job request is stamped once, here, at its origin. The stamp never changes, and a
    // retry keeps it byte-identical.
    let action = match action {
        Action::Job {
            cmd,
            timeout_ms,
            idle_timeout_ms,
            ..
        } => Action::Job {
            cmd,
            timeout_ms,
            idle_timeout_ms,
            validity: Some(jobs::origin_validity(fleet.ledger)?),
        },
        action => action,
    };
    let cwd = args.cwd.clone().map_or_else(
        || std::env::current_dir().map(|p| p.display().to_string()),
        Ok,
    )?;
    let repository = if matches!(action, Action::Place) && args.branch.is_none() {
        None
    } else {
        crate::checkout::discover(fleet.shell, &cwd, &fleet.home, args.branch.is_some())?
    };
    let owner = if matches!(action, Action::Place) {
        std::env::var("HERDR_PANE_ID").unwrap_or_default()
    } else {
        caller()?
    };
    let workspace = std::env::var("HERDR_WORKSPACE_ID").ok();
    let workspace_name = if matches!(action, Action::Place) {
        None
    } else {
        Some(work::workspace(
            fleet.shell,
            workspace
                .as_deref()
                .ok_or_else(|| Error::Invalid("HERDR_WORKSPACE_ID is required".into()))?,
        )?)
    };
    let owner_host = crate::inbox::hostname();
    let validity = if matches!(action, Action::Job { .. }) {
        None
    } else {
        Some(jobs::issue_request_validity(
            fleet.ledger,
            &id,
            &owner,
            &owner_host,
        )?)
    };
    Ok(Request {
        id,
        validity,
        action,
        host: args.host.clone(),
        branch: args.branch.clone(),
        base: args.base.clone(),
        cwd,
        repository,
        workspace,
        workspace_name,
        owner,
        owner_host: Some(owner_host),
    })
}

fn wait_ticket(fleet: &Fleet, id: &str) -> Result<Value> {
    loop {
        let tickets = work::queue(fleet.ledger)?;
        let ticket = tickets
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(|| Error::Invalid(format!("unknown ticket {id}")))?;
        match ticket.state.as_str() {
            "admitted" => {
                return ticket
                    .result
                    .clone()
                    .ok_or_else(|| Error::Invalid("missing admission result".into()));
            }
            "failed" | "cancelled" => {
                let error = Error::Invalid(
                    ticket
                        .error
                        .clone()
                        .unwrap_or_else(|| format!("ticket {id} cancelled")),
                );
                return Err(if let Some(diagnostic) = &ticket.diagnostic {
                    error.with_diagnostic(diagnostic.clone())
                } else {
                    error
                });
            }
            _ => (),
        }
        fleet.ledger.budget.pause()?;
    }
}

pub fn wait_job(fleet: &Fleet, id: &str) -> Result<i32> {
    let host = work::job_host(fleet, id)?;
    // A durable job/item or a published job resolved this target. Later failures
    // cannot turn that positive resolution back into an unknown target.
    (|| loop {
        let job: Job = if host.is_local() {
            jobs::get(fleet.ledger, id)?
        } else {
            fleet.remote(&host, &["job".into(), id.into()])?
        };
        if job.ended_ms.is_some() {
            return Ok(job.exit.unwrap_or(2));
        }
        fleet.ledger.budget.pause()?;
    })()
    .map_err(|source| Error::WaitResolved {
        source: Box::new(source),
    })
}

/// Start `request` now, or queue it; never waits. A queued result is
/// `{"queued":true,"id":…, "ticket":…}`, with `retrying` when the first launch failed and the service
/// retries it with backoff.
pub fn start(fleet: &Fleet, request: Request, waiting: bool) -> Result<Value> {
    start_using(fleet, request, waiting, |fleet, request, now| {
        work::submit_current(fleet, request, waiting, now)
    })
}

/// Hand startup to the admission service instead of spending a tool call's budget.
pub(crate) fn start_queued(fleet: &Fleet, request: Request) -> Result<Value> {
    let id = request.id.clone();
    let ticket = work::enqueue(fleet.ledger, request, false, now_ms())?;
    Ok(json!({"queued":true,"id":id,"ticket":ticket}))
}

/// Only for a caller that already owns the request's admission lock.
pub(crate) fn start_locked(fleet: &Fleet, request: Request) -> Result<Value> {
    start_using(fleet, request, false, |fleet, request, now| {
        work::allow_admission(fleet.ledger, request)?;
        if work::waits_behind(fleet, request)? {
            return Ok(None);
        }
        work::perform_current_locked(fleet, request, now)
    })
}

fn start_using(
    fleet: &Fleet,
    request: Request,
    waiting: bool,
    submit: impl FnOnce(&Fleet, &Request, u64) -> Result<Option<Value>>,
) -> Result<Value> {
    let placement = matches!(request.action, Action::Place);
    let request_id = request.id.clone();
    let mut result = match submit(fleet, &request, now_ms()) {
        Ok(Some(result)) => Ok(result),
        Ok(None) => {
            let ticket = work::enqueue(fleet.ledger, request, waiting, now_ms())?;
            Ok(json!({"queued":true,"ticket":ticket}))
        }
        Err(error @ Error::Launch(_)) => {
            let ticket = work::enqueue_retry(fleet.ledger, request, waiting, &error, now_ms())?;
            Ok(json!({"queued":true,"ticket":ticket,"retrying":error.to_string()}))
        }
        Err(error) => Err(error.correlate(Some(&request_id))),
    }?;
    if placement {
        if result["queued"] == true {
            result["request_id"] = json!(request_id);
        }
    } else {
        result["id"] = json!(request_id);
    }
    Ok(result)
}

fn submit(
    fleet: &Fleet,
    args: &WorkArgs,
    action: Action,
    files: &[PathBuf],
    json_output: bool,
) -> Result<ExitCode> {
    let request = request_with_files(fleet, args, action, files)?;
    let job = matches!(request.action, Action::Job { .. });
    let mut result = start(fleet, request, args.wait)?;
    if result["queued"] == true {
        crate::print(true, &result, String::new)?;
        if !args.wait {
            return Ok(ExitCode::from(1));
        }
        let ticket = result["ticket"].as_str().unwrap_or_default().to_owned();
        result = wait_ticket(fleet, &ticket)?;
    }
    crate::print(
        json_output || !matches!(result["host"], Value::Object(_)),
        &result,
        || format!("{result}\n"),
    )?;
    if args.wait && job {
        let id = result["id"]
            .as_str()
            .ok_or_else(|| Error::Invalid("launch returned no id".into()))?;
        return Ok(ExitCode::from(wait_job(fleet, id)? as u8));
    }
    Ok(ExitCode::SUCCESS)
}

/// The launch of a `kind` child with `message`, checked before anything is placed: a profile
/// is for Pi, and a local child's profile must load.
pub fn agent_action(
    fleet: &Fleet,
    kind: String,
    name: String,
    message: String,
    profile: Option<String>,
    host: Option<&str>,
) -> Result<Action> {
    if !work::KINDS.contains(&kind.as_str()) {
        return Err(Error::Invalid(format!(
            "kind {kind} cannot take its task at launch; use one of {}",
            work::KINDS.join(", ")
        )));
    }
    if profile.is_some() && kind != "pi" {
        return Err(Error::Invalid(
            "profiles configure Pi children; omit the profile or use kind pi".into(),
        ));
    }
    // A peer checks its own profiles.
    if let Some(profile) = &profile
        && host.is_none_or(|h| fleet.find(h).is_ok_and(crate::hosts::Host::is_local))
    {
        crate::profiles::load(profile)?;
    }
    if message.trim().is_empty() {
        return Err(Error::Invalid("the task is empty".into()));
    }
    // The launch line holds paths of the host that runs it, so that host checks its length
    // (`launch::agent`, before it creates a pane). The caller's paths say nothing about a peer's.
    Ok(Action::Agent {
        kind,
        name,
        message,
        profile,
    })
}

#[derive(Debug)]
pub(crate) enum CloseTarget {
    /// A local lead. The owner's close prunes its work; an agent's closes only its pane.
    Lead {
        lead: crate::leads::Record,
        owner: bool,
    },
    Saved(crate::close::Closed, String),
    Pane {
        pane: String,
        host: crate::hosts::Host,
        request: Option<crate::preservation::CloseRequest>,
        owned_child: bool,
    },
    /// The owner's close of a vanished local pane that still owns dispatched tasks.
    Owner {
        pane: String,
        host: crate::hosts::Host,
    },
}

/// A close result. The owner's close of a lead also starts the prune of its work.
#[derive(Debug, serde::Serialize)]
pub struct Closing {
    #[serde(flatten)]
    pub closed: crate::close::Closed,
    /// The host label for the text line.
    #[serde(skip)]
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pruning: Option<crate::lead_prune::Pruning>,
    /// The owner's close of a vanished owner pane also starts the release of its tasks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released: Option<crate::owner_prune::Released>,
}

impl Closing {
    fn of(closed: crate::close::Closed, label: String) -> Self {
        Self {
            closed,
            label,
            pruning: None,
            released: None,
        }
    }

    pub fn line(&self) -> String {
        let line = closed_line(&self.closed, &self.label);
        let summary = match (&self.pruning, &self.released) {
            (Some(pruning), _) => pruning.summary(),
            (None, Some(released)) => released.summary(),
            (None, None) => return line,
        };
        format!("{}; {summary}\n", line.trim_end())
    }
}

/// The CLI still runs the close and waits for the result.
pub fn close(
    fleet: &Fleet,
    target: &str,
    host: Option<&str>,
    rerun_teardown: bool,
) -> Result<Closing> {
    let caller = crate::close::Caller::from_env();
    close_target(fleet, target, host, &caller)?.run(fleet, &caller, rerun_teardown)
}

/// The local lead that `target` names. An agent names a lead by its name and closes only its
/// pane; a lead pane it names closes through the pane path, which also closes only the pane.
/// The owner may also name the lead by `lead-<id>`, or by a pane whose terminal does not prove
/// another agent, and the owner's close prunes the lead's work.
fn lead_target(
    fleet: &Fleet,
    target: &str,
    caller: &crate::close::Caller,
) -> Result<Option<CloseTarget>> {
    let Some(lead) = crate::leads::resolve_local(fleet.ledger, target)? else {
        return Ok(None);
    };
    let (panes, terminals) = crate::cleanup::pane_snapshot(fleet.shell)?;
    let owner = caller.is_owner(&panes);
    let named = lead.name == target
        || (owner
            && (target.strip_prefix("lead-") == Some(lead.id.as_str())
                || crate::leads::protects_pane(
                    &lead,
                    target,
                    terminals.get(target).map(String::as_str),
                )));
    Ok(named.then_some(CloseTarget::Lead { lead, owner }))
}

/// Resolve the target without running teardown or removing anything.
pub(crate) fn close_target(
    fleet: &Fleet,
    target: &str,
    host: Option<&str>,
    caller: &crate::close::Caller,
) -> Result<CloseTarget> {
    let request = crate::address::request_id(fleet.ledger, target)?;
    let pane = target;
    // A local lead closes its pane only while the stored terminal still runs there.
    if request.is_none()
        && host.is_none_or(|host| host == crate::hosts::LOCAL)
        && let Some(lead) = lead_target(fleet, target, caller)?
    {
        return Ok(lead);
    }
    let records = items::list(fleet.ledger)?;
    let host_id = host
        .map(|host| -> Result<_> {
            if records.iter().any(|item| item.host == host) {
                Ok(host.to_owned())
            } else {
                Ok(crate::hosts::command_host(fleet, host)?.id)
            }
        })
        .transpose()?;
    let holder = caller
        .pane
        .as_deref()
        .map(|pane| Holder::of(fleet, pane))
        .transpose()?;
    let holder = holder.as_ref();
    let named = if let Some(id) = &request {
        let item = named_child(&records, id, None, holder)
            .filter(|item| item.id == *id)
            .ok_or_else(|| Error::Invalid(format!("no child item for {target}")))?;
        if host_id.as_ref().is_some_and(|host| *host != item.host) {
            return Err(Error::Invalid(format!(
                "{id} belongs to host {}",
                item.host
            )));
        }
        Some(item)
    } else {
        named_child(&records, target, host_id.as_deref(), holder)
    }
    .cloned();
    let records = if named.is_none() && host_id.as_deref().is_none_or(|h| h == crate::hosts::LOCAL)
    {
        close_pane_items(fleet.shell, fleet.ledger, records, pane)?
    } else {
        records
    };
    let named = named.as_ref();
    let saved = match named {
        Some(item) => item.closed_ms.is_some().then_some(item),
        None => holder.and_then(|holder| {
            items::closed_child_on_pane(&records, pane, host_id.as_deref(), |item| {
                holder.holds(item)
            })
        }),
    };
    if let Some(item) = saved {
        let label = fleet.find(&item.host).map_or_else(
            |_| host.unwrap_or(&item.host).to_owned(),
            |host| host.label.clone(),
        );
        return Ok(CloseTarget::Saved(item.saved_close(), label));
    }
    let pane = named.map_or(pane, |item| item.pane.as_str());
    let host = match (host, named) {
        (None, Some(item)) => crate::hosts::request_host(fleet, &item.id, &item.host)?,
        (Some(host), _) => crate::hosts::command_host(fleet, host)?,
        (None, None) => close_host(fleet, pane)?,
    };
    let item = if request.is_some() {
        named
    } else {
        pane_item(&records, &host.id, pane)
    };
    let owned_child = item.is_some_and(|item| {
        item.kind == "agent" && item.closed_ms.is_none() && holder.is_some_and(|h| h.holds(item))
    });
    if item.is_none() && host.is_local() && vanished_owner(fleet, pane, caller)? {
        return Ok(CloseTarget::Owner {
            pane: pane.to_owned(),
            host,
        });
    }
    Ok(CloseTarget::Pane {
        pane: pane.to_owned(),
        host,
        request: item.map(crate::preservation::CloseRequest::of),
        owned_child,
    })
}

/// Whether `pane` is the owner's close of a vanished owner pane: the caller is the owner, the
/// pane is gone from this host, no open lead names it, and it still owns a queued launch or an
/// unsettled task. No provider can release or settle that pane's tasks any more.
fn vanished_owner(fleet: &Fleet, pane: &str, caller: &crate::close::Caller) -> Result<bool> {
    let (panes, _) = crate::cleanup::pane_snapshot(fleet.shell)?;
    Ok(caller.is_owner(&panes)
        && panes.iter().all(|listed| listed.pane_id != pane)
        && crate::leads::resolve_local(fleet.ledger, pane)?.is_none()
        && crate::owner_prune::owns(fleet.ledger, pane, now_ms())?)
}

impl CloseTarget {
    /// The same target for an agent's close, which never prunes a lead's work or releases an
    /// owner's tasks. An agent's harness can run outside Herdr, where its caller has no pane.
    pub(crate) fn for_agent(self) -> Self {
        match self {
            Self::Lead { lead, .. } => Self::Lead { lead, owner: false },
            Self::Owner { pane, host } => Self::Pane {
                pane,
                host,
                request: None,
                owned_child: false,
            },
            other => other,
        }
    }

    pub(crate) fn run(
        self,
        fleet: &Fleet,
        caller: &crate::close::Caller,
        rerun_teardown: bool,
    ) -> Result<Closing> {
        match self {
            Self::Lead { lead, owner: true } => {
                let (closed, pruning) =
                    crate::lead_prune::owner_close(fleet.shell, fleet.ledger, &lead)?;
                Ok(Closing {
                    pruning: Some(pruning),
                    ..Closing::of(closed, crate::hosts::LOCAL.to_owned())
                })
            }
            Self::Lead { lead, owner: false } => Ok(Closing::of(
                crate::close::lead(fleet.shell, fleet.ledger, &lead, caller)?,
                crate::hosts::LOCAL.to_owned(),
            )),
            Self::Saved(closed, label) => Ok(Closing::of(closed, label)),
            Self::Owner { pane, host } => {
                let released = crate::owner_prune::close(fleet.ledger, &pane)?;
                let closed = crate::close::Closed {
                    pane,
                    worktree: None,
                    pane_closed: false,
                    already_closed: false,
                    retained_branch: None,
                    recovery: None,
                };
                Ok(Closing {
                    released: Some(released),
                    ..Closing::of(closed, host.label)
                })
            }
            Self::Pane {
                pane,
                host,
                request,
                ..
            } => {
                let closed = close_item(
                    fleet,
                    &pane,
                    &host,
                    caller,
                    request.as_ref(),
                    rerun_teardown,
                )?;
                Ok(Closing::of(closed, host.label))
            }
        }
    }
}

/// Use the same close checks locally and on the execution host, with the original caller.
pub(crate) fn close_item(
    fleet: &Fleet,
    pane: &str,
    host: &crate::hosts::Host,
    caller: &crate::close::Caller,
    request: Option<&crate::preservation::CloseRequest>,
    rerun_teardown: bool,
) -> Result<crate::close::Closed> {
    let outcome = (|| -> Result<crate::close::Closed> {
        let closed: crate::close::Closed = if host.is_local() {
            crate::close::with_request(
                fleet.shell,
                fleet.ledger,
                pane,
                caller,
                crate::close::Options {
                    guard: crate::close::Guard::Clean,
                    request,
                    rerun_teardown,
                },
                |closed| {
                    items::close_result(fleet.ledger, &host.id, &closed, now_ms())?;
                    Ok(closed)
                },
            )?
        } else {
            let mut args = vec!["close".into(), pane.into()];
            if rerun_teardown {
                args.push("--rerun-teardown".into());
            }
            if let Some(request) = request {
                args.extend([
                    "--preservation-request".into(),
                    serde_json::to_string(request)?,
                ]);
            }
            let closed = fleet.remote_setup(host, &args)?;
            items::close_result(fleet.ledger, &host.id, &closed, now_ms())?;
            closed
        };
        Ok(closed)
    })();
    outcome.map_err(|error| close_failed(fleet.ledger, request, error))
}

/// Failure recording must finish independently of an expired close command.
const CLOSE_RECORD_BUDGET: Duration = Duration::from_secs(5);

/// Retain the close failure without changing which step failed.
pub(crate) fn close_failed(
    ledger: &crate::ledger::Ledger,
    request: Option<&crate::preservation::CloseRequest>,
    error: Error,
) -> Error {
    if let Some(request) = request {
        let mut recording_ledger = ledger.clone();
        recording_ledger.budget =
            crate::budget::Budget::until(crate::budget::Moment::now() + CLOSE_RECORD_BUDGET);
        if let Err(recording) =
            items::close_blocker(&recording_ledger, &request.item, &error.to_string())
        {
            return Error::CloseRecording {
                source: Box::new(error),
                recording: Box::new(recording),
            };
        }
    }
    error
}

pub fn closed_line(closed: &crate::close::Closed, label: &str) -> String {
    let mut line = closed.worktree.as_ref().map_or_else(
        || {
            if closed.already_closed {
                format!("pane {} on {label} was already closed\n", closed.pane)
            } else {
                format!("closed pane {} on {label}\n", closed.pane)
            }
        },
        |tree| {
            format!(
                "closed {} on {label}: removed {} ({})\n",
                closed.pane, tree.path, tree.branch
            )
        },
    );
    if closed.already_closed
        && let Some(branch) = &closed.retained_branch
    {
        line = format!("{}; retained branch {}\n", line.trim_end(), branch.name);
    }
    if let Some(recovery) = &closed.recovery {
        line = format!("{}; {}\n", line.trim_end(), recovery.summary());
    }
    line
}

pub fn stop(fleet: &Fleet, id: &str) -> Result<()> {
    let host = work::job_host(fleet, id)?;
    if host.is_local() {
        jobs::stop(fleet.ledger, fleet.shell, id)
    } else {
        let _: Value = fleet.remote(&host, &["stop".into(), id.into()])?;
        Ok(())
    }
}

/// The newest output of a child or job of the caller, by name, pane, or id, with its captured
/// final reply. Without such an item, any agent on the fleet by name or pane.
pub fn read(fleet: &Fleet, target: &str, host: Option<&str>) -> Result<Value> {
    if let Some(id) = crate::address::request_id(fleet.ledger, target)? {
        return read_request(fleet, &id, host);
    }
    if host.is_some_and(|host| fleet.find(host).is_err()) {
        return read_selected(&ActionFleet::from_fleet(fleet)?, target, host);
    }
    let pinned = host.map(|host| fleet.find(host)).transpose()?;
    if let Some(item) = recorded_item(fleet, target, pinned)? {
        let host = crate::hosts::request_host(fleet, &item.id, &item.host)?;
        return read_on(fleet, item, &host);
    }
    read_selected(&ActionFleet::from_fleet(fleet)?, target, host)
}

fn read_request(fleet: &Fleet, id: &str, host: Option<&str>) -> Result<Value> {
    let owner = std::env::var("HERDR_PANE_ID").ok();
    let item = crate::store::read(fleet.ledger, |tx| crate::tables::item(tx, id))?;
    if item.as_ref().is_some_and(|item| {
        owner
            .as_ref()
            .is_some_and(|owner| *owner != item.owner_pane)
    }) {
        return Err(result_unavailable());
    }
    // A local job has no item: its own record, or its retained copy after release, names it.
    let item = if item.is_some() {
        item
    } else {
        let job = match jobs::get(fleet.ledger, id) {
            Ok(job) => Some(job),
            Err(_) => crate::launch::retained_job(fleet.ledger, id)?,
        };
        if job
            .as_ref()
            .is_some_and(|job| owner.as_ref().is_some_and(|owner| *owner != job.owner))
        {
            return Err(result_unavailable());
        }
        job.map(|job| Item {
            id: job.id,
            kind: "job".into(),
            host: job.host,
            pane: job.pane,
            owner_pane: job.owner,
            ..Item::default()
        })
    };
    if let Some(item) = item {
        let route = crate::hosts::request_host(fleet, id, &item.host)?;
        if host.is_some_and(|host| host != route.id && host != route.label) {
            return Err(Error::Invalid(format!(
                "{id} belongs to host {}",
                route.label
            )));
        }
        return read_on(fleet, item, &route);
    }
    let ticket = work::ticket_for_request(fleet.ledger, id)?.ok_or_else(result_unavailable)?;
    if owner.is_some_and(|owner| owner != ticket.request.owner) {
        return Err(result_unavailable());
    }
    let state = match ticket.state.as_str() {
        "pending" => "queued",
        "admitting" => "starting",
        "failed" | "cancelled" => {
            return Err(Error::Invalid(ticket.error.unwrap_or(ticket.state)));
        }
        _ => return Err(result_unavailable()),
    };
    let selected = crate::admissions::get(fleet.ledger, id)?.and_then(|attempt| attempt.host);
    if let Some(host) = host {
        let requested = crate::hosts::command_host(fleet, host)?;
        if selected
            .as_ref()
            .is_some_and(|route| route.id != requested.id)
            || (selected.is_none()
                && ticket
                    .request
                    .host
                    .as_ref()
                    .is_some_and(|pinned| *pinned != requested.id && *pinned != requested.label))
        {
            return Err(Error::Invalid(format!(
                "{id} is not queued for host {host}"
            )));
        }
    }
    let host = selected.map(|host| host.label).or(ticket.request.host);
    Ok(json!({"id":id,"ticket":ticket.id,"state":state,"host":host}))
}

fn result_unavailable() -> Error {
    Error::Refused {
        code: Refusal::ResultUnavailable,
        detail: jobs::RESULT_UNAVAILABLE.into(),
    }
}

fn recorded_item(
    fleet: &Fleet,
    target: &str,
    pinned: Option<&crate::hosts::Host>,
) -> Result<Option<Item>> {
    let owner = std::env::var("HERDR_PANE_ID").ok();
    let item = items::list(fleet.ledger)?
        .into_iter()
        .rev()
        .filter(|i| owner.as_ref().is_none_or(|o| *o == i.owner_pane))
        .filter(|i| pinned.is_none_or(|h| h.id == i.host))
        .find(|i| i.pane == target || i.name.as_deref() == Some(target));
    if item.is_none() && target.starts_with("r-") {
        // Execution IDs are immutable. Never reinterpret one as a replacement agent.
        return Err(result_unavailable());
    }
    Ok(item)
}

fn read_selected(fleet: &ActionFleet, target: &str, host: Option<&str>) -> Result<Value> {
    let pinned = host.map(|host| fleet.find(host)).transpose()?;
    if let Some(item) = recorded_item(fleet, target, pinned)? {
        let host = fleet.find(&item.host)?.clone();
        return read_on(fleet, item, &host);
    }
    let found = crate::inbox::resolve(fleet, target, host).map_err(|error| {
        if matches!(error.root(), Error::Invalid(detail) if detail.starts_with("no agent named or in pane")) {
            Error::Refused { code: Refusal::ResultUnavailable, detail: jobs::RESULT_UNAVAILABLE.into() }
        } else { error }
    })?;
    let item = Item {
        kind: "agent".into(),
        host: found.host.id.clone(),
        pane: found.agent.pane,
        name: found.agent.name,
        ..Item::default()
    };
    read_on(fleet, item, &found.host)
}

fn read_on(fleet: &Fleet, item: Item, host: &crate::hosts::Host) -> Result<Value> {
    let tail = if item.kind == "agent" && item.closed_ms.is_some() {
        String::new()
    } else if item.kind == "job" && host.is_local() && jobs::expired(fleet.ledger, &item.id)? {
        // The job's output expired: the reader is told, and the read never fails.
        jobs::OUTPUT_EXPIRED.to_owned()
    } else {
        match crate::watchdog::item_tail(fleet, &item, host) {
            Err(error)
                if item.kind == "job"
                    && !host.is_local()
                    && matches!(
                        error.root(),
                        Error::Ssh {
                            refusal: Some(Refusal::UnknownJob),
                            ..
                        }
                    ) =>
            {
                // The owner item survives remote retention; nothing runs again.
                jobs::OUTPUT_EXPIRED.to_owned()
            }
            result => result?,
        }
    };
    let mut value = json!({
        "name": item.name,
        "kind": item.kind,
        "host": host.label,
        "pane": item.pane,
        "closed": item.closed_ms.is_some(),
        "reply": item.reply.map(|r| r.text),
        "orphan_reply": item.orphan_reply.map(|r| r.text),
        "recovery": item.recovery,
        "close_blocker": item.resource_close_reason,
        "tail": tail,
    });
    if item.closed_ms.is_none() && items::close_request_pending(fleet.ledger, &item.id)? {
        value["closing"] = json!(true);
    }
    if item.kind == "agent"
        && !item.id.is_empty()
        && let Some(unit) = crate::admissions::get(fleet.ledger, &item.id)?.and_then(|a| a.unit)
    {
        let origin = &unit.origin;
        let attempts = crate::admissions::owned(fleet.ledger, &unit.execution.owner_id)?;
        let mut related: Vec<_> = attempts
            .into_iter()
            .filter_map(|attempt| attempt.unit)
            .filter(|attempt| {
                attempt.origin.session_id == origin.session_id
                    && attempt.origin.unit_id == origin.unit_id
            })
            .collect();
        related.sort_unstable_by_key(|attempt| attempt.origin.revision);
        if let Some(previous) = related
            .iter()
            .rfind(|a| a.origin.revision < origin.revision)
        {
            value["previous"] = json!(previous.execution.request_id);
        }
        if let Some(next) = related.iter().find(|a| a.origin.revision > origin.revision) {
            value["next"] = json!(next.execution.request_id);
        }
    }
    Ok(value)
}

fn place(
    fleet: &Fleet,
    resume: Option<&str>,
    args: &WorkArgs,
    json_output: bool,
) -> Result<ExitCode> {
    let id = resume.map_or_else(new_id, str::to_owned);
    eprintln!("placement request {id}");
    let outcome = (|| {
        let request = if resume.is_some() {
            work::resume_placement(fleet.ledger, &id)?
        } else {
            request_with_id(fleet, args, Action::Place, id.clone())?
        };
        let mut result = start(fleet, request, args.wait)?;
        if result["queued"] == true && args.wait {
            crate::print(true, &result, String::new)?;
            result = wait_ticket(fleet, result["ticket"].as_str().unwrap_or_default())?;
        }
        Ok::<_, Error>(result)
    })();
    match outcome {
        Ok(result) => {
            let pending = result["queued"] == true || result["status"] == "pending_release";
            crate::print(true, &result, String::new)?;
            Ok(ExitCode::from(u8::from(pending)))
        }
        Err(error) if args.wait && matches!(error.root(), Error::Deadline(_)) => {
            if json_output {
                crate::print(
                    true,
                    &json!({"request_id":id,"status":"waiting",
                    "deadline":true,"error":error.to_string()}),
                    String::new,
                )?;
            } else {
                println!("still running");
            }
            Ok(ExitCode::from(124))
        }
        Err(error) => {
            if json_output {
                let mut result = json!({"request_id":id,"error":error.to_string(),
                    "deadline":matches!(error.root(), Error::Deadline(_))});
                if let Some(diagnostic) = error.diagnostic() {
                    result["diagnostic"] = json!(diagnostic);
                }
                if let Error::Refused { code, .. } = error.root() {
                    result["code"] = json!(code.code());
                }
                crate::print(true, &result, String::new)?;
            } else {
                eprintln!("placement request {id}: {error}");
            }
            Ok(error.exit_code())
        }
    }
}

pub fn dispatch(fleet: &Fleet, command: Command, json_output: bool) -> Result<ExitCode> {
    match command {
        Command::RetirePreparation {
            request_id,
            host,
            reason,
            cleanup,
        } => {
            let result = crate::preparation_retirement::retire(
                fleet,
                &request_id,
                host.as_deref(),
                &reason,
                cleanup,
            )?;
            crate::print(true, &result, String::new)?;
            Ok(if result["status"] == "retired" {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        Command::Place {
            resume,
            host,
            branch,
            base,
            repo,
            wait,
            max,
        } => place(
            fleet,
            resume.as_deref(),
            &WorkArgs {
                host,
                branch,
                base,
                cwd: repo,
                wait,
                max,
            },
            json_output,
        ),
        Command::Run {
            placement,
            files,
            timeout,
            idle_timeout,
            cmd,
        } => submit(
            fleet,
            &placement,
            Action::Job {
                cmd,
                timeout_ms: timeout,
                idle_timeout_ms: idle_timeout,
                validity: None,
            },
            &files,
            json_output,
        ),
        Command::Agent {
            kind,
            name,
            message,
            message_file,
            profile,
            placement,
        } => {
            let message = crate::inbox::message_text(message, message_file)?;
            let action = agent_action(
                fleet,
                kind,
                name,
                message,
                profile,
                placement.host.as_deref(),
            )?;
            submit(fleet, &placement, action, &[], true)
        }
        Command::Read { target, host } => {
            let read = read(fleet, &target, host.as_deref())?;
            crate::print(json_output, &read, || read_text(&read))?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Machine(command) => {
            machine(fleet.shell, command, json_output)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Profiles => {
            let profiles = crate::profiles::list()?;
            crate::print(json_output, &profiles, || {
                crate::profiles::render(&profiles)
            })?;
            Ok(ExitCode::SUCCESS)
        }
        command => cleanup_command(fleet, command, json_output),
    }
}

fn cleanup_command(fleet: &Fleet, command: Command, json_output: bool) -> Result<ExitCode> {
    match command {
        Command::Doctor { host } => {
            let host = crate::hosts::command_host(fleet, host.as_deref().unwrap_or("local"))?;
            let plan = if host.is_local() {
                crate::cleanup::doctor(&fleet.node(), now_ms())?
            } else {
                fleet.remote_setup(&host, &["doctor".into()])?
            };
            crate::print(json_output, &plan, || crate::cleanup::render(&plan))?;
        }
        Command::Prune {
            host,
            yes,
            path,
            classes,
        } => {
            let host = crate::hosts::command_host(fleet, host.as_deref().unwrap_or("local"))?;
            // A local path may be relative; another host's path means nothing here.
            let path = match path {
                Some(path) if host.is_local() => {
                    Some(std::path::absolute(&path)?.display().to_string())
                }
                Some(path) if !std::path::Path::new(&path).is_absolute() => {
                    return Err(Error::Invalid(format!(
                        "--path {path}: give the absolute path on {}",
                        host.label
                    )));
                }
                path => path,
            };
            let mut plan: crate::cleanup::Plan = if host.is_local() {
                crate::cleanup::doctor(&fleet.node(), now_ms())?
            } else {
                fleet.remote_setup(&host, &["doctor".into()])?
            };
            if let Some(path) = &path {
                if host.is_local() {
                    plan.retain_checkout(path, &classes, crate::worktree::same)?;
                } else {
                    plan.retain_checkout(path, &classes, |a, b| {
                        std::path::Path::new(a) == std::path::Path::new(b)
                    })?;
                }
            } else {
                plan.entries
                    .retain(|e| classes.is_empty() || classes.contains(&e.class));
            }
            crate::print(json_output, &plan, || crate::cleanup::render(&plan))?;
            if !yes {
                eprint!("Remove these eligible entries? [y/N] ");
                std::io::stderr().flush()?;
                let mut answer = String::new();
                std::io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim(), "y" | "Y" | "yes") {
                    return Ok(ExitCode::SUCCESS);
                }
            }
            let applied = crate::commands::prune(fleet, &host, &plan, now_ms())?;
            crate::print(json_output, &applied, || applied.render())?;
            if !applied.failures.is_empty() {
                return Ok(ExitCode::from(2));
            }
        }
        Command::Track { host, pane, name } => {
            let host = crate::hosts::command_host(fleet, &host)?;
            let item = Item {
                id: new_id(),
                kind: "agent".into(),
                host: host.id.clone(),
                pane,
                owner_pane: caller()?,
                name,
                created_ms: now_ms(),
                closed_ms: None,
                ..Item::default()
            };
            items::record(fleet.ledger, item.clone())?;
            if host.is_local() {
                crate::watchdog::register_parent(fleet.ledger, fleet.shell, &item.pane)?;
            } else {
                let _: bool = fleet.remote(&host, &["parent".into(), item.pane.clone()])?;
            }
            crate::print(true, &item, String::new)?;
        }
        Command::Close {
            pane,
            host,
            rerun_teardown,
        } => {
            let closing = close(fleet, &pane, host.as_deref(), rerun_teardown)?;
            crate::print(json_output, &closing, || closing.line())?;
        }
        cmd @ Command::Restart { .. } => return crate::restart::cli(fleet, cmd, json_output),
        command => return inspect(fleet, command, json_output),
    }
    Ok(ExitCode::SUCCESS)
}

pub fn read_text(read: &Value) -> String {
    let text = |key: &str| read[key].as_str().unwrap_or_default().to_owned();
    if let Some(state) = read["state"].as_str() {
        return format!("{} {state} (ticket {})\n", text("id"), text("ticket"));
    }
    let mut out = format!(
        "{} {} on {}{}\n",
        read["name"].as_str().unwrap_or(&text("pane")),
        text("pane"),
        text("host"),
        if read["closed"] == true {
            " (closed)"
        } else {
            ""
        }
    );
    if let Some(reply) = read["reply"].as_str() {
        out.push_str("--- final reply ---\n");
        out.push_str(reply);
        out.push_str("\n--- end final reply ---\n");
    }
    if let Some(reason) = read["close_blocker"].as_str() {
        out.push_str(reason);
        out.push('\n');
    }
    if let Some(id) = read["recovery"]["id"].as_str() {
        out.push_str("saved (recovery ");
        out.push_str(id);
        out.push_str(")\n");
    }
    if let Some(reply) = read["orphan_reply"].as_str() {
        out.push_str("--- stopped orphan reply (not task completion) ---\n");
        out.push_str(reply);
        out.push('\n');
    }
    out.push_str(&text("tail"));
    out.push('\n');
    out
}

/// Exact IDs win. A reused name still selects the live child rather than its predecessor.
/// The calling agent's hold on recorded children.
struct Holder<'a> {
    pane: &'a str,
    /// The caller's live session, read only when a claim names the caller's pane.
    session: Option<String>,
    custodies: Vec<crate::custody::Custody>,
}

impl<'a> Holder<'a> {
    fn of(fleet: &Fleet, pane: &'a str) -> Result<Self> {
        let custodies = crate::custody::list(fleet.ledger)?;
        let session = custodies
            .iter()
            .any(|record| !record.claims.is_empty() && record.custodian_pane == pane)
            .then(|| crate::inbox::local_agent(fleet.shell, pane).ok())
            .flatten()
            .and_then(|agent| agent.agent_session);
        Ok(Self {
            pane,
            session,
            custodies,
        })
    }

    /// Whether the caller answers for `item`. Its origin owner does, until a claim moves the
    /// custody. Then the claiming custodian does while its recorded session is the live one,
    /// the rule that delivery and restart use. A reused pane never inherits a claimed child.
    fn holds(&self, item: &Item) -> bool {
        let custodian = match self.custodies.iter().find(|record| record.item == item.id) {
            Some(record) if !record.claims.is_empty() => {
                crate::inbox::custodian_of(&self.custodies, item)
            }
            _ => crate::inbox::Custodian {
                pane: item.owner_pane.clone(),
                session: None,
            },
        };
        crate::inbox::holds(&custodian, self.pane, self.session.as_deref())
    }
}

fn named_child<'a>(
    items: &'a [Item],
    target: &str,
    host: Option<&str>,
    holder: Option<&Holder<'_>>,
) -> Option<&'a Item> {
    let eligible = || {
        items.iter().rev().filter(|item| {
            // An open job resolves by name or ID, as before. Only an agent's close replays.
            (item.kind == "agent" || item.closed_ms.is_none())
                && !item.pane.is_empty()
                && host.is_none_or(|host| host == item.host)
                && match holder {
                    Some(holder) => holder.holds(item),
                    None => item.closed_ms.is_none(),
                }
        })
    };
    eligible().find(|item| item.id == target).or_else(|| {
        eligible()
            .filter(|item| item.name.as_deref() == Some(target))
            .min_by_key(|item| (item.closed_ms.is_some(), std::cmp::Reverse(item.created_ms)))
    })
}

/// For a bare pane address, do not replay or route through an earlier local terminal.
/// A request ID, unlike a bare pane address, still addresses its own saved result.
/// The item a close of `pane` on `host` names: its open item, else its latest one.
fn pane_item<'a>(records: &'a [Item], host: &str, pane: &str) -> Option<&'a Item> {
    records
        .iter()
        .rev()
        .filter(|item| item.host == host && item.pane == pane)
        .min_by_key(|item| item.closed_ms.is_some())
}

/// The close request of this host's own item on `pane`. A peer that never recorded the child
/// sends no request, so its close names the same item as a close run on this host.
pub(crate) fn local_pane_request(
    shell: &dyn crate::shell::Shell,
    ledger: &crate::ledger::Ledger,
    pane: &str,
) -> Result<Option<crate::preservation::CloseRequest>> {
    let records = close_pane_items(shell, ledger, items::list(ledger)?, pane)?;
    Ok(pane_item(&records, crate::hosts::LOCAL, pane).map(crate::preservation::CloseRequest::of))
}

fn close_pane_items(
    shell: &dyn crate::shell::Shell,
    ledger: &crate::ledger::Ledger,
    items: Vec<Item>,
    pane: &str,
) -> Result<Vec<Item>> {
    if !items
        .iter()
        .any(|item| item.host == crate::hosts::LOCAL && item.pane == pane)
        || !crate::launch::launched(ledger, pane)?
    {
        return Ok(items);
    }
    let current = crate::launch::terminal(shell, pane).ok();
    let mut matching = Vec::new();
    for item in items {
        if item.host != crate::hosts::LOCAL
            || item.pane != pane
            || crate::launch::item_owns_pane(ledger, &item.id, pane, current.as_deref())?
        {
            matching.push(item);
        }
    }
    Ok(matching)
}

/// Pane IDs repeat across hosts, so more than one matching host is ambiguous.
fn close_host(fleet: &Fleet, pane: &str) -> Result<crate::hosts::Host> {
    let items = items::list(fleet.ledger)?;
    let matching: Vec<_> = items.iter().filter(|item| item.pane == pane).collect();
    let hosts: std::collections::BTreeSet<_> =
        matching.iter().map(|item| item.host.as_str()).collect();
    match hosts.len() {
        0 => crate::hosts::command_host(fleet, "local"),
        1 => {
            let item = matching[0];
            crate::hosts::request_host(fleet, &item.id, &item.host)
        }
        _ => Err(Error::Invalid(format!(
            "pane {pane} has open items on {}; pass --host",
            hosts.into_iter().collect::<Vec<_>>().join(", ")
        ))),
    }
}

/// Stream job output, translating remote retention only for an owner-held job.
fn logs(fleet: &Fleet, id: &str, follow: bool) -> Result<()> {
    let host = work::job_host(fleet, id)?;
    let owned_remote_job = !host.is_local()
        && items::list(fleet.ledger)?
            .iter()
            .any(|item| item.kind == "job" && item.id == id && item.host == host.id);
    let mut offset = 0;
    loop {
        let chunk = if host.is_local() {
            jobs::logs(fleet.ledger, id, offset)?
        } else {
            match fleet.remote(
                &host,
                &[
                    "logs".into(),
                    id.to_owned(),
                    "--offset".into(),
                    offset.to_string(),
                ],
            ) {
                Err(error)
                    if owned_remote_job
                        && matches!(
                            error.root(),
                            Error::Ssh {
                                refusal: Some(Refusal::UnknownJob),
                                ..
                            }
                        ) =>
                {
                    jobs::expired_chunk(offset)
                }
                result => result?,
            }
        };
        if chunk.expired {
            writeln!(std::io::stdout(), "{}", jobs::OUTPUT_EXPIRED)?;
            std::io::stdout().flush()?;
            break;
        }
        std::io::stdout().write_all(&chunk.bytes)?;
        std::io::stdout().flush()?;
        offset = chunk.next;
        if chunk.bytes.is_empty() {
            if !follow || chunk.done {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}

/// What `published_inventory` reads.
pub(crate) fn inventory_select() -> crate::observation::ipc::Select {
    crate::observation::ipc::Select::views(
        crate::observation::read::INVENTORY
            .into_iter()
            .chain(["jobs", "active_jobs"]),
    )
}

pub(crate) fn published_inventory(
    published: &crate::observation::Published,
    command: Command,
    json_output: bool,
) -> Result<ExitCode> {
    crate::observation::read::report(published, None);
    match command {
        Command::Items { owner } => {
            let output = crate::observation::read::inventory(published, owner.as_deref())?;
            crate::print(json_output, &output, || format!("{output}\n"))?;
        }
        Command::Ps { all } => {
            let jobs: Vec<jobs::Job> = crate::observation::read::view(
                published,
                if all { "jobs" } else { "active_jobs" },
            )?;
            crate::print(json_output, &jobs, || {
                jobs.iter()
                    .map(|j| {
                        format!(
                            "{} {} {} exit={} {}",
                            j.id,
                            j.host,
                            j.state,
                            j.exit.map_or_else(|| "-".into(), |e| e.to_string()),
                            j.cmd.join(" ")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n"
            })?;
        }
        _ => {
            return Err(Error::Invalid(
                "expected published inventory command".into(),
            ));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn inspect(fleet: &Fleet, command: Command, json_output: bool) -> Result<ExitCode> {
    match command {
        command @ (Command::Items { .. } | Command::Ps { .. }) => {
            return published_inventory(
                &crate::observation::ipc::Client::at(&fleet.ledger.dir)
                    .current(&inventory_select())?,
                command,
                json_output,
            );
        }
        Command::Cancel { ticket } => {
            let result = work::cancel(fleet.ledger, &ticket)?;
            crate::print(json_output, &result, || {
                if result["status"] == "too_late" {
                    format!("Too late: ticket {ticket} already admitted; result preserved\n")
                } else {
                    format!(
                        "Cancelled future admission for ticket {ticket}; execution outcome: {}\n",
                        result["outcome"]
                    )
                }
            })?;
            if result["status"] == "too_late" {
                return Ok(ExitCode::from(2));
            }
        }
        Command::Retry { host } => {
            return crate::observation::peers::retry_command(fleet, &host, json_output);
        }
        Command::Stop { id } => stop(fleet, &id)?,
        Command::EndLostJob { id } => {
            let job = jobs::end_unrecorded(fleet.ledger, fleet.shell, &id)?;
            crate::print(json_output, &job, || {
                format!(
                    "ended job {id}: {}\n",
                    job.reason.as_deref().unwrap_or_default()
                )
            })?;
        }
        Command::Wait { id, .. } => return Ok(ExitCode::from(wait_job(fleet, &id)? as u8)),
        Command::Logs { id, follow } => logs(fleet, &id, follow)?,
        _ => return Err(Error::Invalid("unexpected command dispatcher".into())),
    }
    Ok(ExitCode::SUCCESS)
}

pub fn exec(
    ledger: &crate::ledger::Ledger,
    shell: &dyn crate::shell::Shell,
    id: &str,
    cmd: &[String],
    timeout_ms: Option<u64>,
    idle_timeout_ms: Option<u64>,
    job_validity: Option<u32>,
) -> Result<ExitCode> {
    jobs::validate_id(id)?;
    // The wrapper names the protocol it speaks. A wrapper that speaks another version
    // never starts new execution.
    if let Some(version) = job_validity
        && version != jobs::VALIDITY_PROTOCOL_VERSION
    {
        return Err(Error::Refused {
            code: crate::error::Refusal::JobValidityUnsupported,
            detail: crate::error::Refusal::JobValidityUnsupported
                .message()
                .to_owned(),
        });
    }
    // A job runs only from its claim. A missing record is refused here, and so is an
    // unreadable one: no process, no log, and no pane exist for a job nobody claimed.
    let job = jobs::record(ledger, id)?
        .ok_or_else(|| Error::Invalid(format!("job {id} has no claim to run")))?;
    // The requested id names the record. A record that embeds another id is not this job's
    // claim, and it never reaches the execution lock.
    if job.id != id {
        return Err(Error::Invalid(format!(
            "job {id} claim belongs to job {}",
            job.id
        )));
    }
    // The claim carries the command. A wrapper that names one must name the same one.
    if !cmd.is_empty() && job.cmd != cmd {
        return Err(Error::Invalid(
            "exec command differs from the launch record".into(),
        ));
    }
    // The claim carries the job's options. A request that names different ones asks for a
    // different job, and is refused.
    for (requested, claimed) in [
        (timeout_ms, job.timeout_ms),
        (idle_timeout_ms, job.idle_timeout_ms),
    ] {
        if requested.is_some() && requested != claimed {
            return Err(Error::Invalid(
                "exec options differ from the launch record".into(),
            ));
        }
    }
    Ok(ExitCode::from(jobs::exec(ledger, shell, id, &job)? as u8))
}

fn machine(
    shell: &dyn crate::shell::Shell,
    command: crate::cli::MachineCommand,
    json_output: bool,
) -> Result<()> {
    use crate::cli::MachineCommand as M;
    use crate::machines;
    let line = |m: &machines::Machine| {
        format!(
            "{} {} {}{}\n",
            m.label,
            m.target,
            m.id,
            if m.enabled { "" } else { " (disabled)" }
        )
    };
    match command {
        M::List => {
            let all = machines::list(shell)?;
            crate::print(json_output, &all, || all.iter().map(line).collect())
        }
        M::Rename { machine, label } => {
            let m = machines::rename(shell, &machine, &label)?;
            crate::print(json_output, &m, || line(&m))
        }
        M::Enable { machine } => {
            let m = machines::set_enabled(shell, &machine, true)?;
            crate::print(json_output, &m, || line(&m))
        }
        M::Disable { machine } => {
            let m = machines::set_enabled(shell, &machine, false)?;
            crate::print(json_output, &m, || line(&m))
        }
        M::Reconnect { machine } => {
            let pane = machines::reconnect(shell, &machine)?;
            let value = serde_json::json!({ "pane": pane });
            crate::print(json_output, &value, || {
                format!("Reconnecting {machine} in {pane}; answer its prompts there.\n")
            })
        }
        M::Add { target, label } => {
            let pane = machines::add(shell, &target, label.as_deref())?;
            let value = serde_json::json!({ "pane": pane });
            crate::print(json_output, &value, || {
                format!("Adding {target} in {pane}; answer its prompts there.\n")
            })
        }
    }
}
