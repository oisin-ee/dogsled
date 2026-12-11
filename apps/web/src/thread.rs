//! The selected session's visible regions. Selection belongs to the existing inbox/router adapter.
use crate::{
    components::item::{Item, ItemContent, ItemDescription, ItemTitle, ItemVariant},
    home::{Alert, Screen, Status, error_view, set, use_screen},
    routes::Route,
};
use dioxus::prelude::*;
use dogsled_core::app::{
    AgentKey, Event,
    thread::{
        Action, Availability, Composer, Event as ThreadEvent, Header, HistoryDetail, HistoryPage,
        Intent, LiveEdge, Now, Outgoing, Region, RestartNotice, ThreadError, ThreadView,
    },
};

pub(crate) mod activity;
pub(crate) mod ask_card;
pub(crate) mod composer;
mod events;
#[cfg(test)]
mod tests;
pub(crate) mod timeline;

#[derive(Clone, Copy)]
pub struct ThreadRegions {
    pub(crate) binding: Signal<Option<(AgentKey, u64)>>,
    availability: Signal<Option<Availability>>,
    pub(crate) header: Signal<Option<Header>>,
    history: Signal<Option<HistoryPage>>,
    detail: Signal<Option<HistoryDetail>>,
    edge: Signal<Option<LiveEdge>>,
    now: Signal<Option<Now>>,
    composer: Signal<Option<Composer>>,
    files: composer::DraftFiles,
    outbox: Signal<Vec<Outgoing>>,
    closed: Signal<Option<AgentKey>>,
    /// The unsent message of the selected session, which ask notes can also quote into.
    pub draft: Signal<Option<dogsled_core::app::MessageDraft>>,
}
impl Default for ThreadRegions {
    fn default() -> Self {
        Self::new()
    }
}
impl ThreadRegions {
    pub fn new() -> Self {
        Self {
            binding: Signal::new(None),
            availability: Signal::new(None),
            header: Signal::new(None),
            history: Signal::new(None),
            detail: Signal::new(None),
            edge: Signal::new(None),
            now: Signal::new(None),
            composer: Signal::new(None),
            files: composer::DraftFiles::new(),
            outbox: Signal::new(Vec::new()),
            draft: Signal::new(None),
            closed: Signal::new(None),
        }
    }
    pub fn update(
        mut self,
        mut view: Option<ThreadView>,
        selected: Option<&AgentKey>,
        admitted: bool,
    ) {
        // S4-A clears the selection on an accepted Close of this exact native instance.
        if !admitted {
            set(&mut self.closed, None);
        } else if view.is_none()
            && selected.is_none()
            && self
                .header
                .peek()
                .as_ref()
                .is_some_and(|h| h.pending == Some(Action::Close))
        {
            let closed = self.binding.peek().as_ref().map(|(key, _)| key.clone());
            set(&mut self.closed, closed);
        }
        let binding = view.as_ref().map(|v| (v.target.clone(), v.generation));
        if *self.binding.peek() != binding {
            self.files.clear();
            self.binding.set(binding);
        }
        set(
            &mut self.availability,
            view.as_ref().map(|v| v.availability),
        );
        set(
            &mut self.header,
            view.as_mut().and_then(|v| v.header.take()),
        );
        set(
            &mut self.history,
            view.as_mut().and_then(|v| v.history.take()),
        );
        set(
            &mut self.detail,
            view.as_mut().and_then(|v| v.history_detail.take()),
        );
        set(
            &mut self.edge,
            view.as_mut().and_then(|v| v.live_edge.take()),
        );
        set(&mut self.now, view.as_mut().and_then(|v| v.now.take()));
        let mut composer = view.and_then(|v| v.composer);
        set(
            &mut self.outbox,
            composer
                .as_mut()
                .map_or_else(Vec::new, |c| std::mem::take(&mut c.outbox)),
        );
        set(&mut self.composer, composer);
    }
    pub(crate) fn generation(self, key: &AgentKey) -> Option<u64> {
        self.binding
            .read()
            .as_ref()
            .filter(|(k, _)| k == key)
            .map(|(_, g)| *g)
    }
}

pub(crate) fn act(screen: Screen, generation: u64, intent: Intent) {
    screen.send(Event::Thread(ThreadEvent::Act { generation, intent }));
}

/// Report only the regions the frame actually draws, after S2 has selected the route.
pub(crate) fn use_visibility(route: Route, wide: bool) {
    use crate::{inbox, routes::LeadTab};
    let screen = use_screen();
    let demand = use_memo(use_reactive!(|route, wide| {
        let none = (None, Vec::new());
        let (host, pane, tab) = match &route {
            Route::Lead { host, pane } => (host, pane, LeadTab::Chat),
            Route::LeadPanel { host, pane, tab } => (host, pane, *tab),
            Route::Ask { host, pane, .. } => (host, pane, LeadTab::Chat),
            _ => return none,
        };
        let Some(target) = screen
            .inbox
            .selection
            .read()
            .clone()
            .filter(|k| &k.host == host && (pane.is_empty() || &k.pane == pane))
        else {
            return none;
        };
        if matches!(route, Route::Ask { .. }) || ask_card::full_page(screen, &target).is_some() {
            return (Some(target), vec![Region::Header]);
        }
        let chat = (wide || tab == LeadTab::Chat)
            && !inbox::takes_chat(screen.inbox.detail.read().as_ref(), &target);
        let mut regions = vec![Region::Header];
        let dock = chat || !wide && tab == LeadTab::Todos;
        if wide || dock {
            regions.push(Region::Now);
        }
        if chat {
            regions.push(Region::History);
        }
        if dock {
            regions.push(Region::Composer);
        }
        (Some(target), regions)
    }));
    use_effect(move || {
        let (target, regions) = demand();
        screen.send(Event::Thread(ThreadEvent::Observe { target, regions }));
    });
}

pub(crate) fn use_closed_route() {
    let screen = use_screen();
    let nav = use_navigator();
    let router = router();
    let mut closed = screen.thread.closed;
    use_effect(move || {
        let Some(key) = closed() else { return };
        closed.set(None);
        let same = match router.current::<Route>() {
            Route::Lead { host, pane } | Route::LeadPanel { host, pane, .. } => {
                host == key.host && pane == key.pane
            }
            _ => false,
        };
        if same && screen.inbox.selection.peek().is_none() {
            nav.replace(Route::home());
        }
    });
}

pub(crate) fn action(screen: Screen, generation: u64, which: Action) {
    if which != Action::Close
        || web_sys::window().is_some_and(|w| {
            w.confirm_with_message("Close this agent’s terminal session?")
                .unwrap_or(false)
        })
    {
        act(screen, generation, Intent::Action(which));
    }
}

/// Where the agent's restart is. A failure keeps its cause, the end of Pi's output, and the
/// command that resumes the session by hand. Restart session retries it.
#[component]
pub(crate) fn Restarting(notice: RestartNotice) -> Element {
    if notice.resume.is_none() {
        return rsx! { Status { class: "restart-notice", "{notice.title}" } };
    }
    rsx! {
        Item { class: "restart-notice", variant: ItemVariant::Outline, role: "alert",
            ItemContent {
                ItemTitle { strong { "{notice.title}" } }
                if let Some(cause) = &notice.cause { ItemDescription { "{cause}" } }
                if let Some(resume) = &notice.resume {
                    div { class: "restart-resume",
                        span { "Resume by hand:" }
                        code { tabindex: "0", "{resume}" }
                    }
                }
                // The newest lines stay in view; earlier ones scroll.
                if let Some(output) = &notice.output {
                    pre { class: "restart-output", aria_label: "Pi's output", tabindex: "0", span { "{output}" } }
                }
            }
        }
    }
}

#[component]
pub(crate) fn Failure(error: ThreadError) -> Element {
    let view = match &error {
        ThreadError::Common(e) => error_view(e),
        ThreadError::BlockedNonReply(v) | ThreadError::NotSent(v) => v,
    };
    rsx! {
        Alert {
            "{view.title}"
            if let Some(text) = &view.description {
                " {text}"
            }
        }
    }
}
