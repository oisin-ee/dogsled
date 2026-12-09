//! Owner routes of `dogsled web` that the core reads as typed endpoints.
//!
//! `dogsled web` answers a failure with `{"error": ...}`, `{"error": ..., "code": ...}` or an
//! empty body, not with the common error envelope. A reader classifies such a reply by its
//! status and keeps the body only as a diagnostic.

use serde::{Deserialize, Serialize};

use crate::{
    BoardView, DecodeFailure, EndpointError, NoError,
    agents::{KeysBody, PromptBody, Screen},
    asks,
    questions::{AnswerBody, Answered, Dismissed, PendingList, Rejected, Rejection},
    reviews,
};

/// A projection read's header: the `version` of the publication that the body was cut from.
pub const OBSERVATION_VERSION: &str = "x-observation-version";
/// A projection read's header: the publication's epoch.
pub const OBSERVATION_EPOCH: &str = "x-observation-epoch";
/// A projection read's header: the publication's revision within its epoch.
pub const OBSERVATION_REVISION: &str = "x-observation-revision";

crate::endpoint!(
    /// The board: hosts, and the rows and todos of each repository. A 200 reply carries the
    /// stamp of its publication in the three `OBSERVATION_*` headers.
    GetBoard,
    Get,
    "/api/board",
    (),
    (),
    (),
    BoardView,
    NoError
);

/// The path of `RetryHost`: a peer's stable `host_id`, or its label when it has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPath {
    pub host: String,
}

/// The acknowledgment of `RetryHost`. It is not a health result: the live feed reports health.
/// It carries no `Debug`: a token is never logged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetryToken {
    pub retry_token: String,
}

crate::endpoint!(
    /// Ask the serve observer to check a configured peer now. The request has an empty body;
    /// a 202 reply acknowledges the request. 404 names an unknown peer and 503 an unavailable
    /// observer, each with `{"error": ...}`.
    RetryHost,
    Post,
    "/api/hosts/{host}/retry",
    HostPath,
    (),
    (),
    RetryToken,
    NoError,
    success: 202
);

/// The path of an owner write on one question: the fleet host label and the question ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionPath {
    pub host: String,
    pub id: String,
}

/// A review belongs to one host, even when another host uses the same ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewPath {
    pub host: String,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffQuery {
    pub from: u32,
    pub to: u32,
}

crate::endpoint!(
    ListHostReviews,
    Get,
    "/api/hosts/{host}/reviews",
    HostPath,
    (),
    (),
    reviews::ReviewList,
    NoError
);

crate::endpoint!(
    GetHostReview,
    Get,
    "/api/hosts/{host}/reviews/{id}",
    ReviewPath,
    (),
    (),
    reviews::Review,
    NoError
);

crate::endpoint!(
    GetHostReviewDiff,
    Get,
    "/api/hosts/{host}/reviews/{id}/diff",
    ReviewPath,
    DiffQuery,
    (),
    reviews::DiffView,
    NoError
);

crate::endpoint!(
    PutReviewAnnotations,
    Put,
    "/api/hosts/{host}/reviews/{id}/annotations",
    ReviewPath,
    (),
    reviews::AnnotationsBody,
    reviews::Review,
    NoError
);

crate::endpoint!(
    PutReviewGeneral,
    Put,
    "/api/hosts/{host}/reviews/{id}/general",
    ReviewPath,
    (),
    reviews::GeneralBody,
    reviews::Review,
    NoError
);

crate::endpoint!(
    ApproveReview,
    Post,
    "/api/hosts/{host}/reviews/{id}/approve",
    ReviewPath,
    (),
    reviews::ApproveBody,
    reviews::Review,
    NoError
);

crate::endpoint!(
    RequestReviewChanges,
    Post,
    "/api/hosts/{host}/reviews/{id}/request-changes",
    ReviewPath,
    (),
    (),
    reviews::Review,
    NoError
);

crate::endpoint!(
    /// Close a review without a decision. The session gets no decision event. The reply is
    /// the review with `dismissed_ms` set. A review that already has a decision or a
    /// dismissal is returned unchanged, so a repeated dismiss is not an error. 404 is a
    /// review that is not there.
    DismissReview,
    Post,
    "/api/hosts/{host}/reviews/{id}/dismiss",
    ReviewPath,
    (),
    (),
    reviews::Review,
    NoError
);

crate::endpoint!(
    /// Acknowledge one occurrence of a derived Needs you item (`Blocked` or
    /// `UnseenWorker`). The owner's serve keeps the acknowledgement and leaves the
    /// occurrence out of the inbox; the agent gets nothing. A 204 reply has an empty body.
    /// 400 is another inbox kind or an empty occurrence; 422 is a body that does not parse,
    /// such as an unknown kind.
    DismissNeed,
    Post,
    "/api/inbox/dismissals",
    (),
    (),
    crate::inbox::NeedDismissal,
    (),
    NoError,
    success: 204
);

/// An ask belongs to one host, even when another host uses the same ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskPath {
    pub host: String,
    pub id: String,
}

/// Why an owner write on an ask did not apply. `dogsled web` answers each with
/// `{"error": ...}`, so a reader decides it by status alone ([`AskRefused::from_status`]).
/// None of the cases says that this client saved anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskRefused {
    /// 409: the ask already has an outcome, a new turn withdrew it, or the owner dismissed it.
    Closed,
    /// 410: the ask is not there.
    Gone,
    /// 412: the owner read an older revision; a newer one waits.
    Stale,
    /// 422: Approve while a question has no answer that counts.
    Unanswered,
}

impl AskRefused {
    /// The case of a status, or `None` for any other status.
    #[must_use]
    pub const fn from_status(status: u16) -> Option<Self> {
        match status {
            409 => Some(Self::Closed),
            410 => Some(Self::Gone),
            412 => Some(Self::Stale),
            422 => Some(Self::Unanswered),
            _ => None,
        }
    }
}

impl EndpointError for AskRefused {
    fn status(&self) -> u16 {
        match self {
            Self::Closed => 409,
            Self::Gone => 410,
            Self::Stale => 412,
            Self::Unanswered => 422,
        }
    }
    fn tag(&self) -> &'static str {
        match self {
            Self::Closed => "Closed",
            Self::Gone => "Gone",
            Self::Stale => "Stale",
            Self::Unanswered => "Unanswered",
        }
    }
    fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
        serde_json::to_value(self)
    }
    /// `dogsled web` sends no envelope for these cases: only the status decides.
    fn decode(_: u16, _: &str, _: serde_json::Value) -> Option<Result<Self, DecodeFailure>> {
        None
    }
}

crate::endpoint!(
    /// The open asks of one host, oldest first. A host that the reply lists in `gaps` was
    /// not read: its list is unknown, not empty.
    ListHostAsks,
    Get,
    "/api/hosts/{host}/asks",
    HostPath,
    (),
    (),
    asks::AskList,
    NoError
);

crate::endpoint!(
    /// One ask, open or closed, with every revision and the owner's drafts.
    GetHostAsk,
    Get,
    "/api/hosts/{host}/asks/{id}",
    AskPath,
    (),
    (),
    asks::Ask,
    NoError
);

crate::endpoint!(
    /// The line diff between two revisions of a plan ask.
    GetHostAskDiff,
    Get,
    "/api/hosts/{host}/asks/{id}/diff",
    AskPath,
    DiffQuery,
    (),
    reviews::DiffView,
    NoError
);

crate::endpoint!(
    /// Replace the draft notes of a plan ask. Each note points at the latest revision.
    PutAskNotes,
    Put,
    "/api/hosts/{host}/asks/{id}/notes",
    AskPath,
    (),
    asks::NotesBody,
    asks::Ask,
    AskRefused
);

crate::endpoint!(
    /// Replace the draft answers of an ask. A next revision of the same path keeps them.
    PutAskAnswers,
    Put,
    "/api/hosts/{host}/asks/{id}/answers",
    AskPath,
    (),
    asks::AnswersBody,
    asks::Ask,
    AskRefused
);

crate::endpoint!(
    /// Replace the owner's note on the ask as a whole.
    PutAskGeneral,
    Put,
    "/api/hosts/{host}/asks/{id}/general",
    AskPath,
    (),
    reviews::GeneralBody,
    asks::Ask,
    AskRefused
);

crate::endpoint!(
    /// Close an ask without an outcome. The agent gets nothing. The reply is the ask with
    /// `dismissed_ms` set. An ask that is already closed is returned unchanged, so a
    /// repeated dismiss is not an error. 410 is an ask that is not there; 412 is an open ask
    /// with a newer revision than the body's.
    DismissAsk,
    Post,
    "/api/hosts/{host}/asks/{id}/dismiss",
    AskPath,
    (),
    asks::DismissBody,
    asks::Ask,
    AskRefused
);

crate::endpoint!(
    /// Send the outcome with the saved drafts. The agent's inbox gets its text. 400 is an
    /// outcome that does not fit the ask ([`asks::OutcomeRefusal::Unfit`]); 412 is a newer
    /// revision than the body's ([`asks::OutcomeRefusal::Stale`]).
    SendAskOutcome,
    Post,
    "/api/hosts/{host}/asks/{id}/outcome",
    AskPath,
    (),
    asks::OutcomeBody,
    asks::Ask,
    AskRefused
);

/// A server-issued name for an image stored at the portal origin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftAttachmentPath {
    pub name: String,
}

crate::endpoint!(
    /// Stage one image without choosing an execution host. Returns its name for preview or Send.
    StageLeadAttachment,
    Post,
    "/api/lead-attachments",
    (),
    (),
    Vec<u8>,
    DraftAttachmentPath,
    NoError
);

crate::endpoint!(
    /// Read a staged image at the origin. Like `GetHostAttachment`, the body is raw bytes.
    GetDraftAttachment,
    Get,
    "/api/attachments/{name}",
    DraftAttachmentPath,
    (),
    (),
    Attachment,
    NoError
);

crate::endpoint!(
    UploadHostAttachment,
    Post,
    "/api/hosts/{host}/attachments",
    HostPath,
    (),
    Vec<u8>,
    reviews::Attachment,
    NoError
);

/// The path of an agent route: the fleet host label and the pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPath {
    pub host: String,
    pub pane: String,
}

/// Why an answer or a rejection did not apply: the question was closed before it arrived.
/// `dogsled web` answers each with `{"error": ...}`, so a reader decides it by status alone
/// ([`QuestionClosed::from_status`]). Neither case says that this client saved anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestionClosed {
    /// 409: the question is already answered, or the interview already resolved.
    Resolved,
    /// 410: the question is not there.
    Gone,
}

impl QuestionClosed {
    /// The case of a status, or `None` for any other status.
    #[must_use]
    pub const fn from_status(status: u16) -> Option<Self> {
        match status {
            409 => Some(Self::Resolved),
            410 => Some(Self::Gone),
            _ => None,
        }
    }
}

impl EndpointError for QuestionClosed {
    fn status(&self) -> u16 {
        match self {
            Self::Resolved => 409,
            Self::Gone => 410,
        }
    }
    fn tag(&self) -> &'static str {
        match self {
            Self::Resolved => "Resolved",
            Self::Gone => "Gone",
        }
    }
    fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
        serde_json::to_value(self)
    }
    /// `dogsled web` sends no envelope for these cases: only the status decides.
    fn decode(_: u16, _: &str, _: serde_json::Value) -> Option<Result<Self, DecodeFailure>> {
        None
    }
}

crate::endpoint!(
    /// The pending questions of one host, oldest first. A host that the reply lists in `gaps`
    /// was not read: its list is unknown, not empty. 500 is a store failure and 502 a
    /// host, IPC or peer failure, each with `{"error": ...}`. There is no read of one
    /// question by its ID.
    ListHostQuestions,
    Get,
    "/api/hosts/{host}/questions",
    HostPath,
    (),
    (),
    PendingList,
    NoError
);

/// The path of a host attachment: the fleet host label and the attachment's file name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentPath {
    pub host: String,
    pub name: String,
}

/// A host attachment's reply. It is not JSON: the body is the raw image bytes, and the
/// `Content-Type` header names their type (`image/jpeg` for `jpg`, `image/webp` for `webp`,
/// otherwise `image/png`). A reader builds it from the reply, never by decoding the body. It
/// carries no `Debug`: image bytes are never logged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

crate::endpoint!(
    /// One attachment that the owning host serves, for display only: a question form's image
    /// media. 200 carries the raw bytes ([`Attachment`]). 404 is an invalid or missing name
    /// or file, 500 another storage failure, and 502 a forwarding failure or an invalid binary
    /// relay, each with `{"error": ...}`.
    GetHostAttachment,
    Get,
    "/api/hosts/{host}/attachments/{name}",
    AttachmentPath,
    (),
    (),
    Attachment,
    NoError
);

crate::endpoint!(
    /// Answer a question: one `{id, value}` per answer field, in form order. The server
    /// checks no revision and no required field. 409 is an answered question and 410 a
    /// question that is not there; 400 a malformed body, 413 an oversized one, 500 a store
    /// failure and 502 a forwarding failure.
    AnswerQuestion,
    Post,
    "/api/hosts/{host}/questions/{id}/answer",
    QuestionPath,
    (),
    AnswerBody,
    Answered,
    QuestionClosed
);

crate::endpoint!(
    /// Reject an interview with an optional reason, without its draft answers. 409 is a
    /// resolved interview and 410 a question that is not there; the other statuses are those
    /// of `AnswerQuestion`.
    RejectQuestion,
    Post,
    "/api/hosts/{host}/questions/{id}/reject",
    QuestionPath,
    (),
    Rejection,
    Rejected,
    QuestionClosed
);

crate::endpoint!(
    /// Close a question without an answer. The agent gets no reply: an `end_turn` ask gets
    /// no answer record, and a waiting `interview` poll ends as dismissed. 409 is a resolved
    /// interview and 410 a question that is not there; each means the item is already
    /// closed. The other statuses are those of `AnswerQuestion`.
    DismissQuestion,
    Post,
    "/api/hosts/{host}/questions/{id}/dismiss",
    QuestionPath,
    (),
    (),
    Dismissed,
    QuestionClosed
);

crate::endpoint!(
    /// Send key presses to an agent's terminal. The server admits only its allowed keys,
    /// case-insensitively, and checks the whole list, not the agent's state: 400 names a
    /// missing or refused key, 503 a missing local Herdr socket and 502 a Herdr, machine or
    /// transport failure. A 202 reply has an empty body; it does not say that the agent
    /// unblocked.
    SendAgentKeys,
    Post,
    "/api/agents/{host}/{pane}/keys",
    AgentPath,
    (),
    KeysBody,
    (),
    NoError,
    success: 202
);

crate::endpoint!(
    /// The text on an agent's terminal, with its session and its screen revision. 404 is an
    /// unknown pane; 503 an unavailable or pending detail, a timeout or a disconnected
    /// observer; 502 a failed capture or peer transport.
    GetAgentScreen,
    Get,
    "/api/agents/{host}/{pane}/screen",
    AgentPath,
    (),
    (),
    Screen,
    NoError
);

crate::endpoint!(
    /// Type text into an agent. With `reply: true` it answers the agent's terminal prompt;
    /// the server does not check that the agent is still blocked. 400 is a blank text, 404 an
    /// unknown local pane, 502 a missing live status or a Herdr or peer failure, 503 a missing
    /// local socket. 409 refuses only text without `reply` while the agent is blocked. A 202
    /// reply has an empty body.
    SendPromptReply,
    Post,
    "/api/agents/{host}/{pane}/prompt",
    AgentPath,
    (),
    PromptBody,
    (),
    BlockedNonReply,
    success: 202
);

/// The blocked terminal refused an ordinary message. Only Needs you sends a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedNonReply;

impl EndpointError for BlockedNonReply {
    fn status(&self) -> u16 {
        409
    }
    fn tag(&self) -> &'static str {
        "BlockedNonReply"
    }
    fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
        serde_json::to_value(self)
    }
    fn decode(_: u16, _: &str, _: serde_json::Value) -> Option<Result<Self, DecodeFailure>> {
        None
    }
}

crate::endpoint!(
    GetAgentDecisions,
    Get,
    "/api/agents/{host}/{pane}/decisions",
    AgentPath,
    (),
    (),
    crate::autonomy::DecisionList,
    NoError
);
// These owner routes return untagged error prose. The typed client classifies 409 by route.
crate::error_body!(LeadKeyConflict, status: 409, {});
impl Default for LeadKeyConflict {
    fn default() -> Self {
        Self::new()
    }
}
// Only the accepting service can confirm it refused the request before recording it.
// A generic 503, including one from a gateway, cannot establish this.
crate::error_body!(LeadNotAccepted, status: 503, {});
impl Default for LeadNotAccepted {
    fn default() -> Self {
        Self::new()
    }
}
crate::endpoint_errors!(LeadStartError {
    LeadKeyConflict,
    LeadNotAccepted
});
crate::error_body!(BranchDropRefused, status: 409, {});
impl Default for BranchDropRefused {
    fn default() -> Self {
        Self::new()
    }
}
crate::endpoint_errors!(RecordedDropError { BranchDropRefused });

crate::endpoint!(CreateLead, Post, "/api/leads", (), (), crate::agents::CreateLeadBody, crate::agents::LeadStartView, LeadStartError, success: 202);
crate::endpoint!(
    DropRecordedBranch,
    Post,
    "/api/branches/drop",
    (),
    (),
    crate::lead_work::DropBranchBody,
    crate::lead_work::DropBranchReply,
    RecordedDropError
);

crate::endpoint!(
    GetModels,
    Get,
    "/api/models",
    (),
    (),
    (),
    crate::models::ModelCatalogue,
    NoError
);

/// The settings handler uses an untagged JSON code for the unpublished 404.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsRefusal {
    Unpublished,
    Refused,
    Busy,
    Timeout,
}
impl EndpointError for SettingsRefusal {
    fn status(&self) -> u16 {
        match self {
            Self::Unpublished => 404,
            Self::Refused => 409,
            Self::Busy => 503,
            Self::Timeout => 504,
        }
    }
    fn tag(&self) -> &'static str {
        match self {
            Self::Unpublished => "settings_unavailable",
            Self::Refused => "settings_refused",
            Self::Busy => "settings_busy",
            Self::Timeout => "settings_timeout",
        }
    }
    fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
        serde_json::to_value(self)
    }
    fn decode(_: u16, _: &str, _: serde_json::Value) -> Option<Result<Self, DecodeFailure>> {
        None
    }
}
crate::endpoint!(
    GetAgentSettings,
    Get,
    "/api/agents/{host}/{pane}/settings",
    AgentPath,
    (),
    (),
    crate::models::AgentSettings,
    SettingsRefusal
);
crate::endpoint!(
    ChangeAgentSettings,
    Post,
    "/api/agents/{host}/{pane}/settings",
    AgentPath,
    (),
    crate::models::SettingsChange,
    crate::models::AgentSettings,
    SettingsRefusal
);
crate::endpoint!(
    RefreshAgentSettings,
    Post,
    "/api/agents/{host}/{pane}/settings/refresh",
    AgentPath,
    (),
    (),
    crate::models::AgentSettings,
    SettingsRefusal
);
crate::endpoint!(
    SetFleetAutonomy,
    Post,
    "/api/autonomy/fleet",
    (),
    (),
    crate::autonomy::SwitchBody,
    crate::autonomy::SwitchBody,
    NoError
);
crate::error_body!(AgentSwitchConflict, status: 409, {});
impl Default for AgentSwitchConflict {
    fn default() -> Self {
        Self::new()
    }
}
crate::endpoint_errors!(AgentSwitchError {
    AgentSwitchConflict
});
crate::endpoint!(
    SetAgentAutonomy,
    Post,
    "/api/agents/{host}/{pane}/autonomy",
    AgentPath,
    (),
    crate::autonomy::SwitchBody,
    crate::autonomy::SwitchBody,
    AgentSwitchError
);
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricsQuery {
    pub window: crate::metrics::Window,
    pub group: crate::metrics::ToolGroup,
    pub run_group: crate::metrics::RunGroup,
}
crate::endpoint!(
    GetMetrics,
    Get,
    "/api/metrics",
    (),
    MetricsQuery,
    (),
    crate::metrics::MetricsReport,
    NoError
);

crate::endpoint!(FocusAgent, Post, "/api/agents/{host}/{pane}/focus", AgentPath, (), (), (), NoError, success: 202);
crate::endpoint!(CloseAgent, Post, "/api/agents/{host}/{pane}/close", AgentPath, (), (), (), NoError, success: 202);
crate::endpoint!(
    GetAgentFiles,
    Get,
    "/api/agents/{host}/{pane}/files",
    AgentPath,
    (),
    (),
    crate::files::FilesState,
    NoError
);
