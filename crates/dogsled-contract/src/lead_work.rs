//! Service evidence for lead teams, landings and repository decisions.

use crate::{ObservationAvailability, agents::AgentAddress};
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
    /// Absent for a pull request indexed for an unled branch.
    pub lead_id: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadTeam {
    pub lead_id: String,
    /// Recorded on the host that owns this lead record.
    #[serde(default)]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
    /// A current pane whose live terminal matches the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<AgentAddress>,
    pub members: Vec<TeamMember>,
    pub receipts: Vec<LeadReceipt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub item_id: String,
    pub kind: TeamMemberKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_role: Option<WorkerProfileRole>,
    pub address: Option<AgentAddress>,
    pub name: String,
    pub state: TeamMemberState,
    pub branch: Option<String>,
    pub closed_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamMemberKind {
    Agent,
    Job,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "facet", derive(facet::Facet))]
#[repr(C)]
#[serde(rename_all = "snake_case")]
pub enum WorkerProfileRole {
    Writer,
    Reviewer,
    Scout,
    Architect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamMemberState {
    Working,
    Blocked,
    Done,
    Closed,
    Dropped,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadReceipt {
    pub repository: String,
    pub number: u64,
    pub head_ref: String,
    pub merge_oid: Option<String>,
    pub merged_ms: Option<u64>,
    pub branch_removed: Option<bool>,
    pub workers_closed: u64,
    pub jobs_closed: u64,
    pub recorded_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryDecision {
    pub repository: String,
    pub branches: Vec<UnledBranch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnledBranch {
    pub host: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    pub ahead: u64,
    pub pull_request: Option<(u64, PullRequestState)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DropBranchBody {
    pub host: String,
    pub item: String,
    pub branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DropBranchReply {
    pub branch: String,
    pub discarded: u64,
}
