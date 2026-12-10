//! The inbox detail in a lead's Chat slot: one terminal prompt, and Home's inline prompt
//! keys. An open ask takes the whole thread's place instead (`crate::ask`). The core's
//! `InboxView` determines the values, available actions and visible detail. These
//! components render it and send the owner's intents. The shell never infers success from
//! a click: it shows what the core reports.
use dioxus::prelude::*;
use dioxus::router::Navigator;

use dogsled_core::app::{
    AgentKey, Event,
    inbox::{Demand, DismissControl, Event as InboxEvent, InboxView, KeyFeedback, PendingRef},
};

use crate::home::{RequestAlert, Screen, error_view, use_screen};
use crate::routes::{LeadTab, Route};

pub mod prompt;

#[component]
pub(crate) fn DismissButton(
    control: DismissControl,
    #[props(default)] compact: bool,
    #[props(default)] phone_plan: bool,
) -> Element {
    use crate::components::button::{Button, ButtonSize, ButtonVariant};
    use dogsled_core::region::Submission;

    let screen = use_screen();
    let label = if control.state == Submission::Pending {
        "Dismissing…"
    } else if phone_plan {
        "Dismiss without a reply"
    } else {
        "Dismiss"
    };
    rsx! {
        Button {
            r#type: "button",
            class: if phone_plan { "decision-dismiss-plan" } else { "" },
            // The approved bars show Dismiss as a quiet text button beside the decision.
            variant: ButtonVariant::Ghost,
            size: if compact { ButtonSize::Sm } else { ButtonSize::Default },
            disabled: !control.allowed,
            title: "No reply is sent",
            onclick: move |_| if control.allowed {
                screen.send(Event::Inbox(InboxEvent::Dismiss { item: control.key.clone() }));
            },
            "{label}"
        }
    }
}

/// The inbox regions of the core's view, each in its own signal: the detail of the shown
/// lead, Home's inline key feedback, and the core's selection.
#[derive(Clone, Copy)]
pub struct InboxRegions {
    pub detail: Signal<Option<InboxView>>,
    pub ask: Signal<Option<dogsled_core::app::ask::AskView>>,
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
            ask: Signal::new(None),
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
/// main's order. An ask link shows that ask. The explicit Chat address shows the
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
            if let Some((_, pending)) = instead.iter().find(|(set_aside, _)| *set_aside == target) {
                Demand::Conversation {
                    target,
                    instead_of: pending.clone(),
                }
            } else if *tab == LeadTab::Chat {
                Demand::None
            } else {
                Demand::Lead(target)
            }
        }
        Route::Ask { host, id, pane } => Demand::Ask {
            host: host.clone(),
            id: id.clone(),
            pane: (!pane.is_empty()).then(|| pane.clone()),
        },
        _ => Demand::None,
    }
}

/// Resolve a pane-less ask link only from the same ask on the same host.
pub fn selection(route: &Route, resolved: Option<&Route>) -> Option<AgentKey> {
    let (host, pane) = match route {
        Route::Lead { host, pane } | Route::LeadPanel { host, pane, .. } => (host, pane),
        Route::Ask { host, pane, .. } if !pane.is_empty() => (host, pane),
        Route::Ask { host, id, .. } => match resolved? {
            Route::Ask {
                host: other,
                id: ask,
                pane,
            } if host == other && id == ask => (host, pane),
            _ => return None,
        },
        _ => return None,
    };
    (!pane.is_empty()).then(|| AgentKey {
        host: host.clone(),
        pane: pane.clone(),
    })
}

/// The pending item that the detail shows, as the core names it when the owner sets it
/// aside: the prompt of `target`.
pub fn shown(view: &InboxView, target: &AgentKey) -> Option<PendingRef> {
    view.prompt
        .as_ref()
        .is_some_and(|prompt| prompt.target == *target)
        .then_some(PendingRef::Prompt)
}

/// Only a change of the selected agent's pending identity interrupts a narrow panel.
/// Tab changes, resizes and edits to the same form must not pull the owner back to Chat.
fn use_request_arrival(
    inbox: InboxRegions,
    route: Route,
    narrow: bool,
    mut open: impl FnMut(Route) + 'static,
) {
    let pending = use_memo(move || {
        let selected = inbox.selection.read();
        let target = selected.as_ref()?;
        let detail = inbox.detail.read();
        let view = detail.as_ref()?;
        let ask = inbox.ask.read();
        let pending = ask
            .as_ref()
            .filter(|v| v.control.key.host == target.host && v.pane.as_ref() == Some(&target.pane))
            .map(|v| PendingRef::Ask(v.control.key.id.clone()))
            .or_else(|| shown(view, target))?;
        Some((target.clone(), pending))
    });
    use_effect(move || {
        let Some(request) = pending() else { return };
        if narrow
            && let Route::LeadPanel { host, pane, tab } = &route
            && *tab != LeadTab::Chat
            && request.0.host == *host
            && request.0.pane == *pane
            && !inbox.instead.peek().contains(&request)
        {
            open(Route::Lead {
                host: request.0.host,
                pane: request.0.pane,
            });
        }
    });
}

/// Reports the route's detail and selection to the core (inbox duties 1 and 2). `Observe`
/// is sent on each change of the route or of a choice to see the conversation; the core
/// ignores an unchanged demand. `Select` is sent only when the agent differs from the
/// core's selection.
pub fn use_detail(route: Route, narrow: bool) {
    let screen = use_screen();
    let instead = screen.inbox.instead;
    let selected = screen.inbox.selection;
    let ask = screen.inbox.ask;
    let router = router();
    use_request_arrival(screen.inbox, route.clone(), narrow, move |chat| {
        router.replace(chat);
    });
    // Observe only the address, not every edit or image in the document.
    let resolved = use_memo(move || {
        let ask = ask.read();
        let view = ask.as_ref()?;
        Some(Route::Ask {
            host: view.control.key.host.clone(),
            id: view.control.key.id.clone(),
            pane: view.pane.clone().unwrap_or_default(),
        })
    });
    use_effect(use_reactive!(|route| {
        if router.current::<Route>() != route {
            return;
        }
        let demand = demand(&route, &instead.read());
        screen.send(Event::Inbox(InboxEvent::Observe { demand }));
        let target = selection(&route, resolved().as_ref());
        if *selected.peek() != target {
            screen.send(Event::Select(target));
        }
    }));
}

/// "Show conversation": set the shown prompt aside for this agent and open Chat. It sends
/// nothing to the agent. A phone replaces the menu's entry, so Back returns to the prompt.
pub fn show_conversation(screen: Screen, navigator: Navigator, target: &AgentKey, replace: bool) {
    let pending = screen
        .inbox
        .detail
        .peek()
        .as_ref()
        .and_then(|view| shown(view, target));
    open_chat(screen, navigator, target, pending, replace);
}

/// Set aside the displayed identity, including a linked ask without an inbox card.
pub(crate) fn open_chat(
    screen: Screen,
    navigator: Navigator,
    target: &AgentKey,
    pending: Option<PendingRef>,
    replace: bool,
) {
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

/// Whether the detail takes Chat's place for `target`: the core shows its prompt.
pub fn takes_chat(view: Option<&InboxView>, target: &AgentKey) -> bool {
    view.and_then(|view| view.prompt.as_ref())
        .is_some_and(|prompt| &prompt.target == target)
}

/// The detail in Chat's place: the prompt.
#[component]
pub fn Detail(target: AgentKey) -> Element {
    let screen = use_screen();
    let detail = screen.inbox.detail.read();
    let Some(view) = detail.as_ref() else {
        return rsx! {};
    };
    match view
        .prompt
        .as_ref()
        .filter(|prompt| prompt.target == target)
    {
        Some(prompt) => {
            rsx! { prompt::PromptPanel { prompt: prompt.clone(), generation: view.generation } }
        }
        None => rsx! {},
    }
}

/// Retry only the failed read of the detail that produced this control.
#[component]
fn ReadFailure(error: dogsled_core::region::RequestError, generation: u64) -> Element {
    let screen = use_screen();
    rsx! {
        RequestAlert { view: error_view(&error).clone() }
        crate::components::button::Button {
            variant: crate::components::button::ButtonVariant::Outline, r#type: "button",
            onclick: move |_| screen.send(Event::Inbox(InboxEvent::Retry { generation })),
            "Try again"
        }
    }
}

#[cfg(test)]
mod tests;
