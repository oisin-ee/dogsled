//! One error type for the whole binary. `main` maps it to an exit code.

use serde::{Deserialize, Serialize};
use std::process::ExitCode;

/// Exit code when every eligible host is at capacity. Not an error for callers
/// that queue; the JSON body carries the detail.
pub const EXIT_FULL: u8 = 1;
/// Exit code for every other failure.
pub const EXIT_ERROR: u8 = 2;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("config {path}: {source}")]
    Config {
        path: String,
        #[source]
        source: toml::de::Error,
    },
    #[error("{program} {args}: exit {status}: {stderr}")]
    Command {
        program: String,
        args: String,
        status: String,
        stderr: String,
    },
    /// An ssh read failed. The error holds only a safe category: remote stderr and remote
    /// error text can carry secrets, and an error reaches tickets, handoffs, logs, and JSON.
    /// The raw text never enters this type; see `hosts::record_ssh_detail`.
    #[error("ssh {target}: {}", .refusal.map_or_else(|| failure.to_string(), |r| r.message().to_owned()))]
    Ssh {
        target: String,
        failure: crate::hosts::Failure,
        /// Set when the peer answered with one of dogsled's own refusal codes.
        refusal: Option<Refusal>,
    },
    /// SSH succeeded and the peer returned an operation error, not a transport failure.
    #[error("{target} refused the operation")]
    Peer { target: String },
    /// A refusal dogsled itself raises. `detail` is for this host's own output; a peer sends
    /// only `code`, and the caller shows the code's fixed message.
    #[error("{detail}")]
    Refused { code: Refusal, detail: String },
    #[error("unexpected output from {origin}: {detail}")]
    Parse { origin: String, detail: String },
    #[error("unknown host {0}; see `dogsled status`")]
    UnknownMachine(String),
    #[error("every eligible host is full")]
    Full,
    #[error("{0}")]
    Invalid(String),
    #[error("deadline reached: {0}")]
    Deadline(String),
    /// The wait target was resolved before polling its completion failed.
    #[error("{source}")]
    WaitResolved {
        #[source]
        source: Box<Error>,
    },
    #[error("stdout limit reached: {operation} ({limit} bytes)")]
    OutputLimit { operation: String, limit: usize },
    /// Terminal diagnostics retain the original error classification and payload.
    #[error("{source}; startup output from {pane}:\n{output}")]
    Startup {
        #[source]
        source: Box<Error>,
        pane: String,
        output: String,
    },
    /// Safe diagnostics wrap the original classification, never replacing it.
    #[error("{}", diagnostic_message(source, diagnostic))]
    Diagnostic {
        #[source]
        source: Box<Error>,
        diagnostic: Box<crate::diagnostic::Diagnostic>,
    },
    /// A secondary failure never replaces the step that prevented close.
    #[error("{source}; recording the blocker also failed: {recording}")]
    CloseRecording {
        #[source]
        source: Box<Error>,
        recording: Box<Error>,
    },
    /// An agent launch failed after placement; admission retries it with backoff.
    #[error("launch failed: {0}")]
    Launch(String),
}

/// The refusals a peer reports by code. A caller maps a known code to its fixed message and
/// never shows the peer's own text, which can carry secrets. An unknown code stays hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Refusal {
    /// The target agent has no dogsled inbox reader, so a message would never be delivered.
    NoInboxReader,
    /// A turn signal has no proven session or turn identity.
    SignalUnproven,
    /// The turn already has a different signal or a done handoff.
    SignalConflict,
    /// The peer could not clone the repository.
    CloneFailed,
    /// No retained job is known on this host.
    UnknownJob,
    /// All bounded result identity has expired, or the result was never known.
    ResultUnavailable,
    /// A job request carries no usable validity evidence.
    JobValidityUnprovable,
    /// A job request is older than the validity window.
    JobExpired,
    /// A job request claims a creation time ahead of this host clock.
    JobFromFuture,
    /// The host's validity clock cannot be read or written.
    JobClockUnavailable,
    /// The peer does not speak the job validity protocol.
    JobValidityUnsupported,
    /// The peer explicitly rejects the Files detail operation.
    AgentFilesUnsupported,
    /// The peer does not understand the autonomy switch operation.
    AutonomyUnsupported,
    /// Close found no such pane on the host.
    ClosePaneMissing,
    /// Close refused a working or blocked child.
    CloseBusy,
    /// Close refused a child that has not called done.
    CloseNotDone,
    /// Close refused a checkout with uncommitted changes or unlanded commits.
    CloseUnsaved,
    /// Close refused a checkout that a process, a launch, or another owner still holds.
    CloseHeld,
    /// Close refused for another reason that only the closing host can show.
    CloseRefused,
    /// The item is unknown or no longer has the requested branch.
    DropStale,
    /// A live custodian still holds the child.
    DropHeld,
    /// The recording host refused the drop for another reason.
    DropRefused,
    /// The recording host runs a version without recorded branch drop.
    DropUnsupported,
    /// The lead's host runs a version without the owner's close of a lead.
    CloseLeadUnsupported,
    /// The agent's host runs a version without session restart.
    RestartUnsupported,
}

impl Refusal {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NoInboxReader => "NO_INBOX_READER",
            Self::SignalUnproven => "SIGNAL_UNPROVEN",
            Self::SignalConflict => "SIGNAL_CONFLICT",
            Self::CloneFailed => "CLONE_FAILED",
            Self::UnknownJob => "UNKNOWN_JOB",
            Self::ResultUnavailable => "RESULT_UNAVAILABLE",
            Self::JobValidityUnprovable => "JOB_VALIDITY_UNPROVABLE",
            Self::JobExpired => "JOB_EXPIRED",
            Self::JobFromFuture => "JOB_FROM_FUTURE",
            Self::JobClockUnavailable => "JOB_CLOCK_UNAVAILABLE",
            Self::JobValidityUnsupported => "JOB_VALIDITY_UNSUPPORTED",
            Self::AgentFilesUnsupported => "AGENT_FILES_UNSUPPORTED",
            Self::AutonomyUnsupported => "AUTONOMY_UNSUPPORTED",
            Self::ClosePaneMissing => "CLOSE_PANE_MISSING",
            Self::CloseBusy => "CLOSE_BUSY",
            Self::CloseNotDone => "CLOSE_NOT_DONE",
            Self::CloseUnsaved => "CLOSE_UNSAVED",
            Self::CloseHeld => "CLOSE_HELD",
            Self::CloseRefused => "CLOSE_REFUSED",
            Self::DropStale => "DROP_STALE",
            Self::DropHeld => "DROP_HELD",
            Self::DropRefused => "DROP_REFUSED",
            Self::DropUnsupported => "DROP_UNSUPPORTED",
            Self::CloseLeadUnsupported => "CLOSE_LEAD_UNSUPPORTED",
            Self::RestartUnsupported => "RESTART_UNSUPPORTED",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        [
            Self::NoInboxReader,
            Self::SignalUnproven,
            Self::SignalConflict,
            Self::CloneFailed,
            Self::UnknownJob,
            Self::ResultUnavailable,
            Self::JobValidityUnprovable,
            Self::JobExpired,
            Self::JobFromFuture,
            Self::JobClockUnavailable,
            Self::JobValidityUnsupported,
            Self::AgentFilesUnsupported,
            Self::AutonomyUnsupported,
            Self::ClosePaneMissing,
            Self::CloseBusy,
            Self::CloseNotDone,
            Self::CloseUnsaved,
            Self::CloseHeld,
            Self::CloseRefused,
            Self::DropStale,
            Self::DropHeld,
            Self::DropRefused,
            Self::DropUnsupported,
            Self::CloseLeadUnsupported,
            Self::RestartUnsupported,
        ]
        .into_iter()
        .find(|r| r.code() == code)
    }

    /// The fixed, safe message for this refusal.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::NoInboxReader => {
                "the target has no dogsled inbox reader, so nothing would deliver the message; nothing was sent"
            }
            Self::SignalUnproven => "turn signal identity is unproven; nothing was recorded",
            Self::SignalConflict => "the turn already has a conflicting signal or done handoff",
            Self::CloneFailed => "the peer could not clone the repository",
            Self::UnknownJob => "unknown job",
            Self::ResultUnavailable => crate::jobs::RESULT_UNAVAILABLE,
            Self::JobValidityUnprovable => {
                "job request validity is unprovable; new execution refused"
            }
            Self::JobExpired => "job request is older than 30 days; new execution refused",
            Self::JobFromFuture => {
                "job request creation time is ahead of this host clock; new execution refused"
            }
            Self::JobClockUnavailable => "job validity clock is unavailable; new execution refused",
            Self::AgentFilesUnsupported => "files unsupported",
            Self::AutonomyUnsupported => "autonomous unsupported",
            Self::JobValidityUnsupported => {
                "this host does not support job request validity: host too old for job startup ownership; upgrade it; new execution refused"
            }
            Self::ClosePaneMissing => {
                "the pane does not exist on that host; it may already be closed; nothing was closed"
            }
            Self::CloseBusy => {
                "the child is busy; close only an idle or done child; nothing was closed"
            }
            Self::CloseNotDone => "the child has not called done; nothing was closed",
            Self::CloseUnsaved => {
                "the checkout has uncommitted changes or commits not on a remote; nothing was closed"
            }
            Self::CloseHeld => {
                "the checkout is held by a running process, a pending launch, or its owner; nothing was closed"
            }
            Self::CloseRefused => {
                "the host refused the close; nothing was closed; run `dogsled close` on that host for the reason"
            }
            Self::DropStale => "the item is unknown or no longer has that branch",
            Self::DropHeld => "a live custodian still holds the child",
            Self::DropRefused => "the recording host refused the branch drop",
            Self::DropUnsupported => "upgrade Dogsled on the recording host to drop branches there",
            Self::CloseLeadUnsupported => {
                "upgrade Dogsled on the lead's host to close a lead and its work there; nothing was closed"
            }
            Self::RestartUnsupported => {
                "upgrade Dogsled on the agent's host to restart it there; nothing was restarted"
            }
        }
    }
}

impl Error {
    /// Classify a failure without discarding its startup diagnostics.
    pub fn root(&self) -> &Self {
        match self {
            Self::Startup { source, .. }
            | Self::Diagnostic { source, .. }
            | Self::CloseRecording { source, .. }
            | Self::WaitResolved { source } => source.root(),
            error => error,
        }
    }

    pub fn wait_resolved(&self) -> bool {
        match self {
            Self::WaitResolved { .. } => true,
            Self::Startup { source, .. }
            | Self::Diagnostic { source, .. }
            | Self::CloseRecording { source, .. } => source.wait_resolved(),
            _ => false,
        }
    }

    pub fn with_diagnostic(self, diagnostic: crate::diagnostic::Diagnostic) -> Self {
        Self::Diagnostic {
            source: Box::new(self),
            diagnostic: Box::new(diagnostic),
        }
    }

    /// Add a fixed cause at its owner without replacing a more specific child cause.
    /// The RPC boundary supplies the operation and invocation context.
    pub fn because(self, cause: crate::diagnostic::Cause) -> Self {
        if self.diagnostic().is_some() {
            self
        } else {
            self.with_diagnostic(crate::diagnostic::Diagnostic::new(
                crate::diagnostic::Operation::Other,
                cause,
                crate::diagnostic::Context::default(),
            ))
        }
    }

    pub fn in_directory(mut self, directory: &str) -> Self {
        if let Self::Diagnostic { diagnostic, .. } = &mut self {
            diagnostic.context = diagnostic.context.clone().directory(directory);
        }
        self
    }

    pub fn correlate(mut self, request: Option<&str>) -> Self {
        if let Self::Diagnostic { diagnostic, .. } = &mut self {
            **diagnostic = (**diagnostic).clone().request(request);
        }
        self
    }

    pub fn on_host(mut self, host: &str) -> Self {
        if let Self::Diagnostic { diagnostic, .. } = &mut self {
            diagnostic.host = Some(host.into());
        }
        self
    }

    pub fn diagnostic(&self) -> Option<&crate::diagnostic::Diagnostic> {
        match self {
            Self::Diagnostic { diagnostic, .. } => Some(diagnostic),
            Self::Startup { source, .. }
            | Self::CloseRecording { source, .. }
            | Self::WaitResolved { source } => source.diagnostic(),
            _ => None,
        }
    }

    /// The safe record of a returned failure. It keeps the typed cause, the correlation, and
    /// the classification, and never the original error text.
    pub fn retained(
        &self,
        operation: crate::diagnostic::Operation,
        request_id: Option<&str>,
    ) -> RetainedFailure {
        let (kind, transport, refusal) = match self.root() {
            Error::Deadline(_) => (RetainedKind::Deadline, None, None),
            Error::Refused { code, .. } => (RetainedKind::Refused, None, Some(*code)),
            Error::Ssh {
                failure, refusal, ..
            } => (RetainedKind::Transport, Some(*failure), *refusal),
            _ => (RetainedKind::Other, None, None),
        };
        RetainedFailure {
            operation,
            diagnostic: self.diagnostic().cloned(),
            kind,
            transport,
            refusal,
            request_id: self
                .diagnostic()
                .and_then(|diagnostic| diagnostic.request_id.clone())
                .or_else(|| request_id.map(str::to_owned)),
            detail_withheld: true,
        }
    }

    /// Structured tool errors retain text for older consumers.
    pub fn tool_message(&self) -> String {
        self.diagnostic()
            .filter(|diagnostic| diagnostic.operation != crate::diagnostic::Operation::Other)
            .map_or_else(
                || self.to_string(),
                |diagnostic| {
                    serde_json::json!({"error":self.to_string(),"diagnostic":diagnostic})
                        .to_string()
                },
            )
    }

    #[must_use]
    pub fn exit_code(&self) -> ExitCode {
        match self.root() {
            Self::Full => ExitCode::from(EXIT_FULL),
            _ => ExitCode::from(EXIT_ERROR),
        }
    }
}

/// The safe classification of a failed operation, kept without its original text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetainedKind {
    /// The operation reached its deadline.
    Deadline,
    /// The peer refused the operation with a known code.
    Refused,
    /// The transport failed in a known category.
    Transport,
    /// The failure has no further safe classification.
    Other,
}

/// The safe record of a returned failure. It keeps the typed cause, the correlation, and the
/// classification, and never the original error text: no command argv, no output, no
/// prompt, no script, and no origin that can carry a credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetainedFailure {
    pub operation: crate::diagnostic::Operation,
    /// The typed cause and context, when the failure carried them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<crate::diagnostic::Diagnostic>,
    pub kind: RetainedKind,
    /// The transport category, for a transport failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<crate::hosts::Failure>,
    /// The refusal code, for a refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<Refusal>,
    /// The request this failure belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// The original error text is not retained. This marker says so.
    #[serde(default)]
    pub detail_withheld: bool,
}

impl RetainedFailure {
    /// Rebuild the failure from its safe record. The rebuilt error keeps its classification
    /// and its typed cause, and never shows the withheld text.
    pub fn restore(&self) -> Error {
        let restored = match self.kind {
            RetainedKind::Deadline => Error::Deadline("deadline reached".into()),
            RetainedKind::Refused => {
                let code = self.refusal.unwrap_or(Refusal::CloneFailed);
                Error::Refused {
                    code,
                    detail: code.message().to_owned(),
                }
            }
            RetainedKind::Transport => Error::Ssh {
                target: self
                    .diagnostic
                    .as_ref()
                    .and_then(|diagnostic| diagnostic.host.clone())
                    .unwrap_or_else(|| "unknown host".into()),
                failure: self.transport.unwrap_or(crate::hosts::Failure::Other),
                refusal: self.refusal,
            },
            RetainedKind::Other => {
                // Without a typed cause, the record still names the operation and the
                // request it belongs to. The original text stays withheld.
                let mut message = format!("{:?} failed; untrusted detail withheld", self.operation);
                if let Some(request) = &self.request_id {
                    use std::fmt::Write as _;
                    let _ = write!(message, "; request {request}");
                }
                Error::Invalid(message)
            }
        };
        match &self.diagnostic {
            Some(diagnostic) => restored.with_diagnostic(diagnostic.clone()),
            None => restored,
        }
    }
}

/// The prefix of a diagnostic error keeps the typed cause of the failure.
///
/// A cause that names the remote host is the transport's own text: the caller built it
/// from its own arguments, and it carries no word from the peer. Any later clause
/// belongs to the diagnostic, which shows it already. Every other cause can carry
/// third-party detail, such as another user's worktree lock reason, so it stays
/// withheld.
fn diagnostic_message(source: &Error, diagnostic: &crate::diagnostic::Diagnostic) -> String {
    // Owner annotations do not change local error text. The RPC boundary projects them
    // into the invocation's operation before any text crosses the trust boundary.
    if diagnostic.operation == crate::diagnostic::Operation::Other {
        return source.to_string();
    }
    if diagnostic.operation == crate::diagnostic::Operation::Close
        && matches!(source.root(), Error::Refused { .. })
    {
        return format!("{source}; {diagnostic}");
    }
    format!("{}{diagnostic}", diagnostic_prefix(source))
}

fn diagnostic_prefix(source: &Error) -> String {
    match source.root() {
        Error::Ssh { .. } | Error::Deadline(_) | Error::Parse { .. } => format!("{source}; "),
        Error::Invalid(cause) => match remote_cause(cause) {
            Some(cause) => format!("{cause}; "),
            None => String::new(),
        },
        _ => String::new(),
    }
}

/// The cause the transport named for a remote failure. The transport writes
/// `ssh <host>: <cause>` from the caller's own arguments.
fn remote_cause(cause: &str) -> Option<&str> {
    let first = cause.split("; ").next().unwrap_or(cause);
    first.starts_with("ssh ").then_some(first)
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::{Cause, Context, Diagnostic, Operation};

    fn diagnostic(cause: Cause) -> Diagnostic {
        Diagnostic::new(Operation::Prepare, cause, Context::default())
    }

    /// A plain remote error keeps its typed cause. The cause is the transport's own text,
    /// built from the caller's own arguments, so the printed error names the failure
    /// instead of hiding it behind the diagnostic.
    #[test]
    fn a_plain_remote_error_keeps_its_typed_cause() {
        let error = Error::Invalid("ssh netcup: unknown base origin/x".into())
            .with_diagnostic(diagnostic(Cause::BaseUnavailable));
        let text = error.to_string();
        assert!(text.contains("unknown base origin/x"), "{text}");
        assert!(text.contains("base_unavailable"), "{text}");
    }

    #[test]
    fn local_annotations_keep_plain_tool_errors() {
        let error = Error::Invalid("invalid branch".into()).because(Cause::BranchInvalid);
        assert_eq!(error.tool_message(), "invalid branch");
        assert!(error.diagnostic().is_some());
        let error = error.with_diagnostic(diagnostic(Cause::BranchInvalid));
        let value: serde_json::Value = serde_json::from_str(&error.tool_message()).unwrap();
        assert_eq!(value["diagnostic"]["cause"], "branch_invalid");
    }

    /// A cause that carries third-party detail stays withheld. Another user's worktree
    /// lock reason is theirs, and the diagnostic names the cause without it.
    #[test]
    fn a_third_party_cause_stays_withheld() {
        let error = Error::Invalid("/w/kept is locked (mine); it is not an agent worktree".into())
            .with_diagnostic(diagnostic(Cause::WorkspaceOccupied));
        let text = error.to_string();
        assert!(!text.contains("mine"), "{text}");
        assert!(text.contains("workspace_occupied"), "{text}");
    }

    /// The other roots keep their printed form. An `Ssh`, a `Deadline` and a `Parse` root
    /// already show their cause, and a `Refused` root shows its own fixed message.
    #[test]
    fn the_other_roots_keep_their_printed_form() {
        let ssh = Error::Ssh {
            target: "netcup".into(),
            failure: crate::hosts::Failure::RemoteCommandFailed,
            refusal: None,
        }
        .with_diagnostic(diagnostic(Cause::Unavailable));
        assert!(ssh.to_string().contains("ssh netcup"), "{ssh}");

        let deadline = Error::Deadline("ssh netcup: remote deadline".into())
            .with_diagnostic(diagnostic(Cause::Unavailable));
        assert!(
            deadline.to_string().contains("remote deadline"),
            "{deadline}"
        );

        let parse = Error::Parse {
            origin: "netcup host Prepare".into(),
            detail: "response is not valid for this operation; untrusted detail withheld".into(),
        }
        .with_diagnostic(diagnostic(Cause::Unavailable));
        assert!(parse.to_string().contains("unexpected output"), "{parse}");

        let refused = Error::Refused {
            code: Refusal::CloneFailed,
            detail: "netcup: the peer could not clone the repository".into(),
        }
        .with_diagnostic(diagnostic(Cause::CloneFailed));
        assert!(
            refused
                .to_string()
                .contains("the peer could not clone the repository"),
            "{refused}"
        );
        assert!(refused.to_string().contains("clone_failed"), "{refused}");
    }

    /// The cause of a plain error is the caller's own text. The peer's own text never
    /// reaches this type, so it cannot reach the printed error either.
    #[test]
    fn a_plain_error_shows_no_peer_text() {
        let error = Error::Invalid("ssh netcup: unknown base origin/x".into())
            .with_diagnostic(diagnostic(Cause::BaseUnavailable));
        assert!(!error.to_string().contains("PRIVATE_SENTINEL"), "{error}");
    }
}
