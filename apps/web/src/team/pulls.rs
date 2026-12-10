use crate::{components::scroll_area::ScrollArea, home::Status, sled::Sledding};
use dioxus::prelude::*;
use dioxus_primitives::scroll_area::ScrollDirection;
use dogsled_core::app::team::Pulls;

#[component]
pub(super) fn PullsPanel(view: Pulls) -> Element {
    rsx! { ScrollArea { class: "console-scroll", direction: ScrollDirection::Vertical,
        section { class: "lead-pulls", aria_label: "Pull requests",
            for row in view.rows {
                div { class: "lead-pull", key: "{row.url_key:?}:{row.member_id:?}",
                    {
                        let body = rsx! {
                            strong { "#{row.number}" } span { "{row.title}" }
                            span { class: "pull-state", "{row.state}" } small { "{row.attribution}" }
                        };
                        rsx! {
                            if let Some(url) = row.link { a { href: url, target: "_blank", rel: "noopener noreferrer", {body} } }
                            else { div { {body} } }
                        }
                    }
                }
            }
            if let Some(text) = view.notice {
                if view.reading { Sledding { "{text}" } } else { Status { "{text}" } }
            }
        }
    } }
}
