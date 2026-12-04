//! Home's markup, rendered into a small tree from the virtual DOM's mutations.
use dioxus::core::VirtualDom;
use dioxus::prelude::*;

use dogsled_core::app::{
    AgentKey,
    home::{
        CheckState, HostCheck, HostDetails, HostMeter, HostStatus, NeedCard, NeedItem, NeedKind,
        NeedsBadge, Reading,
    },
};

use super::{HomeRegions, Screen, Tally, hosts, needs};
use crate::components::sidebar::SidebarProvider;
use crate::inbox::InboxRegions;
use crate::routes::Route;
use crate::test_tree::Tree;

/// Renders `body` under the contexts of the admitted root.
fn render(body: fn() -> Element) -> Tree {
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
    tree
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
