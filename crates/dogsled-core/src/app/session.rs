//! The session and the entrance. The shell's Auth SDK keeps and refreshes the session; the
//! core decides what a token, a sign-in and each answer to the board read mean.
//!
//! Every result is fenced. A new identity, an origin, a sign-out, a 401 or a 403 moves the
//! identity epoch and forgets the token and the sign-in email. A refresh keeps the epoch and
//! moves the credential generation. A board read is handled only under the epoch and the
//! generation that issued it; a read of an older generation is issued again.

use crux_core::Command;
use dogsled_contract::{BoardView, GetBoard, NoError};
use facet::Facet;
use serde::{Deserialize, Serialize};

use super::{BoardRegion, Effect, Event, Model, SignInOutcome, render, show_board};
use crate::{
    AuthOperation, AuthResult,
    api_request::{self, ObservationStamp},
    live, messages,
    region::{Recovery, Region, RequestError, Submission, settle},
    request_failure::RequestFailure,
};

/// What the portal shows before any screen: the answer of the board read.
#[derive(Facet, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Entrance {
    /// Waiting for the shell's restored session.
    #[default]
    Restoring,
    /// The first read is in flight.
    Checking,
    /// `GET /api/board` answered 200. Without a token this is the loopback entrance.
    Portal,
    /// The server answered 401: sign in.
    SignIn,
    /// The server answered 403: this identity has no access. Signing in again does not help.
    Denied,
    /// The first read failed without an answer about access. The board region offers a retry.
    Unavailable,
}

/// A signed-in session as the shell's Auth SDK reports it.
// No Debug: it carries a bearer token.
#[derive(Facet, Clone, Serialize, Deserialize)]
pub struct Credentials {
    pub token: String,
    /// The SDK session's user ID. A refresh for another subject changes nothing.
    pub subject: String,
    /// The token's expiry in Unix seconds. A refresh that does not expire later changes
    /// nothing.
    pub expires_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthAction {
    SignIn,
    SignOut,
}

/// The fence of one board read.
#[derive(Clone, Copy)]
pub struct Read {
    id: u64,
    epoch: u64,
    credential: u64,
    /// The count of live boards when the read was issued.
    live_boards: u64,
}

/// Private: the token never reaches a view, a URL or a diagnostic.
#[derive(Default)]
pub(crate) struct Session {
    api_url: String,
    /// The shell reported the session of this origin. Until then nothing is read.
    restored: bool,
    credentials: Option<Credentials>,
    /// The identity epoch. A new identity, a sign-out or a new origin moves it.
    epoch: u64,
    /// Moves on each refresh of the same identity.
    credential: u64,
    /// The pending board read.
    reading: Option<u64>,
    reads: u64,
    sign_in_email: String,
    pub(crate) entrance: Entrance,
    pub(crate) sign_in: Submission,
    pub(crate) sign_in_outcome: SignInOutcome,
    pub(crate) sign_out: Submission,
}

impl Session {
    pub(crate) fn api_url(&self) -> &str {
        &self.api_url
    }

    pub(crate) fn token(&self) -> Option<&str> {
        self.credentials
            .as_ref()
            .map(|credentials| credentials.token.as_str())
    }

    /// The credential generation: it moves on every accepted refresh.
    pub(crate) const fn credential(&self) -> u64 {
        self.credential
    }

    /// Forget the identity: its token, its sign-in email and its pending work. Only the
    /// counters that fence old results stay.
    fn forget(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.credentials = None;
        self.sign_in_email.clear();
        self.reading = None;
        self.sign_in = Submission::Idle;
        self.sign_in_outcome = SignInOutcome::None;
        self.sign_out = Submission::Idle;
    }
}

/// Clear every private projection of the current identity and stop the live stream.
fn clear(model: &mut Model) -> Command<Effect, Event> {
    model.session.forget();
    model.board = BoardRegion::default();
    live::reset(model)
}

/// End the identity at an entrance that shows `error` in the board region.
fn teardown(model: &mut Model, entrance: Entrance, error: RequestError) -> Command<Effect, Event> {
    let command = clear(model);
    model.session.entrance = entrance;
    model.board = BoardRegion::Failed(error);
    command.and(render())
}

/// This identity may not open the portal: a 403 reply or a gateway close with 4403.
pub(crate) fn deny(model: &mut Model) -> Command<Effect, Event> {
    teardown(model, Entrance::Denied, messages::denied())
}

pub(crate) fn start(model: &mut Model, api_url: String) -> Command<Effect, Event> {
    let command = clear(model);
    model.session.api_url = api_url;
    model.session.restored = false;
    model.session.entrance = Entrance::Restoring;
    command.and(render())
}

pub(crate) fn replace(
    model: &mut Model,
    credentials: Option<Credentials>,
    api_url: String,
) -> Command<Effect, Event> {
    let command = clear(model);
    model.session.credentials = credentials;
    model.session.api_url = api_url;
    model.session.restored = true;
    command.and(read_board(model)).and(render())
}

pub(crate) fn refresh(model: &mut Model, credentials: Credentials) -> Command<Effect, Event> {
    // A refresh renews the current identity; an older or a foreign one changes nothing.
    let renews = model.session.credentials.as_ref().is_some_and(|current| {
        current.subject == credentials.subject && credentials.expires_at > current.expires_at
    });
    if !renews {
        return Command::done();
    }
    model.session.credentials = Some(credentials);
    model.session.credential = model.session.credential.wrapping_add(1);
    live::authenticate(model)
}

/// Read the board with the current credential, unless a read is pending or the origin's
/// session has not arrived.
pub(crate) fn read_board(model: &mut Model) -> Command<Effect, Event> {
    let session = &mut model.session;
    if !session.restored || session.reading.is_some() {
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
        credential: session.credential,
        live_boards: model.live.publications.live_boards(),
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
    // The credential was refreshed while this read was in flight: only the current one
    // decides, so ask again with it.
    if read.credential != model.session.credential {
        return read_board(model);
    }
    match result {
        Ok((board, stamp)) => {
            model.session.entrance = Entrance::Portal;
            // The newest board is shown: this one, or a newer live one.
            live::read_board(model, board, stamp, read.live_boards);
            show_board(model);
            live::open(model).and(live::resume(model)).and(render())
        }
        Err(failure @ RequestFailure::SignedOut { .. }) => {
            teardown(model, Entrance::SignIn, messages::board_error(failure))
        }
        Err(RequestFailure::Denied { .. }) => deny(model),
        // Unavailable, offline or unreadable: keep what is shown and offer a retry.
        Err(failure) => {
            settle(&mut model.board, Err(messages::board_error(failure)));
            if model.session.entrance != Entrance::Portal {
                model.session.entrance = Entrance::Unavailable;
            }
            live::resume(model).and(render())
        }
    }
}

pub(crate) fn sign_in(model: &mut Model, email: String) -> Command<Effect, Event> {
    if model.session.credentials.is_some() || matches!(model.session.sign_in, Submission::Pending) {
        return Command::done();
    }
    model.session.sign_in_email.clone_from(&email);
    model.session.sign_in = Submission::Pending;
    model.session.sign_in_outcome = SignInOutcome::None;
    let epoch = model.session.epoch;
    Command::request_from_shell(AuthOperation::SendMagicLink { email })
        .then_send(move |result| Event::AuthDone {
            epoch,
            action: AuthAction::SignIn,
            result,
        })
        .and(render())
}

pub(crate) fn sign_out(model: &mut Model) -> Command<Effect, Event> {
    if matches!(model.session.sign_out, Submission::Pending) {
        return Command::done();
    }
    model.session.sign_out = Submission::Pending;
    let epoch = model.session.epoch;
    Command::request_from_shell(AuthOperation::SignOut)
        .then_send(move |result| Event::AuthDone {
            epoch,
            action: AuthAction::SignOut,
            result,
        })
        .and(render())
}

pub(crate) fn auth_done(
    model: &mut Model,
    epoch: u64,
    action: AuthAction,
    result: AuthResult,
) -> Command<Effect, Event> {
    if epoch != model.session.epoch {
        return Command::done();
    }
    match (action, result) {
        (AuthAction::SignIn, AuthResult::Ok) => {
            model.session.sign_in = Submission::Idle;
            model.session.sign_in_outcome = SignInOutcome::Sent(messages::LINK_SENT.into());
            render()
        }
        (AuthAction::SignOut, AuthResult::Ok) => {
            // The SDK reports the ended session with `Session { credentials: None }`.
            let command = clear(model);
            model.session.entrance = Entrance::SignIn;
            command.and(render())
        }
        (action, AuthResult::Err(_)) => {
            // The SDK's text may hold anything; only the kind is logged.
            log::warn!(target: "core::session", "{action:?} failed");
            let (state, region) = match action {
                AuthAction::SignIn => (&mut model.session.sign_in, Region::SignIn),
                AuthAction::SignOut => (&mut model.session.sign_out, Region::SignOut),
            };
            *state = Submission::Failed(messages::auth_failed(region));
            render()
        }
    }
}

pub(crate) fn recover(model: &mut Model, recovery: Recovery) -> Command<Effect, Event> {
    match recovery {
        Recovery::Retry(Region::Board) => read_board(model).and(render()),
        Recovery::Retry(Region::Live) => live::retry(model),
        // Only a failed submission is retried, with the email that it submitted.
        Recovery::Retry(Region::SignIn) => {
            if !matches!(model.session.sign_in, Submission::Failed(_)) {
                return Command::done();
            }
            let email = model.session.sign_in_email.clone();
            sign_in(model, email)
        }
        Recovery::Retry(Region::SignOut) | Recovery::SignOut => sign_out(model),
        Recovery::SignIn => {
            let signed_in = model.session.credentials.is_some();
            let command = teardown(model, Entrance::SignIn, signed_out());
            if signed_in {
                command.and(sign_out(model))
            } else {
                command
            }
        }
        // The sample's region, and recoveries that this app does not offer.
        Recovery::Retry(Region::Greeting) | Recovery::LoadLatest(_) | Recovery::GoBack => {
            Command::done()
        }
    }
}

fn signed_out() -> RequestError {
    messages::board_error(RequestFailure::SignedOut {
        message: String::new(),
    })
}
