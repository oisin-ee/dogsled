//! The typed routes of the web shell. Every route renders inside one [`Frame`], which
//! stays mounted while the route changes. The paths avoid `/auth` and `/api`, which the
//! gateway serves.
use std::fmt;
use std::str::FromStr;

use dioxus::prelude::*;

use dogsled_core::app::home::{HomeList, ListState, NeedKind, NeedsBadge};

use crate::frame::{Frame, HomeView, LeadView, MetricsView, MissingView, StartView};
use crate::home::{needs::target, use_screen};
use crate::review::ReviewScreen;

#[derive(Clone, Debug, PartialEq, Routable)]
#[rustfmt::skip]
pub enum Route {
    #[layout(Frame)]
        /// Home: the list and the composer. It also reads the old portal's query links.
        #[route("/?:..query")]
        Home { query: LegacyQuery },
        /// Home with its start slot in focus.
        #[route("/new")]
        New {},
        /// A lead that the owner started and that has no pane yet.
        #[route("/starts/:id")]
        Start { id: String },
        /// A lead's conversation.
        #[route("/leads/:host/:pane")]
        Lead { host: String, pane: String },
        /// A lead with one of its panel tabs.
        #[route("/leads/:host/:pane/:tab")]
        LeadPanel { host: String, pane: String, tab: LeadTab },
        /// A question form. The pane is known when the link names it.
        #[route("/questions/:host/:id?:pane")]
        Question { host: String, id: String, pane: String },
        /// A plan review. The pane is known when the link names it.
        #[route("/reviews/:host/:id?:pane")]
        Review { host: String, id: String, pane: String },
        /// A review that the decision log recorded.
        #[route("/recorded-reviews/:host/:id")]
        RecordedReview { host: String, id: String },
        #[route("/metrics")]
        Metrics {},
        #[route("/:..segments")]
        NotFound { segments: Vec<String> },
}

impl Route {
    /// The route of a lead's tab. Chat is the lead's own address.
    pub fn lead(host: String, pane: String, tab: LeadTab) -> Self {
        match tab {
            LeadTab::Chat => Self::Lead { host, pane },
            tab => Self::LeadPanel { host, pane, tab },
        }
    }

    /// Home without a query.
    pub fn home() -> Self {
        Self::Home {
            query: LegacyQuery::default(),
        }
    }
}

/// The panel tabs of a lead, with the labels of the old portal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeadTab {
    /// The conversation. A wide window always shows it, beside the other tabs.
    #[default]
    Chat,
    Todos,
    Team,
    Prs,
    Files,
    Decisions,
}

impl LeadTab {
    /// Every tab, in the order of the tab row.
    pub const ALL: [Self; 6] = [
        Self::Chat,
        Self::Todos,
        Self::Team,
        Self::Prs,
        Self::Files,
        Self::Decisions,
    ];

    /// The tab's value, which is also its path segment.
    pub fn value(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Todos => "todos",
            Self::Team => "team",
            Self::Prs => "prs",
            Self::Files => "files",
            Self::Decisions => "decisions",
        }
    }

    /// The tab's visible label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "Chat",
            Self::Todos => "Todos",
            Self::Team => "Team",
            Self::Prs => "PRs",
            Self::Files => "Files",
            Self::Decisions => "Decisions",
        }
    }
}

impl fmt::Display for LeadTab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.value())
    }
}

/// A tab name that no lead tab has.
#[derive(Debug)]
pub struct UnknownTab;

impl fmt::Display for UnknownTab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unknown lead tab")
    }
}

impl FromStr for LeadTab {
    type Err = UnknownTab;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|tab| tab.value() == value)
            .ok_or(UnknownTab)
    }
}

/// The query of a Home address, kept as the address gave it. The old portal linked
/// to `/?host=&pane=`, `question=`, `review=` and `recorded_review=`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LegacyQuery(String);

impl From<&str> for LegacyQuery {
    fn from(query: &str) -> Self {
        Self(query.to_owned())
    }
}

impl fmt::Display for LegacyQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl LegacyQuery {
    /// The typed route that the old link names, when it names one without data.
    ///
    /// The old portal used `local` for a missing host on a pane or a recorded review,
    /// and found the host of a review or question in the inbox. Without the inbox, a
    /// review or question link with no host stays on Home with its query intact.
    pub fn route(&self) -> Option<Route> {
        let mut host = None;
        let mut pane = None;
        let mut review = None;
        let mut recorded = None;
        let mut question = None;
        for (name, value) in form_urlencoded::parse(self.0.as_bytes()) {
            if value.is_empty() {
                continue;
            }
            let value = Some(value.into_owned());
            match name.as_ref() {
                "host" => host = value,
                "pane" => pane = value,
                "review" => review = value,
                "recorded_review" => recorded = value,
                "question" => question = value,
                _ => {}
            }
        }
        let local = || "local".to_owned();
        if let Some(id) = recorded {
            return Some(Route::RecordedReview {
                host: host.unwrap_or_else(local),
                id,
            });
        }
        if review.is_some() || question.is_some() {
            let host = host?;
            let pane = pane.unwrap_or_default();
            return Some(match (review, question) {
                (Some(id), _) => Route::Review { host, id, pane },
                (None, Some(id)) => Route::Question { host, id, pane },
                (None, None) => return None,
            });
        }
        pane.map(|pane| Route::Lead {
            host: host.unwrap_or_else(local),
            pane,
        })
    }

    /// The pending item that an old link names without a host. Its host comes from the
    /// inbox, as the old portal found it.
    pub fn pending(&self) -> Option<PendingLink> {
        let mut host = false;
        let mut review = None;
        let mut question = None;
        for (name, value) in form_urlencoded::parse(self.0.as_bytes()) {
            if value.is_empty() {
                continue;
            }
            match name.as_ref() {
                "host" => host = true,
                "review" => review = Some(value.into_owned()),
                "question" => question = Some(value.into_owned()),
                // A recorded review has a route of its own.
                "recorded_review" => return None,
                _ => {}
            }
        }
        if host {
            return None;
        }
        match (review, question) {
            (Some(id), _) => Some(PendingLink {
                kind: NeedKind::Review,
                id,
            }),
            (None, Some(id)) => Some(PendingLink {
                kind: NeedKind::Question,
                id,
            }),
            (None, None) => None,
        }
    }
}

/// A question or a review that an old link names by its ID alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingLink {
    pub kind: NeedKind,
    pub id: String,
}

/// What the inbox says of a pending link.
#[derive(Clone, Debug, PartialEq)]
pub enum Resolution {
    /// One host has the item: its host-qualified route.
    Open(Route),
    /// The list is loading, or the inbox is incomplete: the item may still come.
    Wait,
    /// A complete inbox does not have it.
    Missing,
    /// Pane and item IDs can repeat across hosts: more than one host has it.
    Ambiguous,
}

impl Resolution {
    /// The old portal's words for a link that did not open.
    pub fn message(&self) -> Option<&'static str> {
        match self {
            Self::Missing => Some("This question or review is no longer pending."),
            Self::Ambiguous => Some(
                "This item id exists on more than one host. Select the item from its host's inbox instead.",
            ),
            Self::Open(_) | Self::Wait => None,
        }
    }
}

/// Finds the item of `link` in the list's pending items.
pub fn resolve(link: &PendingLink, list: Option<&HomeList>) -> Resolution {
    let Some(list) = list else {
        return Resolution::Wait;
    };
    let mut found = list
        .needs
        .iter()
        .flat_map(|card| &card.items)
        .filter(|item| item.kind == link.kind && item.id == link.id);
    match (found.next(), found.next()) {
        (Some(item), None) => Resolution::Open(target(item)),
        (Some(_), Some(_)) => Resolution::Ambiguous,
        (None, _)
            if list.state == ListState::Loading
                || matches!(
                    list.needs_badge,
                    NeedsBadge::Partial(_) | NeedsBadge::Unknown
                ) =>
        {
            Resolution::Wait
        }
        (None, _) => Resolution::Missing,
    }
}

#[component]
fn Home(query: LegacyQuery) -> Element {
    let navigator = use_navigator();
    let screen = use_screen();
    let list = screen.regions.list;
    let mut link_error = screen.link_error;
    // Replace an old link with its typed route, so Back does not return to it.
    let target = use_memo(use_reactive!(|query| query.route()));
    let pending = use_memo(use_reactive!(|query| query.pending()));
    use_effect(move || {
        if let Some(target) = target() {
            navigator.replace(target);
            return;
        }
        let Some(link) = pending() else {
            return;
        };
        let resolution = resolve(&link, list.read().as_ref());
        let message = resolution.message().map(str::to_owned);
        if *link_error.peek() != message {
            link_error.set(message);
        }
        if let Resolution::Open(route) = resolution {
            navigator.replace(route);
        }
    });
    use_drop(move || {
        if link_error.peek().is_some() {
            link_error.set(None);
        }
    });
    if target.read().is_some() {
        return rsx! {};
    }
    rsx! { HomeView {} }
}

/// Home with the composer in focus.
#[component]
fn New() -> Element {
    rsx! { HomeView { focus: true } }
}

#[component]
fn Start(id: String) -> Element {
    rsx! { StartView { id } }
}

#[component]
fn Lead(host: String, pane: String) -> Element {
    rsx! { LeadView { host, pane, tab: LeadTab::Chat, question: None } }
}

#[component]
fn LeadPanel(host: String, pane: String, tab: LeadTab) -> Element {
    rsx! { LeadView { host, pane, tab, question: None } }
}

#[component]
fn Question(host: String, id: String, pane: String) -> Element {
    rsx! { LeadView { host, pane, tab: LeadTab::Chat, question: Some(id) } }
}

#[component]
fn Review(host: String, id: String, pane: String) -> Element {
    rsx! { ReviewScreen { host, id, pane, recorded: false } }
}

#[component]
fn RecordedReview(host: String, id: String) -> Element {
    rsx! { ReviewScreen { host, id, pane: String::new(), recorded: true } }
}

#[component]
fn Metrics() -> Element {
    rsx! { MetricsView {} }
}

#[component]
fn NotFound(segments: Vec<String>) -> Element {
    rsx! { MissingView { path: segments.join("/") } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(query: &str) -> Option<Route> {
        LegacyQuery::from(query).route()
    }

    #[test]
    fn an_old_pane_link_opens_the_lead() {
        let lead = |host: &str| {
            Some(Route::Lead {
                host: host.to_owned(),
                pane: "w1:p2".to_owned(),
            })
        };
        assert_eq!(route("host=netcup&pane=w1%3Ap2"), lead("netcup"));
        assert_eq!(route("pane=w1:p2"), lead("local"));
    }

    #[test]
    fn an_old_item_link_with_a_host_opens_its_route() {
        assert_eq!(
            route("review=r1&pane=p&host=local"),
            Some(Route::Review {
                host: "local".to_owned(),
                id: "r1".to_owned(),
                pane: "p".to_owned(),
            })
        );
        assert_eq!(
            route("host=netcup&question=q1"),
            Some(Route::Question {
                host: "netcup".to_owned(),
                id: "q1".to_owned(),
                pane: String::new(),
            })
        );
        assert_eq!(
            route("recorded_review=r2"),
            Some(Route::RecordedReview {
                host: "local".to_owned(),
                id: "r2".to_owned(),
            })
        );
    }

    #[test]
    fn an_old_item_link_without_a_host_stays_on_home() {
        assert_eq!(route("review=r1&pane=p"), None);
        assert_eq!(route("question=q1"), None);
        assert_eq!(route(""), None);
        assert_eq!(route("host=netcup"), None);
    }

    #[test]
    fn a_typed_route_round_trips() {
        for route in [
            Route::lead("netcup".into(), "w1:p2".into(), LeadTab::Prs),
            Route::lead("local".into(), "p".into(), LeadTab::Chat),
            Route::Review {
                host: "local".into(),
                id: "r1".into(),
                pane: "p".into(),
            },
        ] {
            assert_eq!(route.to_string().parse::<Route>().ok(), Some(route));
        }
    }
}
