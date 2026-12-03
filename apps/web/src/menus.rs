//! The phone overlays of the frame: the Hosts sheet, the bar menu and the thread
//! menu. One overlay is open at a time. Escape and a click outside close it through
//! the dialog and popover primitives, which also return focus to the opener. Browser
//! Back closes it too: opening an overlay adds one history entry for the same address.
use dioxus::prelude::*;
use dioxus_icons::lucide::{Ellipsis, Menu, Square, X};
use dioxus_primitives::ContentAlign;

use crate::components::button::{Button, ButtonVariant};
use crate::components::popover::{PopoverContent, PopoverRoot, PopoverTrigger};
use crate::components::separator::Separator;
use crate::components::sheet::{Sheet, SheetContentClose, SheetHeader, SheetTitle};
use crate::components::switch::Switch;
use crate::home::{FleetSwitch, hosts::SheetHosts, use_screen};
use crate::inbox::{Aside, show_conversation};
use crate::routes::Route;

/// An overlay of the phone frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    /// The host meters, as a bottom sheet that stops above the footer.
    Hosts,
    /// Metrics and the fleet switch, dropped from the bar's menu button.
    BarMenu,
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

/// Measures the footer that the Hosts sheet must stay above.
fn measure_footer() {
    document::eval(
        "const footer = [...document.querySelectorAll('[data-frame-footer]')]
            .find((element) => element.offsetParent !== null);
        const height = footer ? Math.max(0, window.innerHeight - footer.getBoundingClientRect().top) : 0;
        document.documentElement.style.setProperty('--frame-footer-height', `${height}px`);",
    );
}

/// The phone bar's need count, Hosts button and menu, in the order of the wireframe.
/// The count shows only when the core calls it complete.
#[component]
pub fn BarControls() -> Element {
    let overlays = use_overlays();
    let screen = use_screen();
    let hosts_open = overlays.is_open(Overlay::Hosts);
    let need = screen
        .regions
        .bar
        .read()
        .as_ref()
        .and_then(|bar| bar.need_count);
    rsx! {
        div { class: "frame-bar-controls",
            if let Some(count) = need {
                span { class: "frame-need-count", aria_label: "{count} need you", title: "{count} need you",
                    b { "{count}" }
                }
            }
            Button { class: "frame-hosts-button", variant: ButtonVariant::Ghost, r#type: "button",
                aria_haspopup: "dialog", aria_expanded: hosts_open,
                onclick: move |_| {
                    measure_footer();
                    overlays.open(Overlay::Hosts);
                },
                "Hosts"
            }
            BarMenu {}
        }
    }
}

/// The bar menu: Metrics and the fleet switch, read-only until the fleet unit.
#[component]
pub fn BarMenu() -> Element {
    let overlays = use_overlays();
    let navigator = use_navigator();
    let open = overlays.is_open(Overlay::BarMenu);
    rsx! {
        PopoverRoot { class: "frame-bar-menu", open: Some(open),
            on_open_change: move |open| overlays.set(Overlay::BarMenu, open),
            PopoverTrigger { class: "icon-button frame-menu-button", aria_label: "Menu", title: "Menu",
                aria_expanded: open,
                Menu { size: 18, "aria-hidden": "true" }
            }
            PopoverContent { class: "frame-menu", align: ContentAlign::End, aria_label: "Menu",
                Button { class: "frame-menu-item", variant: ButtonVariant::Ghost, r#type: "button",
                    // Replace the menu's history entry, so Back returns to the screen.
                    onclick: move |_| {
                        overlays.dismiss();
                        navigator.replace(Route::Metrics {});
                    },
                    "Metrics"
                }
                Separator { decorative: true }
                FleetSwitch { id: "fleet-autonomy-menu" }
            }
        }
    }
}

/// The Hosts sheet: one meter per host, and the selected host's details.
#[component]
pub fn HostsSheet() -> Element {
    let overlays = use_overlays();
    let mut open_host = use_screen().open_host;
    let open = overlays.is_open(Overlay::Hosts);
    // Closing the sheet, by any way, closes the details that it showed.
    let was_open = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(false)));
    use_effect(use_reactive!(|open| {
        if was_open.replace(open) && !open && open_host.peek().is_some() {
            open_host.set(None);
        }
    }));
    rsx! {
        Sheet { class: "frame-sheet frame-hosts", "data-side": "bottom",
            open,
            on_open_change: move |open| overlays.set(Overlay::Hosts, open),
            SheetHeader {
                SheetTitle { "Hosts" }
                SheetContentClose { aria_label: "Close hosts", title: "Close hosts" }
            }
            div { class: "frame-sheet-body", aria_label: "Host load",
                SheetHosts {}
            }
        }
    }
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

/// The thread menu: the lead's actions of the wide header, disabled until a later
/// unit reads the lead and wires them. On a pending item it also leads back to Chat.
#[component]
pub fn ThreadMenu(title: String, host: String, conversation: Option<Aside>) -> Element {
    let overlays = use_overlays();
    let navigator = use_navigator();
    let screen = use_screen();
    rsx! {
        Sheet { class: "frame-sheet frame-thread-menu", "data-side": "bottom",
            open: overlays.is_open(Overlay::ThreadMenu),
            on_open_change: move |open| overlays.set(Overlay::ThreadMenu, open),
            SheetHeader {
                SheetTitle { "{title}" }
                SheetContentClose { aria_label: "Close lead actions", title: "Close lead actions" }
            }
            div { class: "frame-sheet-body frame-thread-actions",
                div { class: "autonomy-switch",
                    Switch { id: "agent-autonomy-menu", checked: Some(false), disabled: true }
                    label { r#for: "agent-autonomy-menu", "Autonomous" }
                }
                Button { class: "frame-menu-item", variant: ButtonVariant::Ghost, r#type: "button", disabled: true,
                    Square { size: 16, "aria-hidden": "true" }
                    "Interrupt"
                }
                Button { class: "frame-menu-item herdr-control", variant: ButtonVariant::Ghost, r#type: "button", disabled: true,
                    "Herdr · {host} ↗"
                }
                Button { class: "frame-menu-item", variant: ButtonVariant::Ghost, r#type: "button", disabled: true,
                    X { size: 16, "aria-hidden": "true" }
                    "Close session"
                }
                if let Some(aside) = conversation {
                    Separator { decorative: true }
                    Button { class: "frame-menu-item", variant: ButtonVariant::Ghost, r#type: "button",
                        // Replace the menu's history entry, so Back returns to the pending item.
                        onclick: move |_| {
                            overlays.dismiss();
                            show_conversation(screen, navigator, &aside.target, aside.linked.as_deref(), true);
                        },
                        "Show conversation"
                    }
                }
            }
        }
    }
}
