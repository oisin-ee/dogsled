//! Presentation and explicit owner actions for the selected native session. F1 alone
//! accepts transcript updates; observations here never open a subscription.
mod actions;
pub(in crate::app) use actions::title;
mod activity;
pub(in crate::app) use activity::{asked, now as now_view};
mod commands;
mod composer;
mod history;
#[cfg(test)]
mod tests;

pub use ThreadEvent as Event;
pub use ThreadIntent as Intent;
pub use ThreadRegion as Region;

use super::{
    AgentKey, Effect, Entrance, Event as AppEvent, Model,
    draft::{self, Key},
    media, render,
};
use crate::{
    live::Freshness,
    region::{RequestError, ViewError},
    request_failure::RequestFailure,
};
use crux_core::Command;
use dogsled_contract::{
    NoError,
    agents::DetailSession,
    endpoints::{AgentPath, BlockedNonReply, SettingsRefusal},
    models::AgentSettings,
};
use facet::Facet;
use serde::{Deserialize, Serialize};

pub use super::command_menu::{CommandChoice, CommandKind, CommandMenu, CommandNotice};
pub(super) use actions::file_capture;
pub use actions::{Action, Header, RestartNotice};
pub use activity::{LiveEdge, Now, RunningCall};
pub use composer::{Composer, Delivery, Outgoing};
pub use draft::Image;
pub use history::{
    Anchor, Field, Fold, HistoryDetail, HistoryPage, HistoryRow, Record, Tool, Window,
};

type Cmd = Command<Effect, AppEvent>;
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum ThreadRegion {
    Header,
    History,
    Composer,
    Now,
}

#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum ThreadEvent {
    Observe {
        target: Option<AgentKey>,
        regions: Vec<Region>,
    },
    Act {
        generation: u64,
        intent: Intent,
    },
    #[serde(skip)]
    #[facet(skip)]
    Completed {
        #[facet(opaque)]
        stamp: Stamp,
        #[facet(opaque)]
        result: Box<Completion>,
    },
}

#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum ThreadIntent {
    Page(Anchor),
    Latest,
    EditDraft(String),
    AppendQuote(String),
    Recall {
        earlier: bool,
    },
    AttachImage {
        content_type: String,
        bytes: Vec<u8>,
    },
    RemoveImage {
        id: u64,
    },
    Preview {
        id: Option<u64>,
    },
    Send {
        revision: u64,
    },
    Action(Action),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Stamp {
    key: Key,
    generation: u64,
    selection: u64,
    identity: u64,
    credential: u64,
    id: u64,
}
impl Stamp {
    fn current(&self, model: &Model) -> bool {
        model.thread.key() == Some(&self.key)
            && model.thread.binding_generation == self.generation
            && model.session.identity() == self.credential
    }
}

#[derive(Clone)]
pub enum Completion {
    Prompt(Result<(), RequestFailure<BlockedNonReply>>),
    Uploaded(Result<String, RequestFailure<NoError>>),
    Preview(media::Fetched),
    Action(Action, Result<(), RequestFailure<NoError>>),
    Restart(Result<(), RequestFailure<dogsled_contract::endpoints::RestartError>>),
    Files(Result<dogsled_contract::files::FilesState, RequestFailure<NoError>>),
    Commands(Result<AgentSettings, RequestFailure<SettingsRefusal>>),
}
fn completed(stamp: Stamp, result: Completion) -> AppEvent {
    AppEvent::Thread(Event::Completed {
        stamp,
        result: Box::new(result),
    })
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadView {
    pub target: AgentKey,
    pub generation: u64,
    pub availability: Availability,
    pub header: Option<Header>,
    pub history: Option<HistoryPage>,
    pub history_detail: Option<HistoryDetail>,
    pub live_edge: Option<LiveEdge>,
    pub now: Option<Now>,
    pub composer: Option<Composer>,
}
/// The live reader reports only that the read failed. Its next update recovers the history.
pub const HISTORY_READ_FAILURE: &str =
    "The live reader could not read this conversation. Waiting for the next history update.";

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Availability {
    Loading,
    Missing,
    Current,
    Disconnected,
    HistoryUnavailable,
    LastKnown,
}

// Changes to any of these retire controls, but do not discard the session's draft.
#[derive(PartialEq, Eq)]
struct Binding {
    selection: u64,
    key: Key,
    writable: bool,
    credential: u64,
}

/// A reader gap is reported for a live subscription, not a native session. Bind it at
/// receipt so a replacement occupant at the same pane never inherits its notice.
#[derive(Default)]
struct HistoryReader {
    frame: u64,
    failed_for: Option<(u64, Option<DetailSession>)>,
}

impl HistoryReader {
    fn observe(&mut self, frame: u64, selection: &crate::live::Selection) -> bool {
        let was_failed = self.failed_for.is_some();
        if self.frame != frame {
            self.frame = frame;
            self.failed_for = selection
                .transcript_unavailable
                .then(|| (selection.id, selection.session.clone()));
        } else if let Some((id, session)) = &mut self.failed_for {
            if *id != selection.id || (session.is_some() && *session != selection.session) {
                self.failed_for = None;
            } else if session.is_none() {
                session.clone_from(&selection.session);
            }
        }
        was_failed != self.failed_for.is_some()
    }
}

#[derive(Default)]
pub(crate) struct State {
    target: Option<AgentKey>,
    regions: Vec<Region>,
    bound: Option<Binding>,
    generation: u64,
    serial: u64,
    identity: u64,
    history: history::State,
    reader: HistoryReader,
    activity: activity::State,
    composer: composer::State,
    commands: commands::State,
    actions: actions::State,
    now_ms: Option<u64>,
    pub(crate) agent_frame: u64,
    pub(crate) history_frame: u64,
    // Unlike the displayed control generation, resizing the same Chat does not retire issued work.
    binding_generation: u64,
}
impl State {
    pub(super) fn clear(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            serial: self.serial,
            identity: self.identity.wrapping_add(1),
            now_ms: self.now_ms,
            ..Self::default()
        };
    }
    pub(super) const fn generation(&self) -> u64 {
        self.generation
    }
    pub(super) fn key(&self) -> Option<&Key> {
        self.bound.as_ref().map(|binding| &binding.key)
    }
    fn wants(&self, region: Region) -> bool {
        self.target.is_some() && self.regions.contains(&region)
    }
    fn stamp(&mut self, key: Key, credential: u64) -> Stamp {
        self.serial = self.serial.wrapping_add(1);
        Stamp {
            id: self.serial,
            generation: self.binding_generation,
            selection: self.bound.as_ref().map_or(0, |b| b.selection),
            identity: self.identity,
            key,
            credential,
        }
    }
    pub(crate) fn activity_frame(
        &mut self,
        subscription: u64,
        view: Option<&dogsled_contract::agents::ActivityView>,
        pane: &str,
        selected: Option<&dogsled_contract::agents::DetailSession>,
    ) {
        self.activity
            .receive(subscription, view, pane, selected, self.now_ms);
    }
}
fn path(key: &Key) -> AgentPath {
    AgentPath {
        host: key.target.host.clone(),
        pane: key.target.pane.clone(),
    }
}
pub(super) fn connected(model: &Model, target: &AgentKey) -> bool {
    super::admitted(model)
        && model.live.publications.lanes.board == Freshness::Current
        && super::reachable(model, &target.host)
}
pub(super) fn healthy(model: &Model, key: &Key) -> bool {
    connected(model, &key.target)
        && super::team::status_only(model, &key.target).is_none()
        && super::inventory(model, &key.target).is_some()
        && super::detail_session(model, &key.target) == Some(&key.session)
        // If a conversation reset identifies a different occupant before the next agent
        // frame, neither the old detail nor the replacement transcript authorizes a write.
        && model.live.selection()
            .and_then(|address| model.live.conversations.session(address))
            .is_none_or(|session| session == key.session)
}
fn coarse<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a str> {
    super::selected_event(model, target)
        .and_then(|e| e.state.as_deref())
        .or_else(|| super::inventory(model, target).map(|a| a.state.as_str()))
}
fn blocked(model: &Model, target: &AgentKey) -> bool {
    super::inbox::resolve::blocked(model, target)
        || model.thread.key().is_some_and(|key| {
            key.target == *target
                && model.thread.composer.refused_at(
                    key,
                    model.live.selection.id,
                    model.thread.agent_frame,
                )
        })
}
/// A write never offers automatic retry. Common failure cases remain distinct even
/// when the safest owner instruction is the same for several of them.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum ThreadError {
    Common(RequestError),
    BlockedNonReply(ViewError),
    NotSent(ViewError),
}
fn write_error<D>(
    failure: RequestFailure<D>,
    title: &str,
    unknown: &str,
    declared: impl FnOnce(D) -> ThreadError,
) -> ThreadError {
    super::owner_error(
        failure,
        title,
        "The service refused the request. Nothing was sent.",
        unknown,
        declared,
    )
}
impl From<RequestError> for ThreadError {
    fn from(error: RequestError) -> Self {
        Self::Common(error)
    }
}
fn refusal<D>(model: &mut Model, stamp: &Stamp, failure: &RequestFailure<D>) -> Option<Cmd> {
    if stamp.identity != model.thread.identity {
        return None;
    }
    super::session::auth_refusal(&model.session, stamp.credential, failure)
        .map(|f| super::session::refused(model, f))
}

pub(crate) fn sync(model: &mut Model) -> Cmd {
    let thread = &mut model.thread;
    if thread
        .reader
        .observe(thread.history_frame, &model.live.selection)
    {
        thread.generation = thread.generation.wrapping_add(1);
    }
    let selected = model.live.selection().map(AgentKey::from);
    actions::observe_inventory(model, selected.as_ref());
    let bound = selected.as_ref().and_then(|target| {
        if model.session.entrance != Entrance::Portal || !model.live.selection.confirmed {
            return None;
        }
        let session = super::selected_session(model, target)
            .or_else(|| model.live.selected_history().map(|h| h.session.as_str()))?;
        if session.trim().is_empty() {
            return None;
        }
        let key = Key {
            target: target.clone(),
            session: session.to_owned(),
        };
        let writable = healthy(model, &key);
        Some(Binding {
            selection: model.live.selection.id,
            key,
            writable,
            credential: model.session.identity(),
        })
    });
    if model.thread.target != selected {
        model.thread.target = None;
        model.thread.regions.clear();
    }
    if model.thread.bound != bound {
        if let Some(old) = &model.thread.bound {
            match &bound {
                Some(new) if old.key == new.key => {
                    if old.writable && !new.writable {
                        model.thread.activity.invalidate();
                    }
                }
                _ => model.thread.activity = activity::State::default(),
            }
        }
        model.thread.bound = bound;
        model.thread.binding_generation = model.thread.binding_generation.wrapping_add(1);
        model.thread.generation = model.thread.generation.wrapping_add(1);
        model.thread.history.reset();
    }
    composer::invalidate(model);
    history::sync(model);
    actions::sync_files(model)
        .and(composer::sync_preview(model))
        .and(commands::sync(model))
}
pub(in crate::app) fn settings_target(model: &Model) -> Option<&AgentKey> {
    model
        .thread
        .wants(Region::Composer)
        .then_some(model.thread.target.as_ref())
        .flatten()
}

pub(crate) fn clock(model: &mut Model, now: u64) -> Cmd {
    if model.thread.now_ms.is_some_and(|last| last >= now) {
        return Cmd::done();
    }
    model.thread.now_ms = Some(now);
    if model.thread.wants(Region::Now)
        || model.thread.wants(Region::History)
        || model.thread.wants(Region::Header)
    {
        render()
    } else {
        Cmd::done()
    }
}
pub(crate) fn update(model: &mut Model, event: Event) -> Cmd {
    match event {
        Event::Observe { target, regions } => {
            if target.is_some() && target != model.live.selection().map(AgentKey::from) {
                return Cmd::done();
            }
            if (model.thread.target.as_ref(), &model.thread.regions) == (target.as_ref(), &regions)
            {
                return Cmd::done();
            }
            model.thread.target = target;
            model.thread.regions = regions;
            model.thread.generation = model.thread.generation.wrapping_add(1);
            render()
        }
        Event::Act { generation, intent }
            if model.thread.generation == generation && model.thread.target.is_some() =>
        {
            if let Intent::Action(action) = intent
                && model.thread.wants(Region::Header)
            {
                return actions::act(model, action);
            }
            let Some(key) = model.thread.key().cloned() else {
                return Cmd::done();
            };
            match intent {
                Intent::Latest | Intent::Page(_) if model.thread.wants(Region::History) => {
                    history::navigate(model, intent)
                }
                intent
                    if model.thread.wants(Region::Composer) && composer::writable(model, &key) =>
                {
                    composer::act(model, key, intent)
                }
                _ => Cmd::done(),
            }
        }
        Event::Completed { stamp, result } => match *result {
            Completion::Prompt(result) => composer::sent(model, &stamp, result),
            Completion::Uploaded(result) => composer::uploaded(model, &stamp, result),
            Completion::Preview(result) => composer::previewed(model, &stamp, result),
            Completion::Action(action, result) => actions::finished(model, &stamp, action, result),
            Completion::Restart(result) => actions::restarted(model, &stamp, result),
            Completion::Files(result) => actions::files(model, &stamp, result),
            Completion::Commands(result) => commands::received(model, &stamp, result),
        },
        Event::Act { .. } => Cmd::done(),
    }
}
pub(crate) fn view(model: &Model) -> Option<ThreadView> {
    let s = &model.thread;
    let target = s.target.as_ref()?;
    if model.session.entrance != Entrance::Portal || s.regions.is_empty() {
        return None;
    }
    let retained = model.live.selected_history().is_some();
    let availability = if !connected(model, target) {
        if retained {
            Availability::LastKnown
        } else {
            Availability::Disconnected
        }
    } else if super::inventory(model, target).is_none() {
        Availability::Missing
    } else if s.reader.failed_for.is_some() {
        Availability::HistoryUnavailable
    } else if retained && !model.live.selection.transcript_current {
        Availability::LastKnown
    } else if retained {
        Availability::Current
    } else {
        Availability::Loading
    };
    Some(ThreadView {
        target: target.clone(),
        generation: s.generation,
        availability,
        header: s
            .wants(Region::Header)
            .then(|| actions::header(model, target)),
        history: s.history.page.clone(),
        history_detail: s.history.detail.clone(),
        live_edge: s
            .wants(Region::History)
            .then(|| activity::edge(model))
            .flatten(),
        now: s.wants(Region::Now).then(|| activity::now(model, target)),
        composer: s.wants(Region::Composer).then(|| composer::view(model)),
    })
}
