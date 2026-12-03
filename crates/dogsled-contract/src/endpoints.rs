//! Owner routes of `dogsled web` that the core reads as typed endpoints.
//!
//! `dogsled web` answers a failure with `{"error": ...}`, `{"error": ..., "code": ...}` or an
//! empty body, not with the common error envelope. A reader classifies such a reply by its
//! status and keeps the body only as a diagnostic.

use serde::{Deserialize, Serialize};

use crate::{BoardView, NoError};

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
