//! The selected agent: its subscription ID, its detail frames and the cursor it offers.

use dogsled_contract::{
    agents::{ActivityView, AgentAddress, AgentEvent, DetailSession},
    live::{ClientFrame, ServerFrame},
};

use super::conversations::{Conversations, UpdateResult};

/// Why a detail of the selection is unavailable. The server's text is not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gap {
    /// The server published that it cannot read it.
    Server,
    /// The connection that carried it is gone; the next one sends it again.
    Lost,
}

/// The latest selection. Its ID changes on every new subscription, so a frame of an older
/// one, even for the same address, never reaches the new view.
#[derive(Default)]
pub(crate) struct Selection {
    pub(crate) id: u64,
    pub(crate) address: Option<AgentAddress>,
    pub(crate) agent: Option<Result<Box<AgentEvent>, Gap>>,
    pub(crate) activity: Option<Result<Box<ActivityView>, Gap>>,
    pub(crate) session: Option<DetailSession>,
    /// This selection's own subscription confirmed the session: an agent frame, or a
    /// conversation frame that applied. Until then a cached history of the address stays
    /// private; another agent may run at that pane now. Its cursor is still offered.
    pub(crate) confirmed: bool,
    /// The server could not read the selected history.
    pub(crate) transcript_unavailable: bool,
    /// This subscription applied a conversation frame and no loss has followed it: the history
    /// is the server's current one, not a retained copy.
    pub(crate) transcript_current: bool,
    /// Ask for the conversation without a cursor: the retained base cannot be spliced.
    pub(crate) reset_conversation: bool,
}

impl Selection {
    /// Follow another address, or none, with a fresh ID.
    pub(crate) fn select(
        &mut self,
        address: Option<AgentAddress>,
        conversations: &mut Conversations,
    ) {
        // A base of another session cannot receive more splices once we leave. Do not show
        // it on a later visit before that agent's first event.
        if let Some(previous) = &self.address
            && conversations
                .session(previous)
                .is_some_and(|session| !self.session_matches(session))
        {
            conversations.discard(previous);
        }
        if let Some(address) = &address {
            conversations.visit(address);
        }
        *self = Self {
            id: self.id.wrapping_add(1),
            address,
            ..Self::default()
        };
    }

    /// The attempt that carried this subscription is retired: a fresh ID for the next one,
    /// and its detail is unavailable until then.
    pub(crate) fn lost(&mut self) {
        self.id = self.id.wrapping_add(1);
        self.agent = Some(Err(Gap::Lost));
        self.activity = Some(Err(Gap::Lost));
        self.transcript_current = false;
    }

    /// A new connection: no transient detail of the old one. The ID moved at the loss.
    pub(crate) fn connected(&mut self) {
        self.agent = None;
        self.activity = None;
    }

    /// Whether a retained history may be shown: this selection confirmed the session, and the
    /// history belongs to the agent's current session.
    pub(crate) fn shows(&self, session: &str) -> bool {
        self.confirmed && self.session_matches(session)
    }

    /// Whether a retained history belongs to the agent's current session, as far as known.
    pub(crate) fn session_matches(&self, session: &str) -> bool {
        match &self.session {
            Some(DetailSession::Available(current)) => current == session,
            Some(DetailSession::Unavailable) => false,
            None => true,
        }
    }

    /// The `Open` frame of the current selection, offering the cached cursor.
    pub(crate) fn frame(&self, conversations: &Conversations) -> ClientFrame {
        let conversation = if self.reset_conversation {
            None
        } else {
            self.address
                .as_ref()
                .and_then(|address| conversations.cursor(address))
                .cloned()
        };
        ClientFrame::Open {
            id: self.id,
            address: self.address.clone(),
            conversation,
        }
    }

    /// Apply a detail frame of this subscription. A history that cannot be updated moves the
    /// selection to a fresh ID, which the caller sends again.
    pub(crate) fn receive(&mut self, frame: ServerFrame, conversations: &mut Conversations) {
        match frame {
            ServerFrame::Agent { id, event } if id == self.id => {
                self.confirmed = true;
                self.session = Some(event.session.clone());
                self.agent = Some(Ok(event));
            }
            ServerFrame::AgentUnavailable { id, .. } if id == self.id => {
                self.agent = Some(Err(Gap::Server));
            }
            ServerFrame::Activity { id, view } if id == self.id => self.activity = Some(Ok(view)),
            ServerFrame::ActivityUnavailable { id } if id == self.id => {
                self.activity = Some(Err(Gap::Server));
            }
            ServerFrame::Conversation { id, update } if id == self.id => {
                let Some(address) = &self.address else {
                    return;
                };
                match conversations.apply(address, *update) {
                    UpdateResult::Current => {
                        self.confirmed = true;
                        self.transcript_unavailable = false;
                        self.transcript_current = true;
                        self.reset_conversation = false;
                    }
                    UpdateResult::Unavailable => {
                        self.transcript_unavailable = true;
                        self.transcript_current = false;
                    }
                    UpdateResult::NeedsReset => {
                        self.transcript_current = false;
                        // Reopen without a base. Late frames of the old ID cannot change the
                        // history that we keep until the reset arrives.
                        self.id = self.id.wrapping_add(1);
                        self.reset_conversation = true;
                    }
                }
            }
            _ => {}
        }
    }
}
