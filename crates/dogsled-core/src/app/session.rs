//! The session and the entrance. The shell's Auth SDK keeps and refreshes the session; the
//! core decides what a token, a sign-in and each answer to the first read mean.
//!
//! Every result is fenced by the identity epoch, so a late reply for an old token changes
//! nothing. A refresh keeps the epoch and moves only the credential generation.

use crux_core::Command;
use dogsled_contract::{BoardView, GetBoard, NoError};
use facet::Facet;
use serde::{Deserialize, Serialize};

use super::{BoardRegion, Effect, Event, Model, SignInOutcome, render, show_board};
use crate::{
    AuthOperation, AuthResult, api_request, live, messages,
    region::{Recovery, Region, RequestError, Submission, settle},
    request_failure::RequestFailure,
};

/// What the portal shows before any screen: the answer of the first read.
#[derive(Facet, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Entrance {
    /// Waiting for the shell's restored session.
    #[default]
    Restoring,
    /// The first read is in flight, or failed before it was answered.
    Checking,
    /// `GET /api/board` answered 200. Without a token this is the loopback entrance.
    Portal,
    /// The server answered 401: sign in.
    SignIn,
    /// The server answered 403: this identity has no access. Signing in again does not help.
    Denied,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AuthAction {
    SignIn,
    SignOut,
}

/// Private: the token never reaches a view, a URL or a diagnostic.
#[derive(Default)]
pub(crate) struct Session {
    api_url: String,
    token: Option<String>,
    /// The identity epoch. A new identity, a sign-out or a new origin moves it.
    epoch: u64,
    /// Moves on each refresh of the same identity.
    credential: u64,
    reading: bool,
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
        self.token.as_deref()
    }

    /// Forget the identity's private data, keeping only the counters that fence old results.
    fn forget(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.reading = false;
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

pub(crate) fn start(model: &mut Model, api_url: String) -> Command<Effect, Event> {
    let command = clear(model);
    model.session.api_url = api_url;
    model.session.entrance = Entrance::Restoring;
    command.and(render())
}

pub(crate) fn replace(
    model: &mut Model,
    token: Option<String>,
    api_url: String,
) -> Command<Effect, Event> {
    let command = clear(model);
    model.session.token = token;
    model.session.api_url = api_url;
    model.session.sign_in_email.clear();
    model.session.entrance = Entrance::Checking;
    command.and(read_board(model)).and(render())
}

pub(crate) fn refresh(model: &mut Model, token: String) -> Command<Effect, Event> {
    // A refresh renews an identity; without one there is nothing to renew.
    if model.session.token.is_none() {
        return Command::done();
    }
    model.session.token = Some(token);
    model.session.credential = model.session.credential.wrapping_add(1);
    live::authenticate(model)
}

fn read_board(model: &mut Model) -> Command<Effect, Event> {
    if model.session.reading {
        return Command::done();
    }
    model.session.reading = true;
    model.board.begin_refresh();
    let epoch = model.session.epoch;
    let credential = model.session.credential;
    api_request::portal_request::<GetBoard, _, _>(
        &model.session.api_url,
        model.session.token.as_deref(),
        &(),
        &(),
        &(),
        move |result| Event::BoardRead {
            epoch,
            credential,
            result: Box::new(result),
        },
    )
}

pub(crate) fn board_read(
    model: &mut Model,
    epoch: u64,
    credential: u64,
    result: Result<BoardView, RequestFailure<NoError>>,
) -> Command<Effect, Event> {
    if epoch != model.session.epoch || !model.session.reading {
        return Command::done();
    }
    model.session.reading = false;
    match result {
        Ok(board) => {
            model.session.entrance = Entrance::Portal;
            live::show_board(model, board);
            show_board(model);
            live::open(model).and(render())
        }
        // The token was refreshed while this read was in flight: ask again with the new one.
        Err(RequestFailure::SignedOut { .. }) if credential != model.session.credential => {
            read_board(model)
        }
        Err(failure @ (RequestFailure::SignedOut { .. } | RequestFailure::Denied { .. })) => {
            let entrance = if matches!(failure, RequestFailure::SignedOut { .. }) {
                Entrance::SignIn
            } else {
                Entrance::Denied
            };
            let command = clear(model);
            model.session.entrance = entrance;
            model.board = BoardRegion::Failed(messages::board_error(failure));
            command.and(render())
        }
        // Unavailable, offline or unreadable: keep what is shown and offer a retry.
        Err(failure) => {
            settle(&mut model.board, Err(messages::board_error(failure)));
            render()
        }
    }
}

pub(crate) fn sign_in(model: &mut Model, email: String) -> Command<Effect, Event> {
    if model.session.token.is_some() || matches!(model.session.sign_in, Submission::Pending) {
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
            // The SDK reports the ended session with `Session { token: None }`.
            let command = clear(model);
            model.session.token = None;
            model.session.entrance = Entrance::SignIn;
            command.and(render())
        }
        (action, AuthResult::Err(cause)) => {
            let (state, region) = match action {
                AuthAction::SignIn => (&mut model.session.sign_in, Region::SignIn),
                AuthAction::SignOut => (&mut model.session.sign_out, Region::SignOut),
            };
            *state = Submission::Failed(messages::auth(region, cause));
            render()
        }
    }
}

pub(crate) fn recover(model: &mut Model, recovery: Recovery) -> Command<Effect, Event> {
    match recovery {
        Recovery::Retry(Region::Board) => read_board(model).and(render()),
        Recovery::Retry(Region::Live) => live::retry(model),
        Recovery::Retry(Region::SignIn) => {
            let email = model.session.sign_in_email.clone();
            sign_in(model, email)
        }
        Recovery::Retry(Region::SignOut) | Recovery::SignOut => sign_out(model),
        Recovery::SignIn => {
            let signed_in = model.session.token.is_some();
            let command = clear(model);
            model.session.token = None;
            model.session.entrance = Entrance::SignIn;
            model.board = BoardRegion::Failed(signed_out());
            if signed_in {
                command.and(sign_out(model))
            } else {
                command.and(render())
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
