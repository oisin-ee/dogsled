//! An open, ready Ask can sit in the thread. The full page still owns reads,
//! errors, the decision bar and settled results.
use crate::{
    home::{Alert, Screen, failure_text},
    inbox::DismissButton,
    routes::Route,
};
use dioxus::prelude::*;
use dioxus_icons::lucide::{ArrowRight, CircleQuestionMark};
use dogsled_core::{
    app::{
        AgentKey,
        ask::{AskData, AskDocument, AskView},
    },
    region::Refresh,
};

fn open_data(view: &AskView) -> Option<&AskData> {
    match &view.document {
        AskDocument::Ready { data, refresh }
            if data.outcome.is_none()
                && !data.dismissed
                && !data.withdrawn
                && !matches!(refresh, Refresh::Failed(_)) =>
        {
            Some(data)
        }
        _ => None,
    }
}

/// The inbox resolver has already chosen the Ask for this lead.
pub(crate) fn full_page(screen: Screen, target: &AgentKey) -> Option<String> {
    let id = crate::ask::replacing_thread(screen, target)?;
    let ask = screen.inbox.ask.read();
    if ask.as_ref().and_then(open_data).is_some() {
        None
    } else {
        Some(id)
    }
}

#[component]
pub(crate) fn AskCard(target: AgentKey) -> Element {
    let screen = crate::home::use_screen();
    let phone = try_use_context::<crate::frame::ConsoleWidth>()
        .is_some_and(|width| width.0() < crate::frame::PHONE);
    let Some(id) = crate::ask::replacing_thread(screen, &target) else {
        return rsx! {};
    };
    let ask = screen.inbox.ask.read();
    let Some((view, data)) = ask
        .as_ref()
        .and_then(|view| open_data(view).map(|data| (view, data)))
    else {
        return rsx! {};
    };
    let kind = if data.path.is_some() {
        "Plan review"
    } else {
        "Question"
    };
    let action = if data.path.is_some() {
        "Review plan"
    } else {
        "Answer"
    };
    let age = view.age.as_deref();
    let route = Route::Ask {
        host: target.host,
        id,
        pane: target.pane,
    };
    rsx! {
        aside { class: "lead-ask-card", aria_label: "Ask from this lead",
            CircleQuestionMark { size: 20, "aria-hidden": "true" }
            div { class: "lead-ask-summary",
                span { "{kind}"
                    if let Some(age) = age {
                        if phone { " · {crate::ask::compact_age(age)}" } else { " · {age}" }
                    }
                }
                strong { "{data.title}" }
            }
            div { class: "lead-ask-actions",
                // The phone card of the approved mocks has only Answer; Dismiss stays on the ask page.
                if !phone && let Some(control) = &view.dismiss { DismissButton { control: control.clone(), compact: true } }
                Link { class: "lead-ask-answer", to: route,
                    "{action}"
                    ArrowRight { size: 14, "aria-hidden": "true" }
                }
            }
            if let Some(message) = view.dismiss.as_ref().and_then(|c| failure_text(&c.state)) {
                div { class: "lead-ask-error", Alert { "{message}" } }
            }
        }
    }
}
