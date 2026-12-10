//! One keyboard and listbox interaction for both compose fields.
use crate::sled::SledWords;
use dioxus::prelude::*;
use dogsled_core::app::thread::{CommandKind, CommandMenu, CommandNotice};

pub(crate) struct CommandInput {
    menu: Option<CommandMenu>,
    id: &'static str,
    revision: Option<u64>,
    active: usize,
    highlight: Signal<(String, usize)>,
    dismissed: Signal<Option<u64>>,
    choose: Callback<String>,
}

pub(crate) fn use_commands(
    menu: Option<CommandMenu>,
    id: &'static str,
    revision: Option<u64>,
    choose: Callback<String>,
) -> CommandInput {
    let highlight = use_signal(|| (String::new(), 0usize));
    let dismissed = use_signal(|| None);
    let menu = menu.filter(|m| {
        revision.is_some()
            && *dismissed.read() != revision
            && (m.loading || !m.choices.is_empty() || m.notice.is_some())
    });
    let active = menu.as_ref().map_or(0, |menu| {
        let h = highlight.read();
        if h.0 == menu.query {
            h.1.min(menu.choices.len().saturating_sub(1))
        } else {
            0
        }
    });
    CommandInput {
        menu,
        id,
        revision,
        active,
        highlight,
        dismissed,
        choose,
    }
}

impl CommandInput {
    pub(crate) fn controls(&self) -> Option<&'static str> {
        self.menu.as_ref().map(|_| self.id)
    }

    pub(crate) fn descendant(&self) -> Option<String> {
        self.menu
            .as_ref()
            .filter(|m| !m.choices.is_empty())
            .map(|_| format!("{}-{}", self.id, self.active))
    }

    pub(crate) fn render(&self) -> Element {
        let Some(menu) = &self.menu else {
            return rsx! {};
        };
        let id = self.id;
        let active = self.active;
        let choose = self.choose;
        rsx! { Commands { id, menu: menu.clone(), active, choose } }
    }

    pub(crate) fn handle(&mut self, e: &KeyboardEvent) -> bool {
        let Some(menu) = &self.menu else {
            return false;
        };
        if e.is_composing() || !e.modifiers().is_empty() {
            return false;
        }
        if e.key() == Key::Named(NamedKey::Escape) {
            e.prevent_default();
            e.stop_propagation();
            self.dismissed.set(self.revision);
            return true;
        }
        let Some(choice) = menu.choices.get(self.active) else {
            return false;
        };
        let n = menu.choices.len();
        let next = match e.key() {
            Key::Named(NamedKey::ArrowDown) => (self.active + 1) % n,
            Key::Named(NamedKey::ArrowUp) => (self.active + n - 1) % n,
            // A fully typed command sends on Enter. Tab always completes it.
            Key::Named(NamedKey::Enter) if menu.query == choice.name => return false,
            Key::Named(NamedKey::Enter | NamedKey::Tab) => {
                e.prevent_default();
                self.choose.call(choice.name.clone());
                return true;
            }
            _ => return false,
        };
        e.prevent_default();
        self.highlight.set((menu.query.clone(), next));
        document::eval(&format!(
            "document.getElementById('{}-{next}')?.scrollIntoView({{block:'nearest'}})",
            self.id
        ));
        true
    }
}

const fn kind(kind: CommandKind) -> &'static str {
    match kind {
        CommandKind::Command => "command",
        CommandKind::Prompt => "prompt",
        CommandKind::Skill => "skill",
    }
}

/// A row press keeps focus in the draft, so typing can continue.
#[component]
fn Commands(
    id: &'static str,
    menu: CommandMenu,
    active: usize,
    choose: Callback<String>,
) -> Element {
    rsx! {
        div { id, class: "composer-commands", role: "listbox", aria_label: "Commands", aria_busy: menu.loading,
            if menu.loading && menu.choices.is_empty() {
                div { class: "composer-commands-empty", role: "status", SledWords { "Loading commands" } }
            }
            if let Some(CommandNotice::NoLiveSession(text) | CommandNotice::Unavailable(text)) = &menu.notice {
                div { class: "composer-commands-empty", role: "status", "{text}" }
            }
            for (i, choice) in menu.choices.iter().enumerate() {
                div { key: "{choice.name}", id: "{id}-{i}", role: "option", aria_selected: i == active,
                    "data-highlighted": i == active,
                    title: choice.description.clone().unwrap_or_else(|| format!("/{}", choice.name)),
                    onmousedown: move |e| e.prevent_default(),
                    onclick: { let name = choice.name.clone(); move |_| choose.call(name.clone()) },
                    span { class: "composer-command-name", "/{choice.name}" }
                    if let Some(description) = &choice.description {
                        span { class: "composer-command-description", "{description}" }
                    }
                    span { class: "composer-command-kind", "{kind(choice.kind)}" }
                }
            }
        }
    }
}
