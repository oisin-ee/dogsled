use crate::{
    components::{
        accordion::{Accordion, AccordionContent, AccordionItem, AccordionTrigger},
        badge::{Badge, BadgeVariant},
        checkbox::Checkbox,
        item::{Item, ItemContent, ItemDescription, ItemGroup, ItemMedia, ItemSize, ItemTitle},
        scroll_area::ScrollArea,
    },
    home::Status,
};
use dioxus::prelude::*;
use dioxus_primitives::{checkbox::CheckboxState, scroll_area::ScrollDirection};
use dogsled_core::app::team::{TodoLine, TodoSections};

#[component]
pub(super) fn TodosPanel(view: TodoSections) -> Element {
    rsx! { section { class: "todo-panel", aria_label: "Agent todos",
        header { class: "todo-panel-heading", h2 { "Todos" }
            if let Some(left) = view.completed.zip(view.total).and_then(|(done, all)| all.checked_sub(done)) {
                Badge { variant: BadgeVariant::Secondary, "{left} left" }
            }
        }
        ScrollArea { class: "console-scroll todo-list", direction: ScrollDirection::Vertical,
            if let Some(text) = view.notice { Status { "data-part": "column-empty", "{text}" } }
            Accordion { allow_multiple_open: true, horizontal: false,
                for (index, section) in view.sections.into_iter().enumerate() {
                    AccordionItem { key: "{section.session:?}:{section.label}", index, default_open: true,
                        AccordionTrigger { "{section.label} · {section.count}" }
                        AccordionContent { ItemGroup {
                            for row in section.rows {
                                Line { key: "{row.line.key}", line: row.line,
                                    if !row.children.is_empty() { ItemGroup {
                                        for child in row.children { Line { key: "{child.key}", line: child } }
                                    } }
                                }
                            }
                        } }
                    }
                }
            }
        }
    } }
}

#[component]
fn Line(line: TodoLine, children: Element) -> Element {
    let (status, checked) = match line.status.as_str() {
        "Completed" => ("completed", CheckboxState::Checked),
        "In progress" => ("in-progress", CheckboxState::Indeterminate),
        "Abandoned" => ("abandoned", CheckboxState::Unchecked),
        _ => ("pending", CheckboxState::Unchecked),
    };
    rsx! { Item { class: "todo-item", "data-status": status, size: ItemSize::Sm, role: "listitem",
        ItemMedia { Checkbox { checked: Some(checked), disabled: true, aria_label: "{line.text}: {line.status}" } }
        ItemContent { ItemTitle { class: "todo-title", "{line.text}" }
            if let Some(name) = line.worker { ItemDescription { "{name}" } }
            if let Some(text) = line.description { ItemDescription { "{text}" } }
            {children}
        }
    } }
}
