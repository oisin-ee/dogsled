//! The selected agent: its subscription ID, its detail frames and the cursor it offers.

use dogsled_contract::{
    agents::{ActivityView, AgentAddress, AgentEvent, DetailSession},
    live::{ClientFrame, ServerFrame},
};

use super::conversations::{Conversations, UpdateResult};

/// The latest selection. Its ID changes on every new subscription, so a frame of an older
/// one, even for the same address, never reaches the new view.
#[derive(Default)]
pub(crate) struct Selection {
    pub(crate) id: u64,
    pub(crate) address: Option<AgentAddress>,
    pub(crate) agent: Option<Result<Box<AgentEvent>, String>>,
    /// `Err` means the activity of this subscription is unavailable.
    pub(crate) activity: Option<Result<Box<ActivityView>, ()>>,
    pub(crate) session: Option<DetailSession>,
    pub(crate) transcript_error: Option<String>,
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

    /// A new physical connection: a fresh ID, and no transient detail of the old one.
    pub(crate) fn reconnect(&mut self) {
        self.id = self.id.wrapping_add(1);
        self.agent = None;
        self.activity = None;
    }

    /// Whether a retained history may be shown beside the agent's current session.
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
                self.session = Some(event.session.clone());
                self.agent = Some(Ok(event));
            }
            ServerFrame::AgentUnavailable { id, error } if id == self.id => {
                self.agent = Some(Err(error));
            }
            ServerFrame::Activity { id, view } if id == self.id => self.activity = Some(Ok(view)),
            ServerFrame::ActivityUnavailable { id } if id == self.id => {
                self.activity = Some(Err(()))
            }
            ServerFrame::Conversation { id, update } if id == self.id => {
                let Some(address) = &self.address else {
                    return;
                };
                match conversations.apply(address, *update) {
                    UpdateResult::Current => {
                        self.transcript_error = None;
                        self.reset_conversation = false;
                    }
                    UpdateResult::Unavailable(error) => self.transcript_error = Some(error),
                    UpdateResult::NeedsReset => {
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
