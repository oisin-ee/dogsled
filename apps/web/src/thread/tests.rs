use super::composer::{Shortcut, shortcut};
use dioxus::prelude::{Key, Modifiers, NamedKey};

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
