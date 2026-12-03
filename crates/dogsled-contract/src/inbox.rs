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
