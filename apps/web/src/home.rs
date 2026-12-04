//! Home: what needs the owner, what each lead said last, and how much room each host has.
//!
//! It moves the old console's list, tally and meters (`web/src/app.rs`, `board.rs`,
//! `host_meter.rs`, `lead_work.rs`) onto the core's `HomeView`, with their class names,
//! words and glyphs. The core decides every count, label and state; these components
//! only draw them. Unknown is `—`, never 0.
use dioxus::prelude::*;
use dioxus_icons::lucide::Check;

use dogsled_core::{
    app::{
        Event,
        home::{
            Bar, DecisionCard, Ending, HomeList, HomeView, HostDetails, HostMeter, LiveStatus, Pip,
            Reply, Unread,
        },
    },
    live::{LiveConnection, LiveView},
    region::{RequestError, ViewError},
};

use crate::components::badge::{Badge, BadgeVariant};
use crate::components::button::{Button, ButtonVariant};
use crate::components::item::{Item, ItemContent, ItemTitle, ItemVariant};
use crate::components::switch::Switch;

pub mod hosts;
pub mod leads;
pub mod needs;

/// The regions of the core's view that the frame draws, each in its own signal. The shell
/// sets a signal only when its region changed, so a new host reading does not draw the
/// list again.
#[derive(Clone, Copy)]
pub struct HomeRegions {
    pub bar: Signal<Option<Bar>>,
    pub hosts: Signal<Vec<HostMeter>>,
    pub list: Signal<Option<HomeList>>,
    pub details: Signal<Option<HostDetails>>,
    pub live: Signal<LiveView>,
}

impl HomeRegions {
    /// Creates the signals. Call it inside a component scope.
    pub fn new() -> Self {
        Self {
            bar: Signal::new(None),
            hosts: Signal::new(Vec::new()),
            list: Signal::new(None),
            details: Signal::new(None),
            live: Signal::new(LiveView::default()),
        }
    }

    /// Copies the sections of one view that changed.
    pub fn update(mut self, home: Option<HomeView>, live: LiveView) {
        let (bar, hosts, list, details) = match home {
            Some(home) => (Some(home.bar), home.hosts, home.list, home.host_details),
            None => (None, Vec::new(), None, None),
        };
        set(&mut self.bar, bar);
        set(&mut self.hosts, hosts);
        set(&mut self.list, list);
        set(&mut self.details, details);
        set(&mut self.live, live);
    }
}

impl Default for HomeRegions {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn set<T: PartialEq + 'static>(signal: &mut Signal<T>, value: T) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

/// What the screens read from the core, and the way back to it. The admitted root
/// provides it; the frame and its routes consume it.
#[derive(Clone, Copy)]
pub struct Screen {
    pub regions: HomeRegions,
    /// The inbox detail, Home's inline key feedback and the core's selection.
    pub inbox: crate::inbox::InboxRegions,
    pub review: crate::ReviewRegions,
    pub thread: crate::ThreadRegions,
    pub team: crate::TeamRegions,
    /// The host whose details are open, by its meter ID: a meter's popover or the Hosts
    /// sheet. The frame reports it to the core with `Observe`.
    pub open_host: Signal<Option<String>>,
    /// Why an old item link did not open, for Needs you.
    pub link_error: Signal<Option<String>>,
    send: Callback<Event>,
}

impl Screen {
    /// Creates the context. Call it inside a component scope.
    pub fn new(
        regions: HomeRegions,
        inbox: crate::inbox::InboxRegions,
        review: crate::ReviewRegions,
        thread: crate::ThreadRegions,
        team: crate::TeamRegions,
        send: Callback<Event>,
    ) -> Self {
        Self {
            regions,
            inbox,
            review,
            thread,
            team,
            open_host: Signal::new(None),
            link_error: Signal::new(None),
            send,
        }
    }

    /// Sends an event to the core. Never call it while a signal borrow is held.
    pub fn send(&self, event: Event) {
        self.send.call(event);
    }
}

/// The screen context of the admitted root.
pub fn use_screen() -> Screen {
    use_context()
}

/// The core's error view of a request error.
pub fn error_view(error: &RequestError) -> &ViewError {
    match error {
        RequestError::SignedOut { view, .. }
        | RequestError::NotFound { view }
        | RequestError::Denied { view, .. }
        | RequestError::BadInput { view, .. }
        | RequestError::RateLimited { view, .. }
        | RequestError::Unavailable { view, .. }
        | RequestError::Offline { view }
        | RequestError::InvalidReply { view } => view,
    }
}

/// A problem the owner must see, announced as an alert (`web/src/notice.rs`).
#[component]
pub fn Alert(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        Item { variant: ItemVariant::Outline, role: "alert", attributes,
            ItemContent { ItemTitle { {children} } }
        }
    }
}

/// A neutral state of the page, announced politely as a status (`web/src/notice.rs`).
#[component]
pub fn Status(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        Item { variant: ItemVariant::Muted, role: "status", attributes,
            ItemContent { ItemTitle { {children} } }
        }
    }
}

/// The fleet tally of the bar. A count that has not arrived is `—`; the waiting count
/// shows only when the core calls it complete.
#[component]
pub fn Tally(bar: Option<Bar>) -> Element {
    let known =
        |count: Option<u32>| count.map_or_else(|| "—".to_owned(), |count| count.to_string());
    let need = bar.as_ref().and_then(|bar| bar.need_count);
    let working = known(bar.as_ref().and_then(|bar| bar.working));
    let idle = known(bar.as_ref().and_then(|bar| bar.idle));
    rsx! {
        p { class: "console-tally", aria_label: "Fleet",
            if let Some(count) = need {
                span { class: "tally-waiting", b { "{count}" } " need you" }
            }
            span { class: "tally-working", b { "{working}" } " working" }
            span { b { "{idle}" } " idle" }
        }
    }
}

/// The bar's tally, from the core's bar.
#[component]
pub fn FleetTally() -> Element {
    let screen = use_screen();
    let bar = screen.regions.bar.read().clone();
    rsx! { Tally { bar } }
}

/// The fleet switch, read-only: its known position, and the hosts whose release has no
/// autonomy (`web/src/decisions.rs`). Switching it comes with the fleet unit.
#[component]
pub fn FleetSwitch(id: &'static str) -> Element {
    let screen = use_screen();
    let fleet = screen
        .regions
        .bar
        .read()
        .as_ref()
        .and_then(|bar| bar.fleet.clone());
    let on = fleet.as_ref().is_some_and(|fleet| fleet.on);
    let hosts = fleet
        .map(|fleet| fleet.unsupported.join(", "))
        .unwrap_or_default();
    rsx! {
        div { class: "autonomy-switch",
            Switch { id, checked: Some(on), disabled: true }
            label { r#for: id, "Autonomous" }
            if !hosts.is_empty() {
                span { class: "autonomy-note", "data-part": "autonomy-unsupported",
                    title: "These hosts run a release without autonomy. Their agents still ask you.",
                    "not on {hosts}"
                }
            }
        }
    }
}

/// The live status of the bar: an ended or parked stream with the core's copy and its
/// recovery, "Live updates paused", or a polite announcement of delayed hosts.
#[component]
pub fn LiveNotice() -> Element {
    let screen = use_screen();
    let connection = screen.regions.live.read().connection.clone();
    let status = screen
        .regions
        .bar
        .read()
        .as_ref()
        .map(|bar| bar.live.clone());
    let announcement = match &status {
        Some(LiveStatus::Delayed(hosts)) => format!("Updates delayed: {}", hosts.join(", ")),
        _ => String::new(),
    };
    let notice = match connection {
        LiveConnection::Ended(error) => Some((true, error_view(&error).clone())),
        LiveConnection::Verifying(view) => Some((false, view)),
        _ => None,
    };
    rsx! {
        if let Some((alert, view)) = notice {
            StreamNotice { alert, view }
        } else if matches!(status, Some(LiveStatus::Paused)) {
            Status { "Live updates paused" }
        }
        span { class: "host-health-announcement", role: "status", "{announcement}" }
    }
}

/// The core's copy of a stopped stream and its actions, such as Retry.
#[component]
fn StreamNotice(alert: bool, view: ViewError) -> Element {
    let screen = use_screen();
    let title = view.description.as_ref().map_or_else(
        || view.title.clone(),
        |description| format!("{} {description}", view.title),
    );
    rsx! {
        div { class: "frame-live-notice", role: if alert { "alert" } else { "status" }, title: "{title}",
            span { class: "frame-live-title", "{view.title}" }
            for action in view.actions {
                Button { key: "{action.label}", variant: ButtonVariant::Outline, r#type: "button",
                    onclick: {
                        let recovery = action.recovery.clone();
                        move |_| screen.send(Event::Recover(recovery.clone()))
                    },
                    "{action.label}"
                }
            }
        }
    }
}

/// The serving release, when known.
#[component]
pub fn Version() -> Element {
    let screen = use_screen();
    let version = screen
        .regions
        .bar
        .read()
        .as_ref()
        .and_then(|bar| bar.version.clone());
    rsx! {
        if let Some(version) = version {
            Badge { class: "console-version", variant: BadgeVariant::Outline, title: "Dogsled {version}", "v{version}" }
        }
    }
}

/// Home's recorded branches and the commands authorized for each displayed card.
#[component]
pub fn Decisions(cards: Vec<DecisionCard>, unavailable: Option<String>) -> Element {
    let home = matches!(
        use_route::<crate::routes::Route>(),
        crate::routes::Route::Home { .. }
    );
    rsx! {
        for card in cards {
            article { key: "{card.repository}", class: "repository-decision", title: "{card.repository}",
                h3 { "Decision · {card.label}" }
                p { "{card.caption}" }
                ul {
                    for branch in card.branches {
                        li { key: "{branch.host}:{branch.name}",
                            code { "{branch.name}" }
                            " · {branch.commits} · {branch.pull_request}"
                        }
                    }
                }
                if home && let Some(actions) = card.actions {
                    crate::team::repository::Actions { repository: card.repository.clone(), actions }
                }
            }
        }
        if home { crate::team::repository::HomeProgress {} }
        if let Some(text) = unavailable {
            Status { "{text}" }
        }
    }
}

/// The decisions of the shown list, where the frame puts them.
#[component]
pub fn HomeDecisions() -> Element {
    let screen = use_screen();
    let (cards, unavailable) = screen
        .regions
        .list
        .read()
        .as_ref()
        .map(|list| (list.decisions.clone(), list.decisions_unavailable.clone()))
        .unwrap_or_default();
    rsx! { Decisions { cards, unavailable } }
}

/// How a turn ended, as `web/src/end_state.rs` draws it: a yellow disc with `?` for ask,
/// a yellow square with `!` for blocked, a green ring for waiting, an indigo check for
/// done.
#[component]
pub fn EndGlyph(kind: Ending) -> Element {
    let (name, label) = match kind {
        Ending::Ask => ("ask", "Asked you a question"),
        Ending::Blocked => ("blocked", "Blocked"),
        Ending::Waiting => ("waiting", "Waiting on its workers"),
        Ending::Done => ("done", "Done"),
    };
    rsx! {
        span { class: "end-state", "data-kind": name, role: "img", aria_label: label, title: label,
            match kind {
                Ending::Ask => rsx! { span { aria_hidden: "true", "?" } },
                Ending::Blocked => rsx! { span { aria_hidden: "true", "!" } },
                Ending::Waiting => rsx! { span { class: "end-state-centre", aria_hidden: "true" } },
                Ending::Done => rsx! { Check { size: 9, "aria-hidden": "true" } },
            }
        }
    }
}

/// The name of a pip, as its CSS and its label say it.
pub fn pip_name(pip: Pip) -> &'static str {
    match pip {
        Pip::NeedsYou => "needs you",
        Pip::Running => "running",
        Pip::Idle => "idle",
        Pip::Done => "done",
    }
}

/// The pips of a waiting lead's team, in member order, with their counts as the label.
#[component]
pub fn TeamPips(pips: Vec<Pip>) -> Element {
    if pips.is_empty() {
        return rsx! {};
    }
    let parts: Vec<String> = [Pip::NeedsYou, Pip::Running, Pip::Idle, Pip::Done]
        .into_iter()
        .filter_map(|pip| {
            let count = pips.iter().filter(|other| **other == pip).count();
            (count > 0).then(|| format!("{count} {}", pip_name(pip)))
        })
        .collect();
    let label = format!("Workers: {}", parts.join(", "));
    rsx! {
        span { class: "team-pips", role: "img", aria_label: "{label}", title: "{label}",
            for (index, pip) in pips.into_iter().enumerate() {
                span { key: "{index}", class: "team-pip", "data-pip": pip_name(pip), aria_hidden: "true" }
            }
        }
    }
}

/// The Auto badge of an autonomous lead.
#[component]
pub fn AutoBadge() -> Element {
    rsx! { Badge { class: "auto-badge", variant: BadgeVariant::Outline, title: "Autonomous", "Auto" } }
}

/// The blue dot of a reply that this browser profile has not read. Until the stored
/// receipts arrive the core says `Unknown`, and no dot shows.
#[component]
pub fn UnreadDot(reply: Option<Reply>) -> Element {
    rsx! { ReplyDot { unread: reply.map(|r| r.unread) } }
}

#[component]
pub(crate) fn ReplyDot(unread: Option<Unread>) -> Element {
    rsx! {
        if unread == Some(Unread::Unread) {
            dogsled-unread-dot { "data-unread": "true", role: "img", aria_label: "Unread reply", title: "Unread reply" }
        }
    }
}

#[cfg(test)]
mod tests;
