//! A terminal prompt: the keys that may answer it, the agent's screen, and the reply draft.
//!
//! A prompt is a separate blocked *state* of the agent's terminal (`AgentView::blocked`, or
//! the state `blocked`). An `end_turn` blocked ending is not one: it opens the agent's work
//! and never authorizes typing into its terminal.

use std::collections::BTreeMap;

use dogsled_contract::agents::{AgentEvent, AgentView, BlockedPrompt, DetailRevisions};

use super::{AgentKey, PanelKey};

/// The keys that `dogsled web` sends to a terminal (`apps/dogsled/src/web/agents.rs`). The
/// server admits them case-insensitively. Home's inline keys and the prompt panel share this
/// one list.
const ALLOWED_KEYS: &[&str] = &[
    "enter",
    "esc",
    "tab",
    "space",
    "backspace",
    "delete",
    "ctrl+c",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
    "y",
    "n",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "0",
];

/// Whether the server admits `key`, as it checks it: case-insensitively.
pub(crate) fn allowed_key(key: &str) -> bool {
    ALLOWED_KEYS.contains(&key.to_ascii_lowercase().as_str())
}

/// The panel's terminal keys after the prompt's own options: the key, its text and its
/// accessible name when the text is a glyph.
const PANEL_KEYS: &[(&str, &str, Option<&str>)] = &[
    ("esc", "Esc", None),
    ("enter", "Enter", None),
    ("up", "↑", Some("Arrow up")),
    ("down", "↓", Some("Arrow down")),
];

/// The agent's terminal state: the inventory's, updated by the selected agent's newest event
/// as the console merges them (`web/src/agent_view.rs:474–488`).
pub(super) struct Terminal {
    pub(super) blocked: bool,
    pub(super) prompt: Option<BlockedPrompt>,
}

pub(super) fn terminal(agent: Option<&AgentView>, event: Option<&AgentEvent>) -> Terminal {
    let mut state = agent.map(|agent| agent.state.clone());
    let mut prompt = agent.and_then(|agent| agent.blocked.clone());
    if let Some(event) = event {
        if let Some(current) = &event.state {
            state = Some(current.clone());
            prompt.clone_from(&event.blocked);
        } else if event.blocked.is_some() {
            prompt.clone_from(&event.blocked);
        }
    }
    Terminal {
        blocked: state.as_deref() == Some("blocked") || prompt.is_some(),
        prompt,
    }
}

/// The published options first, each "key · label", then Esc, Enter, ↑ and ↓.
pub(super) fn panel_keys(prompt: Option<&BlockedPrompt>) -> Vec<PanelKey> {
    prompt
        .iter()
        .flat_map(|prompt| &prompt.options)
        .map(|option| PanelKey {
            key: option.key.clone(),
            text: format!("{} · {}", option.key, option.label),
            label: None,
            allowed: allowed_key(&option.key),
        })
        .chain(PANEL_KEYS.iter().map(|&(key, text, label)| PanelKey {
            key: key.to_owned(),
            text: text.to_owned(),
            label: label.map(str::to_owned),
            allowed: true,
        }))
        .collect()
}

/// Whether the panel offers `key`: exactly a published option's key, or a panel key.
pub(super) fn panel_offers(prompt: Option<&BlockedPrompt>, key: &str) -> bool {
    panel_keys(prompt)
        .iter()
        .any(|offered| offered.allowed && offered.key == key)
}

/// "Agent needs your response" when the screen gave no question.
pub(super) fn title(prompt: Option<&BlockedPrompt>) -> String {
    prompt.map_or_else(
        || "Agent needs your response".to_owned(),
        |prompt| prompt.question.clone(),
    )
}

/// The key of one screen read: a new key reads again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ScreenKey {
    pub(super) target: AgentKey,
    pub(super) window: u64,
    pub(super) session: String,
    pub(super) trigger: u64,
}

/// The newest screen read: its key, and its request and credential while it is in flight.
pub(super) struct Issued {
    pub(super) key: ScreenKey,
    pub(super) request: Option<(u64, u64)>,
}

/// A screen of the followed agent, with the session that it was read in.
pub(super) struct Shown {
    pub(super) target: AgentKey,
    pub(super) session: String,
    pub(super) text: String,
}

/// One prompt instance: an agent at its address, in one detail session. Another agent at the
/// same pane is another instance; its draft, keys and replies are its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Instance {
    pub(super) target: AgentKey,
    pub(super) session: String,
}

/// An outstanding prompt reply: its request, credential, instance and text, to restore on
/// failure into that instance's draft only.
pub(super) struct ReplyWrite {
    pub(super) request: u64,
    pub(super) credential: u64,
    pub(super) instance: Instance,
    pub(super) text: String,
}

/// The newest panel key of one prompt instance.
pub(super) struct KeyWrite {
    pub(super) request: u64,
    pub(super) credential: u64,
    pub(super) instance: Instance,
    pub(super) state: crate::region::Submission,
}

/// The selected agent's prompt state, and the reply drafts.
#[derive(Default)]
pub(super) struct Prompt {
    /// The agent whose events the fields below follow.
    pub(super) target: Option<AgentKey>,
    /// The revisions of its last event.
    revisions: Option<DetailRevisions>,
    /// It was blocked after its last event.
    blocked: bool,
    /// Moves on each event that changes the screen of a blocked agent.
    pub(super) trigger: u64,
    /// The trigger when the agent was followed: no event has asked for its screen while they
    /// are equal (`web/src/agent_view.rs:629–631`).
    pub(super) followed_at: u64,
    pub(super) issued: Option<Issued>,
    pub(super) screen: Option<Shown>,
    /// Reply drafts by prompt instance.
    pub(super) replies: BTreeMap<Instance, String>,
    pub(super) reply: Option<ReplyWrite>,
    pub(super) reply_failure: Option<(Instance, crate::region::RequestError)>,
    /// The panel key in flight or failed.
    pub(super) key: Option<KeyWrite>,
}

impl Prompt {
    /// Nothing of the identity: no target, screen, draft or reply. The trigger stays.
    pub(super) fn cleared(&self) -> Self {
        Self {
            trigger: self.trigger,
            followed_at: self.trigger,
            ..Self::default()
        }
    }

    /// Follow another agent, or none: its screen and its revisions start again. Its screen is
    /// read once an event asks for it, and not while the event marks the screen pending.
    pub(super) fn follow(&mut self, target: Option<&AgentKey>, blocked: bool) {
        if self.target.as_ref() == target {
            return;
        }
        self.target = target.cloned();
        self.revisions = None;
        self.blocked = blocked;
        self.screen = None;
        self.issued = None;
        self.followed_at = self.trigger;
    }

    /// An event of the followed agent asked for its screen.
    pub(super) const fn due(&self) -> bool {
        self.trigger != self.followed_at
    }

    /// A new event of the followed agent. Older peers send no revisions: each of their events
    /// changes the screen. A part that the event marks pending is not read yet. An agent that
    /// is no longer blocked drops its screen; another session drops it too.
    pub(super) fn event(&mut self, event: &AgentEvent, session_changed: bool) {
        let was_blocked = self.blocked;
        let blocked = blocked_after(event, was_blocked);
        let changed = event.revisions.as_ref().is_none_or(|revisions| {
            self.revisions
                .as_ref()
                .is_none_or(|held| held.screen != revisions.screen)
        });
        let pending = event.pending.as_ref().is_some_and(|pending| pending.screen);
        if session_changed || !blocked {
            self.screen = None;
        }
        if blocked && (changed || !was_blocked || session_changed) && !pending {
            self.trigger = self.trigger.wrapping_add(1);
        }
        self.revisions.clone_from(&event.revisions);
        self.blocked = blocked;
    }
}

/// An event's blocked state: its prompt, its state, or the state before it.
pub(super) fn blocked_after(event: &AgentEvent, was_blocked: bool) -> bool {
    event.blocked.is_some()
        || event
            .state
            .as_deref()
            .map_or(was_blocked, |state| state == "blocked")
}
