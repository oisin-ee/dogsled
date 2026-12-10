use super::composer::{Shortcut, UploadResult, shortcut};
use dioxus::prelude::*;
use dogsled_core::app::{
    AgentKey,
    thread::{Availability, Composer, Image, ThreadView},
};

use crate::{HomeRegions, InboxRegions, Screen, ThreadRegions, test_tree::Tree};

#[test]
fn record_time_preserves_the_meaning_of_unformattable_timestamps() {
    use super::events::Message;
    use dogsled_core::app::thread::Record;

    // Message consumes the core's projected records, not the original transcript turns.
    for (role, source, meaning) in [
        ("user", "pi", None),
        (
            "assistant",
            "pi",
            Some("Request started (not response completion)"),
        ),
        ("assistant", "claude", Some("Harness message time")),
        ("context", "pi", Some("Transcript entry recorded")),
        (
            "context",
            "Dogsled · message",
            Some("Dogsled delivery created"),
        ),
    ] {
        let record = Record {
            id: "turn".into(),
            group: "group".into(),
            role: role.into(),
            author: "Author".into(),
            source: source.into(),
            delivery: None,
            time_ms: meaning.map(|_| 1_799_999_999_123),
            time_meaning: meaning.map(str::to_owned),
            text: "Message".into(),
            tool: None,
            ending: None,
            read_edge: None,
            continuation: None,
        };
        let mut dom = VirtualDom::new_with_props(|record| rsx! { Message { record } }, record);
        let mut tree = Tree::new();
        dom.rebuild(&mut tree);
        if role == "user" {
            // The approved owner bubble shows no time.
            assert!(tree.with_class(0, "conversation-time").is_empty());
            continue;
        }
        let [stamp] = tree.with_class(0, "conversation-time")[..] else {
            panic!("expected one timestamp for {source} {role}");
        };
        assert_eq!(tree.text(stamp), "—");
        assert_eq!(tree.attribute(stamp, "datetime"), None);
        if let Some(meaning) = meaning {
            assert_eq!(tree.tagged(0, "time"), [stamp]);
            assert_eq!(
                tree.attribute(stamp, "data-timestamp-ms"),
                Some("1799999999123")
            );
            let label = format!("{meaning}; date and time formatting unavailable");
            assert_eq!(tree.attribute(stamp, "aria-label"), Some(label.as_str()));
            assert_eq!(tree.attribute(stamp, "title"), Some(label.as_str()));
        } else {
            assert!(tree.tagged(0, "span").contains(&stamp));
            assert_eq!(
                tree.attribute(stamp, "aria-label"),
                Some("Time unavailable")
            );
            assert_eq!(tree.attribute(stamp, "data-timestamp-ms"), None);
        }
    }
}

#[test]
fn first_upload_waits_for_its_image_id() {
    let mut composer = Composer {
        writable: true,
        can_send: false,
        uploading: false,
        images: Vec::new(),
        outbox: Vec::new(),
        error: None,
        preview: None,
        preview_id: None,
        commands: None,
        settings: None,
    };
    let previous = composer.images.last().map(|i| i.id);
    assert_eq!(
        UploadResult::observe(&composer, previous),
        UploadResult::Pending
    );
    composer.images.push(Image {
        id: 1,
        name: "upload.png".into(),
    });
    assert_eq!(
        UploadResult::observe(&composer, previous),
        UploadResult::Attached(1)
    );
}

#[test]
fn pending_file_state_survives_an_input_remount_but_not_a_binding_change() {
    use super::composer::Dock;
    use std::rc::{Rc, Weak};

    fn view(generation: u64) -> ThreadView {
        ThreadView {
            target: AgentKey {
                host: "host".into(),
                pane: "pane".into(),
            },
            generation,
            availability: Availability::Current,
            header: None,
            history: None,
            history_detail: None,
            live_edge: None,
            now: None,
            composer: None,
        }
    }

    #[component]
    fn FirstLayout(target: AgentKey) -> Element {
        let screen = crate::home::use_screen();
        use_hook(move || {
            let handle = consume_context::<Weak<()>>().upgrade().unwrap();
            screen.thread.files.start_read(async move {
                std::future::pending::<()>().await;
                drop(handle);
            });
        });
        rsx! { Dock { target, now: false } }
    }

    let handle = Rc::new(());
    let mut dom = VirtualDom::new(|| {
        use_context_provider(|| {
            let thread = ThreadRegions::new();
            thread.update(Some(view(1)), None, true);
            Screen::new(
                HomeRegions::new(),
                InboxRegions::new(),
                thread,
                crate::TeamRegions::new(),
                crate::LeadRegions::default(),
                Callback::new(|_| {}),
            )
        });
        let resized = use_context_provider(|| Signal::new(false));
        let target = view(1).target;
        rsx! {
            if resized() { Dock { target, now: false } }
            else { FirstLayout { target } }
        }
    })
    .with_root_context(Rc::downgrade(&handle));
    let mut tree = Tree::new();
    let busy = |tree: &Tree| tree.attribute(tree.tagged(0, "form")[0], "aria-busy") == Some("true");
    dom.rebuild(&mut tree);
    assert!(busy(&tree));

    dom.in_scope(ScopeId::APP, || consume_context::<Signal<bool>>().set(true));
    dom.render_immediate(&mut tree);
    assert!(busy(&tree), "the new input must still see the pending read");
    assert_eq!(
        Rc::strong_count(&handle),
        2,
        "unmount must not cancel the read"
    );

    dom.in_scope(ScopeId::APP, || {
        consume_context::<Screen>()
            .thread
            .update(Some(view(2)), None, true)
    });
    dom.render_immediate(&mut tree);
    assert!(!busy(&tree));
    assert_eq!(
        Rc::strong_count(&handle),
        1,
        "rebinding must cancel the read"
    );
}

#[test]
fn message_shortcuts_leave_newlines_composition_and_modified_arrows_to_the_field() {
    let enter = Key::Named(NamedKey::Enter);
    assert_eq!(
        shortcut(&enter, Modifiers::empty(), false),
        Some(Shortcut::Send)
    );
    assert_eq!(shortcut(&enter, Modifiers::SHIFT, false), None);
    assert_eq!(shortcut(&enter, Modifiers::empty(), true), None);
    for (key, earlier) in [(NamedKey::ArrowUp, true), (NamedKey::ArrowDown, false)] {
        let key = Key::Named(key);
        assert_eq!(
            shortcut(&key, Modifiers::empty(), false),
            Some(Shortcut::Recall(earlier))
        );
        assert_eq!(shortcut(&key, Modifiers::SHIFT, false), None);
        assert_eq!(shortcut(&key, Modifiers::empty(), true), None);
    }
}
