//! The Trailhead rail, list column, main pane and phone navigation.
//!
//! The navigation and list draw the core's `HomeView` (`crate::home`). A lead's open
//! ask takes the thread's place (`crate::ask`), and its terminal prompt takes Chat's place
//! (`crate::inbox`). The visible detail tab draws its projection from `crate::team`.
use std::{cell::RefCell, collections::HashSet, rc::Rc};

use dioxus::prelude::*;
use dioxus_icons::lucide::{
    ChartNoAxesColumnIncreasing, ChevronLeft, Inbox as InboxIcon, Plus, Server, Square, UsersRound,
    X,
};
use dioxus_primitives::scroll_area::ScrollDirection;

use dogsled_core::app::{
    AgentKey, Event,
    home::{Event as HomeEvent, HomeList, ListState, NeedsBadge, NoticeKind},
    thread::{Action, Header},
};

use crate::components::button::{Button, ButtonVariant};
use crate::components::scroll_area::ScrollArea;
use crate::components::sidebar::{Sidebar, SidebarCollapsible, SidebarProvider};
use crate::components::skeleton::Skeleton;
use crate::components::tabs::{TabContent, TabList, TabTrigger, Tabs};
use crate::components::toast::ToastProvider;
use crate::components::toggle_group::{ToggleGroup, ToggleItem};
use crate::home::{
    Alert, FleetCard, LiveNotice, Status,
    hosts::{HostMeters, SheetHosts},
    leads::{Leads, row_has_unread},
    leftovers::Leftovers,
    needs::{NeedsYou, badge_label},
    use_screen,
};
use crate::inbox::{self, show_conversation};
use crate::lead::switches::Autonomy;
use crate::menus::{
    SettingsMenu, ThreadMenu, ThreadMenuButton, use_overlays_provider, use_viewport_measurement,
};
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
const WIDE: u32 = 1280;
/// Below this width the desktop list column takes its compact width.
const COMPACT: u32 = 1100;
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
        Route::Home { .. } => ("home", LeadTab::Chat, None),
        Route::New {} => ("new", LeadTab::Chat, None),
        Route::Leads {} => ("leads", LeadTab::Chat, None),
        Route::Fleet {} => ("fleet", LeadTab::Chat, None),
        Route::Start { .. } => ("start", LeadTab::Chat, None),
        Route::Lead { host, pane } => ("lead", LeadTab::Chat, Some((host.clone(), pane.clone()))),
        Route::LeadPanel { host, pane, tab } => ("lead", *tab, Some((host.clone(), pane.clone()))),
        Route::Ask { .. } => ("ask", LeadTab::Chat, None),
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
    let phone = width() < PHONE;
    let wide = width() >= WIDE;
    // Size and observation use the same cuts as the rendered panels.
    inbox::use_detail(route.clone(), !wide);
    crate::thread::use_closed_route();
    crate::thread::use_visibility(route.clone(), wide);
    crate::team::use_visibility(route.clone(), wide);
    // An overlay belongs to the screen that opened it.
    use_effect(use_reactive!(|route| {
        let _ = &route;
        overlays.dismiss();
    }));
    use_effect(use_reactive!(|route, phone| {
        let _ = (&route, phone);
        if open_host.peek().is_some() {
            open_host.set(None);
        }
    }));
    use_effect(use_reactive!(|phone| {
        if !phone {
            overlays.close_any();
        }
    }));
    let (view, tab, lead) = shown(&route);
    let destination = Destination::of(&route);
    let list_root = matches!(route, Route::Home { .. } | Route::Leads {});
    let tabs_visible = phone && (list_root || matches!(route, Route::Fleet {}));
    let list_visible = !phone || list_root;
    crate::lead::use_visibility(route.clone(), phone, overlays);
    use_effect(use_reactive!(|list_visible| {
        let detail_host = open_host();
        screen.send(Event::Home(HomeEvent::Observe {
            list_visible,
            detail_host,
        }));
    }));
    use_viewport_measurement();
    rsx! {
        SidebarProvider { class: "console-provider", "data-phone": phone,
        Tabs { class: "console-shell", "data-view": view, "data-panel": tab.value(), horizontal: true,
            "data-wide": wide, "data-compact": width() < COMPACT,
            "data-list-root": list_root, "data-phone-tabs": tabs_visible,
            value: Some(tab.value().to_owned()),
            on_value_change: move |value: String| {
                if let (Some((host, pane)), Ok(next)) = (lead.clone(), value.parse::<LeadTab>()) {
                    navigator.replace(Route::lead(host, pane, next));
                }
            },
            if !phone {
                Sidebar { class: "frame-rail", collapsible: SidebarCollapsible::None,
                    Link { class: "frame-brand", to: Route::home(), aria_label: "Homepage", "Dogsled" }
                    Navigation { destination, phone }
                    SettingsMenu {}
                }
            }
            ListColumn { route, leads: destination == Destination::Leads, visible: list_visible }
            main { class: "console-main", Outlet::<Route> {} }
            if tabs_visible { Navigation { destination, phone } }
            ToastProvider { class: "launch-toasts", crate::lead::opening::ReadyToasts {} }
        }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Inbox,
    Leads,
    Metrics,
    Fleet,
}

impl Destination {
    fn of(route: &Route) -> Self {
        match route {
            Route::Leads {}
            | Route::Lead { .. }
            | Route::LeadPanel { .. }
            | Route::Start { .. } => Self::Leads,
            Route::Metrics {} => Self::Metrics,
            Route::Fleet {} => Self::Fleet,
            _ => Self::Inbox,
        }
    }

    fn route(self) -> Route {
        match self {
            Self::Inbox => Route::home(),
            Self::Leads => Route::Leads {},
            Self::Metrics => Route::Metrics {},
            Self::Fleet => Route::Fleet {},
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Inbox => "Inbox",
            Self::Leads => "Leads",
            Self::Metrics => "Metrics",
            Self::Fleet => "Fleet",
        }
    }
}

#[component]
fn Navigation(destination: Destination, phone: bool) -> Element {
    use Destination::{Fleet, Inbox, Leads, Metrics};
    let screen = use_screen();
    let list = screen.regions.list.read();
    let bar = screen.regions.bar.read();
    let badge = list.as_ref().map_or_else(
        || {
            bar.as_ref()
                .and_then(|bar| bar.need_count)
                .map_or(NeedsBadge::Hidden, NeedsBadge::Exact)
        },
        |list| list.needs_badge,
    );
    let leftovers = bar
        .as_ref()
        .and_then(|bar| bar.leftovers.as_ref())
        .is_some_and(|leftovers| !leftovers.rows.is_empty());
    rsx! {
        nav { class: if phone { "frame-tabs" } else { "frame-destinations" }, aria_label: "Main navigation",
            for item in [Inbox, Leads, Metrics, Fleet] {
                if !phone || item != Metrics {
                    Link { key: "{item.label()}", class: "frame-destination", to: item.route(),
                        aria_current: (destination == item).then_some("true"),
                        span { class: "frame-destination-icon",
                            match item {
                                Inbox => rsx! { InboxIcon { size: 20, "aria-hidden": "true" } },
                                Leads => rsx! { UsersRound { size: 20, "aria-hidden": "true" } },
                                Fleet => rsx! { Server { size: 20, "aria-hidden": "true" } },
                                Metrics => rsx! { ChartNoAxesColumnIncreasing { size: 20, "aria-hidden": "true" } },
                            }
                            if item == Inbox && let Some(label) = badge_label(badge) {
                                span { class: "frame-nav-count", title: "Needs you: {label}",
                                    aria_label: "Needs you: {label}",
                                    match badge {
                                        NeedsBadge::Partial(Some(count)) => rsx! { "{count}+" },
                                        NeedsBadge::Partial(None) => rsx! { "—" },
                                        _ => rsx! { "{label}" },
                                    }
                                }
                            }
                            if item == Fleet && leftovers {
                                span { class: "frame-fleet-mark", role: "img", aria_label: "Leftover branches", title: "Leftover branches" }
                            }
                        }
                        "{item.label()}"
                    }
                }
            }
            if phone { NewLeadLink { round: true } }
        }
    }
}

#[component]
fn NewLeadLink(round: bool) -> Element {
    rsx! {
        Link { class: "frame-new", "data-round": round, to: Route::New {}, aria_label: "New lead",
            Plus { size: 18, "aria-hidden": "true" }
            if !round { "New lead" }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum InboxFilter {
    #[default]
    NeedsYou,
    Unread,
    AllLeads,
}

impl InboxFilter {
    const ALL: [Self; 3] = [Self::NeedsYou, Self::Unread, Self::AllLeads];
}

/// Keep the filter and last projection when a phone detail hides the list.
#[component]
fn ListColumn(route: Route, leads: bool, visible: bool) -> Element {
    let screen = use_screen();
    let navigator = use_navigator();
    let mut filter = use_signal(InboxFilter::default);
    let kept = use_hook(|| Rc::new(RefCell::new(None::<HomeList>)));
    let list = match (screen.regions.list)() {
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
    let title = if leads { "Leads" } else { "Inbox" };
    let choice = filter();
    let (state, badge, count) = list
        .as_ref()
        .map_or((ListState::Loading, NeedsBadge::Hidden, None), |list| {
            (list.state, list.needs_badge, list.lead_count)
        });
    let (notices, cards, mut repos) = list.map_or_else(Default::default, |list| {
        (list.notices, list.needs, list.repos)
    });
    let unread = repos
        .iter()
        .flat_map(|repo| &repo.rows)
        .filter(|row| row_has_unread(row))
        .count();
    let needs_label = badge_label(badge).map_or_else(
        || "Needs you".to_owned(),
        |label| format!("Needs you {label}"),
    );
    let unread_label = count.map_or_else(|| "—".to_owned(), |_| unread.to_string());
    let all_label = count.map_or_else(|| "—".to_owned(), |n| n.to_string());
    let unread_only = !leads && choice == InboxFilter::Unread;
    if unread_only {
        repos.retain_mut(|repo| {
            repo.starts.clear();
            repo.rows.retain(row_has_unread);
            !repo.rows.is_empty()
        });
    }
    rsx! {
        if visible {
            aside { class: "console-agents", aria_label: title,
                header { class: "frame-list-header",
                    h1 { class: "frame-title", "{title}" }
                    NewLeadLink { round: leads }
                }
                if !leads {
                    ToggleGroup { "data-part": "inbox-filters", aria_label: "Inbox filter", horizontal: true, roving_loop: true,
                        pressed: Some(HashSet::from([choice as usize])),
                        on_pressed_change: move |pressed: HashSet<usize>| {
                            if let Some(next) = InboxFilter::ALL.iter().copied().find(|f| pressed.contains(&(*f as usize))) {
                                filter.set(next);
                            }
                        },
                        ToggleItem { index: 0usize, "{needs_label}" }
                        ToggleItem { index: 1usize, "Unread {unread_label}" }
                        ToggleItem { index: 2usize, "All leads {all_label}" }
                    }
                }
                ScrollArea { class: "console-scroll", direction: ScrollDirection::Vertical,
                    LiveNotice {}
                    if let Some(message) = link_error { Alert { "{message}" } }
                    for notice in notices {
                        if !leads || !matches!(notice.kind, NoticeKind::Inbox | NoticeKind::InboxHosts) {
                            Alert { key: "{notice.text}", "{notice.text}" }
                        }
                    }
                    if !leads && choice == InboxFilter::NeedsYou {
                        if state == ListState::Loading && cards.is_empty() {
                            Skeleton { role: "status", aria_label: "Loading Inbox" }
                        } else if badge == NeedsBadge::Hidden && state != ListState::Unavailable {
                            Status { "No items to show" }
                        } else {
                            NeedsYou { badge, notices: Vec::new(), cards, current: Some(route), on_open, show_heading: false }
                        }
                    } else {
                        Leads { count, state, notices: Vec::new(), repos, current: Some(route), on_open, unread_only, show_heading: false }
                    }
                }
                FleetCard {}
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
            section { class: "frame-device",
                h2 { "This device" }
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

/// The composer of a new conversation. `/new` focuses it on either layout.
#[component]
pub fn HomeView(#[props(default)] focus: bool) -> Element {
    let phone = use_context::<ConsoleWidth>().0() < PHONE;
    rsx! {
        section { class: "new-lead", aria_label: "New conversation",
            div { class: "new-lead-center",
                if phone { BackLink { to: Route::home(), label: "Back to Inbox" } }
                h1 { class: "new-lead-title", "New conversation" }
                p { class: "new-lead-lede", "Describe the task. Choose a host or let Dogsled pick one." }
                div { class: "new-lead-composer", "data-frame-footer": "true",
                    crate::lead::composer::Launch { focus, phone }
                }
                if !phone {
                    crate::lead::composer::CatchUp {}
                }
            }
        }
    }
}

/// The lead header: the heading, the narrow tab row, and the lead's actions. A phone
/// shows Back and ··· instead of the actions; ··· opens the thread menu.
#[component]
fn LeadHeader(host: String, pane: String, tabs: bool, aside: Option<AgentKey>) -> Element {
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
            else { BackLink { to: Route::Leads {}, label: "Back to Leads" } }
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
                            show_conversation(screen, navigator, &aside, false);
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

/// Chat, or its pending prompt with its reply dock.
#[component]
fn ChatSlot(target: AgentKey, pending: bool) -> Element {
    rsx! {
        if pending {
            div { class: "lead-chat", inbox::Detail { target } }
        } else {
            crate::thread::timeline::Chat { key: "{target.host}:{target.pane}", target }
        }
    }
}

/// A lead's thread. A wide window shows Chat in the centre and Now with the other
/// tabs in a 348 px column; a narrower one puts all six tabs in the header. A pending
/// prompt takes Chat's place. An open ask replaces the entire thread.
#[component]
pub fn LeadView(host: String, pane: String, #[props(default)] tab: LeadTab) -> Element {
    let width = use_context::<ConsoleWidth>().0;
    let wide = width() >= WIDE;
    let navigator = use_navigator();
    let screen = use_screen();
    let target = AgentKey {
        host: host.clone(),
        pane: pane.clone(),
    };
    if let Some(id) = crate::ask::replacing_thread(screen, &target) {
        return rsx! { crate::ask::AskScreen { host, pane, id } };
    }
    let detail = screen.inbox.detail.read();
    let view = Option::as_ref(&*detail);
    let pending = inbox::takes_chat(view, &target);
    let can_set_aside = view.and_then(|v| inbox::shown(v, &target)).is_some();
    drop(detail);
    let aside = (pending && can_set_aside && !pane.is_empty()).then(|| target.clone());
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
            div { class: "lead-notices",
                if let Some(error) = header.as_ref().and_then(|h| h.feedback.clone()) { crate::thread::Failure { error } }
            }
            if wide {
                if let Some(text) = &status_only { div { class: "lead-chat", crate::home::Status { "{text}" } } }
                else { ChatSlot { target: target.clone(), pending } }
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
                        else { ChatSlot { target: target.clone(), pending } }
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
    rsx! {
        div { class: "frame-metrics",
            BackLink { to: Route::home(), label: "Back to Inbox" }
            crate::lead::metrics::Metrics {}
        }
    }
}

#[component]
pub fn FleetView() -> Element {
    let phone = use_context::<ConsoleWidth>().0() < PHONE;
    rsx! {
        section { class: "frame-fleet", aria_label: "Fleet",
            header { class: "frame-fleet-header",
                h1 { class: "frame-title", "Fleet" }
                if phone { SettingsMenu { phone: true } }
            }
            div { class: "frame-fleet-scroll",
                if phone { LiveNotice {} }
                div { class: "frame-fleet-controls",
                    Autonomy { id: "fleet-autonomy" }
                    Leftovers {}
                }
                if phone {
                    section { class: "frame-fleet-hosts", aria_label: "Host load", SheetHosts {} }
                } else { HostMeters {} }
                ForgetDevice {}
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
