//! A lead start's page. The core owns the request, the start handle and its binding.
use crate::{components::scroll_area::ScrollArea, frame::BackLink};
use crate::{
    home::{Status, use_screen},
    routes::Route,
};
use dioxus::prelude::*;
use dioxus_primitives::scroll_area::ScrollDirection;

#[component]
pub(crate) fn StartView(id: String) -> Element {
    let start = use_screen().lead.opening;
    let handle = id.parse::<u64>().ok();
    let router = router();
    use_effect(use_reactive!(|id| {
        if router.current::<Route>() != (Route::Start { id: id.clone() }) {
            return;
        }
        if let Some(target) = start
            .read()
            .as_ref()
            .filter(|s| Some(s.handle) == id.parse().ok())
            .and_then(|s| s.bound.clone())
        {
            router.replace(Route::Lead {
                host: target.host,
                pane: target.pane,
            });
        }
    }));
    let read = start.read();
    let view = read.as_ref().filter(|s| Some(s.handle) == handle);
    let title = view.map_or("New lead", |s| s.title.as_str());
    rsx! { section { class: "lead-panel", aria_label: "Lead conversation", "data-start": id,
        header { class: "lead-header",
            BackLink { to: Route::home(), label: "Back to Home" }
            div { class: "lead-heading", h1 { "{title}" } }
        }
        div { class: "lead-chat",
            ScrollArea { class: "conversation-scroll", direction: ScrollDirection::Vertical,
                div { class: "conversation-turns", div { class: "conversation-column",
                    if let Some(s) = view {
                        crate::lead::opening::Record { start: s.clone() }
                    } else { Status { "Lead request unavailable." } }
                } }
            }
        }
    } }
}
