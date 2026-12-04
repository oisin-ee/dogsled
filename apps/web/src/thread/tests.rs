use super::composer::{Shortcut, UploadResult, shortcut};
use dioxus::prelude::{Key, Modifiers, NamedKey};
use dogsled_core::app::thread::{Composer, Image};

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
