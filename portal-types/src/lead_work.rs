//! Cached GitHub evidence for the leads' pull requests.

use crate::ObservationAvailability;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestIndex {
    /// Each entry is one host's view of a repository. Multiple hosts can index the
    /// same GitHub repository independently, with different revisions and fetch times.
    pub repositories: Vec<RepositoryPulls>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryPulls {
    pub repository: String,
    /// Changes only when the attributed rows change, not when a refresh retries or fails.
    pub revision: u64,
    /// Last complete read, if any. Use with `availability` to distinguish an empty
    /// result from a repository that has not returned a usable result yet.
    pub fetched_ms: Option<u64>,
    pub availability: ObservationAvailability,
    pub error: Option<String>,
    pub pulls: Vec<PullRequestRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestRow {
    pub lead_id: String,
    pub member_id: Option<String>,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PullRequestState,
    pub checks: PullRequestChecks,
    pub author: Option<String>,
    pub head_repository: String,
    pub head_ref: String,
    pub head_oid: String,
    pub base_ref: String,
    pub merged_ms: Option<u64>,
    pub merge_oid: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestState {
    Draft,
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestChecks {
    Expected,
    Pending,
    Success,
    Error,
    Failure,
    Unknown,
}
