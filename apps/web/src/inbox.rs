//! The inbox detail in a lead's Chat slot: one question form or one terminal prompt, and
//! Home's inline prompt keys. The core's `InboxView` determines the values, available
//! actions and visible detail. These components render it and send the owner's intents.
//! The shell never infers success from a click: it shows what the core reports.
use dioxus::prelude::*;
use dioxus::router::Navigator;

use dogsled_core::app::{
    AgentKey, Event,
    inbox::{
        Demand, DismissControl, Event as InboxEvent, InboxView, KeyFeedback, PendingRef,
        QuestionDetail,
    },
};

use crate::home::{RequestAlert, Screen, Status, error_view, use_screen};
use crate::routes::{LeadTab, Route};
use crate::sled::SledRun;

pub mod form;
pub mod media;
pub mod prompt;

#[component]
pub(crate) fn DismissButton(control: DismissControl, #[props(default)] compact: bool) -> Element {
    use crate::components::button::{Button, ButtonSize, ButtonVariant};
    use dogsled_core::region::Submission;

    let screen = use_screen();
    let label = if control.state == Submission::Pending {
        "Dismissing…"
    } else {
        "Dismiss"
    };
    rsx! {
        Button {
            r#type: "button",
            variant: if compact { ButtonVariant::Ghost } else { ButtonVariant::Outline },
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
        Route::Question { host, id, pane } => Demand::Question {
            host: host.clone(),
            id: id.clone(),
            pane: (!pane.is_empty()).then(|| pane.clone()),
        },
        Route::Review { host, id, pane } => Demand::Review {
            host: host.clone(),
            id: id.clone(),
            pane: (!pane.is_empty()).then(|| pane.clone()),
        },
        Route::RecordedReview { host, id } => Demand::RecordedReview {
            host: host.clone(),
            id: id.clone(),
        },
        _ => Demand::None,
    }
}

/// A pane-less question link acquires a visible pane only from its own form.
pub(crate) fn question_pane(
    view: Option<&InboxView>,
    host: &str,
    id: Option<&str>,
) -> Option<String> {
    let form = view?.question.as_ref()?.form.as_ref()?;
    (form.question.host == host && Some(form.question.id.as_str()) == id).then(|| form.pane.clone())
}

/// Resolve a pane-less link only from the same kind of document on the same host.
/// A recorded document does not select a live conversation.
pub fn selection(route: &Route, resolved: Option<&Route>) -> Option<AgentKey> {
    let (host, pane) = match route {
        Route::Lead { host, pane } | Route::LeadPanel { host, pane, .. } => (host, pane),
        Route::Ask { host, pane, .. }
        | Route::Question { host, pane, .. }
        | Route::Review { host, pane, .. }
            if !pane.is_empty() =>
        {
            (host, pane)
        }
        _ => match (route, resolved?) {
            (
                Route::Question { host, id, .. },
                Route::Question {
                    host: other,
                    id: doc,
                    pane,
                },
            )
            | (
                Route::Review { host, id, .. },
                Route::Review {
                    host: other,
                    id: doc,
                    pane,
                },
            )
            | (
                Route::Ask { host, id, .. },
                Route::Ask {
                    host: other,
                    id: doc,
                    pane,
                },
            ) if host == other && id == doc => (host, pane),
            _ => return None,
        },
    };
    (!pane.is_empty()).then(|| AgentKey {
        host: host.clone(),
        pane: pane.clone(),
    })
}

/// The pending item that the detail shows, as the core names it when the owner sets it
/// aside. A question that has not loaded is named by its link, or by the inbox.
pub fn shown(view: &InboxView, target: &AgentKey, linked: Option<&str>) -> Option<PendingRef> {
    if let Some(review) = view
        .review
        .as_ref()
        .filter(|r| r.target == *target && linked.is_none())
    {
        return Some(PendingRef::Review(review.id.clone()));
    }
    if linked.is_none() && view.prompt.as_ref().is_some_and(|p| p.target == *target) {
        return Some(PendingRef::Prompt);
    }
    let detail = question_at(view, target, linked)?;
    detail
        .form
        .as_ref()
        .map(|form| form.question.id.clone())
        .or_else(|| linked.map(str::to_owned))
        .map(PendingRef::Question)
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
            .or_else(|| shown(view, target, None))?;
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
    let detail = screen.inbox.detail;
    let instead = screen.inbox.instead;
    let selected = screen.inbox.selection;
    let review = screen.review.detail;
    let ask = screen.inbox.ask;
    let router = router();
    use_request_arrival(screen.inbox, route.clone(), narrow, move |chat| {
        router.replace(chat);
    });
    let mut previous = use_signal(|| None::<(Route, AgentKey)>);
    // Observe only the address, not every edit or image in the document.
    let resolved_ask = use_memo(move || {
        let ask = ask.read();
        let view = ask.as_ref()?;
        Some(Route::Ask {
            host: view.control.key.host.clone(),
            id: view.control.key.id.clone(),
            pane: view.pane.clone().unwrap_or_default(),
        })
    });
    let resolved = use_memo(move || {
        if let Some(v) = review.read().as_ref() {
            let key = &v.control.key;
            return Some(if v.recorded {
                Route::RecordedReview {
                    host: key.host.clone(),
                    id: key.id.clone(),
                }
            } else {
                Route::Review {
                    host: key.host.clone(),
                    id: key.id.clone(),
                    pane: v.pane.clone().unwrap_or_default(),
                }
            });
        }
        detail
            .read()
            .as_ref()?
            .question
            .as_ref()?
            .form
            .as_ref()
            .map(|f| Route::Question {
                host: f.question.host.clone(),
                id: f.question.id.clone(),
                pane: f.pane.clone(),
            })
    });
    use_effect(use_reactive!(|route| {
        if router.current::<Route>() != route {
            return;
        }
        let demand = demand(&route, &instead.read());
        screen.send(Event::Inbox(InboxEvent::Observe { demand }));
        let doc = if matches!(route, Route::Ask { .. }) {
            resolved_ask()
        } else {
            resolved()
        };
        let target = selection(&route, doc.as_ref());
        if matches!(route, Route::Question { .. } | Route::Review { .. }) {
            // Only a matching document can supply the missing pane. Keep that address
            // while this link is displayed, in case the resolver moves to another item.
            let known = previous
                .peek()
                .clone()
                .filter(|(link, _)| *link == route)
                .map(|(_, t)| t);
            let matching = match (&route, &doc) {
                (
                    Route::Question { host, id, .. },
                    Some(Route::Question { host: h, id: i, .. }),
                )
                | (Route::Review { host, id, .. }, Some(Route::Review { host: h, id: i, .. })) => {
                    host == h && id == i
                }
                _ => false,
            };
            if matching {
                if let Some(t) = &target
                    && known.as_ref() != Some(t)
                {
                    previous.set(Some((route.clone(), t.clone())));
                }
            } else if screen.inbox.detail.peek().is_some()
                && (matches!(route, Route::Review { .. }) || known.is_some() || doc.is_some())
            {
                // The core no longer resolves the link. Do not select the next form's pane.
                router.replace(target.or(known).map_or_else(Route::home, |t| Route::Lead {
                    host: t.host,
                    pane: t.pane,
                }));
                return;
            }
        } else if previous.peek().is_some() {
            previous.set(None);
        }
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
        .and_then(|view| shown(view, target, linked));
    open_chat(screen, navigator, target, pending, replace);
}

/// Set aside the displayed identity, including a direct review without an inbox card.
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

/// Whether the detail takes Chat's place for `target`: the core shows a form, a prompt or
/// the status of a question read for this pane. A status does not identify a form.
pub fn takes_chat(view: Option<&InboxView>, target: &AgentKey, question: bool) -> bool {
    let Some(view) = view else {
        return question;
    };
    question
        || question_at(view, target, None).is_some()
        || view
            .prompt
            .as_ref()
            .is_some_and(|prompt| &prompt.target == target)
}

/// The target of a read is known even if there is no form. During a route change the
/// previous projection must not supply the new pane's notice or retry control.
fn question_at<'a>(
    view: &'a InboxView,
    target: &AgentKey,
    linked: Option<&str>,
) -> Option<&'a QuestionDetail> {
    view.question.as_ref().filter(|detail| {
        detail.host == target.host
            && (target.pane.is_empty() || detail.pane.as_ref() == Some(&target.pane))
            && linked.is_none_or(|id| {
                detail.id.as_deref() == Some(id)
                    || detail.form.as_ref().is_some_and(|f| f.question.id == id)
            })
    })
}

/// The detail in Chat's place: the form, its status, or the prompt.
#[component]
pub fn Detail(target: AgentKey, linked: Option<String>) -> Element {
    let screen = use_screen();
    let detail = screen.inbox.detail.read();
    let Some(view) = detail.as_ref() else {
        return rsx! {};
    };
    if let Some(prompt) = view
        .prompt
        .as_ref()
        .filter(|p| p.target == target && linked.is_none())
    {
        return rsx! { prompt::PromptPanel { prompt: prompt.clone(), generation: view.generation } };
    }
    let Some(detail) = question_at(view, &target, linked.as_deref()) else {
        return rsx! { SledRun { "Loading question" } };
    };
    if let Some(form) = &detail.form {
        return rsx! {
            form::QuestionForm { key: "{form.question.host}:{form.question.id}", form: form.clone(), attachments: view.attachments.clone(), status: detail.status.clone(), generation: view.generation }
        };
    }
    rsx! {
        div { class: "question-body console-scroll",
            div { class: "question-measure",
                QuestionStatus { status: detail.status.clone(), generation: view.generation }
            }
        }
    }
}

/// A question that has no form to show: loading, delayed, gone, or a failed read.
#[component]
fn QuestionStatus(status: dogsled_core::app::inbox::QuestionStatus, generation: u64) -> Element {
    use dogsled_core::app::inbox::QuestionStatus as Shown;
    match status {
        Shown::Loading | Shown::Ready => rsx! { SledRun { "Loading question" } },
        Shown::Delayed(text) | Shown::Absent(text) => rsx! { Status { "{text}" } },
        Shown::Failed(error) => rsx! { ReadFailure { error, generation } },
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
