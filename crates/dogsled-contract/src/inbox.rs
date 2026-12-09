//! Actionable items in the portal's unified inbox.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxKind {
    Review,
    Question,
    /// A terminal prompt on the agent's screen.
    Prompt,
    UnseenWorker,
    /// The agent ended its turn with `end_turn` blocked. Its message is the title.
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxItem {
    #[serde(default = "local_host")]
    pub host: String,
    pub kind: InboxKind,
    pub id: String,
    /// The review's number of submitted revisions; 0 for other kinds.
    #[serde(default)]
    pub revision: u64,
    pub pane: String,
    pub title: String,
    pub agent_title: Option<String>,
    pub repository: Option<String>,
    pub age_ms: u64,
    /// The occurrence of a derived item that the owner can dismiss: the blocked signal of a
    /// `Blocked` item, or the worker message of an `UnseenWorker` item. Absent for other kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<String>,
}

/// The body of `DismissNeed`: one occurrence of a derived item that the owner acknowledges.
/// The item leaves Needs you, and a new occurrence shows again. The agent gets nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeedDismissal {
    /// The fleet host label of the item.
    pub host: String,
    /// `Blocked` or `UnseenWorker`. Other kinds are records with their own dismiss route.
    pub kind: InboxKind,
    pub id: String,
    pub occurrence: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxView {
    pub count: usize,
    pub items: Vec<InboxItem>,
    /// Hosts whose items could not be read. Absent when every host answered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<HostGap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostGap {
    pub host: String,
    pub error: String,
}

#[must_use]
pub fn local_host() -> String {
    "local".to_owned()
}
