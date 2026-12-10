//! Owner-scoped data shared by the loopback and paired portal entrances.
use serde::{Deserialize, Serialize};

/// The exact reply the owner read. A pane alone is not a conversation identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "facet", derive(facet::Facet))]
#[serde(deny_unknown_fields)]
pub struct ReceiptKey {
    pub host: String,
    pub pane: String,
    pub session: String,
    pub id: String,
}

impl ReceiptKey {
    /// A stable DOM key for an exact edge. The browser does not persist it.
    #[must_use]
    pub fn storage_key(&self) -> String {
        serde_json::to_string(&(&self.host, &self.pane, &self.session, &self.id))
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyReceipts {
    pub entries: Vec<ReceiptKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedOn {
    pub day: u32,
    pub month: u32,
    pub year: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerSession {
    pub display_name: Option<String>,
    pub entrance: DeviceEntrance,
    /// A loopback session has no paired device.
    pub paired_on: Option<PairedOn>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "facet", derive(facet::Facet))]
#[repr(C)]
#[serde(rename_all = "snake_case")]
pub enum DeviceEntrance {
    Direct,
    Local,
}
