use super::*;

#[test]
fn demand_follows_the_visible_tab_not_the_sidebar_or_mounted_slots() {
    let target = AgentKey {
        host: "peer".into(),
        pane: "worker".into(),
    };
    let region = |panel, wide| {
        if wide {
            Region::WideDetail {
                target: target.clone(),
                panel,
            }
        } else {
            Region::Detail {
                target: target.clone(),
                panel,
            }
        }
    };
    let route = |tab| Route::lead(target.host.clone(), target.pane.clone(), tab);
    let observe = |route: &Route, wide| visible(route, wide, Some(&target), false);
    for wide in [false, true] {
        assert_eq!(
            observe(&route(LeadTab::Chat), wide),
            region(Panel::Chat, wide)
        );
        let decisions = route(LeadTab::Decisions);
        assert_eq!(observe(&decisions, wide), region(Panel::Decisions, wide));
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
