//! Home's markup, rendered into a small tree from the virtual DOM's mutations.
use dioxus::core::VirtualDom;
use dioxus::prelude::*;

use dogsled_core::app::{
    AgentKey,
    home::{
        CheckState, HostCheck, HostDetails, HostMeter, HostStatus, LeadRow, ListState, NeedCard,
        NeedItem, NeedKind, NeedsBadge, PromptKey, Reading, RepoSection,
    },
    inbox::ItemKey,
    team::Owner,
};

use super::{HomeRegions, Screen, Tally, hosts, leads, needs};
use crate::components::sidebar::SidebarProvider;
use crate::inbox::InboxRegions;
use crate::routes::Route;
use crate::test_tree::Tree;

/// Renders `body` under the contexts of the admitted root.
fn mount(body: fn() -> Element) -> (VirtualDom, Tree) {
    #[derive(Props, Clone)]
    struct RootProps {
        body: fn() -> Element,
    }
    // A test renders once: its props never compare.
    impl PartialEq for RootProps {
        fn eq(&self, _: &Self) -> bool {
            false
        }
    }
    #[expect(non_snake_case, reason = "a component")]
    fn Root(props: RootProps) -> Element {
        use_context_provider(|| {
            Screen::new(
                HomeRegions::new(),
                InboxRegions::new(),
                crate::ReviewRegions::new(),
                crate::ThreadRegions::new(),
                crate::TeamRegions::new(),
                crate::LeadRegions::default(),
                Callback::new(|_| {}),
            )
        });
        rsx! { SidebarProvider { {(props.body)()} } }
    }
    let mut dom = VirtualDom::new_with_props(Root, RootProps { body });
    let mut tree = Tree::new();
    dom.rebuild(&mut tree);
    (dom, tree)
}

fn render(body: fn() -> Element) -> Tree {
    mount(body).1
}

fn item(kind: NeedKind, id: &str, title: &str) -> NeedItem {
    NeedItem {
        host: "netcup".into(),
        pane: "w1:p2".into(),
        kind,
        id: id.into(),
        revision: 1,
        title: title.into(),
        age: "4 m".into(),
        dismiss: None,
    }
}

fn question_card() -> NeedCard {
    NeedCard {
        owner: AgentKey {
            host: "netcup".into(),
            pane: "w1:p2".into(),
        },
        title: "Ship the release".into(),
        worker: false,
        auto: false,
        items: vec![item(NeedKind::Question, "q1", "Which tag?")],
        reply: None,
        keys: Vec::new(),
    }
}

#[test]
fn a_question_card_has_one_action_that_opens_the_question() {
    let tree = render(|| {
        rsx! {
            needs::NeedsYou { badge: NeedsBadge::Exact(1), notices: Vec::new(), cards: vec![question_card()] }
        }
    });
    let cards = tree.with_class(0, "waiting-agent");
    assert_eq!(cards.len(), 1);
    let buttons = tree.tagged(cards[0], "button");
    assert_eq!(buttons.len(), 1, "one primary action");
    let text = tree.text(cards[0]);
    assert!(text.contains("Which tag?"), "{text}");
    assert!(text.contains("Questions"), "{text}");
    assert!(!text.contains("Answer"), "{text}");
    assert_eq!(
        needs::target(&question_card().items[0]),
        Route::Question {
            host: "netcup".into(),
            id: "q1".into(),
            pane: "w1:p2".into(),
        }
    );
}

#[test]
fn inline_prompt_keys_show_the_published_labels_but_only_offer_allowed_actions() {
    fn keys() -> Vec<PromptKey> {
        vec![
            PromptKey {
                key: "y".into(),
                label: "Continue".into(),
                allowed: false,
            },
            PromptKey {
                key: "n".into(),
                label: "Cancel".into(),
                allowed: true,
            },
        ]
    }
    let tree = render(|| {
        let card = NeedCard {
            items: vec![item(NeedKind::Prompt, "p1", "Proceed?")],
            keys: keys(),
            ..question_card()
        };
        rsx! { needs::NeedsYou { badge: NeedsBadge::Exact(1), notices: Vec::new(), cards: vec![card] } }
    });
    let group = tree.with_class(0, "inbox-keys")[0];
    let buttons = tree.tagged(group, "button");
    assert_eq!(buttons.len(), 2);
    let item = ItemKey {
        host: "netcup".into(),
        pane: "w1:p2".into(),
        id: "p1".into(),
        revision: 1,
    };
    for (button, key) in buttons.into_iter().zip(keys()) {
        assert_eq!(tree.text(button), key.key);
        assert_eq!(
            tree.attribute(button, "aria-label"),
            Some(key.label.as_str())
        );
        assert_eq!(
            tree.attribute(button, "disabled") == Some("true"),
            !key.allowed
        );
        assert_eq!(needs::inline_key(&item, &key, false).is_some(), key.allowed);
        assert!(needs::inline_key(&item, &key, true).is_none());
    }
}

#[test]
fn the_sidebar_highlights_the_routed_lead_or_the_workers_proved_root() {
    let (mut dom, mut tree) = mount(|| {
        let route = use_context_provider(|| {
            Signal::new(Route::Lead {
                host: "local".into(),
                pane: "worker".into(),
            })
        });
        let rows = ["local", "netcup"].map(|host| LeadRow {
            key: AgentKey {
                host: host.into(),
                pane: "root".into(),
            },
            lead_id: None,
            title: "Same title".into(),
            secondary: host.into(),
            running: false,
            auto: false,
            stale: false,
            ending: None,
            pips: vec![],
            progress: None,
            reply: None,
        });
        let repo = RepoSection {
            repository: None,
            label: "Other".into(),
            starts: vec![],
            rows: rows.into(),
        };
        rsx! { leads::Leads { count: Some(2), state: ListState::Populated, notices: vec![], repos: vec![repo],
        current: route() } }
    });
    let worker = AgentKey {
        host: "local".into(),
        pane: "worker".into(),
    };
    let root = AgentKey {
        host: "netcup".into(),
        pane: "root".into(),
    };
    let screen = dom.in_scope(ScopeId::APP, consume_context::<Screen>);
    let mut selection = screen.inbox.selection;
    let mut owner = screen.team.owner;
    let mut status = screen.team.status_only;
    dom.in_scope(ScopeId::APP, || selection.set(Some(worker.clone())));
    let active = |tree: &Tree| {
        tree.tagged(0, "button")
            .into_iter()
            .filter(|node| tree.attribute(*node, "aria-current") == Some("true"))
            .map(|node| tree.text(node))
            .collect::<Vec<_>>()
    };
    dom.render_immediate(&mut tree);
    assert!(active(&tree).is_empty(), "unknown owner");
    dom.in_scope(ScopeId::APP, || {
        owner.set(Some(Owner {
            lead_id: "lead".into(),
            title: None,
            address: Some(root),
            is_root: false,
        }))
    });
    dom.render_immediate(&mut tree);
    assert_eq!(active(&tree), ["Same titlenetcup"]);
    assert_eq!(*selection.peek(), Some(worker));
    dom.in_scope(ScopeId::APP, || {
        status.set(Some("Ownership unavailable".into()))
    });
    dom.render_immediate(&mut tree);
    assert!(active(&tree).is_empty(), "stale ownership");
    dom.in_scope(ScopeId::APP, || {
        let mut route = consume_context::<Signal<Route>>();
        route.set(Route::Lead {
            host: "local".into(),
            pane: "root".into(),
        });
        selection.set(Some(AgentKey {
            host: "local".into(),
            pane: "root".into(),
        }));
    });
    dom.render_immediate(&mut tree);
    assert_eq!(active(&tree), ["Same titlelocal"], "status-only lead");
}

#[test]
fn a_partial_inbox_shows_no_definite_count() {
    let partial = render(|| {
        rsx! { needs::NeedsYou { badge: NeedsBadge::Partial(None), notices: Vec::new(), cards: Vec::new() } }
    });
    assert_eq!(badge(&partial), "Partial");
    let known = render(|| {
        rsx! { needs::NeedsYou { badge: NeedsBadge::Partial(Some(2)), notices: Vec::new(), cards: Vec::new() } }
    });
    assert_eq!(badge(&known), "2 known · partial");
    let unknown = render(|| {
        rsx! { needs::NeedsYou { badge: NeedsBadge::Unknown, notices: Vec::new(), cards: Vec::new() } }
    });
    assert_eq!(badge(&unknown), "—");
    // The bar's tally shows a waiting count only when the core calls it complete.
    let tally = render(|| rsx! { Tally { bar: None } });
    let text = tree_text(&tally);
    assert!(!text.contains("need you"), "{text}");
    assert_eq!(text, "— working— idle");
}

fn badge(tree: &Tree) -> String {
    let badge = tree
        .elements(0)
        .into_iter()
        .find(|node| tree.attribute(*node, "data-part") == Some("inbox-count"))
        .expect("the Needs you badge");
    tree.text(badge)
}

fn tree_text(tree: &Tree) -> String {
    tree.text(0)
}

fn meter(reading: Option<Reading>, status: HostStatus) -> HostMeter {
    HostMeter {
        id: "netcup".into(),
        label: "netcup".into(),
        reading,
        status,
    }
}

#[test]
fn a_meter_draws_a_real_reading_and_says_unknown_otherwise() {
    let known = render(|| {
        let reading = Reading {
            busy: 2.4,
            cores: 8,
            value: "2/8".into(),
            percent: 30.0,
        };
        rsx! { hosts::Meter { meter: meter(Some(reading), HostStatus::Live) } }
    });
    let button = known.with_class(0, "console-host")[0];
    assert_eq!(
        known.attribute(button, "aria-label"),
        Some("netcup, CPU 2/8. Host details")
    );
    assert_eq!(known.text(known.with_class(0, "host-value")[0]), "2/8");
    assert_eq!(known.attribute(button, "data-stale"), Some("false"));

    let unknown = render(|| rsx! { hosts::Meter { meter: meter(None, HostStatus::Delayed) } });
    let button = unknown.with_class(0, "console-host")[0];
    assert_eq!(
        unknown.attribute(button, "aria-label"),
        Some("netcup, Updates delayed, CPU unknown. Host details")
    );
    assert_eq!(unknown.text(unknown.with_class(0, "host-value")[0]), "—");
    assert_eq!(unknown.attribute(button, "data-stale"), Some("true"));
}

#[test]
fn a_peer_details_show_its_state_and_check_now() {
    let tree = render(|| {
        let details = HostDetails {
            id: "netcup".into(),
            state: "Updates delayed".into(),
            sampled: Some("12s ago".into()),
            next_check: Some("In 4s".into()),
            stale_warning: None,
            details: vec!["connection refused".into()],
            check: Some(HostCheck {
                enabled: true,
                state: CheckState::Idle,
            }),
        };
        rsx! { hosts::DetailsBody { meter: meter(None, HostStatus::Delayed), details: Some(details) } }
    });
    let text = tree_text(&tree);
    for part in [
        "Updates delayed",
        "Last update",
        "12s ago",
        "Next check",
        "In 4s",
        "connection refused",
        "Check now",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    // The local host has no "Check now", and details that have not arrived say no more
    // than the meter's state.
    let local = render(
        || rsx! { hosts::DetailsBody { meter: meter(None, HostStatus::Live), details: None } },
    );
    let text = tree_text(&local);
    assert_eq!(text, "netcupLive");
    assert!(local.tagged(0, "button").is_empty());
}
