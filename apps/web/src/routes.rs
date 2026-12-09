//! The typed routes of the web shell. Every route renders inside one [`Frame`], which
//! stays mounted while the route changes. The paths avoid `/auth` and `/api`, which the
//! gateway serves.
use std::fmt;
use std::str::FromStr;

use dioxus::prelude::*;
use dioxus::router::{RouterContext, router};

use dogsled_core::app::{
    Event as AppEvent,
    home::{Event as HomeEvent, LegacyLink, LegacyLookup, LegacyResolution},
};

use crate::frame::{Frame, HomeView, LeadView, MetricsView, MissingView};
use crate::home::use_screen;
use crate::review::ReviewScreen;
use crate::team::repository::StartView;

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
        #[route("/leads/:host/:pane", LeadView)]
        Lead { host: String, pane: String },
        /// A lead with one of its panel tabs.
        #[route("/leads/:host/:pane/:tab", LeadView)]
        LeadPanel { host: String, pane: String, tab: LeadTab },
        /// An ask, with a plan, questions, or both.
        #[route("/asks/:host/:id?:pane")]
        Ask { host: String, id: String, pane: String },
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
/// to `/?host=&pane=`, `question=`, `review=` and `recorded_review=`. The ask
/// command also links to this entry point with `ask=`.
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

enum Bookmark {
    Direct(Route),
    Pending(LegacyLink),
}

impl LegacyQuery {
    /// The route supplied by the URL alone, without consulting the inbox.
    pub fn route(&self) -> Option<Route> {
        match self.bookmark()? {
            Bookmark::Direct(route) => Some(route),
            Bookmark::Pending(_) => None,
        }
    }

    /// Only a pending item without a host needs the inbox to supply its destination.
    fn bookmark(&self) -> Option<Bookmark> {
        let mut host = None;
        let mut pane = None;
        let mut review = None;
        let mut recorded = None;
        let mut question = None;
        let mut ask = None;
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
                "ask" => ask = value,
                _ => {}
            }
        }
        let local = || "local".to_owned();
        if let Some(id) = recorded {
            return Some(Bookmark::Direct(Route::RecordedReview {
                host: host.unwrap_or_else(local),
                id,
            }));
        }
        if let Some(link) = ask
            .map(LegacyLink::Ask)
            .or_else(|| review.map(LegacyLink::Review))
            .or_else(|| question.map(LegacyLink::Question))
        {
            return Some(match host {
                Some(host) => Bookmark::Direct(item_route(link, host, pane.unwrap_or_default())),
                None => Bookmark::Pending(link),
            });
        }
        pane.map(|pane| {
            Bookmark::Direct(Route::Lead {
                host: host.unwrap_or_else(local),
                pane,
            })
        })
    }
}

fn item_route(link: LegacyLink, host: String, pane: String) -> Route {
    match link {
        LegacyLink::Question(id) => Route::Question { host, id, pane },
        LegacyLink::Review(id) => Route::Review { host, id, pane },
        LegacyLink::Ask(id) => Route::Ask { host, id, pane },
    }
}

/// Re-read the current URL before applying a result: the owner may have navigated away
/// or opened a different bookmark since the core projected it.
fn follow_bookmark(router: RouterContext, lookup: Option<&LegacyLookup>) -> Option<&'static str> {
    let Route::Home { query } = router.current::<Route>() else {
        return None;
    };
    let route = match query.bookmark()? {
        Bookmark::Direct(route) => route,
        Bookmark::Pending(link) => match &lookup.filter(|lookup| lookup.link == link)?.resolution {
            LegacyResolution::Open(target) => {
                item_route(link, target.host.clone(), target.pane.clone())
            }
            LegacyResolution::Wait => return None,
            LegacyResolution::Missing => {
                return Some(match link {
                    LegacyLink::Ask(_) => "This ask is no longer pending.",
                    _ => "This question or review is no longer pending.",
                });
            }
            LegacyResolution::Ambiguous => {
                return Some(
                    "This item id exists on more than one host. Select the item from its host's inbox instead.",
                );
            }
        },
    };
    // Back must not return to the bookmark that led here.
    router.replace(route);
    None
}

#[component]
fn Home(query: LegacyQuery) -> Element {
    let router = router();
    let screen = use_screen();
    let mut link_error = screen.link_error;
    use_effect(use_reactive!(|query| {
        let link = match query.bookmark() {
            Some(Bookmark::Pending(link)) => Some(link),
            _ => None,
        };
        screen.send(AppEvent::Home(HomeEvent::LookupLegacy(link)));
    }));
    use_effect(move || {
        let lookup = (screen.regions.legacy_lookup)();
        let message = follow_bookmark(router, lookup.as_ref()).map(str::to_owned);
        crate::home::set(&mut link_error, message);
    });
    use_drop(move || {
        screen.send(AppEvent::Home(HomeEvent::LookupLegacy(None)));
        crate::home::set(&mut link_error, None);
    });
    if query.route().is_some() {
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
fn Ask(host: String, id: String, pane: String) -> Element {
    rsx! { crate::ask::AskScreen { host, id, pane } }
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
    fn legacy_link_qualified_review_wins_over_question_and_decodes_the_pane() {
        assert_eq!(
            route("review=r1&question=q1&pane=w1%3Ap2&host=netcup"),
            Some(Route::Review {
                host: "netcup".to_owned(),
                id: "r1".to_owned(),
                pane: "w1:p2".to_owned(),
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
    fn legacy_link_opens_a_qualified_ask_and_resolves_unqualified_asks_by_kind() {
        assert_eq!(
            route("ask=a1&pane=w1%3Ap2&host=netcup"),
            Some(Route::Ask {
                host: "netcup".into(),
                id: "a1".into(),
                pane: "w1:p2".into(),
            })
        );
        assert!(
            matches!(LegacyQuery::from("ask=a1").bookmark(), Some(Bookmark::Pending(LegacyLink::Ask(id))) if id == "a1")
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
    fn legacy_link_replaces_history_and_ignores_a_late_result_after_leaving() {
        // Exercise the real router and its in-memory history without mounting the browser UI.
        let mut dom = VirtualDom::new(|| {
            let _outlet = Router::<Route>(Default::default());
            VNode::empty()
        });
        dom.rebuild_in_place();
        dom.in_scope(ScopeId::APP, || {
            let router = router();
            let bookmark = Route::Home {
                query: "question=q1".into(),
            };
            let lookup = LegacyLookup {
                link: LegacyLink::Question("q1".into()),
                resolution: LegacyResolution::Open(dogsled_core::app::AgentKey {
                    host: "peer".into(),
                    pane: "p".into(),
                }),
            };
            router.push(Route::Metrics {});
            router.push(bookmark.clone());
            follow_bookmark(router, None);
            assert_eq!(router.current::<Route>(), bookmark);
            follow_bookmark(router, Some(&lookup));
            assert_eq!(
                router.current::<Route>(),
                Route::Question {
                    host: "peer".into(),
                    pane: "p".into(),
                    id: "q1".into(),
                }
            );
            router.go_back();
            assert_eq!(router.current::<Route>(), Route::Metrics {});

            router.push(bookmark);
            router.go_back();
            follow_bookmark(router, Some(&lookup));
            assert_eq!(router.current::<Route>(), Route::Metrics {});
            let other = Route::Home {
                query: "review=q1".into(),
            };
            router.push(other.clone());
            follow_bookmark(router, Some(&lookup));
            assert_eq!(router.current::<Route>(), other);
        });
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
