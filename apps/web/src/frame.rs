//! The frame of the web shell: the bar, the list, the main region and the lead's
//! panels. It moves the markup and class names of the old portal's console
//! (`web/src/app.rs`, `agent_view.rs`, `review_view.rs`), so a wide window looks like
//! today's portal. `assets/frame.css` adds the phone layout and the sheets.
//!
//! The bar, the list and Home draw the core's `HomeView` (`crate::home`). A lead's
//! pending question, plan review or terminal prompt takes Chat's place
//! (`crate::inbox`). The slots of the later units are empty, and their controls are
//! present for the layout and disabled.
use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use dioxus_icons::lucide::{ArrowUp, ChevronLeft, Paperclip, Plus, Square, X};
use dioxus_primitives::scroll_area::ScrollDirection;

use dogsled_core::app::{
    AgentKey, Event,
    home::{Event as HomeEvent, HomeList, ListState, NeedsBadge, NoticeKind},
};

use crate::components::button::{Button, ButtonVariant};
use crate::components::scroll_area::ScrollArea;
use crate::components::sidebar::{Sidebar, SidebarCollapsible, SidebarProvider};
use crate::components::switch::Switch;
use crate::components::tabs::{TabContent, TabList, TabTrigger, Tabs};
use crate::components::textarea::Textarea;
use crate::home::{
    Decisions, FleetSwitch, FleetTally, HomeDecisions, LiveNotice, Version, hosts::HostMeters,
    leads::Leads, needs::NeedsYou, use_screen,
};
use crate::inbox::{self, Aside, show_conversation};
use crate::menus::{BarControls, HostsSheet, ThreadMenu, ThreadMenuButton, use_overlays_provider};
use crate::routes::{LeadTab, Route};

/// The new rules of the phone layout and the sheets.
const FRAME_CSS: Asset = asset!("/assets/frame.css");

/// Links the frame's stylesheet. Mount it after the console's `Styles` and the
/// component styles: a link in a parent scope enters the head before its children's.
#[component]
pub fn FrameStyles() -> Element {
    rsx! { document::Stylesheet { href: FRAME_CSS } }
}

/// From this width the lead shows Chat in the centre and its other tabs on the right,
/// as the old portal does.
const WIDE: u32 = 1400;
/// Below this width the frame takes the phone layout (`assets/frame.css`).
pub const PHONE: u32 = 800;

/// The window width, which chooses the lead's wide or narrow panels.
#[derive(Clone, Copy)]
pub struct ConsoleWidth(pub Signal<u32>);

fn window_width() -> u32 {
    web_sys::window()
        .and_then(|window| window.inner_width().ok())
        .and_then(|width| width.as_f64())
        .filter(|width| width.is_finite() && *width >= 0.0)
        .map_or(1440, |width| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let width = width as u32;
            width
        })
}

fn use_console_width_provider() -> Signal<u32> {
    let mut width = use_context_provider(|| ConsoleWidth(Signal::new(window_width()))).0;
    use_hook(move || {
        spawn(async move {
            let mut eval = document::eval(
                "window.addEventListener('resize', () => dioxus.send(window.innerWidth));",
            );
            while let Ok(value) = eval.recv::<u32>().await {
                if *width.peek() != value {
                    width.set(value);
                }
            }
        });
    });
    width
}

/// What the route shows, for the frame's layout attributes and tabs.
fn shown(route: &Route) -> (&'static str, LeadTab, Option<(String, String)>) {
    match route {
        Route::Home { .. } | Route::New {} => ("home", LeadTab::Chat, None),
        Route::Start { .. } => ("start", LeadTab::Chat, None),
        Route::Lead { host, pane } => ("lead", LeadTab::Chat, Some((host.clone(), pane.clone()))),
        Route::LeadPanel { host, pane, tab } => ("lead", *tab, Some((host.clone(), pane.clone()))),
        Route::Question { host, pane, .. } => (
            "question",
            LeadTab::Chat,
            Some((host.clone(), pane.clone())),
        ),
        Route::Review { .. } | Route::RecordedReview { .. } => ("review", LeadTab::Chat, None),
        Route::Metrics {} => ("metrics", LeadTab::Chat, None),
        Route::NotFound { .. } => ("missing", LeadTab::Chat, None),
    }
}

/// The layout of every route. It stays mounted while the route changes.
#[component]
pub fn Frame() -> Element {
    let route = use_route::<Route>();
    let width = use_console_width_provider();
    let overlays = use_overlays_provider();
    let navigator = use_navigator();
    let screen = use_screen();
    let mut open_host = screen.open_host;
    // The route's inbox detail and selection, reported while the frame stays mounted.
    inbox::use_detail(route.clone());
    // An overlay belongs to the screen that opened it.
    use_effect(use_reactive!(|route| {
        let _ = &route;
        overlays.dismiss();
        if open_host.peek().is_some() {
            open_host.set(None);
        }
    }));
    use_effect(move || {
        if width() >= PHONE {
            overlays.close_any();
        }
    });
    let (view, tab, lead) = shown(&route);
    let phone = width() < PHONE;
    // A wide window shows the list beside every screen; a phone shows it on Home only.
    let list_visible = !phone || view == "home";
    use_effect(use_reactive!(|list_visible| {
        let detail_host = open_host();
        screen.send(Event::Home(HomeEvent::Observe {
            list_visible,
            detail_host,
        }));
    }));
    let new = matches!(route, Route::New {});
    let metrics = matches!(route, Route::Metrics {});
    rsx! {
        SidebarProvider { class: "console-provider",
        Tabs { class: "console-shell", "data-view": view, "data-panel": tab.value(), horizontal: true,
            value: Some(tab.value().to_owned()),
            on_value_change: move |value: String| {
                if let (Some((host, pane)), Ok(next)) = (lead.clone(), value.parse::<LeadTab>()) {
                    navigator.replace(Route::lead(host, pane, next));
                }
            },
            header { class: "console-topbar",
                div { class: "console-brand",
                    Link { to: Route::home(), aria_label: "Homepage", "Dogsled" }
                    Version {}
                }
                div { class: "console-actions",
                    Button { class: "console-new", variant: ButtonVariant::Secondary, r#type: "button", aria_pressed: new,
                        onclick: move |_| { navigator.push(Route::New {}); },
                        Plus { size: 16, "aria-hidden": "true" }
                        "New"
                    }
                    Button { class: "console-metrics", variant: ButtonVariant::Secondary, r#type: "button", aria_pressed: metrics,
                        onclick: move |_| { navigator.push(Route::Metrics {}); },
                        "Metrics"
                    }
                    FleetSwitch { id: "fleet-autonomy" }
                }
                FleetTally {}
                LiveNotice {}
                HostMeters {}
                BarControls {}
            }
            Sidebar { class: "console-agents", collapsible: SidebarCollapsible::None, aria_label: "Repositories and agents",
                ScrollArea { class: "console-scroll", direction: ScrollDirection::Vertical,
                    HomeListView { phone }
                }
            }
            main { class: "console-main", Outlet::<Route> {} }
            HostsSheet {}
        }
        }
    }
}

/// The list: Needs you above the leads, and on a phone the repository decisions below
/// them. It stays mounted while the route changes, so Back finds it as it was. While a
/// phone hides it the core sends no list, and it keeps the last one.
#[component]
fn HomeListView(phone: bool) -> Element {
    let screen = use_screen();
    let route = use_route::<Route>();
    let navigator = use_navigator();
    let kept = use_hook(|| Rc::new(RefCell::new(None::<HomeList>)));
    let shown = screen.regions.list.read().clone();
    let list = match shown {
        Some(list) => {
            kept.replace(Some(list.clone()));
            Some(list)
        }
        None => kept.borrow().clone(),
    };
    let link_error = (screen.link_error)();
    let on_open = move |route: Route| {
        navigator.push(route);
    };
    let Some(list) = list else {
        return rsx! {
            NeedsYou { badge: NeedsBadge::Hidden, notices: Vec::new(), cards: Vec::new(), link_error, on_open }
            Leads { count: None, state: ListState::Loading, notices: Vec::new(), repos: Vec::new(), on_open }
        };
    };
    let (inbox, lanes): (Vec<_>, Vec<_>) = list
        .notices
        .into_iter()
        .partition(|notice| matches!(notice.kind, NoticeKind::Inbox | NoticeKind::InboxHosts));
    rsx! {
        NeedsYou { badge: list.needs_badge, notices: inbox, cards: list.needs, link_error,
            current: Some(route.clone()), on_open }
        Leads { count: list.lead_count, state: list.state, notices: lanes, repos: list.repos,
            current: Some(route), on_open }
        if phone {
            div { class: "frame-decisions",
                Decisions { cards: list.decisions, unavailable: list.decisions_unavailable }
            }
        }
    }
}

/// A message box and its send controls. Home's box takes a draft; sending, and the
/// other screens' boxes, wait for the units that wire them.
#[component]
fn Composer(
    label: &'static str,
    placeholder: Option<&'static str>,
    #[props(default)] draft: bool,
    #[props(default)] focus: bool,
) -> Element {
    rsx! {
        form { class: "console-composer message-composer", aria_label: "Message composer",
            onsubmit: move |event| event.prevent_default(),
            div { class: "composer-field",
                Textarea { name: "message", aria_label: label, placeholder, rows: "1", disabled: !draft,
                    onmounted: move |event: MountedEvent| {
                        if focus {
                            spawn(async move {
                                let _ = event.set_focus(true).await;
                            });
                        }
                    },
                }
            }
            div { class: "composer-toolbar",
                Button { class: "icon-button attach-button", variant: ButtonVariant::Ghost, r#type: "button",
                    aria_label: "Attach images", title: "Attach images", disabled: true,
                    Paperclip { size: 16, "aria-hidden": "true" }
                }
                Button { class: "icon-button send-button", r#type: "button", aria_label: "Send message", title: "Send message",
                    disabled: true,
                    ArrowUp { size: 16, "aria-hidden": "true" }
                }
            }
        }
    }
}

/// The phone's way back to Home. The wide frame keeps the list beside every screen.
#[component]
fn BackLink(to: Route, label: &'static str) -> Element {
    rsx! {
        Link { class: "frame-back", to, aria_label: label, title: label,
            ChevronLeft { size: 20, "aria-hidden": "true" }
        }
    }
}

/// Home: the composer of a new conversation, then the repository decisions. On a phone
/// the list above it is Home, and the decisions are at the end of the list. `/new`
/// focuses the composer.
#[component]
pub fn HomeView(#[props(default)] focus: bool) -> Element {
    let width = use_context::<ConsoleWidth>().0;
    let phone = width() < PHONE;
    rsx! {
        section { class: "new-lead", aria_label: "New conversation",
            div { class: "new-lead-center",
                h1 { class: "new-lead-title", "New conversation" }
                p { class: "new-lead-lede", "Describe the task. Choose a host or let Dogsled pick one." }
                div { class: "new-lead-composer", "data-frame-footer": "true",
                    Composer { label: "Message", placeholder: Some("Send a message or start a task…"), draft: true, focus }
                }
                if !phone {
                    HomeDecisions {}
                }
            }
        }
    }
}

/// A lead that the owner started and that has no pane yet: no composer, Now or menu.
#[component]
pub fn StartView(id: String) -> Element {
    rsx! {
        section { class: "lead-panel", aria_label: "Lead conversation", "data-start": id,
            header { class: "lead-header",
                BackLink { to: Route::home(), label: "Back to Home" }
                div { class: "lead-heading", h1 { "New lead" } }
            }
            div { class: "lead-chat",
                div { class: "conversation-scroll",
                    div { class: "conversation-turns", div { class: "conversation-column" } }
                }
            }
        }
    }
}

/// The lead header: the heading, the narrow tab row, and the lead's actions. A phone
/// shows Back and ··· instead of the actions; ··· opens the thread menu.
#[component]
fn LeadHeader(host: String, pane: String, tabs: bool, aside: Option<Aside>) -> Element {
    let navigator = use_navigator();
    let screen = use_screen();
    rsx! {
        header { class: "lead-header",
            BackLink { to: Route::home(), label: "Back to Home" }
            div { class: "lead-heading",
                h1 { "{pane}" }
                p { class: "lead-meta", span { "{host}" } }
            }
            if tabs {
                div { class: "lead-tabs",
                    TabList { aria_label: "Lead view",
                        for (index, tab) in LeadTab::ALL.into_iter().enumerate() {
                            TabTrigger { key: "{tab}", value: tab.value(), index, "{tab.label()}" }
                        }
                    }
                }
            }
            div { class: "autonomy-switch",
                Switch { id: "agent-autonomy", checked: Some(false), disabled: true }
                label { r#for: "agent-autonomy", "Autonomous" }
            }
            div { class: "lead-actions",
                if let Some(aside) = aside.clone() {
                    Button { class: "icon-button", variant: ButtonVariant::Ghost, r#type: "button",
                        aria_label: "Show conversation", title: "Show conversation",
                        onclick: move |_| {
                            show_conversation(screen, navigator, &aside.target, aside.linked.as_deref(), false);
                        },
                        X { size: 16, "aria-hidden": "true" }
                    }
                }
                Button { class: "icon-button", variant: ButtonVariant::Outline, r#type: "button", disabled: true,
                    aria_label: "Interrupt", title: "Interrupt",
                    Square { size: 16, "aria-hidden": "true" }
                }
                Button { class: "herdr-control", variant: ButtonVariant::Outline, r#type: "button", disabled: true,
                    "Herdr · {host} ↗"
                }
                Button { class: "icon-button", variant: ButtonVariant::Outline, r#type: "button", disabled: true,
                    aria_label: "Close session", title: "Close session",
                    X { size: 16, "aria-hidden": "true" }
                }
            }
            ThreadMenuButton {}
        }
        ThreadMenu { title: pane, host, conversation: aside }
    }
}

/// The lead's conversation and its pinned composer.
#[component]
fn Chat() -> Element {
    rsx! {
        div { class: "lead-chat",
            ScrollArea { class: "conversation-scroll", direction: ScrollDirection::Vertical,
                aria_label: "Conversation",
                div { class: "conversation-turns" }
            }
            footer { class: "conversation-footer", "data-frame-footer": "true",
                Composer { label: "Message this agent", placeholder: None }
            }
        }
    }
}

/// Chat, or the pending item that takes its place: the core's form, prompt or plan
/// link, with its pinned answer bar or reply dock.
#[component]
fn ChatSlot(pending: bool, question: Option<String>) -> Element {
    rsx! {
        if pending {
            div { class: "lead-chat", "data-question": question, inbox::Detail {} }
        } else {
            Chat {}
        }
    }
}

/// A lead's thread. A wide window shows Chat in the centre and Now with the other
/// tabs in a 400 px column; a narrower one puts all six tabs in the header. A pending
/// question, plan review or prompt takes Chat's place, inside the same six tabs.
#[component]
pub fn LeadView(host: String, pane: String, tab: LeadTab, question: Option<String>) -> Element {
    let width = use_context::<ConsoleWidth>().0;
    let wide = width() >= WIDE;
    let navigator = use_navigator();
    let screen = use_screen();
    inbox::use_settled_link(host.clone(), question.clone());
    let detail = screen.inbox.detail.read();
    let view = Option::as_ref(&*detail);
    // A question link without a pane names its lead once the form is known.
    let pane = if pane.is_empty() {
        view.and_then(|view| view.question.as_ref()?.form.as_ref())
            .map(|form| form.pane.clone())
            .unwrap_or_default()
    } else {
        pane
    };
    let target = AgentKey {
        host: host.clone(),
        pane: pane.clone(),
    };
    let pending = inbox::takes_chat(view, &target, question.is_some());
    drop(detail);
    let aside = (pending && !pane.is_empty()).then(|| Aside {
        target,
        linked: question.clone(),
    });
    let detail = if tab == LeadTab::Chat {
        LeadTab::Todos
    } else {
        tab
    };
    let details = &LeadTab::ALL[1..];
    rsx! {
        section { class: "lead-panel", aria_label: "Lead conversation",
            LeadHeader { host: host.clone(), pane: pane.clone(), tabs: !wide, aside }
            div { class: "lead-notices" }
            if wide {
                ChatSlot { pending, question: question.clone() }
                aside { class: "console-todos",
                    section { class: "now-panel", aria_label: "Now",
                        h2 { class: "detail-heading", "Now" }
                    }
                    Tabs { class: "lead-detail", horizontal: true, value: Some(detail.value().to_owned()),
                        on_value_change: move |value: String| {
                            if let Ok(next) = value.parse::<LeadTab>() {
                                navigator.replace(Route::lead(host.clone(), pane.clone(), next));
                            }
                        },
                        header { class: "console-column-header detail-header",
                            div { class: "lead-tabs detail-tabs",
                                TabList { aria_label: "Lead detail",
                                    for (index, tab) in details.iter().enumerate() {
                                        TabTrigger { key: "{tab}", value: tab.value(), index, "{tab.label()}" }
                                    }
                                }
                            }
                        }
                        for (index, tab) in details.iter().enumerate() {
                            TabContent { key: "{tab}", class: "detail-content", value: tab.value(), index }
                        }
                    }
                }
            } else {
                TabContent { class: "chat-tab", value: "chat", index: 0usize,
                    ChatSlot { pending, question }
                }
                TabContent { class: "todos-tab", value: "todos", index: 1usize,
                    div { class: "todo-tab-body" }
                    div { class: "conversation-footer", "data-frame-footer": "true",
                        Composer { label: "Message this agent", placeholder: None }
                    }
                }
                TabContent { class: "team-tab", value: "team", index: 2usize }
                TabContent { class: "prs-tab", value: "prs", index: 3usize }
                TabContent { class: "files-tab", value: "files", index: 4usize }
                TabContent { class: "decisions-tab", value: "decisions", index: 5usize }
            }
        }
    }
}

/// A plan review, right of the list. It has its own header and no lead menu.
#[component]
pub fn ReviewView(host: String, id: String, pane: String, recorded: bool) -> Element {
    let back = if pane.is_empty() {
        Route::home()
    } else {
        Route::lead(host.clone(), pane, LeadTab::Chat)
    };
    let navigator = use_navigator();
    rsx! {
        section { class: "lead-panel", "data-review-open": "true", aria_label: "Plan review",
        div { class: "pending-review", "data-review": id, "data-recorded": recorded,
            Tabs { class: "review-editor", horizontal: true, value: Some("plan".to_owned()),
                header { class: "review-header",
                    BackLink { to: back.clone(), label: "Close plan review" }
                    div { class: "review-heading",
                        h1 { "Plan review" }
                        p { span { "{host}" } }
                    }
                    TabList { aria_label: "Review view",
                        TabTrigger { value: "plan", index: 0usize, "Plan" }
                    }
                    Button { class: "icon-button frame-review-close", variant: ButtonVariant::Outline, r#type: "button",
                        aria_label: "Close plan review", title: "Close plan review",
                        onclick: move |_| { navigator.push(back.clone()); },
                        X { size: 16, "aria-hidden": "true" }
                    }
                }
                div { class: "review-body",
                    TabContent { class: "review-document console-scroll", value: "plan", index: 0usize }
                }
            }
        }
        }
    }
}

/// The Metrics screen. Its report comes with the metrics unit.
#[component]
pub fn MetricsView() -> Element {
    rsx! {
        section { class: "metrics-page", aria_label: "Metrics",
            header { class: "lead-header metrics-header",
                BackLink { to: Route::home(), label: "Back to Home" }
                h1 { "Metrics" }
            }
        }
    }
}

/// An address that no route has.
#[component]
pub fn MissingView(path: String) -> Element {
    rsx! {
        div { class: "console-empty",
            h1 { "Page not found" }
            p { "Dogsled has no page at /{path}." }
            Link { to: Route::home(), "Back to Home" }
        }
    }
}
