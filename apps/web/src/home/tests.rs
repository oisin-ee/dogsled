//! Home's markup, rendered into a small tree from the virtual DOM's mutations.
use std::collections::HashMap;

use dioxus::core::{BorrowedAttributeValue, ElementId, VirtualDom, WriteMutations};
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
use crate::routes::Route;

/// A node of the rendered tree.
#[derive(Clone, Debug, Default)]
struct Node {
    tag: Option<String>,
    text: String,
    attributes: Vec<(String, String)>,
    children: Vec<usize>,
    parent: Option<usize>,
}

/// Applies the virtual DOM's mutations to an arena of nodes. Node 0 is the root.
struct Tree {
    nodes: Vec<Node>,
    stack: Vec<usize>,
    ids: HashMap<ElementId, usize>,
}

impl Tree {
    fn new() -> Self {
        Self {
            nodes: vec![Node {
                tag: Some("root".into()),
                ..Node::default()
            }],
            stack: Vec::new(),
            ids: HashMap::from([(ElementId::ROOT, 0)]),
        }
    }

    fn add(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn top(&self) -> usize {
        *self.stack.last().expect("a node on the stack")
    }

    fn take(&mut self, count: usize) -> Vec<usize> {
        self.stack.split_off(self.stack.len() - count)
    }

    fn detach(&mut self, node: usize) {
        if let Some(parent) = self.nodes[node].parent.take() {
            self.nodes[parent].children.retain(|child| *child != node);
        }
    }

    fn insert(&mut self, anchor: usize, nodes: Vec<usize>, offset: usize) {
        let parent = self.nodes[anchor].parent.expect("an attached anchor");
        let at = self.nodes[parent]
            .children
            .iter()
            .position(|child| *child == anchor)
            .expect("the anchor in its parent")
            + offset;
        for (index, node) in nodes.into_iter().enumerate() {
            self.detach(node);
            self.nodes[node].parent = Some(parent);
            self.nodes[parent].children.insert(at + index, node);
        }
    }

    fn deep_clone(&mut self, node: usize) -> usize {
        let mut copy = self.nodes[node].clone();
        copy.parent = None;
        copy.children = Vec::new();
        let copy = self.add(copy);
        for child in self.nodes[node].children.clone() {
            let child = self.deep_clone(child);
            self.nodes[child].parent = Some(copy);
            self.nodes[copy].children.push(child);
        }
        copy
    }

    /// Every element under `node`, in document order.
    fn elements(&self, node: usize) -> Vec<usize> {
        let mut found = Vec::new();
        for child in &self.nodes[node].children {
            if self.nodes[*child].tag.is_some() {
                found.push(*child);
            }
            found.extend(self.elements(*child));
        }
        found
    }

    fn text(&self, node: usize) -> String {
        let current = &self.nodes[node];
        if current.tag.is_none() {
            return current.text.clone();
        }
        current
            .children
            .iter()
            .map(|child| self.text(*child))
            .collect()
    }

    fn attribute(&self, node: usize, name: &str) -> Option<&str> {
        self.nodes[node]
            .attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn tagged(&self, node: usize, tag: &str) -> Vec<usize> {
        self.elements(node)
            .into_iter()
            .filter(|element| self.nodes[*element].tag.as_deref() == Some(tag))
            .collect()
    }

    fn with_class(&self, node: usize, class: &str) -> Vec<usize> {
        self.elements(node)
            .into_iter()
            .filter(|element| {
                self.attribute(*element, "class")
                    .is_some_and(|classes| classes.split_whitespace().any(|name| name == class))
            })
            .collect()
    }
}

impl WriteMutations for Tree {
    fn push_id(&mut self, id: ElementId) {
        let node = self.ids[&id];
        self.stack.push(node);
    }

    fn child(&mut self, index: usize) {
        let top = self.stack.pop().expect("a node on the stack");
        self.stack.push(self.nodes[top].children[index]);
    }

    fn pop(&mut self) {
        self.stack.pop();
    }

    fn create_element(&mut self, tag: &str, _: Option<&str>) {
        let node = self.add(Node {
            tag: Some(tag.to_owned()),
            ..Node::default()
        });
        self.stack.push(node);
    }

    fn create_text(&mut self, value: &str) {
        let node = self.add(Node {
            text: value.to_owned(),
            ..Node::default()
        });
        self.stack.push(node);
    }

    fn clone(&mut self) {
        let top = self.stack.pop().expect("a node on the stack");
        let copy = self.deep_clone(top);
        self.stack.push(copy);
    }

    fn append_children(&mut self, m: usize) {
        let nodes = self.take(m);
        let parent = self.top();
        for node in nodes {
            self.detach(node);
            self.nodes[node].parent = Some(parent);
            self.nodes[parent].children.push(node);
        }
    }

    fn replace_with(&mut self, m: usize) {
        let nodes = self.take(m);
        let target = self.stack.pop().expect("a target");
        self.insert(target, nodes, 0);
        self.detach(target);
    }

    fn insert_after(&mut self, m: usize) {
        let nodes = self.take(m);
        let anchor = self.top();
        self.insert(anchor, nodes, 1);
    }

    fn insert_before(&mut self, m: usize) {
        let nodes = self.take(m);
        let anchor = self.top();
        self.insert(anchor, nodes, 0);
    }

    fn set_attribute(&mut self, name: &str, _: Option<&str>, value: BorrowedAttributeValue<'_>) {
        let value = match value {
            BorrowedAttributeValue::Text(text) => Some(text.to_owned()),
            BorrowedAttributeValue::Float(value) => Some(value.to_string()),
            BorrowedAttributeValue::Int(value) => Some(value.to_string()),
            BorrowedAttributeValue::Bool(value) => Some(value.to_string()),
            BorrowedAttributeValue::Any(_) | BorrowedAttributeValue::None => None,
        };
        let top = self.top();
        let attributes = &mut self.nodes[top].attributes;
        attributes.retain(|(key, _)| key != name);
        if let Some(value) = value {
            attributes.push((name.to_owned(), value));
        }
    }

    fn set_text(&mut self, value: &str) {
        let top = self.top();
        value.clone_into(&mut self.nodes[top].text);
    }

    fn add_event_listener(&mut self, _: &str) {}

    fn remove_event_listener(&mut self, _: &str) {}

    fn remove(&mut self) {
        let top = self.stack.pop().expect("a node on the stack");
        self.detach(top);
    }

    fn set_id(&mut self, id: ElementId) {
        let top = self.top();
        self.ids.insert(id, top);
    }
}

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
        use_context_provider(|| Screen::new(HomeRegions::new(), Callback::new(|_| {})));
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
