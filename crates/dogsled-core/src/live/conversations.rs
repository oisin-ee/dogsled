//! Conversation histories, kept per host for the most recently visited panes.
//!
//! A splice is checked first and then applied in place: the kept turns move inside their
//! vector and are never cloned.

use std::collections::{BTreeMap, VecDeque};

use dogsled_contract::{
    agents::{AgentAddress, Turn},
    live::{ConversationCursor, ConversationUpdate},
};

/// Complete histories for the sixteen most recently visited panes on each host.
const CAPACITY: usize = 16;

#[derive(Default)]
pub(crate) struct Conversations {
    hosts: BTreeMap<String, VecDeque<History>>,
}

pub(crate) struct History {
    pub(crate) pane: String,
    pub(crate) cursor: ConversationCursor,
    pub(crate) session: String,
    pub(crate) turns: Vec<Turn>,
    pub(crate) truncated: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum UpdateResult {
    Current,
    /// The server could not read the history. The retained base stays.
    Unavailable(String),
    /// The base or the range does not fit. Keep the history and ask without a cursor.
    NeedsReset,
}

impl Conversations {
    pub(crate) fn history(&self, address: &AgentAddress) -> Option<&History> {
        self.hosts
            .get(&address.host)?
            .iter()
            .find(|entry| entry.pane == address.pane)
    }

    fn history_mut(&mut self, address: &AgentAddress) -> Option<&mut History> {
        self.hosts
            .get_mut(&address.host)?
            .iter_mut()
            .find(|entry| entry.pane == address.pane)
    }

    pub(crate) fn cursor(&self, address: &AgentAddress) -> Option<&ConversationCursor> {
        self.history(address).map(|entry| &entry.cursor)
    }

    pub(crate) fn session(&self, address: &AgentAddress) -> Option<&str> {
        self.history(address).map(|entry| entry.session.as_str())
    }

    pub(crate) fn discard(&mut self, address: &AgentAddress) {
        if let Some(entries) = self.hosts.get_mut(&address.host) {
            entries.retain(|entry| entry.pane != address.pane);
        }
    }

    /// Move a pane to the most recent place of its host.
    pub(crate) fn visit(&mut self, address: &AgentAddress) {
        if let Some(entries) = self.hosts.get_mut(&address.host)
            && let Some(index) = entries.iter().position(|entry| entry.pane == address.pane)
            && let Some(entry) = entries.remove(index)
        {
            entries.push_back(entry);
        }
    }

    fn insert(&mut self, address: &AgentAddress, history: History) {
        let entries = self.hosts.entry(address.host.clone()).or_default();
        entries.retain(|entry| entry.pane != address.pane);
        entries.push_back(history);
        if entries.len() > CAPACITY {
            entries.pop_front();
        }
    }

    pub(crate) fn apply(
        &mut self,
        address: &AgentAddress,
        update: ConversationUpdate,
    ) -> UpdateResult {
        match update {
            ConversationUpdate::Confirm { cursor } => {
                if self.cursor(address) == Some(&cursor) {
                    UpdateResult::Current
                } else {
                    UpdateResult::NeedsReset
                }
            }
            ConversationUpdate::Reset {
                cursor,
                session,
                turns,
                truncated,
            } => {
                self.insert(
                    address,
                    History {
                        pane: address.pane.clone(),
                        cursor,
                        session,
                        turns,
                        truncated,
                    },
                );
                UpdateResult::Current
            }
            ConversationUpdate::Splice {
                base,
                cursor,
                drop_front,
                keep,
                turns,
                truncated,
            } => {
                let Some(entry) = self.history_mut(address) else {
                    return UpdateResult::NeedsReset;
                };
                if entry.cursor != base || base.token != cursor.token || base == cursor {
                    return UpdateResult::NeedsReset;
                }
                let Some(end) = drop_front
                    .checked_add(keep)
                    .filter(|end| *end <= entry.turns.len())
                else {
                    return UpdateResult::NeedsReset;
                };
                entry.turns.truncate(end);
                entry.turns.drain(..drop_front);
                entry.turns.extend(turns);
                entry.cursor = cursor;
                entry.truncated = truncated;
                self.visit(address);
                UpdateResult::Current
            }
            ConversationUpdate::Unavailable { error } => UpdateResult::Unavailable(error),
        }
    }
}
