use super::{Problem, use_screen};
use crate::components::{
    input::Input,
    popover::{PopoverContent, PopoverRoot, PopoverTrigger},
    select::SelectOption,
};
use dioxus::{html::geometry::PixelsVector2D, prelude::*};
use dioxus_icons::lucide::{ChevronDown, ChevronRight, Gauge, Server, Sparkles};
use dioxus_primitives::{
    ContentAlign, ContentSide,
    select::{Select, SelectList, SelectTrigger},
};
use dogsled_core::app::{
    AgentKey, Event,
    lead::{self, Picker, PickerWindow, Selection, SettingsState},
};
use std::rc::Rc;

const ROW: u32 = 44;
const OVERSCAN: u32 = 3;

#[component]
pub(crate) fn SessionControls(target: AgentKey) -> Element {
    let screen = use_screen();
    let Some(s) = (screen.lead.settings)().filter(|s| s.target == target) else {
        return rsx! {};
    };
    let identity = (screen.lead.identity)();
    let browse_target = target.clone();
    rsx! {
        if !s.read_only && let Some(picker) = s.picker {
            ModelPicker { id: "session-model-list", side: ContentSide::Top, picker, busy: s.state != SettingsState::Idle,
                browse: move |window| screen.send(Event::Lead(lead::Event::BrowseSettings { target: browse_target.clone(), generation: s.generation, window })),
                change: move |change| if let Some(identity) = identity { screen.send(Event::Lead(lead::Event::Settings { identity, target: target.clone(), generation: s.generation, change })); }
            }
        }
        if s.read_only {
            if let Some(model) = s.recorded_model {
                span { class: "model-trigger model-read-only", title: s.read_only_reason.clone(), aria_label: "Model: {model}",
                    Sparkles { size: 14, "aria-hidden": "true" } span { class: "model-trigger-value", "{model}" }
                }
            }
            if let Some(effort) = s.recorded_effort {
                span { class: "model-trigger model-read-only", title: s.read_only_reason, aria_label: "Effort: {effort}",
                    span { class: "effort-ring", "data-level": "{effort}", aria_hidden: "true" }
                    span { class: "model-trigger-value", "{effort}" }
                }
            }
        }
        if s.state == SettingsState::Applying { span { role: "status", "Applying" } }
        if let Some(error) = s.error { Problem { error } }
    }
}

#[component]
pub(super) fn CompactSelect<T: Clone + PartialEq + 'static>(
    label: &'static str,
    display: String,
    selected: ReadSignal<Option<T>>,
    disabled: bool,
    #[props(default)] labelled: bool,
    on_change: EventHandler<T>,
    children: Element,
) -> Element {
    // The desktop chips of the approved mocks read "Location: Auto" and, before a choice, "Effort".
    let chip = if label == "Location" {
        format!("{label}: {display}")
    } else if selected.read().is_none() {
        label.to_owned()
    } else {
        display.clone()
    };
    rsx! { Select::<T> { class: "model-picker", value: Some(selected), disabled,
        on_value_change: move |value| if let Some(value) = value { on_change.call(value) },
        SelectTrigger { class: "model-trigger", aria_label: "{label}: {display}", title: "{label}: {display}",
            if labelled {
                PickerRow { label, value: display.clone(),
                    if label == "Effort" { Gauge { size: 18, "aria-hidden": "true" } } else { Server { size: 18, "aria-hidden": "true" } }
                }
            } else {
                if label == "Effort" { span { class: "effort-ring", "data-level": display.clone(), aria_hidden: "true" } }
                else { Server { size: 14, "aria-hidden": "true" } }
                span { class: "model-trigger-value", "{chip}" }
                ChevronDown { size: 12, "aria-hidden": "true" }
            }
        }
        SelectList { class: "composer-select-menu", aria_label: label, {children} }
    } }
}

/// A phone New lead row of the approved mocks: an icon tile, the name over its value, and a chevron.
#[component]
pub(super) fn PickerRow(label: &'static str, value: String, children: Element) -> Element {
    rsx! {
        span { class: "new-lead-picker-icon", {children} }
        span { class: "model-trigger-value",
            strong { class: "new-lead-picker-label", "{label}" }
            span { class: "new-lead-picker-value", "{value}" }
        }
        ChevronRight { size: 16, "aria-hidden": "true" }
    }
}

#[derive(PartialEq, Debug)]
pub(super) enum Navigation {
    Highlight(u32),
    Choose(Option<u32>),
}
pub(super) fn navigate(
    key: &Key,
    current: Option<u32>,
    count: u32,
    composing: bool,
) -> Option<Navigation> {
    if composing {
        return None;
    }
    if *key == Key::Named(NamedKey::Enter) {
        return Some(Navigation::Choose(current.filter(|i| *i < count)));
    }
    if count == 0 {
        return None;
    }
    Some(Navigation::Highlight(match key {
        Key::Named(NamedKey::ArrowDown) => current.map_or(0, |i| (i + 1) % count),
        Key::Named(NamedKey::ArrowUp) => current.filter(|i| *i > 0).map_or(count - 1, |i| i - 1),
        Key::Named(NamedKey::Home) => 0,
        Key::Named(NamedKey::End) => count - 1,
        _ => return None,
    }))
}

#[component]
pub(super) fn ModelPicker(
    id: &'static str,
    side: ContentSide,
    picker: Picker,
    busy: bool,
    browse: EventHandler<Option<PickerWindow>>,
    default_model: Option<EventHandler<()>>,
    #[props(default)] labelled: bool,
    change: EventHandler<Selection>,
) -> Element {
    let mut open = use_signal(|| false);
    let mut query = use_signal(String::new);
    let mut top = use_signal(|| 0u32);
    let mut height = use_signal(|| 320u32);
    let mut active = use_signal(|| None::<u32>);
    let mut list = use_signal(|| None::<Rc<MountedData>>);
    let window = use_memo(move || {
        open().then(|| PickerWindow {
            query: query(),
            offset: (top() / ROW).saturating_sub(OVERSCAN),
            limit: (top() % ROW + height()).div_ceil(ROW) + 2 * OVERSCAN,
        })
    });
    let mut last = use_signal(|| None::<PickerWindow>);
    use_effect(move || {
        let w = window();
        if *last.peek() != w {
            last.set(w.clone());
            browse.call(w);
        }
    });
    let reset = move |value| {
        open.set(value);
        query.set(String::new());
        top.set(0);
        active.set(None);
    };
    let start = picker.offset;
    let count = picker.total;
    let end = start + picker.choices.len() as u32;
    let focused = active().filter(|i| (start..end).contains(i));

    let mut scroll = move |offset| {
        top.set(offset);
        if let Some(el) = list.peek().as_ref() {
            let request = el.scroll(
                PixelsVector2D::new(0.0, f64::from(offset)),
                ScrollBehavior::Instant,
            );
            spawn(async move {
                let _ = request.await;
            });
        }
    };
    let choices = picker.choices.clone();
    let keys = move |e: KeyboardEvent| {
        if busy {
            return;
        }
        if let Some(action) = navigate(&e.key(), focused, count, e.is_composing()) {
            e.prevent_default();
            e.stop_propagation();
            match action {
                Navigation::Choose(index) => {
                    if let Some(c) = index.and_then(|i| choices.get((i - start) as usize)) {
                        change.call(Selection::Model(c.model.clone()));
                        open.set(false);
                    }
                }
                Navigation::Highlight(i) => {
                    active.set(Some(i));
                    let y = i * ROW;
                    if y < top() {
                        scroll(y);
                    } else if y + ROW > top() + height() {
                        scroll((y + ROW).saturating_sub(height()));
                    }
                }
            }
        }
    };
    let selected_level = picker.effort.clone();
    let effort = use_memo(use_reactive!(|selected_level| selected_level));
    rsx! {
        PopoverRoot { class: "model-picker", open: Some(open()), on_open_change: reset,
            PopoverTrigger { class: "model-trigger", disabled: busy || (!picker.has_options && default_model.is_none()),
                title: "Model: {picker.label}", aria_label: "Model: {picker.label}", aria_haspopup: "dialog", aria_expanded: open(),
                if labelled {
                    PickerRow { label: "Model", value: picker.label.clone(), Sparkles { size: 18, "aria-hidden": "true" } }
                } else {
                    span { class: "model-trigger-value", "{picker.label}" }
                    ChevronDown { size: 12, "aria-hidden": "true" }
                }
            }
            PopoverContent { class: "model-menu", side, align: ContentAlign::Start,
                Input { class: "repo-search", role: "combobox", name: "model", autocomplete: "off", "spellcheck": "false",
                    aria_label: "Search models", placeholder: "Search models…", aria_expanded: "true", aria_autocomplete: "list",
                    aria_controls: id, aria_activedescendant: focused.map(|i| format!("{id}-{i}")), value: query(), disabled: busy,
                    onmounted: move |e: MountedEvent| async move { let _ = e.set_focus(true).await; },
                    oninput: move |e: FormEvent| { query.set(e.value()); active.set(None); scroll(0); }, onkeydown: keys,
                }
                div { id, class: "model-options", role: "listbox", aria_label: "Models", aria_disabled: busy,
                    onmounted: move |e| list.set(Some(e.data())),
                    onresize: move |e| if let Ok(size) = e.get_content_box_size() { height.set(size.height.ceil() as u32) },
                    onscroll: move |e| top.set(e.scroll_top().max(0.0) as u32),
                    div { role: "presentation", style: "padding-top:{start*ROW}px;padding-bottom:{count.saturating_sub(end)*ROW}px",
                        for (j, c) in picker.choices.into_iter().enumerate() {
                            { let i = start + j as u32; let pattern = format!("{}/{}", c.model.provider, c.model.id);
                              rsx! { div { key: "{pattern}", id: "{id}-{i}", role: "option", style: "height:{ROW}px", aria_posinset: "{i+1}", aria_setsize: "{count}", aria_selected: c.selected,
                                "data-selected": c.selected, "data-highlighted": focused == Some(i), title: "{c.name} · {pattern}",
                                onmousemove: move |_| if !busy && *active.peek() != Some(i) { active.set(Some(i)); }, onmousedown: move |e| e.prevent_default(),
                                onclick: move |_| if !busy { change.call(Selection::Model(c.model.clone())); open.set(false); },
                                div { class: "repo-slug", "{c.name}" if c.scoped { small { class: "model-scope", "Scoped" } } }
                                div { class: "repo-description", "{pattern}" }
                              } } }
                        }
                    }
                    if count == 0 { div { class: "repo-empty", "No matching models" } }
                }
                if let Some(reset_model) = default_model {
                    crate::components::button::Button { r#type: "button", disabled: busy,
                        onclick: move |_| { reset_model.call(()); open.set(false); }, "Use Pi default"
                    }
                }
            }
        }
        CompactSelect::<String> { label: "Effort", display: picker.effort.unwrap_or_else(|| "Pi default".into()), selected: effort, disabled: busy || picker.levels.is_empty(), labelled, on_change: move |level| change.call(Selection::Effort(level)),
            for (index, level) in picker.levels.into_iter().enumerate() { SelectOption::<String> { key: "{level}", index, value: level.clone(), text_value: level.clone(), "{level}" } }
        }
    }
}
