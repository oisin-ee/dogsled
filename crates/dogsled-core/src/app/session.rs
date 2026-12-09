//! Device admission. Each `Start` retires the identity and issues a restore fence. The
//! shell answers once with `Session { start, credential }` for this origin (none on
//! loopback). A late or duplicate restore does nothing. Only a board read admits it.
//!
//! A new start or a refusal ends the identity: forget private state, close the stream
//! and advance the epoch. The shell aborts requests held under the old epoch. Never
//! log a request, response or frame. Only the shell stores or forgets the pairing.

use crux_core::Command;
use dogsled_contract::{BoardView, GetBoard, NoError};
use facet::Facet;
use serde::{Deserialize, Serialize};

use super::{BoardRegion, Effect, Event, Model, home, inbox, render, show_board};
use crate::{
    api_request::{self, ObservationStamp},
    live, messages,
    region::{Recovery, Region, RequestError, settle},
    request_failure::RequestFailure,
};

#[derive(Facet, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Entrance {
    #[default]
    Restoring,
    Checking,
    Portal,
    PairDevice,
    Denied,
    Unavailable,
}

/// Pairing links carry an opaque URL-safe token. Reject malformed storage before
/// constructing an HTTP header or a live frame.
pub fn valid_device_token(token: &str) -> bool {
    !token.is_empty()
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The fence of one board read.
#[derive(Clone, Copy)]
pub struct Read {
    id: u64,
    epoch: u64,
}

#[derive(Default)]
pub(crate) struct Session {
    api_url: String,
    epoch: u64,
    restoring: Option<u64>,
    token: Option<String>,
    reading: Option<u64>,
    reads: u64,
    pub(crate) entrance: Entrance,
}

impl Session {
    pub(crate) fn api_url(&self) -> &str {
        &self.api_url
    }
    pub(crate) fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }
    pub(super) const fn identity(&self) -> u64 {
        self.epoch
    }
    pub(super) const fn restore(&self) -> Option<u64> {
        self.restoring
    }
}

fn clear(model: &mut Model) -> Command<Effect, Event> {
    model.session.epoch = model.session.epoch.wrapping_add(1);
    model.session.token = None;
    model.session.reading = None;
    model.session.restoring = None;
    model.board = BoardRegion::default();
    let command = live::reset(model);
    home::clear(&mut model.home);
    inbox::clear(&mut model.inbox);
    super::ask::clear(&mut model.ask);
    super::review::clear(&mut model.review);
    model.drafts.clear();
    model.thread.clear();
    super::team::clear(model);
    model.lead = super::lead::State::default();
    home::project(model);
    command
}

fn teardown(model: &mut Model, entrance: Entrance, error: RequestError) -> Command<Effect, Event> {
    let command = clear(model);
    model.session.entrance = entrance;
    model.board = BoardRegion::Failed(error);
    command.and(render())
}

pub(crate) fn deny(model: &mut Model) -> Command<Effect, Event> {
    teardown(model, Entrance::Denied, messages::denied())
}

pub(crate) fn require_pair(model: &mut Model) -> Command<Effect, Event> {
    teardown(model, Entrance::PairDevice, messages::pair_device())
}

pub(crate) fn refused(
    model: &mut Model,
    failure: RequestFailure<NoError>,
) -> Command<Effect, Event> {
    match failure {
        RequestFailure::SignedOut { .. } => require_pair(model),
        RequestFailure::Denied { .. } => deny(model),
        _ => Command::done(),
    }
}

pub(super) fn auth_refusal<D>(
    session: &Session,
    epoch: u64,
    failure: &RequestFailure<D>,
) -> Option<RequestFailure<NoError>> {
    if epoch != session.identity() {
        return None;
    }
    match failure {
        RequestFailure::SignedOut { .. } => Some(RequestFailure::SignedOut {
            message: String::new(),
        }),
        RequestFailure::Denied { .. } => Some(RequestFailure::Denied {
            message: String::new(),
        }),
        _ => None,
    }
}

pub(crate) fn start(model: &mut Model, api_url: String) -> Command<Effect, Event> {
    let command = clear(model);
    model.session.api_url = api_url;
    model.session.restoring = Some(model.session.epoch);
    model.session.entrance = Entrance::Restoring;
    command.and(render())
}

pub(crate) fn restore(
    model: &mut Model,
    start: u64,
    credential: Option<String>,
) -> Command<Effect, Event> {
    if model.session.restoring != Some(start) {
        return Command::done();
    }
    model.session.restoring = None;
    if credential
        .as_deref()
        .is_some_and(|token| !valid_device_token(token))
    {
        return require_pair(model);
    }
    model.session.token = credential;
    model.session.entrance = Entrance::Checking;
    read_board(model).and(render())
}

fn read_board(model: &mut Model) -> Command<Effect, Event> {
    let session = &mut model.session;
    if matches!(
        session.entrance,
        Entrance::Restoring | Entrance::PairDevice | Entrance::Denied
    ) || session.reading.is_some()
    {
        return Command::done();
    }
    session.reads = session.reads.wrapping_add(1);
    session.reading = Some(session.reads);
    if session.entrance != Entrance::Portal {
        session.entrance = Entrance::Checking;
    }
    model.board.begin_refresh();
    let read = Read {
        id: session.reads,
        epoch: session.epoch,
    };
    api_request::portal_projection::<GetBoard, _, _>(
        &session.api_url,
        session.token(),
        move |result| Event::BoardRead {
            read,
            result: Box::new(result),
        },
    )
}

pub(crate) fn board_read(
    model: &mut Model,
    read: Read,
    result: Result<(BoardView, ObservationStamp), RequestFailure<NoError>>,
) -> Command<Effect, Event> {
    if read.epoch != model.session.epoch || model.session.reading != Some(read.id) {
        return Command::done();
    }
    model.session.reading = None;
    match result {
        Ok((board, stamp)) => {
            model.session.entrance = Entrance::Portal;
            live::read_board(model, board, stamp);
            show_board(model);
            live::open(model).and(render())
        }
        Err(RequestFailure::SignedOut { .. }) => require_pair(model),
        Err(RequestFailure::Denied { .. }) => deny(model),
        Err(failure) => {
            settle(&mut model.board, Err(messages::board_error(failure)));
            if model.session.entrance != Entrance::Portal {
                model.session.entrance = Entrance::Unavailable;
            }
            render()
        }
    }
}

pub(crate) fn recover(model: &mut Model, recovery: Recovery) -> Command<Effect, Event> {
    match recovery {
        Recovery::Retry(Region::Board) => {
            model.session.reading = None;
            read_board(model).and(render())
        }
        Recovery::Retry(Region::Live) => live::retry(model),
        // Sample's regions and actions are not offered by this app.
        Recovery::Retry(Region::Greeting | Region::SignIn | Region::SignOut)
        | Recovery::SignIn
        | Recovery::SignOut
        | Recovery::LoadLatest(_)
        | Recovery::GoBack => Command::done(),
    }
}
