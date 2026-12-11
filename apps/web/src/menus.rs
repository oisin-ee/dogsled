//! The frame's Settings dropdown and the phone lead's action sheet. Opening the
//! sheet adds a history entry for the same address so browser Back closes it.
use crate::components::avatar::{Avatar, AvatarFallback};
use dioxus::prelude::*;
use dioxus_icons::lucide::{Ellipsis, RotateCcw, Settings, Square, User, X};
use dogsled_core::app::thread::{Action, Header};

use crate::components::button::{Button, ButtonVariant};
use crate::components::dropdown_menu::{
    DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger,
};
use crate::components::separator::Separator;
use crate::components::sheet::{Sheet, SheetContentClose, SheetHeader, SheetTitle};
use crate::home::{Version, use_screen};
use crate::inbox::show_conversation;
use crate::lead::switches::Autonomy;
use crate::routes::Route;

/// An overlay of the phone frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    /// The selected lead's actions, as a bottom sheet.
    ThreadMenu,
}

/// The one open overlay, shared by the frame and its routes.
#[derive(Clone, Copy)]
pub struct Overlays {
    active: Signal<Option<Overlay>>,
    /// Whether the open overlay owns the current history entry.
    pushed: Signal<bool>,
    /// A `history.back()` that this module started, whose `popstate` it must ignore.
    popping: Signal<bool>,
}

impl Overlays {
    /// Whether `overlay` is open. Reading it subscribes the caller.
    pub fn is_open(&self, overlay: Overlay) -> bool {
        (self.active)() == Some(overlay)
    }

    /// Opens `overlay` and closes any other one.
    pub fn open(mut self, overlay: Overlay) {
        if !*self.pushed.peek() && push_entry() {
            self.pushed.set(true);
        }
        self.active.set(Some(overlay));
    }

    /// Closes `overlay` if it is the open one, and removes its history entry.
    pub fn close(mut self, overlay: Overlay) {
        if *self.active.peek() != Some(overlay) {
            return;
        }
        self.active.set(None);
        if *self.pushed.peek() {
            self.pushed.set(false);
            self.popping.set(true);
            if !back() {
                self.popping.set(false);
            }
        }
    }

    /// Follows an open-state change that a primitive reports.
    pub fn set(self, overlay: Overlay, open: bool) {
        if open {
            self.open(overlay);
        } else {
            self.close(overlay);
        }
    }

    /// Closes whichever overlay is open, and removes its history entry.
    pub fn close_any(self) {
        if let Some(overlay) = *self.active.peek() {
            self.close(overlay);
        }
    }

    /// Closes the open overlay without touching history, as when the route changes.
    pub fn dismiss(mut self) {
        if self.active.peek().is_some() {
            self.active.set(None);
        }
        if *self.pushed.peek() {
            self.pushed.set(false);
        }
    }

    fn popped(mut self) {
        if *self.popping.peek() {
            self.popping.set(false);
        } else if *self.pushed.peek() {
            // Back removed the overlay's entry.
            self.pushed.set(false);
            self.active.set(None);
        }
    }
}

fn push_entry() -> bool {
    let Some(history) = web_sys::window().and_then(|window| window.history().ok()) else {
        return false;
    };
    // Keep the router's state, so its scroll restoration still reads it.
    let state = history
        .state()
        .unwrap_or(web_sys::wasm_bindgen::JsValue::NULL);
    history.push_state(&state, "").is_ok()
}

fn back() -> bool {
    web_sys::window()
        .and_then(|window| window.history().ok())
        .is_some_and(|history| history.back().is_ok())
}

/// Provides the overlay state and closes the open overlay on browser Back.
pub fn use_overlays_provider() -> Overlays {
    let overlays = use_context_provider(|| Overlays {
        active: Signal::new(None),
        pushed: Signal::new(false),
        popping: Signal::new(false),
    });
    use_hook(move || {
        spawn(async move {
            let mut eval =
                document::eval("window.addEventListener('popstate', () => dioxus.send(true));");
            while eval.recv::<bool>().await.is_ok() {
                overlays.popped();
            }
        });
    });
    overlays
}

/// The overlay state of the frame.
pub fn use_overlays() -> Overlays {
    use_context()
}

/// Keep the phone viewport and action sheet clear of the soft keyboard and dock.
pub fn use_viewport_measurement() {
    let eval = use_hook(|| {
        document::eval(
            r#"
        const root = document.documentElement;
        let footer;
        const measure = () => {
            const vv = window.visualViewport;
            const height = vv ? vv.height : window.innerHeight;
            const top = vv ? vv.offsetTop : 0;
            root.style.setProperty('--frame-visible-height', height + 'px');
            root.style.setProperty('--frame-visible-top', top + 'px');
            const next = Array.from(document.querySelectorAll('[data-frame-footer]')).find(e => e.getClientRects().length);
            if (next !== footer) {
                if (footer) observer.unobserve(footer);
                footer = next;
                if (footer) observer.observe(footer);
            }
            const dock = footer ? Math.max(0, top + height - footer.getBoundingClientRect().top) : 0;
            root.style.setProperty('--frame-footer-height', dock + 'px');
        };
        const observer = new ResizeObserver(measure);
        const changes = new MutationObserver(measure);
        changes.observe(document.body, {subtree:true, childList:true});
        window.addEventListener('resize',measure);
        window.visualViewport?.addEventListener('resize',measure);
        window.visualViewport?.addEventListener('scroll',measure);
        measure();
        await dioxus.recv();
        observer.disconnect(); changes.disconnect();
        window.removeEventListener('resize',measure);
        window.visualViewport?.removeEventListener('resize',measure);
        window.visualViewport?.removeEventListener('scroll',measure);
        for (const prop of ['--frame-visible-height','--frame-visible-top','--frame-footer-height']) root.style.removeProperty(prop);
    "#,
        )
    });
    use_drop(move || {
        let _ = eval.send(true);
    });
}

/// Settings keeps the serving version and the old bar's destinations in one place.
#[component]
pub fn SettingsMenu(#[props(default)] phone: bool) -> Element {
    let navigator = use_navigator();
    rsx! {
        DropdownMenu { class: "frame-settings", "data-phone-menu": phone,
            DropdownMenuTrigger { class: "frame-settings-trigger", aria_label: "Settings", title: "Settings",
                if phone { OwnerAvatar {} }
                else { Settings { size: 20, "aria-hidden": "true" } span { "Settings" } }
            }
            DropdownMenuContent { class: "frame-settings-menu",
                DropdownMenuItem::<Route> { class: "frame-settings-item", value: Route::Fleet {}, index: 0usize,
                    on_select: move |route: Route| { navigator.push(route); },
                    "Fleet and host controls"
                }
                DropdownMenuItem::<Route> { class: "frame-settings-item", value: Route::Metrics {}, index: 1usize,
                    on_select: move |route: Route| { navigator.push(route); },
                    "Metrics"
                }
                Version {}
            }
        }
    }
}

#[component]
pub(crate) fn OwnerAvatar() -> Element {
    let owner = (use_screen().regions.owner)();
    rsx! { Avatar { class: "frame-owner-avatar", aria_hidden: "true", title: owner.as_ref().map(|o| o.name.clone()),
        AvatarFallback {
            if let Some(owner) = owner.as_ref().filter(|o| !o.initials.is_empty()) { "{owner.initials}" }
            else { User { size: 15, "aria-hidden": "true" } }
        }
    } }
}

/// The ··· button of a lead header, which opens the thread menu.
#[component]
pub fn ThreadMenuButton() -> Element {
    let overlays = use_overlays();
    rsx! {
        Button { class: "icon-button frame-more", variant: ButtonVariant::Ghost, r#type: "button",
            aria_label: "Lead actions", title: "Lead actions", aria_haspopup: "dialog",
            aria_expanded: overlays.is_open(Overlay::ThreadMenu),
            onclick: move |_| overlays.open(Overlay::ThreadMenu),
            Ellipsis { size: 18, "aria-hidden": "true" }
        }
    }
}

/// The phone shares the wide header’s action permits. On pending work it also leads back to Chat.
#[component]
pub fn ThreadMenu(
    target: dogsled_core::app::AgentKey,
    title: String,
    host: String,
    header: Option<Header>,
    generation: Option<u64>,
    conversation: Option<dogsled_core::app::AgentKey>,
) -> Element {
    let overlays = use_overlays();
    let navigator = use_navigator();
    let screen = use_screen();
    let allows = |action| header.as_ref().is_some_and(|h| h.allowed.contains(&action));
    // The phone tab row leaves Files and Decisions to this sheet; a wide window shows every tab.
    let phone = use_context::<crate::frame::ConsoleWidth>().0() < crate::frame::PHONE;
    let panels = target.clone();
    let run = move |action| {
        if let Some(g) = generation {
            crate::thread::action(screen, g, action);
        }
    };
    rsx! {
        Sheet { class: "frame-sheet frame-thread-menu", "data-side": "bottom",
            open: overlays.is_open(Overlay::ThreadMenu),
            on_open_change: move |open| overlays.set(Overlay::ThreadMenu, open),
            SheetHeader {
                SheetTitle { "{title}" }
                SheetContentClose { aria_label: "Close lead actions", title: "Close lead actions" }
            }
            div { class: "frame-sheet-body frame-thread-actions",
                if overlays.is_open(Overlay::ThreadMenu) { Autonomy { id: "agent-autonomy-menu", target } }
                Button { class: "frame-menu-item", variant: ButtonVariant::Ghost, r#type: "button", disabled: !allows(Action::Interrupt), onclick: move |_| run(Action::Interrupt),
                    Square { size: 16, "aria-hidden": "true" }
                    "Interrupt"
                }
                Button { class: "frame-menu-item herdr-control", variant: ButtonVariant::Ghost, r#type: "button", disabled: !allows(Action::Focus), onclick: move |_| run(Action::Focus),
                    "Herdr · {host} ↗"
                }
                Button { class: "frame-menu-item", variant: ButtonVariant::Ghost, r#type: "button", disabled: !allows(Action::Restart), onclick: move |_| run(Action::Restart),
                    RotateCcw { size: 16, "aria-hidden": "true" }
                    "Restart session"
                }
                Button { class: "frame-menu-item", variant: ButtonVariant::Ghost, r#type: "button", disabled: !allows(Action::Close), onclick: move |_| run(Action::Close),
                    X { size: 16, "aria-hidden": "true" }
                    "Close session"
                }
                if phone { Separator { decorative: true } }
                for tab in crate::routes::LeadTab::ALL.into_iter().filter(|tab| phone && !tab.on_phone_row()) {
                    Button { key: "{tab}", class: "frame-menu-item", variant: ButtonVariant::Ghost, r#type: "button",
                        onclick: {
                            let target = panels.clone();
                            move |_| {
                                overlays.dismiss();
                                navigator.replace(Route::lead(target.host.clone(), target.pane.clone(), tab));
                            }
                        },
                        crate::frame::TabIcon { tab }
                        "{crate::frame::tab_name(tab, header.as_ref())}"
                    }
                }
                if let Some(aside) = conversation {
                    Separator { decorative: true }
                    Button { class: "frame-menu-item", variant: ButtonVariant::Ghost, r#type: "button",
                        // Replace the menu's history entry, so Back returns to the pending item.
                        onclick: move |_| {
                            overlays.dismiss();
                            show_conversation(screen, navigator, &aside, true);
                        },
                        "Show conversation"
                    }
                }
            }
        }
    }
}
