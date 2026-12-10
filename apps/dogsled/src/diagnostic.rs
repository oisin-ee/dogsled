//! Credential-safe operation diagnostics. Peer text never becomes a message.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Prepare,
    Checkout,
    Launch,
    Reserve,
    Close,
    Other,
}

impl Operation {
    pub fn from_args(args: &[String]) -> Self {
        match args.first().map(String::as_str) {
            Some("prepare" | "prepared" | "preparation-lookup") => Self::Prepare,
            Some("checkout") => Self::Checkout,
            Some("launch") => Self::Launch,
            Some("reserve" | "placement-finished") => Self::Reserve,
            Some("close") => Self::Close,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    BaseUnavailable,
    BranchExists,
    WorkspaceOccupied,
    CheckoutIdentityMismatch,
    CloneFailed,
    SetupFailed,
    /// The preparation failed and its outcome could not be recorded. The intent stays
    /// uncertain, so this cause says so instead of naming a preparation failure.
    OutcomeUnrecorded,
    ExecutionDirectoryMissing,
    CheckoutUnavailable,
    RequestChanged,
    ProtocolUnsupported,
    PreparationBindingMissing,
    PreparationBindingMismatch,
    PreparationHeld,
    PreparationInterrupted,
    PreparationContradictory,
    LaunchReceiptMissing,
    LaunchReceiptMismatch,
    JobClaimUnresolved,
    JobClaimExists,
    PaneUnavailable,
    PaneIdentityMismatch,
    PaneBusy,
    CheckoutHeld,
    WorkspaceUnavailable,
    BranchInvalid,
    ProfileInvalid,
    CommandTooLong,
    StartupUncertain,
    LaunchRefused,
    InvalidRequest,
    ValidityUnprovable,
    RequestExpired,
    RequestFromFuture,
    ValidityClockUnavailable,
    IoFailed,
    StateFailed,
    InvalidPayload,
    ConfigInvalid,
    CommandFailed,
    HerdrUnavailable,
    Unavailable,
}

impl Cause {
    fn is_common(self) -> bool {
        !matches!(
            self,
            Self::BaseUnavailable
                | Self::BranchExists
                | Self::WorkspaceOccupied
                | Self::CloneFailed
                | Self::SetupFailed
                | Self::OutcomeUnrecorded
                | Self::CheckoutHeld
        )
    }

    fn message(self) -> &'static str {
        match self {
            Self::ExecutionDirectoryMissing => "execution directory does not exist",
            Self::CheckoutUnavailable => {
                "checkout is missing, unreadable, or has no captured identity"
            }
            Self::RequestChanged => "request identity or ownership changed",
            Self::ProtocolUnsupported => "unsupported launch or preparation protocol",
            Self::PreparationBindingMissing => {
                "preparation receipt is missing its binding; claim remains held"
            }
            Self::PreparationBindingMismatch => {
                "preparation binding changed; ownership remains unresolved"
            }
            Self::PreparationHeld => {
                "preparation disposition remains held; execution is prohibited"
            }
            Self::PreparationInterrupted => {
                "request stopped during preparation; inspect this host before resubmitting"
            }
            Self::PreparationContradictory => {
                "request has a contradictory preparation receipt; inspect this host"
            }
            Self::LaunchReceiptMissing => {
                "final launch receipt disappeared or has no dispatch evidence"
            }
            Self::LaunchReceiptMismatch => {
                "saved launch receipt does not match this request, host, command, or pane"
            }
            Self::JobClaimUnresolved => {
                "job has an unresolved claim; inspect that host before resubmitting"
            }
            Self::JobClaimExists => {
                "job has a claim but no saved launch receipt; inspect that host before resubmitting"
            }
            Self::PaneUnavailable => "launch pane or terminal identity is unavailable",
            Self::PaneIdentityMismatch => "launch terminal changed; refusing to take it over",
            Self::PaneBusy => "pane is busy or belongs to another agent; refusing to take it over",
            Self::CheckoutHeld => "checkout is held",
            Self::WorkspaceUnavailable => "caller workspace name or root pane is unavailable",
            Self::BranchInvalid => "requested branch name is invalid",
            Self::ProfileInvalid => "agent profile is invalid or incompatible with the launch",
            Self::CommandTooLong => "agent command exceeds the launch line budget",
            Self::StartupUncertain => {
                "startup outcome is unknown; inspect this host before resubmitting"
            }
            Self::LaunchRefused => "native agent startup refused the launch",
            Self::InvalidRequest => "launch request is invalid",
            Self::ValidityUnprovable => "request validity is unprovable",
            Self::RequestExpired => "request expired; submit a new request",
            Self::RequestFromFuture => "request creation time is ahead of this host clock",
            Self::ValidityClockUnavailable => "request validity clock is unavailable",
            Self::IoFailed => "host filesystem operation failed",
            Self::StateFailed => "host state could not be read or written",
            Self::InvalidPayload => "request or retained state has an invalid payload",
            Self::ConfigInvalid => "repository or host configuration is invalid",
            Self::CommandFailed => "host command failed",
            Self::HerdrUnavailable => "no Herdr server is reachable on this host",
            Self::BaseUnavailable => {
                "requested base unavailable; provide a commit available on the selected host"
            }
            Self::BranchExists => "branch exists; omit --base",
            Self::WorkspaceOccupied => {
                "workspace occupied; inspect the selected host before resubmitting"
            }
            Self::CheckoutIdentityMismatch => {
                "checkout identity mismatch; inspect the selected checkout"
            }
            Self::CloneFailed => {
                "the peer could not clone the repository; check repository access on the selected host"
            }
            Self::SetupFailed => {
                "repository setup command failed; inspect setup on the selected host"
            }
            Self::OutcomeUnrecorded => {
                "the preparation failed and its cause was not recorded; \
                 inspect this host before resubmitting"
            }
            Self::Unavailable => "remote command failed",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::ExecutionDirectoryMissing => "execution_directory_missing",
            Self::CheckoutUnavailable => "checkout_unavailable",
            Self::RequestChanged => "request_changed",
            Self::ProtocolUnsupported => "protocol_unsupported",
            Self::PreparationBindingMissing => "preparation_binding_missing",
            Self::PreparationBindingMismatch => "preparation_binding_mismatch",
            Self::PreparationHeld => "preparation_held",
            Self::PreparationInterrupted => "preparation_interrupted",
            Self::PreparationContradictory => "preparation_contradictory",
            Self::LaunchReceiptMissing => "launch_receipt_missing",
            Self::LaunchReceiptMismatch => "launch_receipt_mismatch",
            Self::JobClaimUnresolved => "job_claim_unresolved",
            Self::JobClaimExists => "job_claim_exists",
            Self::PaneUnavailable => "pane_unavailable",
            Self::PaneIdentityMismatch => "pane_identity_mismatch",
            Self::PaneBusy => "pane_busy",
            Self::CheckoutHeld => "checkout_held",
            Self::WorkspaceUnavailable => "workspace_unavailable",
            Self::BranchInvalid => "branch_invalid",
            Self::ProfileInvalid => "profile_invalid",
            Self::CommandTooLong => "command_too_long",
            Self::StartupUncertain => "startup_uncertain",
            Self::LaunchRefused => "launch_refused",
            Self::InvalidRequest => "invalid_request",
            Self::ValidityUnprovable => "validity_unprovable",
            Self::RequestExpired => "request_expired",
            Self::RequestFromFuture => "request_from_future",
            Self::ValidityClockUnavailable => "validity_clock_unavailable",
            Self::IoFailed => "io_failed",
            Self::StateFailed => "state_failed",
            Self::InvalidPayload => "invalid_payload",
            Self::ConfigInvalid => "config_invalid",
            Self::CommandFailed => "command_failed",
            Self::HerdrUnavailable => "herdr_unavailable",
            Self::BaseUnavailable => "base_unavailable",
            Self::BranchExists => "branch_exists",
            Self::WorkspaceOccupied => "workspace_occupied",
            Self::CheckoutIdentityMismatch => "checkout_identity_mismatch",
            Self::CloneFailed => "clone_failed",
            Self::SetupFailed => "setup_failed",
            Self::OutcomeUnrecorded => "outcome_unrecorded",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Occupancy {
    Path,
    Locked,
    MainCheckout,
    OpenWorkspace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HolderKind {
    Process,
    Job,
    Pane,
    Lead,
    Caller,
    Launch,
    Lock,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub kind: HolderKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
}

impl Holder {
    pub fn new(kind: HolderKind) -> Self {
        Self {
            kind,
            pid: None,
            job: None,
            pane: None,
        }
    }

    pub fn pane(kind: HolderKind, pane: &str) -> Self {
        Self {
            pane: Some(pane.into()),
            ..Self::new(kind)
        }
    }

    fn remote(value: &serde_json::Value) -> Option<Self> {
        let kind = serde_json::from_value(value.get("kind")?.clone()).ok()?;
        Some(Self {
            kind,
            pid: value["pid"]
                .as_u64()
                .and_then(|n| i32::try_from(n).ok())
                .filter(|&n| n > 0)
                .map(i32::unsigned_abs),
            job: value["job"]
                .as_str()
                .filter(|id| safe_id(id) && crate::jobs::validate_id(id).is_ok())
                .map(str::to_owned),
            pane: value["pane"]
                .as_str()
                .filter(|id| pane_id(id))
                .map(str::to_owned),
        })
    }

    fn next_action(&self, f: &mut fmt::Formatter<'_>, host: &str) -> fmt::Result {
        let host = crate::shell::quote(host);
        let kind = match self.kind {
            HolderKind::Process => "process",
            HolderKind::Job => "job",
            HolderKind::Pane => "pane",
            HolderKind::Lead => "lead",
            HolderKind::Caller => "caller",
            HolderKind::Launch => "launch",
            HolderKind::Lock => "lock",
            HolderKind::Other => "other holder",
        };
        if self.kind == HolderKind::Job
            && let Some(job) = &self.job
        {
            let separator = if job.starts_with('-') { "-- " } else { "" };
            return write!(f, "job {job}: run `dogsled stop {separator}{job}`");
        }
        if self.kind == HolderKind::Process
            && let Some(pid) = self.pid
        {
            return write!(
                f,
                "process {pid}: run `dogsled run --host {host} -- ps -o pid,etime,command -p {pid}`"
            );
        }
        if let Some(pane) = &self.pane {
            let name = if self.kind == HolderKind::Pane {
                ""
            } else {
                kind
            };
            let prefix = if name.is_empty() { "" } else { " " };
            return write!(
                f,
                "{name}{prefix}pane {pane}: run `dogsled read {pane} --host {host}`"
            );
        }
        write!(f, "{kind}: run `dogsled doctor --host {host}`")
    }
}

fn pane_id(value: &str) -> bool {
    value.len() <= 64
        && value
            .strip_prefix('w')
            .and_then(|id| id.split_once(":p"))
            .is_some_and(|(workspace, pane)| {
                !workspace.is_empty()
                    && workspace.bytes().all(|b| b.is_ascii_alphanumeric())
                    && !pane.is_empty()
                    && pane.bytes().all(|b| b.is_ascii_alphanumeric())
            })
}

/// No origins, command output, prompts, or scripts are permitted in this context.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occupancy: Option<Occupancy>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub new_worktree_removed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holders: Vec<Holder>,
}

impl Context {
    pub fn new(branch: Option<&str>, base: Option<&str>, workspace: Option<&str>) -> Self {
        Self {
            branch: branch.filter(|s| safe_ref(s)).map(str::to_owned),
            base: base.filter(|s| safe_ref(s)).map(str::to_owned),
            workspace: workspace.filter(|s| safe_path(s)).map(str::to_owned),
            ..Self::default()
        }
    }

    pub fn directory(mut self, directory: &str) -> Self {
        self.directory = safe_path(directory).then(|| directory.to_owned());
        self
    }

    pub fn occupied(mut self, occupancy: Occupancy) -> Self {
        self.occupancy = Some(occupancy);
        self
    }

    pub fn removed(mut self) -> Self {
        self.new_worktree_removed = true;
        self
    }

    fn valid(&self) -> bool {
        self.branch.as_deref().is_none_or(safe_ref)
            && self.base.as_deref().is_none_or(safe_ref)
            && self.workspace.as_deref().is_none_or(safe_path)
            && self.directory.as_deref().is_none_or(safe_path)
    }
}

fn safe_ref(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && !value.starts_with('-')
        && !value.contains("..")
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/_-.~^".contains(&c))
}

fn safe_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && !value.contains("..")
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b" /_-.".contains(&c))
}

fn safe_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Omission {
    #[default]
    UntrustedDetail,
    MissingEnvelope,
    InvalidEnvelope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostic {
    pub version: u8,
    pub operation: Operation,
    pub cause: Cause,
    pub context: Context,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default)]
    pub omission: Omission,
}

impl Diagnostic {
    pub fn new(operation: Operation, cause: Cause, context: Context) -> Self {
        Self {
            version: 1,
            operation,
            cause,
            context,
            status: None,
            host: None,
            request_id: None,
            omission: Omission::UntrustedDetail,
        }
    }

    pub fn close(cause: Cause, holders: Vec<Holder>) -> Self {
        Self::new(
            Operation::Close,
            cause,
            Context {
                holders,
                ..Context::default()
            },
        )
    }

    /// Project every peer failure into a typed envelope. No source text enters it.
    pub fn for_error(error: &crate::error::Error, args: &[String]) -> Self {
        use crate::error::{Error, Refusal};
        let mut diagnostic = error.diagnostic().cloned().unwrap_or_else(|| {
            let cause = match error.root() {
                Error::Io(_) => Cause::IoFailed,
                Error::Json(_) | Error::Parse { .. } => Cause::InvalidPayload,
                Error::Sqlite(_) => Cause::StateFailed,
                Error::Config { .. } => Cause::ConfigInvalid,
                Error::Command { .. } => Cause::CommandFailed,
                Error::Refused { code, .. } => match code {
                    Refusal::JobExpired => Cause::RequestExpired,
                    Refusal::JobFromFuture => Cause::RequestFromFuture,
                    Refusal::JobClockUnavailable => Cause::ValidityClockUnavailable,
                    Refusal::JobValidityUnsupported => Cause::ProtocolUnsupported,
                    Refusal::JobValidityUnprovable => Cause::ValidityUnprovable,
                    Refusal::CloneFailed => Cause::CloneFailed,
                    _ => Cause::InvalidRequest,
                },
                Error::Launch(_) => Cause::StartupUncertain,
                Error::Deadline(_) | Error::Ssh { .. } | Error::Peer { .. } => Cause::Unavailable,
                _ => Cause::InvalidRequest,
            };
            Self::new(Operation::Other, cause, Context::default())
        });
        diagnostic.operation = Operation::from_args(args);
        diagnostic
    }

    pub fn request(mut self, request: Option<&str>) -> Self {
        self.request_id = request.filter(|s| safe_id(s)).map(str::to_owned);
        self
    }

    fn decode_close(value: &serde_json::Value) -> Option<Self> {
        let mut diagnostic: Self = serde_json::from_value(serde_json::json!({
            "version": value["version"],
            "operation": value["operation"],
            "cause": value["cause"],
            "context": {},
        }))
        .ok()?;
        diagnostic.context.holders = value["context"]["holders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Holder::remote)
            .collect();
        Some(diagnostic)
    }

    /// Operation, status, and correlation come from this invocation, never the peer.
    /// Close imports only allowlisted holder fields; other envelopes require valid context.
    pub fn remote(
        value: Option<&serde_json::Value>,
        args: &[String],
        status: Option<i32>,
        host: &str,
    ) -> Self {
        let operation = Operation::from_args(args);
        let request = args
            .windows(2)
            .find(|p| p[0] == "--request-id" || p[0] == "--id")
            .map(|p| p[1].clone())
            .or_else(|| {
                let input = args.windows(2).find(|p| p[0] == "--request")?;
                let launch: serde_json::Value = serde_json::from_str(&input[1]).ok()?;
                launch["id"]
                    .as_str()
                    .filter(|s| safe_id(s))
                    .map(str::to_owned)
            });
        let decoded = value.and_then(|v| {
            if operation == Operation::Close {
                Self::decode_close(v)
            } else {
                serde_json::from_value::<Self>(v.clone()).ok()
            }
        });
        let valid = decoded.filter(|d| {
            d.version == 1
                && d.operation == operation
                && d.context.valid()
                && d.request_id.as_deref().is_none_or(safe_id)
                && match operation {
                    Operation::Prepare => matches!(
                        d.cause,
                        Cause::BaseUnavailable
                            | Cause::BranchExists
                            | Cause::WorkspaceOccupied
                            | Cause::SetupFailed
                            | Cause::OutcomeUnrecorded
                    ),
                    Operation::Checkout => matches!(
                        d.cause,
                        Cause::CheckoutIdentityMismatch | Cause::CloneFailed | Cause::SetupFailed
                    ),
                    Operation::Close => matches!(d.cause, Cause::PaneBusy | Cause::CheckoutHeld),
                    Operation::Launch | Operation::Reserve | Operation::Other => false,
                }
                || (d.version == 1
                    && d.operation == operation
                    && d.context.valid()
                    && d.request_id.as_deref().is_none_or(safe_id)
                    && matches!(
                        operation,
                        Operation::Prepare
                            | Operation::Checkout
                            | Operation::Launch
                            | Operation::Reserve
                    )
                    && d.cause.is_common())
        });
        let accepted = valid.is_some();
        let mut diagnostic = valid.unwrap_or_else(|| {
            let mut d = Self::new(operation, Cause::Unavailable, Context::default());
            d.omission = if value.is_some() {
                Omission::InvalidEnvelope
            } else {
                Omission::MissingEnvelope
            };
            d
        });
        // Context at an untrusted boundary must be bound to this caller's inputs, not
        // merely printable. A peer can put a secret in an otherwise valid ref or path.
        if accepted {
            diagnostic.omission = Omission::UntrustedDetail;
            let arg = |flag: &str| {
                args.windows(2)
                    .find(|p| p[0] == flag)
                    .map(|p| p[1].as_str())
            };
            let mut context = Context::new(arg("--branch"), arg("--base"), arg("--path"));
            if operation == Operation::Close {
                context.holders = diagnostic.context.holders;
            }
            context.occupancy = diagnostic.context.occupancy;
            context.new_worktree_removed = diagnostic.context.new_worktree_removed;
            // A launch's cwd is already mapped by the origin. Never import a peer path.
            if operation == Operation::Launch
                && let Some(input) = arg("--request")
                && let Ok(launch) = serde_json::from_str::<serde_json::Value>(input)
                && let Some(cwd) = launch["cwd"].as_str()
            {
                context = context.directory(cwd);
            }
            diagnostic.context = context;
        }
        diagnostic.host = Some(host.to_owned());
        diagnostic.status = status;
        diagnostic.request_id = request.filter(|s| safe_id(s));
        diagnostic
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.operation == Operation::Close && !self.context.holders.is_empty() {
            let host = self.host.as_deref().unwrap_or(crate::hosts::LOCAL);
            for (index, holder) in self.context.holders.iter().enumerate() {
                if index > 0 {
                    write!(f, "; ")?;
                }
                holder.next_action(f, host)?;
            }
            return Ok(());
        }
        let message = self.cause.message();
        let code = self.cause.code();
        if self.cause != Cause::Unavailable
            && let Some(host) = &self.host
        {
            let operation = match self.operation {
                Operation::Prepare => "preparation",
                Operation::Checkout => "checkout",
                Operation::Launch => "launch",
                Operation::Reserve => "placement",
                Operation::Close => "close",
                Operation::Other => "operation",
            };
            write!(f, "{host} refused the {operation}: {code}: ")?;
        } else {
            if let Some(host) = &self.host {
                write!(f, "{host}: ")?;
            }
            write!(f, "{:?}: {code}: ", self.operation)?;
        }
        if self.cause == Cause::ExecutionDirectoryMissing {
            write!(f, "execution directory")?;
            if let Some(directory) = &self.context.directory {
                write!(f, " {directory}")?;
            }
            write!(f, " does not exist")?;
            if let Some(host) = &self.host {
                write!(f, " on {host}")?;
            }
        } else if self.cause == Cause::BranchExists
            && let Some(branch) = &self.context.branch
        {
            write!(f, "branch {branch} exists; omit --base")?;
        } else {
            write!(f, "{message}")?;
            if let Some(branch) = &self.context.branch {
                write!(f, "; branch {branch}")?;
            }
        }
        match self.context.occupancy {
            Some(Occupancy::MainCheckout) => write!(f, "; checked out in the main checkout")?,
            Some(Occupancy::Locked) => write!(f, "; locked; it is not an agent worktree")?,
            Some(Occupancy::OpenWorkspace) => {
                write!(f, "; a Herdr workspace already shows this worktree")?;
            }
            _ => (),
        }
        if self.context.new_worktree_removed {
            write!(f, "; the new worktree was removed")?;
        }
        if let Some(base) = &self.context.base {
            write!(f, "; base {base}")?;
        }
        if let Some(workspace) = &self.context.workspace {
            write!(f, "; workspace {workspace}")?;
        }
        if self.cause != Cause::ExecutionDirectoryMissing
            && let Some(directory) = &self.context.directory
        {
            write!(f, "; directory {directory}")?;
        }
        if let Some(status) = self.status {
            write!(f, "; status {status}")?;
        }
        if let Some(request) = &self.request_id {
            write!(f, "; request {request}")?;
        }
        let reason = match self.omission {
            Omission::UntrustedDetail => "only validated cause and context are shown",
            Omission::MissingEnvelope => "peer supplied no diagnostic envelope",
            Omission::InvalidEnvelope => "peer diagnostic envelope is malformed or unknown",
        };
        write!(f, "; untrusted detail withheld: {reason}")
    }
}

/// Never format argv in a deadline: it can contain launch JSON or scripts.
pub fn shell_operation(program: &str) -> &'static str {
    match program {
        "ssh" => "ssh",
        "git" => "git",
        "herdr" => "herdr",
        "mise" => "mise",
        "sh" => "shell",
        _ => "command",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(cause: Cause) -> serde_json::Value {
        serde_json::json!({"version":1,"operation":"prepare","cause":cause,
            "context":{"branch":"worker","base":"main"}})
    }

    #[test]
    fn an_unrecorded_outcome_is_a_known_preparation_cause() {
        let args = vec![
            "prepare".to_owned(),
            "--branch".to_owned(),
            "worker".to_owned(),
            "--base".to_owned(),
            "main".to_owned(),
            "--request-id".to_owned(),
            "r-1".to_owned(),
        ];
        let diagnostic = Diagnostic::remote(
            Some(&envelope(Cause::OutcomeUnrecorded)),
            &args,
            Some(2),
            "netcup",
        );
        assert_eq!(diagnostic.cause, Cause::OutcomeUnrecorded);
        assert_eq!(diagnostic.host.as_deref(), Some("netcup"));
        assert_eq!(diagnostic.request_id.as_deref(), Some("r-1"));
        assert_eq!(diagnostic.status, Some(2));
        assert_eq!(diagnostic.context.branch.as_deref(), Some("worker"));
        let text = diagnostic.to_string();
        assert!(text.contains("outcome_unrecorded"), "{text}");
        assert!(text.contains("cause was not recorded"), "{text}");
        assert!(
            text.contains("inspect this host before resubmitting"),
            "{text}"
        );
    }

    /// A peer reports its own deadline as `unavailable`. The envelope is valid, so the
    /// caller does not call it malformed, and it keeps only the caller's own context.
    #[test]
    fn a_peer_deadline_envelope_is_accepted_with_the_callers_context() {
        let args: Vec<String> = ["prepare", "--branch", "worker", "--request-id", "r-1"]
            .map(str::to_owned)
            .into();
        let deadline = crate::error::Error::Deadline("lock".into());
        let mut value = serde_json::to_value(Diagnostic::for_error(&deadline, &args)).unwrap();
        value["context"]["branch"] = "peer-branch".into();
        let diagnostic = Diagnostic::remote(Some(&value), &args, Some(2), "netcup");
        assert_eq!(diagnostic.cause, Cause::Unavailable);
        assert_eq!(diagnostic.omission, Omission::UntrustedDetail);
        assert_eq!(diagnostic.context.branch.as_deref(), Some("worker"));
    }

    #[test]
    fn an_unrecorded_outcome_is_not_accepted_for_another_operation() {
        let value = serde_json::json!({"version":1,"operation":"checkout",
            "cause":"outcome_unrecorded","context":{}});
        let args = vec!["checkout".to_owned()];
        let diagnostic = Diagnostic::remote(Some(&value), &args, Some(2), "netcup");
        assert_eq!(diagnostic.cause, Cause::Unavailable);
        assert_eq!(diagnostic.omission, Omission::InvalidEnvelope);
    }
}

#[cfg(test)]
mod holder_tests {
    use super::*;

    #[test]
    fn a_peer_holder_keeps_a_pane_id_with_letters_and_drops_other_text() {
        let kept = Holder::remote(&serde_json::json!({"kind":"pane","pane":"w197:p2A"})).unwrap();
        assert_eq!(kept.pane.as_deref(), Some("w197:p2A"));
        let dropped =
            Holder::remote(&serde_json::json!({"kind":"pane","pane":"w1:p1; rm -rf /"})).unwrap();
        assert_eq!(dropped.pane, None);
    }
}
