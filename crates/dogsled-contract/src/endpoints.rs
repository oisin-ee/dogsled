//! Owner routes of `dogsled web` that the core reads as typed endpoints.
//!
//! `dogsled web` answers a failure with `{"error": ...}`, `{"error": ..., "code": ...}` or an
//! empty body, not with the common error envelope. A reader classifies such a reply by its
//! status and keeps the body only as a diagnostic.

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
