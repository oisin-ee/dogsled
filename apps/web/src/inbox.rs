//! The inbox detail in a lead's Chat slot: one question form or one terminal prompt, and
//! Home's inline prompt keys. It moves the old console's form and prompt panel
//! (`web/src/question_form.rs`, `web/src/agent_view.rs`) onto the core's `InboxView`,
//! with their class names, words and order. The core decides what is shown, every value,
//! and whether a write may go; these components draw it and send the owner's intents.
//! The shell never infers success from a click: it shows what the core reports.
use dioxus::prelude::*;
use dioxus::router::Navigator;

use dogsled_core::app::{
    AgentKey, Event,
    inbox::{Demand, Event as InboxEvent, InboxView, KeyFeedback, PendingRef},
};

use crate::home::{Alert, Screen, Status, error_view, use_screen};
use crate::routes::{LeadTab, Route};

pub mod form;
pub mod media;
pub mod prompt;

/// The inbox regions of the core's view, each in its own signal: the detail of the shown
/// lead, Home's inline key feedback, and the core's selection.
#[derive(Clone, Copy)]
pub struct InboxRegions {
    pub detail: Signal<Option<InboxView>>,
    pub keys: Signal<Vec<KeyFeedback>>,
    pub selection: Signal<Option<AgentKey>>,
    /// The pending item that the owner chose to see the conversation instead of, per
    /// agent. It lives with the page, so a reload of the explicit Chat address shows
    /// Chat with no detail.
    pub instead: Signal<Vec<(AgentKey, PendingRef)>>,
}

impl InboxRegions {
    /// Creates the signals. Call it inside a component scope.
    pub fn new() -> Self {
        Self {
            detail: Signal::new(None),
            keys: Signal::new(Vec::new()),
            selection: Signal::new(None),
            instead: Signal::new(Vec::new()),
        }
    }

    /// Copies the parts of one view that changed.
    pub fn update(mut self, inbox: Option<InboxView>, selection: Option<AgentKey>) {
        let (detail, keys) = match inbox {
            Some(mut view) => {
                let keys = std::mem::take(&mut view.keys);
                (Some(view), keys)
            }
            None => (None, Vec::new()),
        };
        set(&mut self.detail, detail);
        set(&mut self.keys, keys);
        set(&mut self.selection, selection);
    }
}

impl Default for InboxRegions {
    fn default() -> Self {
        Self::new()
    }
}

fn set<T: PartialEq + 'static>(signal: &mut Signal<T>, value: T) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

/// What a route asks the detail to show. A lead shows its pending work by itself, in
/// main's order. A question link shows that question. The explicit Chat address shows the
/// conversation instead of the pending item that the owner set aside there; another
/// pending item still takes its place.
pub fn demand(route: &Route, instead: &[(AgentKey, PendingRef)]) -> Demand {
    let agent = |host: &str, pane: &str| AgentKey {
        host: host.to_owned(),
        pane: pane.to_owned(),
    };
    match route {
        Route::Lead { host, pane } if !pane.is_empty() => Demand::Lead(agent(host, pane)),
        Route::LeadPanel { host, pane, tab } if !pane.is_empty() => {
            let target = agent(host, pane);
            if *tab != LeadTab::Chat {
                return Demand::Lead(target);
            }
            instead
                .iter()
                .find(|(set_aside, _)| *set_aside == target)
                .map_or(Demand::None, |(_, pending)| Demand::Conversation {
                    target,
                    instead_of: pending.clone(),
                })
        }
        Route::Question { host, id, pane } => Demand::Question {
            host: host.clone(),
            id: id.clone(),
            pane: (!pane.is_empty()).then(|| pane.clone()),
        },
        _ => Demand::None,
    }
}

/// The agent that a route selects: the lead's pane, or the shown question's. A question
/// link without a pane selects the pane of its form once the core knows it. An empty
/// pane is never selected.
pub fn selection(route: &Route, form_pane: Option<&str>) -> Option<AgentKey> {
    let (host, pane) = match route {
        Route::Lead { host, pane } | Route::LeadPanel { host, pane, .. } => {
            (host, Some(pane.as_str()))
        }
        Route::Question { host, pane, .. } => (host, Some(pane.as_str())),
        _ => return None,
    };
    pane.filter(|pane| !pane.is_empty())
        .or(form_pane.filter(|pane| !pane.is_empty()))
        .map(|pane| AgentKey {
            host: host.clone(),
            pane: pane.to_owned(),
        })
}

/// The pending item that the detail shows, as the core names it when the owner sets it
/// aside. A question that has not loaded is named by its link, or by the inbox.
pub fn shown(view: &InboxView, linked: Option<&str>) -> Option<PendingRef> {
    if let Some(review) = &view.review {
        return Some(PendingRef::Review(review.id.clone()));
    }
    if view.prompt.is_some() {
        return Some(PendingRef::Prompt);
    }
    let detail = view.question.as_ref()?;
    detail
        .form
        .as_ref()
        .map(|form| form.question.id.clone())
        .or_else(|| linked.map(str::to_owned))
        .map(PendingRef::Question)
}

/// Reports the route's detail and selection to the core (inbox duties 1 and 2). `Observe`
/// is sent on each change of the route or of a choice to see the conversation; the core
/// ignores an unchanged demand. `Select` is sent only when the agent differs from the
/// core's selection.
pub fn use_detail(route: Route) {
    let screen = use_screen();
    let detail = screen.inbox.detail;
    let instead = screen.inbox.instead;
    let selected = screen.inbox.selection;
    let form_pane = use_memo(move || {
        detail
            .read()
            .as_ref()
            .and_then(|view| view.question.as_ref()?.form.as_ref())
            .map(|form| form.pane.clone())
    });
    use_effect(use_reactive!(|route| {
        let demand = demand(&route, &instead.read());
        let target = selection(&route, form_pane.read().as_deref());
        screen.send(Event::Inbox(InboxEvent::Observe { demand }));
        if *selected.peek() != target {
            screen.send(Event::Select(target));
        }
    }));
}

/// The agent whose pending item "Show conversation" sets aside, and the question that
/// the address links, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aside {
    pub target: AgentKey,
    pub linked: Option<String>,
}

/// "Show conversation": set the shown pending item aside for this agent and open Chat.
/// It sends nothing to the agent. A phone replaces the menu's entry, so Back returns to
/// the pending item.
pub fn show_conversation(
    screen: Screen,
    navigator: Navigator,
    target: &AgentKey,
    linked: Option<&str>,
    replace: bool,
) {
    let pending = screen
        .inbox
        .detail
        .peek()
        .as_ref()
        .and_then(|view| shown(view, linked));
    let mut instead = screen.inbox.instead;
    if let Some(pending) = pending {
        let mut list = instead.write();
        list.retain(|(agent, _)| agent != target);
        list.push((target.clone(), pending));
    }
    let route = Route::LeadPanel {
        host: target.host.clone(),
        pane: target.pane.clone(),
        tab: LeadTab::Chat,
    };
    if replace {
        navigator.replace(route);
    } else {
        navigator.push(route);
    }
}

/// A question link whose form was shown and then left, answered here or closed
/// elsewhere, gives way to its lead's address, so the pane's next pending item or its
/// conversation takes its place. The link is replaced only while it is still shown.
pub fn use_settled_link(host: String, id: Option<String>) {
    let screen = use_screen();
    let detail = screen.inbox.detail;
    let navigator = use_navigator();
    // The question and the pane of the form while it is shown.
    let mut seen = use_signal(|| None::<(String, String, String)>);
    use_effect(use_reactive!(|host, id| {
        let Some(id) = id else {
            return;
        };
        let current = detail.read().as_ref().and_then(|view| {
            view.question
                .as_ref()
                .and_then(|detail| detail.form.as_ref())
                .filter(|form| form.question.host == host && form.question.id == id)
                .map(|form| form.pane.clone())
        });
        let shown = current.map(|pane| (host.clone(), id.clone(), pane));
        let before = seen.peek().clone();
        match (shown, before) {
            (Some(shown), before) => {
                if before.as_ref() != Some(&shown) {
                    seen.set(Some(shown));
                }
            }
            (None, Some((seen_host, seen_id, pane))) => {
                seen.set(None);
                if seen_host == host && seen_id == id {
                    navigator.replace(Route::Lead { host, pane });
                }
            }
            (None, None) => {}
        }
    }));
}

/// Whether the detail takes Chat's place for `target`: the core shows a form, a prompt or
/// a review of this agent, or the shown question link's status.
pub fn takes_chat(view: Option<&InboxView>, target: &AgentKey, question: bool) -> bool {
    let Some(view) = view else {
        return question;
    };
    let ours = |agent: &AgentKey| agent == target;
    question
        || view
            .question
            .as_ref()
            .and_then(|detail| detail.form.as_ref())
            .is_some_and(|form| form.question.host == target.host && form.pane == target.pane)
        || view
            .prompt
            .as_ref()
            .is_some_and(|prompt| ours(&prompt.target))
        || view
            .review
            .as_ref()
            .is_some_and(|review| ours(&review.target))
}

/// The detail in Chat's place: the form, its status, the prompt, or a link to the plan.
#[component]
pub fn Detail() -> Element {
    let screen = use_screen();
    let view = screen.inbox.detail.read().clone();
    let Some(view) = view else {
        return rsx! {};
    };
    if let Some(prompt) = view.prompt {
        return rsx! { prompt::PromptPanel { prompt, generation: view.generation } };
    }
    if let Some(review) = view.review {
        let route = Route::Review {
            host: review.target.host.clone(),
            id: review.id.clone(),
            pane: review.target.pane.clone(),
        };
        return rsx! {
            div { class: "question-body console-scroll",
                div { class: "question-measure",
                    Status { "Waiting for your plan review" }
                    Link { to: route, "Open the plan review" }
                }
            }
        };
    }
    let Some(detail) = view.question else {
        return rsx! {};
    };
    if let Some(form) = detail.form {
        let attachments = view.attachments;
        return rsx! {
            form::QuestionForm { key: "{form.question.host}:{form.question.id}", form, attachments, generation: view.generation }
        };
    }
    rsx! {
        div { class: "question-body console-scroll",
            div { class: "question-measure",
                QuestionStatus { status: detail.status, generation: view.generation }
            }
        }
    }
}

/// A question that has no form to show: loading, delayed, gone, or a failed read.
#[component]
fn QuestionStatus(status: dogsled_core::app::inbox::QuestionStatus, generation: u64) -> Element {
    use dogsled_core::app::inbox::QuestionStatus as Shown;
    let screen = use_screen();
    match status {
        Shown::Loading | Shown::Ready => rsx! { Status { "Loading question…" } },
        Shown::Delayed(text) | Shown::Absent(text) => rsx! { Status { "{text}" } },
        Shown::Failed(error) => {
            let view = error_view(&error).clone();
            rsx! {
                Alert { "{view.title}" if let Some(description) = view.description { " {description}" } }
                crate::components::button::Button {
                    variant: crate::components::button::ButtonVariant::Outline, r#type: "button",
                    onclick: move |_| screen.send(Event::Inbox(InboxEvent::Retry { generation })),
                    "Try again"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
