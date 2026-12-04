use crate::{
    components::{
        accordion::{Accordion, AccordionContent, AccordionItem, AccordionTrigger},
        item::{Item, ItemContent, ItemDescription, ItemGroup, ItemSize, ItemTitle},
        scroll_area::ScrollArea,
        skeleton::Skeleton,
    },
    home::Status,
};
use dioxus::prelude::*;
use dioxus_primitives::scroll_area::ScrollDirection;
use dogsled_core::app::team::{FileStatus, Files};

#[component]
pub(super) fn FilesPanel(view: Files) -> Element {
    rsx! { section { class: "files-panel", aria_label: "Checkout changes",
        ScrollArea { class: "console-scroll files-list", direction: ScrollDirection::Vertical,
            if view.status == FileStatus::Loading {
                div { class: "files-loading", role: "status", aria_label: view.notice, Skeleton {} Skeleton {} Skeleton {} }
            } else if let Some(text) = view.notice { Status { "{text}" } }
            if view.clean { Status { "Working tree clean" } }
            if !view.groups.is_empty() {
                Accordion { allow_multiple_open: true, horizontal: false,
                    for (index, group) in view.groups.iter().enumerate() {
                        AccordionItem { key: "{group.label}", index, default_open: true,
                            AccordionTrigger { "{group.label} · {group.rows.len()}" }
                            AccordionContent { ItemGroup {
                                for row in &group.rows {
                                    Item { key: "{row.key}", class: "files-row", size: ItemSize::Sm, role: "listitem",
                                        span { class: "files-code", "{row.code}" }
                                        ItemContent {
                                            ItemTitle { "{row.path}" }
                                            if let Some(from) = &row.previous { ItemDescription { class: "files-previous", "{from}" } }
                                        }
                                    }
                                }
                            } }
                        }
                    }
                }
            }
        }
    } }
}
