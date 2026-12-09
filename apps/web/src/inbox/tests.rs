//! The detail's markup and the shell's route duties: what the core's tests cannot see.
use std::{cell::RefCell, rc::Rc};

use dioxus::core::VirtualDom;
use dioxus::prelude::*;

use dogsled_core::{
    app::{
        AgentKey, Event,
        inbox::{Demand, InboxView, PanelKey, PendingRef, PromptView},
    },
    region::Submission,
};

use super::{InboxRegions, demand, selection};
use crate::home::{HomeRegions, Screen};
use crate::routes::{LeadTab, Route};
use crate::test_tree::Tree;

type Sent = Rc<RefCell<Vec<Event>>>;

/// Renders the detail of `view` under the admitted root's context, and records what it
/// sends to the core.
fn render(view: InboxView) -> (Tree, Sent) {
    let (_, tree, sent) = mounted(view);
    (tree, sent)
}

fn mounted(view: InboxView) -> (VirtualDom, Tree, Sent) {
    #[derive(Props, Clone)]
    struct RootProps {
        view: InboxView,
        sent: Sent,
    }
    // A test renders once: its props never compare.
    impl PartialEq for RootProps {
        fn eq(&self, _: &Self) -> bool {
            false
        }
    }
    #[expect(non_snake_case, reason = "a component")]
    fn Root(props: RootProps) -> Element {
        let sent = props.sent.clone();
        let view = props.view.clone();
        use_context_provider(move || {
            let inbox = InboxRegions::new();
            let mut detail = inbox.detail;
            detail.set(Some(view));
            Screen::new(
                HomeRegions::new(),
                inbox,
                crate::ThreadRegions::new(),
                crate::TeamRegions::new(),
                crate::LeadRegions::default(),
                Callback::new(move |event| sent.borrow_mut().push(event)),
            )
        });
        rsx! { super::Detail { target: agent() } }
    }
    let sent = Sent::default();
    let mut dom = VirtualDom::new_with_props(
        Root,
        RootProps {
            view,
            sent: sent.clone(),
        },
    );
    let mut tree = Tree::new();
    dom.rebuild(&mut tree);
    (dom, tree, sent)
}

fn agent() -> AgentKey {
    AgentKey {
        host: "netcup".into(),
        pane: "w1:p2".into(),
    }
}

/// A blocked agent's prompt, titled `title`, for `target`.
fn prompt(target: AgentKey, title: &str) -> InboxView {
    InboxView {
        generation: 3,
        prompt: Some(PromptView {
            target,
            title: title.into(),
            screen: Some("Do you want to proceed?".into()),
            screen_note: None,
            screen_refresh: dogsled_core::region::Refresh::Idle,
            keys: vec![
                PanelKey {
                    key: "y".into(),
                    text: "y · Yes".into(),
                    label: None,
                    allowed: true,
                },
                PanelKey {
                    key: "up".into(),
                    text: "↑".into(),
                    label: Some("Arrow up".into()),
                    allowed: true,
                },
            ],
            reply: String::new(),
            reply_write: Submission::Idle,
            key_write: Submission::Idle,
            writable: true,
        }),
        keys: Vec::new(),
    }
}

fn button(tree: &Tree, text: &str) -> usize {
    tree.tagged(0, "button")
        .into_iter()
        .find(|button| tree.text(*button).trim() == text)
        .unwrap_or_else(|| panic!("a {text} button"))
}

fn disabled(tree: &Tree, node: usize) -> bool {
    tree.attribute(node, "disabled") == Some("true")
}

#[test]
fn markdown_escapes_html_and_refuses_unsafe_links() {
    let html = crate::markdown::render(
        "<script>alert(1)</script>\n\n[a](javascript:alert(1)) [b](https://example.com) ![i](data:text/html,x)",
    );
    assert!(!html.contains("<script"), "{html}");
    assert!(html.contains("&lt;script&gt;"), "{html}");
    assert!(!html.contains("javascript:"), "{html}");
    assert!(html.contains(r#"href="https://example.com""#), "{html}");
    assert!(!html.contains("data:"), "{html}");
}

#[test]
fn a_prompt_shows_its_screen_its_keys_and_a_reply_dock() {
    let view = prompt(agent(), "Proceed?");
    let (tree, _) = render(view);
    let text = tree.text(0);
    assert!(text.contains("Proceed?"), "{text}");
    let screen = tree.tagged(0, "pre");
    assert_eq!(
        tree.attribute(screen[0], "aria-label"),
        Some("Agent screen")
    );
    assert!(!disabled(&tree, button(&tree, "y · Yes")));
    let up = button(&tree, "↑");
    assert_eq!(tree.attribute(up, "aria-label"), Some("Arrow up"));
    let docks = tree.with_class(0, "prompt-composer");
    assert_eq!(tree.attribute(docks[0], "data-frame-footer"), Some("true"));
    // A blank reply cannot be sent.
    let send = tree
        .tagged(docks[0], "button")
        .into_iter()
        .find(|button| tree.attribute(*button, "aria-label") == Some("Send reply"))
        .expect("Send reply");
    assert!(disabled(&tree, send));
}

#[test]
fn a_new_request_opens_chat_on_a_narrow_panel_without_reopening_a_dismissed_request() {
    let panel = |tab| Route::lead(agent().host, agent().pane, tab);
    let mut dom = VirtualDom::new(|| {
        let inbox = use_context_provider(InboxRegions::new);
        let mut route = use_context_provider(|| {
            Signal::new(Route::lead(agent().host, agent().pane, LeadTab::Todos))
        });
        super::use_request_arrival(inbox, route(), true, move |chat| route.set(chat));
        rsx! { "{route}" }
    });
    let mut tree = Tree::new();
    dom.rebuild(&mut tree);
    let (mut inbox, mut route) = dom.in_scope(ScopeId::APP, || {
        (
            consume_context::<InboxRegions>(),
            consume_context::<Signal<Route>>(),
        )
    });
    let publish = move |dom: &mut VirtualDom, tree: &mut Tree, view: InboxView| {
        dom.in_scope(ScopeId::APP, || inbox.update(Some(view), Some(agent())));
        dom.render_immediate(tree);
    };
    let other = AgentKey {
        host: "local".into(),
        pane: agent().pane,
    };
    publish(&mut dom, &mut tree, prompt(other, "Proceed?"));
    assert_eq!(route(), panel(LeadTab::Todos));
    publish(&mut dom, &mut tree, prompt(agent(), "Proceed?"));
    assert_eq!(route(), panel(LeadTab::Chat));
    dom.in_scope(ScopeId::APP, || route.set(panel(LeadTab::Files)));
    publish(&mut dom, &mut tree, prompt(agent(), "Proceed now?"));
    assert_eq!(
        route(),
        panel(LeadTab::Files),
        "same request, changed detail"
    );
    dom.in_scope(ScopeId::APP, || {
        inbox.instead.set(vec![(agent(), PendingRef::Prompt)]);
        inbox.update(None, Some(agent()));
    });
    dom.render_immediate(&mut tree);
    publish(&mut dom, &mut tree, prompt(agent(), "Proceed?"));
    assert_eq!(route(), panel(LeadTab::Files), "dismissed identity");
}

#[test]
fn routes_report_the_detail_and_show_conversation_sets_one_item_aside() {
    let lead = Route::Lead {
        host: "netcup".into(),
        pane: "w1:p2".into(),
    };
    assert_eq!(demand(&lead, &[]), Demand::Lead(agent()));
    let chat = Route::LeadPanel {
        host: "netcup".into(),
        pane: "w1:p2".into(),
        tab: LeadTab::Chat,
    };
    // The explicit Chat address without a choice shows no detail.
    assert_eq!(demand(&chat, &[]), Demand::None);
    let aside = vec![(agent(), PendingRef::Ask("q1".into()))];
    assert_eq!(
        demand(&chat, &aside),
        Demand::Conversation {
            target: agent(),
            instead_of: PendingRef::Ask("q1".into()),
        }
    );
    let todos = Route::LeadPanel {
        host: "netcup".into(),
        pane: "w1:p2".into(),
        tab: LeadTab::Todos,
    };
    assert_eq!(demand(&todos, &aside), demand(&chat, &aside));
    assert_eq!(demand(&todos, &[]), Demand::Lead(agent()));
    assert_eq!(
        demand(&lead, &aside),
        Demand::Lead(agent()),
        "Back to the request"
    );
    let link = Route::Ask {
        host: "netcup".into(),
        id: "q1".into(),
        pane: String::new(),
    };
    assert_eq!(
        demand(&link, &[]),
        Demand::Ask {
            host: "netcup".into(),
            id: "q1".into(),
            pane: None,
        }
    );
    // A link without a pane selects its ask's pane once the core knows it.
    assert_eq!(selection(&link, None), None);
    assert_eq!(
        selection(
            &link,
            Some(&Route::Ask {
                host: "netcup".into(),
                id: "q1".into(),
                pane: "w1:p2".into()
            })
        ),
        Some(agent())
    );
    assert_eq!(demand(&Route::home(), &aside), Demand::None);
}
