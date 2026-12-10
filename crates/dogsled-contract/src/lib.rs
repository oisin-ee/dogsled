//! Shared endpoint declarations and strict typed error decoding, and the wire types of
//! `dogsled web`. The server builds the wire types from its board; the portal UI reads them.
//! The wire types hold data only, so they compile to wasm32 as well.

/// Declare an endpoint:
/// `endpoint!(Name, Method, "/api/path", Path, Query, Body, Response, Error);`.
/// Doc comments before the name document the endpoint type.
#[macro_export]
macro_rules! endpoint {
    ($(#[$doc:meta])* $name:ident, $method:ident, $path:literal, $params:ty, $query:ty, $body:ty, $response:ty, $error:ty $(, success: $success:literal)? $(,)?) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $name;
        impl $crate::Endpoint for $name {
            const METHOD: $crate::Method = $crate::Method::$method;
            const PATH: &'static str = $path;
            type Path = $params;
            type Query = $query;
            type Body = $body;
            type Response = $response;
            type Error = $error;
            $(const SUCCESS: u16 = $success;)?
        }
    };
}

pub mod agents;
pub mod asks;
pub mod autonomy;
pub mod documents;
pub mod endpoints;
pub mod errors;
pub mod files;
pub mod inbox;
pub mod lead_work;
pub mod live;
pub mod metrics;
pub mod models;
pub mod portal_owner;
pub mod questions;
#[cfg(test)]
mod tests;

pub use endpoints::GetBoard;
pub use errors::CommonError;

/// The closed set of domain errors declared by an endpoint.
pub trait EndpointError: Sized {
    fn status(&self) -> u16;
    /// The declaration's tag, never a value read from a response.
    fn tag(&self) -> &'static str;
    fn body(&self) -> Result<serde_json::Value, serde_json::Error>;
    fn decode(
        status: u16,
        tag: &str,
        body: serde_json::Value,
    ) -> Option<Result<Self, DecodeFailure>>;
}

/// An operation without domain errors still admits common failures.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum NoError {}

impl EndpointError for NoError {
    fn status(&self) -> u16 {
        match *self {}
    }
    fn tag(&self) -> &'static str {
        match *self {}
    }
    fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
        match *self {}
    }
    fn decode(_: u16, _: &str, _: serde_json::Value) -> Option<Result<Self, DecodeFailure>> {
        None
    }
}

/// Declare an error enum using local or qualified body names.
/// `endpoint_errors!(NotesUpdateError as UpdateError { errors::RevisionConflict });`.
/// The unique Rust name is used by codegen; callers may use the local alias.
/// Default serde external tagging works for JSON and the binary shell bridge.
#[macro_export]
macro_rules! endpoint_errors {
    ($full:ident as $name:ident { $($body:tt)* }) => {
        $crate::endpoint_errors!(@collect [$full $name] [] $($body)* ,);
    };
    ($name:ident { $($body:tt)* }) => {
        $crate::endpoint_errors!(@collect [$name] [] $($body)* ,);
    };
    (@collect $names:tt [$($pairs:tt)*] ,) => {
        $crate::endpoint_errors!(@emit $names [$($pairs)*]);
    };
    (@collect $names:tt [$($pairs:tt)*]) => {
        $crate::endpoint_errors!(@emit $names [$($pairs)*]);
    };
    (@collect $names:tt [$($pairs:tt)*] $head:ident $($tail:tt)*) => {
        $crate::endpoint_errors!(@path $names [$($pairs)*] [] $head $($tail)*);
    };
    (@path $names:tt [$($pairs:tt)*] [$($prefix:tt)*] $head:ident :: $($tail:tt)*) => {
        $crate::endpoint_errors!(@path $names [$($pairs)*] [$($prefix)* $head ::] $($tail)*);
    };
    (@path $names:tt [$($pairs:tt)*] [$($prefix:tt)*] $last:ident, $($tail:tt)*) => {
        $crate::endpoint_errors!(@collect $names [$($pairs)* ($last, $($prefix)* $last)] $($tail)*);
    };
    (@emit [$full:ident $name:ident] $pairs:tt) => {
        $crate::endpoint_errors!(@enum $full $pairs);
        pub type $name = $full;
    };
    (@emit [$name:ident] $pairs:tt) => {
        $crate::endpoint_errors!(@enum $name $pairs);
    };
    (@enum $name:ident [$(($variant:ident, $body:ty))*]) => {
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        #[cfg_attr(feature = "facet", derive(facet::Facet))]
        #[repr(C)]
        pub enum $name { $($variant($body),)* }

        impl $crate::EndpointError for $name {
            fn status(&self) -> u16 {
                match self { $(Self::$variant(_) => <$body as $crate::errors::ErrorBody>::STATUS,)* }
            }
            fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
                serde_json::to_value(self)
            }
            fn tag(&self) -> &'static str {
                match self { $(Self::$variant(_) => stringify!($variant),)* }
            }
            fn decode(status: u16, tag: &str, body: serde_json::Value) -> Option<Result<Self, $crate::DecodeFailure>> {
                $(if status == <$body as $crate::errors::ErrorBody>::STATUS && tag == stringify!($variant) {
                    return Some(serde_json::from_value(body).map_err($crate::DecodeFailure::from));
                })*
                None
            }
        }
    };
}

/// JSON failure structure without the input value or serde's value-bearing prose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonFailure {
    pub category: serde_json::error::Category,
    pub line: usize,
    pub column: usize,
}

impl From<serde_json::Error> for JsonFailure {
    fn from(error: serde_json::Error) -> Self {
        Self {
            category: error.classify(),
            line: error.line(),
            column: error.column(),
        }
    }
}

/// Strict decoding failures contain no response values, including unknown tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeFailure {
    MissingBody { status: u16 },
    InvalidEnvelope { status: u16 },
    Undeclared { status: u16 },
    Json(JsonFailure),
}

impl From<serde_json::Error> for DecodeFailure {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error.into())
    }
}

/// A non-success response contains either a declared or a common error.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure<D> {
    Common(CommonError),
    Declared(D),
}

impl<D: EndpointError> Failure<D> {
    /// Decode an error only when its status, tag, and fields match the contract.
    ///
    /// # Errors
    /// Returns a diagnostic for missing, malformed, or undeclared bodies.
    pub fn decode(status: u16, body: Option<&[u8]>) -> Result<Self, DecodeFailure> {
        let body: serde_json::Value =
            serde_json::from_slice(body.ok_or(DecodeFailure::MissingBody { status })?)
                .map_err(DecodeFailure::from)?;
        let tag = body
            .as_object()
            .filter(|object| object.len() == 1)
            .and_then(|object| object.iter().next())
            .filter(|(_, payload)| payload.is_object())
            .map(|(tag, _)| tag)
            .ok_or(DecodeFailure::InvalidEnvelope { status })?
            .to_owned();
        if let Some(result) = D::decode(status, &tag, body.clone()) {
            return result.map(Self::Declared);
        }
        if let Some(result) = CommonError::decode(status, &tag, body) {
            return result.map(Self::Common);
        }
        Err(DecodeFailure::Undeclared { status })
    }
}

/// An HTTP method of an endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

/// One API operation, declared once for the server and the core.
pub trait Endpoint {
    /// The HTTP method.
    const METHOD: Method;
    /// The HTTP status of a successful response.
    const SUCCESS: u16 = 200;
    /// The domain failures this operation can return.
    type Error: EndpointError;
    /// The path template with `{name}` segments, such as `/api/events/{id}/rsvps`.
    const PATH: &'static str;
    /// The path parameters: a struct whose serialized field names are the
    /// template's segment names, or `()`.
    type Path;
    /// The query parameters, or `()`.
    type Query;
    /// The JSON request body, or `()`.
    type Body;
    /// The JSON success response, or `()` for an empty body.
    type Response;
}

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Greeting {
    pub message: String,
}
endpoint!(
    GetGreeting,
    Get,
    "/api/greeting",
    (),
    (),
    (),
    Greeting,
    NoError
);

/// Portal payload version; independent of the host observation IPC envelope.
pub const PORTAL_VERSION: u32 = 2;

/// One ordered portal stream carries either a coherent snapshot or connection status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PortalEvent {
    Snapshot(Box<PortalSnapshot>),
    Status(PortalStatus),
}

/// The required discriminator cannot occur in a snapshot's status shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalStatus {
    pub observation: PortalAvailability,
    pub error: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortalAvailability {
    Unavailable,
    Disconnected,
}

/// One coherent portal update. All payloads and gaps belong to this exact publication.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalSnapshot {
    pub version: u32,
    /// The Dogsled release of the server that serves the portal, such as `0.42.0`. The
    /// observation leaves it out; the portal server sets it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dogsled: String,
    pub epoch: String,
    pub revision: u64,
    pub published_ms: u64,
    pub board: Option<BoardView>,
    pub agents: Option<Vec<agents::AgentView>>,
    pub inbox: Option<inbox::InboxView>,
    pub repos: Option<agents::RepoList>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_requests: Option<lead_work::PullRequestIndex>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_teams: Option<Vec<lead_work::LeadTeam>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_decisions: Option<Vec<lead_work::RepositoryDecision>>,
    /// The fleet switch. Absent when autonomy could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autonomy: Option<autonomy::AutonomyView>,
    /// Recent lead starts accepted by this machine. Absent when the ledger cannot be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_starts: Option<Vec<agents::LeadStartView>>,
    pub gaps: Vec<ObservationGap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationAvailability {
    Available,
    Unavailable,
    Failed,
    Unsupported,
    Stale,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationGap {
    pub domain: String,
    pub availability: ObservationAvailability,
    pub detail: String,
}

/// Everything the board shows, grouped by repository.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardView {
    pub hosts: Vec<HostView>,
    pub repos: Vec<RepoGroup>,
    pub generated_ms: u64,
}

/// One repository's rows and todos. `repository: None` is the "Unsorted" group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoGroup {
    pub repository: Option<String>,
    pub rows: Vec<RowView>,
    pub todos: Vec<TodoView>,
}

/// The board group a row belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupView {
    ToLand,
    Attention,
    Running,
    Waiting,
    Held,
}

/// A worker clock is usable only while its sampled live phase is valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerClock {
    pub clock: agents::TurnClock,
    pub valid_until_ms: u64,
}

impl WorkerClock {
    #[must_use]
    pub fn seconds(self, now_ms: u64) -> Option<u64> {
        if now_ms >= self.valid_until_ms {
            return None;
        }
        self.clock.seconds(now_ms)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RowView {
    pub group: GroupView,
    pub kind: String,
    /// The last known owner or execution is not current. Never route actions from this row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ownership_stale: bool,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_id: Option<String>,
    pub name: String,
    pub what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_pane: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<Cleanup>,
    /// A worker in idle/done/closed state whose newest message to its owner is unread.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unseen: bool,
    pub state: String,
    pub activity: String,
    pub age_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_clock: Option<WorkerClock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u64>,
    #[serde(default)]
    pub dirty: bool,
    /// The canonical `host/owner/name` of the agent's repository, when it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
}

/// The known reason a finished row needs cleanup, and the next action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cleanup {
    pub cause: CleanupCause,
    pub action: CleanupAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupCause {
    NeverMerged,
    Dirty,
    MergedNotPushed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupAction {
    Land,
    Commit,
    PushMain,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostView {
    /// Stable host ID in this publication, distinct from the display label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// Time of the last known sample, in Unix milliseconds, even if the host is offline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampled_ms: Option<u64>,
    /// Name reported by the machine, independent of the viewer’s routing alias.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    pub label: String,
    pub service: String,
    pub reachable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<f64>,
    pub cores: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_used_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_free_percent: Option<f64>,
    pub eligible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_ms: Option<u64>,
}

#[cfg(test)]
#[test]
fn legacy_host_view_has_no_id_or_sample_time() -> Result<(), serde_json::Error> {
    let payload = serde_json::json!({
        "label": "peer",
        "service": "down",
        "reachable": false,
        "cores": 0,
        "eligible": false,
    });
    let host: HostView = serde_json::from_value(payload.clone())?;
    assert_eq!(host.host_id, None);
    assert_eq!(host.sampled_ms, None);
    assert_eq!(serde_json::to_value(host)?, payload);
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatusView {
    InProgress,
    Pending,
    Completed,
    Abandoned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoChildView {
    pub status: TodoStatusView,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub unit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItemView {
    pub status: TodoStatusView,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub review: bool,
    pub unit: Option<String>,
    pub children: Vec<TodoChildView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoSectionView {
    pub status: TodoStatusView,
    pub count: usize,
    pub items: Vec<TodoItemView>,
}

/// One agent's todo sections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoView {
    pub session: String,
    pub branch: Option<String>,
    pub revision: u64,
    pub current: String,
    pub pane: String,
    pub sections: Vec<TodoSectionView>,
}
