//! How an agent's turn ended, drawn as a glyph, and the pips of a lead's team.

use dioxus::prelude::*;
use dioxus_icons::lucide::Check;
use dogsled_contract::agents::{AgentView, EndTurnKind};
use dogsled_contract::lead_work::{LeadTeam, TeamMemberKind, TeamMemberState};

use crate::app::InboxItem;

/// What the glyph says to a screen reader. A plain reply has no glyph: the unread dot shows it.
pub(crate) fn label(kind: EndTurnKind) -> Option<&'static str> {
    match kind {
        EndTurnKind::Reply => None,
        EndTurnKind::Ask => Some("Asked you a question"),
        EndTurnKind::Blocked => Some("Blocked"),
        EndTurnKind::Waiting => Some("Waiting on its workers"),
        EndTurnKind::Done => Some("Done"),
    }
}

/// One glyph for each way a turn ends: a yellow disc with `?` for ask, a yellow square with
/// `!` for blocked, a green ring with a centre dot for waiting, and an indigo disc with a
/// check for done.
#[component]
pub(crate) fn EndStateGlyph(kind: EndTurnKind) -> Element {
    let Some(label) = label(kind) else {
        return rsx! {};
    };
    rsx! {
        span { class: "end-state", "data-kind": kind.as_str(), role: "img", aria_label: label, title: label,
            match kind {
                EndTurnKind::Ask => rsx! { span { aria_hidden: "true", "?" } },
                EndTurnKind::Blocked => rsx! { span { aria_hidden: "true", "!" } },
                EndTurnKind::Waiting => rsx! { span { class: "end-state-centre", aria_hidden: "true" } },
                _ => rsx! { Check { size: 9, attributes: dioxus_primitives::dioxus_attributes::attributes!(svg { "aria-hidden": "true" }) } },
            }
        }
    }
}

/// The state of one team member, as its pip draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Pip {
    NeedsYou,
    Running,
    Idle,
    Done,
}

impl Pip {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::NeedsYou => "needs you",
            Self::Running => "running",
            Self::Idle => "idle",
            Self::Done => "done",
        }
    }
}

/// The pip of one member, or none for a member that was dropped or that ended.
pub(crate) fn member_pip(
    member: &dogsled_contract::lead_work::TeamMember,
    inbox: &[InboxItem],
    agents: &[AgentView],
) -> Option<Pip> {
    let address = member.address.as_ref();
    let agent = address.and_then(|address| {
        agents
            .iter()
            .find(|agent| agent.host == address.host && agent.pane == address.pane)
    });
    let asks = address.is_some_and(|address| {
        inbox
            .iter()
            .any(|item| item.selection.host == address.host && item.selection.pane == address.pane)
    });
    match member.state {
        TeamMemberState::Dropped | TeamMemberState::Ended => None,
        TeamMemberState::Done | TeamMemberState::Closed => Some(Pip::Done),
        _ if asks => Some(Pip::NeedsYou),
        TeamMemberState::Blocked => Some(Pip::NeedsYou),
        TeamMemberState::Working => Some(
            if member.kind == TeamMemberKind::Job
                || agent.is_none_or(|agent| matches!(agent.state.as_str(), "working" | "running"))
            {
                Pip::Running
            } else {
                Pip::Idle
            },
        ),
    }
}

/// One pip for each member of the team, in record order.
pub(crate) fn pips(team: &LeadTeam, inbox: &[InboxItem], agents: &[AgentView]) -> Vec<Pip> {
    team.members
        .iter()
        .filter_map(|member| member_pip(member, inbox, agents))
        .collect()
}

/// What the pips say, as counts: "2 running, 1 needs you".
fn pips_label(pips: &[Pip]) -> String {
    let mut sorted = pips.to_vec();
    sorted.sort();
    let mut parts: Vec<String> = Vec::new();
    for pip in [Pip::NeedsYou, Pip::Running, Pip::Idle, Pip::Done] {
        let count = sorted.iter().filter(|other| **other == pip).count();
        if count > 0 {
            parts.push(format!("{count} {}", pip.name()));
        }
    }
    format!("Workers: {}", parts.join(", "))
}

/// The pips of a lead's team: a green dot for running, a yellow square for needs you, an
/// indigo ring for done and a grey ring for idle.
#[component]
pub(crate) fn TeamPips(pips: Vec<Pip>) -> Element {
    if pips.is_empty() {
        return rsx! {};
    }
    let label = pips_label(&pips);
    rsx! {
        span { class: "team-pips", role: "img", aria_label: "{label}", title: "{label}",
            for (index, pip) in pips.into_iter().enumerate() {
                span { key: "{index}", class: "team-pip", "data-pip": pip.name(), aria_hidden: "true" }
            }
        }
    }
}
