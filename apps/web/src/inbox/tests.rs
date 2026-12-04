//! The detail's markup and the shell's route duties: what the core's tests cannot see.
use std::{cell::RefCell, rc::Rc};

use dioxus::core::VirtualDom;
use dioxus::prelude::*;

use dogsled_core::{
    app::{
        AgentKey, Event,
        inbox::{
            ContentView, Demand, FieldInput, FieldView, FormView, ImageSource, InboxView,
            MediaPlacement, MediaView, NoteView, OptionView, PanelKey, PendingRef, PromptView,
            QuestionDetail, QuestionKey, QuestionStatus, Weight,
        },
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
                crate::ReviewRegions::new(),
                crate::ThreadRegions::new(),
                crate::TeamRegions::new(),
                crate::LeadRegions::default(),
                Callback::new(move |event| sent.borrow_mut().push(event)),
            )
        });
        rsx! { super::Detail {} }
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
    (tree, sent)
}

fn agent() -> AgentKey {
    AgentKey {
        host: "netcup".into(),
        pane: "w1:p2".into(),
    }
}

fn option(label: &str, selected: bool) -> OptionView {
    OptionView {
        label: label.into(),
        recommended: label == "Rebase",
        selected,
        content: None,
        note: selected.then(|| NoteView {
            label: "More context (optional)".into(),
            text: String::new(),
            required: false,
            missing: false,
        }),
    }
}

fn form(writable: bool) -> FormView {
    FormView {
        question: QuestionKey {
            host: "netcup".into(),
            id: "q1".into(),
        },
        pane: "w1:p2".into(),
        title: "Ship the release".into(),
        description: None,
        age: Some("2m".into()),
        fields: vec![
            FieldView {
                id: "merge".into(),
                number: 1,
                question: "How should it land?".into(),
                context: None,
                weight: Weight::Critical,
                content: Some(ContentView {
                    source: "<script>alert(1)</script> [x](javascript:alert(1))".into(),
                    markdown: true,
                }),
                media: Some(MediaView::Image {
                    source: ImageSource::HostAttachment {
                        host: "netcup".into(),
                        name: "shot.png".into(),
                    },
                    alt: Some("Shot".into()),
                    caption: None,
                }),
                media_placement: MediaPlacement::Above,
                input: FieldInput::Single(vec![
                    option("Rebase", true),
                    option("Merge", false),
                    option("Other", false),
                ]),
            },
            FieldView {
                id: "notes".into(),
                number: 2,
                question: "Anything else?".into(),
                context: None,
                weight: Weight::Normal,
                content: None,
                media: None,
                media_placement: MediaPlacement::Above,
                input: FieldInput::Text(String::new()),
            },
        ],
        answered: 1,
        total: 2,
        reason: String::new(),
        write: Submission::Idle,
        rejecting: false,
        writable,
        stale: (!writable)
            .then(|| "Last known question. Answers are disabled until it is confirmed.".into()),
        read_error: None,
    }
}

fn question_view(form: FormView) -> InboxView {
    InboxView {
        generation: 7,
        question: Some(QuestionDetail {
            status: QuestionStatus::Ready,
            form: Some(form),
        }),
        review: None,
        prompt: None,
        keys: Vec::new(),
        attachments: Vec::new(),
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
fn the_form_takes_chats_place_with_mains_words_and_one_answer_bar() {
    let (tree, _) = render(question_view(form(true)));
    let text = tree.text(0);
    for words in [
        "Ship the release",
        "How should it land?",
        "Anything else?",
        "Recommended",
        "More context (optional)",
        "Reason for rejecting (optional)",
        "1 of 2 answered",
    ] {
        assert!(text.contains(words), "{words} in {text}");
    }
    assert!(!text.contains("Last known question"), "{text}");
    assert!(!disabled(&tree, button(&tree, "Send answers")));
    assert!(!disabled(&tree, button(&tree, "Reject questions")));
    assert!(
        !tree
            .tagged(0, "button")
            .iter()
            .any(|button| tree.text(*button).trim() == "Answer"),
        "no Answer button"
    );
    let footers = tree.with_class(0, "question-decision");
    assert_eq!(footers.len(), 1);
    assert_eq!(
        tree.attribute(footers[0], "data-frame-footer"),
        Some("true")
    );
    // The host image has no address until the core holds its bytes: no bearer, no URL.
    assert!(tree.tagged(0, "img").is_empty());
    assert!(text.contains("Loading image…"), "{text}");
}

#[test]
fn a_stale_form_stays_readable_and_answers_nothing() {
    let (tree, _) = render(question_view(form(false)));
    let text = tree.text(0);
    assert!(
        text.contains("Last known question. Answers are disabled until it is confirmed."),
        "{text}"
    );
    assert!(text.contains("How should it land?"), "{text}");
    assert!(disabled(&tree, button(&tree, "Send answers")));
    assert!(disabled(&tree, button(&tree, "Reject questions")));
}

#[test]
fn question_markdown_escapes_html_and_refuses_unsafe_links() {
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
    let view = InboxView {
        generation: 3,
        question: None,
        review: None,
        prompt: Some(PromptView {
            target: agent(),
            title: "Proceed?".into(),
            screen: Some("Do you want to proceed?".into()),
            screen_note: None,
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
        attachments: Vec::new(),
    };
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
    let aside = vec![(agent(), PendingRef::Question("q1".into()))];
    assert_eq!(
        demand(&chat, &aside),
        Demand::Conversation {
            target: agent(),
            instead_of: PendingRef::Question("q1".into()),
        }
    );
    let todos = Route::LeadPanel {
        host: "netcup".into(),
        pane: "w1:p2".into(),
        tab: LeadTab::Todos,
    };
    assert_eq!(demand(&todos, &aside), Demand::Lead(agent()));
    let link = Route::Question {
        host: "netcup".into(),
        id: "q1".into(),
        pane: String::new(),
    };
    assert_eq!(
        demand(&link, &[]),
        Demand::Question {
            host: "netcup".into(),
            id: "q1".into(),
            pane: None,
        }
    );
    // A link without a pane selects its form's pane once the core knows it.
    assert_eq!(selection(&link, None), None);
    assert_eq!(
        selection(
            &link,
            Some(&Route::Question {
                host: "netcup".into(),
                id: "q1".into(),
                pane: "w1:p2".into()
            })
        ),
        Some(agent())
    );
    assert_eq!(demand(&Route::home(), &aside), Demand::None);
}
