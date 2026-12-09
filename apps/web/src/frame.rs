//! The frame of the web shell: the bar, the list, the main region and the lead's
//! panels. `assets/frame.css` adds the phone layout and the sheets.
//!
//! The bar, the list and Home draw the core's `HomeView` (`crate::home`). A lead's
//! pending question, plan review or terminal prompt takes Chat's place
//! (`crate::inbox`). The visible detail tab draws its projection from `crate::team`.
use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use dioxus_icons::lucide::{ChevronLeft, Plus, Square, X};
use dioxus_primitives::scroll_area::ScrollDirection;

use dogsled_core::app::{
    AgentKey, Event,
    home::{Event as HomeEvent, HomeList, ListState, NeedsBadge, NoticeKind},
    thread::{Action, Header},
};

use crate::components::button::{Button, ButtonVariant};
use crate::components::scroll_area::ScrollArea;
use crate::components::sidebar::{Sidebar, SidebarCollapsible, SidebarProvider};
use crate::components::tabs::{TabContent, TabList, TabTrigger, Tabs};
use crate::home::{
    Decisions, FleetTally, HomeDecisions, LiveNotice, Version, hosts::HostMeters, leads::Leads,
    needs::NeedsYou, use_screen,
};
use crate::inbox::{self, Aside, show_conversation};
use crate::lead::switches::Autonomy;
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

/// From this width the lead shows Chat in the centre and its other tabs on the right.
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
    inbox::use_detail(route.clone(), width() < WIDE);
    crate::thread::use_closed_route();
    crate::thread::use_visibility(route.clone(), width() >= WIDE);
    crate::team::use_visibility(route.clone(), width() >= WIDE);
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
    crate::lead::use_visibility(route.clone(), phone, overlays);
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
                        onclick: move |_| {
                            if new { document::eval("document.getElementById('launch-message')?.focus()"); }
                            else { navigator.push(Route::New {}); }
                        },
                        Plus { size: 16, "aria-hidden": "true" }
                        "New"
                    }
                    Button { class: "console-metrics", variant: ButtonVariant::Secondary, r#type: "button", aria_pressed: metrics,
                        onclick: move |_| { navigator.push(Route::Metrics {}); },
                        "Metrics"
                    }
                    if !phone { Autonomy { id: "fleet-autonomy" } }
                }
                FleetTally {}
                LiveNotice {}
                HostMeters {}
                BarControls {}
            }
            Sidebar { class: "console-agents", collapsible: SidebarCollapsible::None, aria_label: "Repositories and agents",
                ScrollArea { class: "console-scroll", direction: ScrollDirection::Vertical,
                    HomeListView { phone }
                    ForgetDevice {}
                }
            }
            main { class: "console-main", Outlet::<Route> {} }
            HostsSheet {}
            dioxus_primitives::toast::ToastProvider { class: "launch-toasts", crate::lead::opening::ReadyToasts {} }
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
    let show_cards = phone && matches!(route, Route::Home { .. } | Route::New {});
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
        if show_cards {
            div { class: "frame-decisions",
                Decisions { cards: list.decisions, unavailable: list.decisions_unavailable }
            }
        }
    }
}

/// The local pairing action. Only the shell accesses the stored token.
#[derive(Clone, Copy)]
pub struct LocalDevice {
    pub stored: Signal<bool>,
    pub forget: Callback<()>,
}

#[component]
pub fn ForgetDevice() -> Element {
    let Some(device) = try_use_context::<LocalDevice>() else {
        return rsx! {};
    };
    rsx! {
        if (device.stored)() {
            div { class: "grid gap-2",
                p { class: "text-text-muted", "Forgetting removes the pairing from this browser. It does not revoke the device on the host." }
                Button { variant: ButtonVariant::Secondary, r#type: "button", onclick: move |_| device.forget.call(()), "Forget this device" }
            }
        }
    }
}

/// The phone's way back to Home. The wide frame keeps the list beside every screen.
#[component]
pub(crate) fn BackLink(to: Route, label: &'static str) -> Element {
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
                    crate::lead::composer::Launch { focus, phone }
                }
                if !phone {
                    crate::lead::composer::CatchUp {}
                    HomeDecisions {}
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
    let target = AgentKey {
        host: host.clone(),
        pane: pane.clone(),
    };
    let phone = use_context::<ConsoleWidth>().0() < PHONE;
    let owner = screen
        .team
        .owner
        .read()
        .as_ref()
        .filter(|o| !o.is_root && screen.inbox.selection.read().as_ref() == Some(&target))
        .cloned();
    let back = owner
        .as_ref()
        .and_then(|o| o.address.as_ref())
        .map(|key| Route::Lead {
            host: key.host.clone(),
            pane: key.pane.clone(),
        });
    let generation = screen.thread.generation(&target);
    let header = generation.and_then(|_| (screen.thread.header)());
    let allows = |action| header.as_ref().is_some_and(|h| h.allowed.contains(&action));
    let title = header
        .as_ref()
        .and_then(|h| h.title.as_deref())
        .unwrap_or("—");
    let machine = header
        .as_ref()
        .and_then(|h| h.machine.as_deref())
        .unwrap_or(&host);
    rsx! {
        header { class: "lead-header",
            if let Some(to) = back.clone() { BackLink { to, label: "Back to lead" } }
            else { BackLink { to: Route::home(), label: "Back to Home" } }
            div { class: "lead-heading",
                h1 { title: "{title}", "{title}" }
                p { class: "lead-meta",
                    if !phone && let Some(state) = header.as_ref().and_then(|h| h.state.as_ref()) {
                        span { "{state}" }
                    }
                    if let Some(o) = &owner {
                        span { "Worker of "
                            if let Some(to) = back { Link { to, "{o.title.as_deref().unwrap_or(&o.lead_id)}" } }
                            else { "{o.title.as_deref().unwrap_or(&o.lead_id)}" }
                        }
                    } else if let Some(role) = header.as_ref().and_then(|h| h.role.as_ref()) { span { "{role}" } }
                    if let Some(h) = &header {
                        if let Some(harness) = &h.harness { span { "{harness}" } }
                        if let Some(branch) = &h.branch { code { "{branch}" } }
                        if !matches!(h.harness.as_deref(), Some("claude" | "codex")) && let Some(model) = &h.model { span { "{model}" } }
                    }
                }
                if header.as_ref().is_some_and(|h| matches!(h.harness.as_deref(), Some("claude" | "codex"))) {
                    crate::lead::picker::RecordedModel { target: target.clone() }
                }
            }
            if tabs {
                div { class: "lead-tabs",
                    TabList { aria_label: "Lead view",
                        for (index, tab) in LeadTab::ALL.into_iter().enumerate() {
                            TabTrigger { key: "{tab}", value: tab.value(), index, "{tab_name(tab, header.as_ref())}" }
                        }
                    }
                }
            }
            if !phone { Autonomy { id: "agent-autonomy", target: target.clone() } }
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
                Button { class: "icon-button", variant: ButtonVariant::Outline, r#type: "button", disabled: !allows(Action::Interrupt), onclick: move |_| if let Some(g) = generation { crate::thread::action(screen, g, Action::Interrupt) },
                    aria_label: "Interrupt", title: "Interrupt",
                    Square { size: 16, "aria-hidden": "true" }
                }
                Button { class: "herdr-control", variant: ButtonVariant::Outline, r#type: "button", disabled: !allows(Action::Focus), onclick: move |_| if let Some(g) = generation { crate::thread::action(screen, g, Action::Focus) },
                    "Herdr · {machine} ↗"
                }
                Button { class: "icon-button", variant: ButtonVariant::Outline, r#type: "button", disabled: !allows(Action::Close), onclick: move |_| if let Some(g) = generation { crate::thread::action(screen, g, Action::Close) },
                    aria_label: "Close session", title: "Close session",
                    X { size: 16, "aria-hidden": "true" }
                }
            }
            ThreadMenuButton {}
        }
        ThreadMenu { target, title: title.to_owned(), host: machine.to_owned(), header: header.clone(), generation, conversation: aside }
    }
}

fn tab_name(tab: LeadTab, h: Option<&Header>) -> String {
    let count = h.and_then(|h| match tab {
        LeadTab::Chat => None,
        LeadTab::Todos => h.completed.zip(h.todos).map(|(d, n)| format!("{d}/{n}")),
        LeadTab::Team => h.team.map(|n| n.to_string()),
        LeadTab::Prs => h.pulls.map(|n| n.to_string()),
        LeadTab::Files => h.files.map(|n| n.to_string()),
        LeadTab::Decisions => h.decisions.map(|n| n.to_string()),
    });
    count.map_or_else(|| tab.label().into(), |n| format!("{} {n}", tab.label()))
}

/// Chat, or its pending form or prompt with its pinned answer bar or reply dock.
#[component]
fn ChatSlot(target: AgentKey, pending: bool, question: Option<String>) -> Element {
    rsx! {
        if pending {
            div { class: "lead-chat", "data-question": question, inbox::Detail { target, linked: question.clone() } }
        } else {
            crate::thread::timeline::Chat { key: "{target.host}:{target.pane}", target }
        }
    }
}

/// A lead's thread. A wide window shows Chat in the centre and Now with the other
/// tabs in a 400 px column; a narrower one puts all six tabs in the header. A pending
/// question or prompt takes Chat's place. A review replaces the entire thread.
#[component]
pub fn LeadView(
    host: String,
    pane: String,
    #[props(default)] tab: LeadTab,
    question: Option<String>,
) -> Element {
    let width = use_context::<ConsoleWidth>().0;
    let wide = width() >= WIDE;
    let navigator = use_navigator();
    let screen = use_screen();
    let detail = screen.inbox.detail.read();
    let view = Option::as_ref(&*detail);
    // A question link without a pane names its lead once the form is known.
    let pane = if pane.is_empty() {
        inbox::question_pane(view, &host, question.as_deref()).unwrap_or_default()
    } else {
        pane
    };
    let target = AgentKey {
        host: host.clone(),
        pane: pane.clone(),
    };
    if question.is_none()
        && let Some(id) = screen
            .review
            .detail
            .read()
            .as_ref()
            .filter(|r| !r.recorded && r.control.key.host == host && r.pane.as_ref() == Some(&pane))
            .map(|r| r.control.key.id.clone())
    {
        return rsx! { crate::review::ReviewScreen { host, pane, id, recorded: false } };
    }
    let pending = inbox::takes_chat(view, &target, question.is_some());
    let can_set_aside = view
        .and_then(|v| inbox::shown(v, &target, question.as_deref()))
        .is_some();
    drop(detail);
    let aside = (pending && can_set_aside && !pane.is_empty()).then(|| Aside {
        target: target.clone(),
        linked: question.clone(),
    });
    let detail = crate::team::detail_tab(tab, wide);
    let status_only = screen
        .team
        .status_only
        .read()
        .clone()
        .filter(|_| screen.inbox.selection.read().as_ref() == Some(&target));
    let details = &LeadTab::ALL[1..];
    let header = screen
        .thread
        .generation(&target)
        .and_then(|_| (screen.thread.header)());
    rsx! {
        section { class: "lead-panel", aria_label: "Lead conversation",
            LeadHeader { host: host.clone(), pane: pane.clone(), tabs: !wide, aside }
            div { class: "lead-notices", crate::review::ListFailure { host: host.clone() }
                if let Some(error) = header.as_ref().and_then(|h| h.feedback.clone()) { crate::thread::Failure { error } }
            }
            if wide {
                if let Some(text) = &status_only { div { class: "lead-chat", crate::home::Status { "{text}" } } }
                else { ChatSlot { target: target.clone(), pending, question: question.clone() } }
                aside { class: "console-todos",
                    section { class: "now-panel", aria_label: "Now",
                        h2 { class: "detail-heading", "Now" }
                        crate::thread::activity::Activity { target: target.clone() }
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
                                        TabTrigger { key: "{tab}", value: tab.value(), index, "{tab_name(*tab, header.as_ref())}" }
                                    }
                                }
                            }
                        }
                        for (index, tab) in details.iter().enumerate() {
                            TabContent { key: "{tab}", class: "detail-content", value: tab.value(), index,
                                if detail == *tab { crate::team::PanelBody { tab: *tab, target: target.clone() } }
                            }
                        }
                    }
                }
            } else {
                TabContent { class: "chat-tab", value: "chat", index: 0usize,
                    if tab == LeadTab::Chat {
                        if let Some(text) = &status_only { crate::home::Status { "{text}" } }
                        else { ChatSlot { target: target.clone(), pending, question } }
                    }
                }
                TabContent { class: "todos-tab", value: "todos", index: 1usize,
                    if tab == LeadTab::Todos {
                        div { class: "todo-tab-body", crate::team::PanelBody { tab, target: target.clone() } }
                        if status_only.is_none() { crate::thread::composer::Dock { target: target.clone(), now: false } }
                    }
                }
                for (index, panel) in LeadTab::ALL.into_iter().enumerate().skip(2) {
                    TabContent { key: "{panel}", class: "{panel}-tab", value: panel.value(), index,
                        if tab == panel { crate::team::PanelBody { tab: panel, target: target.clone() } }
                    }
                }
            }
        }
    }
}

/// The Metrics screen uses only the core's report for the visible query.
#[component]
pub fn MetricsView() -> Element {
    rsx! { crate::lead::metrics::Metrics {} }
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
