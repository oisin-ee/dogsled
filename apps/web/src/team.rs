//! The frame reports one visible team region. Only the active body reads its signal;
//! member clocks and PR ages do not invalidate the header, Chat, or Home.
use crate::{
    home::{set, use_screen},
    routes::{LeadTab, Route},
};
use dioxus::prelude::*;
use dogsled_core::app::{
    AgentKey, Event,
    team::{self, Body, DropProgress, Owner, Panel, Region, StartProxy, StartView, TeamView},
};

mod decisions;
mod files;
mod members;
mod pulls;
pub(crate) mod repository;
#[cfg(test)]
mod tests;
mod todos;

#[derive(Clone, Copy)]
pub struct TeamRegions {
    pub(crate) owner: Signal<Option<Owner>>,
    pub(crate) status_only: Signal<Option<String>>,
    body: Signal<Option<Body>>,
    drops: Signal<Vec<DropProgress>>,
    starts: Signal<Vec<StartProxy>>,
    start: Signal<Option<StartView>>,
}
impl Default for TeamRegions {
    fn default() -> Self {
        Self::new()
    }
}
impl TeamRegions {
    pub fn new() -> Self {
        Self {
            owner: Signal::new(None),
            status_only: Signal::new(None),
            body: Signal::new(None),
            drops: Signal::new(Vec::new()),
            starts: Signal::new(Vec::new()),
            start: Signal::new(None),
        }
    }
    pub fn update(mut self, view: Option<TeamView>) {
        let (owner, status, body, drops, starts, start) = match view {
            Some(TeamView::Detail {
                owner,
                status_only,
                body,
            }) => (owner, status_only, Some(body), Vec::new(), Vec::new(), None),
            Some(TeamView::Home { drops, starts }) => (None, None, None, drops, starts, None),
            Some(TeamView::Start(s)) => (None, None, None, Vec::new(), Vec::new(), Some(s)),
            None => Default::default(),
        };
        set(&mut self.owner, owner);
        set(&mut self.status_only, status);
        set(&mut self.body, body);
        set(&mut self.drops, drops);
        set(&mut self.starts, starts);
        set(&mut self.start, start);
    }
}

pub(crate) fn detail_tab(tab: LeadTab, wide: bool) -> LeadTab {
    if wide && tab == LeadTab::Chat {
        LeadTab::Todos
    } else {
        tab
    }
}

fn visible(route: &Route, wide: bool, selected: Option<&AgentKey>, review_open: bool) -> Region {
    let (host, pane, tab) = match route {
        Route::Home { query } if query.route().is_none() => return Region::Home,
        Route::Start { id } => return id.parse().map_or(Region::Hidden, Region::Start),
        Route::LeadPanel { host, pane, tab } => (host, pane, *tab),
        Route::Lead { host, pane } | Route::Question { host, pane, .. } => {
            (host, pane, LeadTab::Chat)
        }
        _ => return Region::Hidden,
    };
    let Some(target) = selected.filter(|k| &k.host == host && &k.pane == pane && !pane.is_empty())
    else {
        return Region::Hidden;
    };
    if review_open {
        return Region::Hidden;
    }
    let panel = match detail_tab(tab, wide) {
        LeadTab::Chat => Panel::Chat,
        LeadTab::Todos => Panel::Todos,
        LeadTab::Team => Panel::Team,
        LeadTab::Prs => Panel::Pulls,
        LeadTab::Files => Panel::Files,
        LeadTab::Decisions => Panel::Decisions,
    };
    Region::Detail {
        target: target.clone(),
        panel,
    }
}

pub(crate) fn use_visibility(route: Route, wide: bool) {
    let screen = use_screen();
    let region = use_memo(use_reactive!(|route, wide| {
        // A pane-less link has no visible agent until its own document resolves.
        let mut route = route;
        if let Route::Question { host, pane, id } = &mut route
            && pane.is_empty()
            && let Some(resolved) =
                crate::inbox::question_pane(screen.inbox.detail.read().as_ref(), host, Some(id))
        {
            *pane = resolved;
        }
        let selected = screen.inbox.selection.read();
        let review_open = !matches!(route, Route::Question { .. })
            && selected.as_ref().is_some_and(|k| {
                screen.review.detail.read().as_ref().is_some_and(|r| {
                    !r.recorded && r.control.key.host == k.host && r.pane.as_ref() == Some(&k.pane)
                })
            });
        visible(&route, wide, selected.as_ref(), review_open)
    }));
    use_effect(move || screen.send(Event::Team(team::Event::Observe { region: region() })));
}

#[component]
pub(crate) fn PanelBody(tab: LeadTab, target: AgentKey) -> Element {
    let screen = use_screen();
    if screen.inbox.selection.read().as_ref() != Some(&target) {
        return rsx! {};
    }
    match (tab, screen.team.body.read().as_ref()) {
        (LeadTab::Team, Some(Body::Team(v))) => {
            rsx! { members::MembersPanel { view: v.clone(), target } }
        }
        (LeadTab::Prs, Some(Body::Pulls(v))) => rsx! { pulls::PullsPanel { view: v.clone() } },
        (LeadTab::Files, Some(Body::Files(v))) => rsx! { files::FilesPanel { view: v.clone() } },
        (LeadTab::Todos, Some(Body::Todos(v))) => rsx! { todos::TodosPanel { view: v.clone() } },
        (LeadTab::Decisions, Some(Body::Decisions(v))) => {
            rsx! { decisions::DecisionsPanel { view: v.clone() } }
        }
        _ => rsx! {},
    }
}
