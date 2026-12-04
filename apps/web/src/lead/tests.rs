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
fn hidden_bar_and_sidebar_do_not_demand_fleet_or_home() {
    assert_eq!(
        visible(&Route::Metrics {}, true, None, None),
        Demand {
            metrics: true,
            ..Default::default()
        }
    );
    assert_eq!(
        visible(&Route::home(), true, Some(Overlay::BarMenu), None),
        Demand {
            composer: true,
            fleet: true,
            ..Default::default()
        }
    );
    assert_eq!(
        visible(&Route::Start { id: "19".into() }, false, None, None),
        Demand {
            opening: Some(19),
            fleet: true,
            ..Default::default()
        }
    );
}
