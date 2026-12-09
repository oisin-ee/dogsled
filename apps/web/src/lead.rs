//! The frame reports visible lead controls. Only browser gestures dispatch draft or control writes.
use crate::{
    home::{RequestAlert, Screen, error_view, set, use_screen},
    menus::{Overlay, Overlays},
    routes::{LeadTab, Route},
};
use dioxus::prelude::*;
use dogsled_core::app::{
    AgentKey, Event,
    lead::{
        self, Composer, Demand, DraftIntent, Failure, MetricsView, ReadyLead, SessionSettings,
        StartView, Switch,
    },
};

pub(crate) mod composer;
pub(crate) mod metrics;
pub(crate) mod opening;
pub(crate) mod picker;
pub(crate) mod switches;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Default)]
pub struct LeadRegions {
    identity: Signal<Option<u64>>,
    composer: Signal<Option<Composer>>,
    pub(crate) opening: Signal<Option<StartView>>,
    ready: Signal<Vec<ReadyLead>>,
    settings: Signal<Option<SessionSettings>>,
    agent_switch: Signal<Option<Switch>>,
    fleet_switch: Signal<Option<Switch>>,
    metrics: Signal<Option<MetricsView>>,
}
impl LeadRegions {
    pub fn update(mut self, mut view: Option<lead::View>) {
        set(&mut self.identity, view.as_ref().map(|v| v.identity));
        set(
            &mut self.composer,
            view.as_mut().and_then(|v| v.composer.take()),
        );
        set(
            &mut self.opening,
            view.as_mut().and_then(|v| v.opening.take()),
        );
        set(
            &mut self.settings,
            view.as_mut().and_then(|v| v.settings.take()),
        );
        set(
            &mut self.agent_switch,
            view.as_mut().and_then(|v| v.agent_switch.take()),
        );
        set(
            &mut self.fleet_switch,
            view.as_mut().and_then(|v| v.fleet_switch.take()),
        );
        set(
            &mut self.ready,
            view.as_mut()
                .map(|v| std::mem::take(&mut v.ready))
                .unwrap_or_default(),
        );
        set(&mut self.metrics, view.and_then(|v| v.metrics));
    }
}

fn visible(
    route: &Route,
    phone: bool,
    overlay: Option<Overlay>,
    controls: Option<AgentKey>,
) -> Demand {
    Demand {
        composer: matches!(route, Route::New {})
            || matches!(route, Route::Home { query } if query.route().is_none()),
        opening: match route {
            Route::Start { id } => id.parse().ok(),
            _ => None,
        },
        agent: controls,
        fleet: !phone || overlay == Some(Overlay::BarMenu),
        metrics: matches!(route, Route::Metrics {}),
    }
}

pub(crate) fn use_visibility(route: Route, phone: bool, overlays: Overlays) {
    let screen = use_screen();
    let demand = use_memo(use_reactive!(|route, phone| {
        let overlay = [Overlay::BarMenu, Overlay::ThreadMenu, Overlay::Hosts]
            .into_iter()
            .find(|o| overlays.is_open(*o));
        let agent = (|| {
            let (host, pane, tab, question) = match &route {
                Route::Lead { host, pane } => (host, pane, LeadTab::Chat, false),
                Route::LeadPanel { host, pane, tab } => (host, pane, *tab, false),
                Route::Question { host, pane, .. } => (host, pane, LeadTab::Chat, true),
                _ => return None,
            };
            let resolved = match &route {
                Route::Question { id, .. } if pane.is_empty() => {
                    crate::inbox::question_pane(screen.inbox.detail.read().as_ref(), host, Some(id))
                }
                _ => None,
            };
            let pane = resolved.as_ref().unwrap_or(pane);
            let selected = screen.inbox.selection.read();
            let target = selected
                .as_ref()
                .filter(|k| k.host == *host && k.pane == *pane)?;
            if !question
                && screen.review.detail.read().as_ref().is_some_and(|r| {
                    !r.recorded
                        && r.control.key.host == *host
                        && r.pane.as_ref() == Some(&target.pane)
                })
            {
                return None;
            }
            let dock = screen.team.status_only.read().is_none()
                && (tab == LeadTab::Todos
                    || tab == LeadTab::Chat
                        && !crate::inbox::takes_chat(
                            screen.inbox.detail.read().as_ref(),
                            target,
                            question,
                        ));
            let recorded = screen.thread.generation(target).is_some()
                && screen
                    .thread
                    .header
                    .read()
                    .as_ref()
                    .is_some_and(|h| matches!(h.harness.as_deref(), Some("claude" | "codex")));
            (!phone
                || overlay == Some(Overlay::ThreadMenu)
                || (dock || recorded) && overlay.is_none())
            .then(|| target.clone())
        })();
        visible(&route, phone, overlay, agent)
    }));
    use_effect(move || screen.send(Event::Lead(lead::Event::Observe(demand()))));
}

#[derive(Clone, Copy, PartialEq)]
struct Draft {
    identity: u64,
    revision: u64,
}
impl Draft {
    fn edit(self, screen: Screen, intent: DraftIntent) {
        screen.send(Event::Lead(lead::Event::Draft {
            identity: self.identity,
            revision: self.revision,
            intent,
        }));
    }
}
#[component]
fn Problem(error: Failure) -> Element {
    let v = match &error {
        Failure::Common(e) => error_view(e),
        Failure::Unpublished(v) | Failure::Refused(v) | Failure::Busy(v) | Failure::Timeout(v) => v,
    };
    rsx! { RequestAlert { view: v.clone() } }
}
