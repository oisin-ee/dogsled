use super::*;
use picker::{
    Navigation::{Choose, Highlight},
    navigate,
};

#[test]
fn no_crypto_keeps_the_opening_unsent() {
    assert_eq!(
        composer::submit(None, |_| panic!("start without entropy")),
        Err("Could not generate a lead request key.")
    );
}

#[test]
fn picker_enter_chooses_only_a_highlight_and_never_composition() {
    assert_eq!(
        navigate(&Key::Named(NamedKey::ArrowUp), None, 1000, false),
        Some(Highlight(999))
    );
    assert_eq!(
        navigate(&Key::Named(NamedKey::ArrowDown), Some(999), 1000, false),
        Some(Highlight(0))
    );
    assert_eq!(
        navigate(&Key::Named(NamedKey::Enter), Some(999), 1000, false),
        Some(Choose(Some(999)))
    );
    assert_eq!(
        navigate(&Key::Named(NamedKey::Enter), None, 1000, false),
        Some(Choose(None))
    );
    assert_eq!(
        navigate(&Key::Named(NamedKey::Enter), Some(0), 1, true),
        None
    );
}

#[test]
fn demand_tracks_the_route_and_visible_launch_composer() {
    assert_eq!(
        visible(&Route::Metrics {}, true, None),
        Demand {
            metrics: true,
            ..Default::default()
        }
    );
    for phone in [false, true] {
        assert_eq!(
            visible(&Route::Fleet {}, phone, None),
            Demand {
                fleet: true,
                ..Default::default()
            }
        );
        assert_eq!(
            visible(&Route::home(), phone, None),
            Demand {
                composer: !phone,
                ..Default::default()
            }
        );
        assert_eq!(
            visible(&Route::New {}, phone, None),
            Demand {
                composer: true,
                ..Default::default()
            }
        );
    }
    assert_eq!(
        visible(&Route::Start { id: "19".into() }, false, None),
        Demand {
            opening: Some(19),
            ..Default::default()
        }
    );
}
