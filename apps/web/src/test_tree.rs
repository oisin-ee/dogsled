//! A small tree of the virtual DOM's mutations, for the shell's markup tests.
use std::collections::HashMap;

use dioxus::core::{BorrowedAttributeValue, ElementId, WriteMutations};

/// A node of the rendered tree.
#[derive(Clone, Debug, Default)]
pub(crate) struct Node {
    tag: Option<String>,
    text: String,
    attributes: Vec<(String, String)>,
    children: Vec<usize>,
    parent: Option<usize>,
}

/// Applies the virtual DOM's mutations to an arena of nodes. Node 0 is the root.
pub(crate) struct Tree {
    nodes: Vec<Node>,
    stack: Vec<usize>,
    ids: HashMap<ElementId, usize>,
}

impl Tree {
    pub(crate) fn new() -> Self {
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
    pub(crate) fn elements(&self, node: usize) -> Vec<usize> {
        let mut found = Vec::new();
        for child in &self.nodes[node].children {
            if self.nodes[*child].tag.is_some() {
                found.push(*child);
            }
            found.extend(self.elements(*child));
        }
        found
    }

    pub(crate) fn text(&self, node: usize) -> String {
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

    pub(crate) fn attribute(&self, node: usize, name: &str) -> Option<&str> {
        self.nodes[node]
            .attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn tagged(&self, node: usize, tag: &str) -> Vec<usize> {
        self.elements(node)
            .into_iter()
            .filter(|element| self.nodes[*element].tag.as_deref() == Some(tag))
            .collect()
    }

    pub(crate) fn with_class(&self, node: usize, class: &str) -> Vec<usize> {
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
