use super::*;

#[test]
fn demand_follows_the_visible_tab_not_the_sidebar_or_mounted_slots() {
    let target = AgentKey {
        host: "peer".into(),
        pane: "worker".into(),
    };
    let region = |panel| Region::Detail {
        target: target.clone(),
        panel,
    };
    let route = |tab| Route::lead(target.host.clone(), target.pane.clone(), tab);
    let observe = |route: &Route, wide| visible(route, wide, Some(&target), false);
    assert_eq!(observe(&route(LeadTab::Chat), false), region(Panel::Chat));
    assert_eq!(observe(&route(LeadTab::Chat), true), region(Panel::Todos));
    for wide in [false, true] {
        let decisions = route(LeadTab::Decisions);
        assert_eq!(observe(&decisions, wide), region(Panel::Decisions));
        assert_eq!(
            visible(&decisions, wide, Some(&target), true),
            Region::Hidden
        );
        assert_eq!(visible(&decisions, wide, None, false), Region::Hidden);
        assert_eq!(observe(&Route::Metrics {}, wide), Region::Hidden);
        assert_eq!(observe(&Route::New {}, wide), Region::Hidden);
        assert_eq!(observe(&Route::home(), wide), Region::Home);
        assert_eq!(
            observe(&Route::Start { id: "9".into() }, wide),
            Region::Start(9)
        );
    }
}
