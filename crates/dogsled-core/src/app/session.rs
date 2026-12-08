//! The session and the entrance. The shell's Auth SDK keeps and refreshes the session; the
//! core decides what a token, a sign-in and each answer to the board read mean.
//!
//! # Identity changes
//!
//! The identity changes in exactly three ways, and in no other:
//!
//! - **A restore.** Each `Start` issues a start generation (`ViewModel::restore`). The shell
//!   restores the SDK session of that origin and reports it once with
//!   `Session { start, credentials }`. The first `Session` of the current start is accepted
//!   and consumes the start; any other `Session` changes nothing and emits nothing.
//! - **A refresh.** Each accepted `Session` with credentials establishes a session generation
//!   (`ViewModel::session`). `CredentialsRefreshed` echoes it with a rotation sequence: the
//!   SDK's count of token rotations of that SDK session, from 1. Only the current session
//!   generation and a sequence higher than the last accepted one count. The subject must stay
//!   the same. `expires_at` is data, not an order.
//! - **The core's own sign-out.** `SignOut` asks the SDK to end the session. While it is
//!   pending, it owns the restore: the current start's `Session` is held, not applied, also
//!   for a `Start` that arrives during the sign-out. A successful sign-out discards the held
//!   restore and ends the outstanding one, and the entrance is sign-in. A failed sign-out
//!   applies the held restore as if it had just arrived. A new `Start`, a 401 or a 403 does
//!   not end a pending sign-out; only its result does.
//!
//! Any other change that the SDK reports (a completed sign-in, another tab that signed in or
//! out, another user) is not an event of its own: the shell sends `Start` again, which issues
//! a new start generation. The core never asks the SDK to sign out by itself.
//!
//! A credential with an empty token or an empty subject, and a refresh for another subject,
//! put the entrance at sign-in and leave no bearer. The core asks nothing of the SDK.
//!
//! # The shell's duties
//!
//! 1. Send `Start { api_url }` when the shell knows the origin, and again each time that the
//!    SDK reports an identity change that is not the result of the core's `SignOut`. Read
//!    `ViewModel::restore` right after that dispatch, before any other callback, and keep it
//!    with the restore task that it starts.
//! 2. Report each restore once with `Session { start, credentials }`, where `start` is the
//!    value read in duty 1 and `credentials` is `None` when the SDK has no session. On
//!    loopback, report `None`. If the restore does not answer within the shell's bound, send
//!    `Session { start, credentials: None }` at the first chance after that deadline, and
//!    drop the late answer.
//! 3. Fill `Credentials` from the SDK session: `token` is its access token, `subject` is its
//!    `user.id`, and `expires_at` is its `expires_at` in Unix seconds, or the `exp` claim of
//!    that token, or `None`. Never estimate an expiry from the time of a callback.
//! 4. Bind each refresh task to the SDK session that it rotates. Read `ViewModel::session`
//!    right after the `Session` dispatch and send `CredentialsRefreshed { session, rotation,
//!    credentials }` with that value only, counting `rotation` from 1. Never send the result
//!    of an older task with a newer generation.
//! 5. Resolve each `AuthOperation` once, with `AuthResult::Ok` or `AuthResult::Err`, also
//!    within the shell's bound. The end of the session that the core's `SignOut` requested
//!    arrives in that result, not as a `Start`.
//! 6. Resolve each HTTP request once within the shell's bound, the body included; at the
//!    first chance after the deadline, resolve it as a transport error. Check the deadlines
//!    of a suspended tab again when it resumes. Serve the API from the same origin, or with CORS that lets the
//!    browser read the status of 401 and 403 answers and exposes the `x-observation-version`,
//!    `x-observation-epoch` and `x-observation-revision` headers. A reply that the browser
//!    blocks is a transport error, never an invented status.
//! 7. Log only effect kinds, numeric IDs and the kind of a failure. Requests, responses,
//!    frames and Auth errors can carry the bearer.
//! 8. When the core ends an identity (a new `Start`, a 401, a 403, or the result of its
//!    `SignOut`), abort every HTTP request that the shell still holds from before that
//!    event, and resolve each as a transport failure. Do not send a queued one. The shell
//!    cannot take back bytes that it already sent.
//!
//! Core teardown is not an SDK sign-out: after a 401 the SDK keeps its session until the
//! user signs in or out.
//!
//! # Fences
//!
//! A start, an applied restore, a successful sign-out, a 401 or a 403 moves the identity epoch
//! and forgets the token and the sign-in email. A held restore moves nothing until it is
//! applied. A refresh keeps the epoch and moves the credential generation.
//! A board read is handled only under the epoch and as the newest read: a refresh or a
//! `Retry(Board)` replaces a pending read at once, and the older read's answer does nothing.
//!
//! Sign-in is accepted only at the `SignIn` entrance. At `Denied` the recovery is sign-out.

use crux_core::Command;
use dogsled_contract::{BoardView, GetBoard, NoError};
use facet::Facet;
use serde::{Deserialize, Serialize};

use super::{BoardRegion, Effect, Event, Model, SignInOutcome, home, inbox, render, show_board};
use crate::{
    AuthOperation, AuthResult,
    api_request::{self, ObservationStamp},
    live::{self, Probed},
    messages,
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
    /// The server answered 401, or the credential was unusable: sign in.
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
    /// The SDK session's user ID. A refresh for another subject is refused.
    pub subject: String,
    /// The token's expiry in Unix seconds, if the shell knows it. It never orders refreshes.
    pub expires_at: Option<u64>,
}

impl Credentials {
    /// A token and a subject are present. The expiry is optional.
    fn usable(&self) -> bool {
        !self.token.is_empty() && !self.subject.is_empty()
    }
}

/// The Auth operation that answered, with its fence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthAction {
    /// Fenced by the identity epoch that sent the link.
    SignIn { epoch: u64 },
    /// Fenced by the pending sign-out: there is at most one.
    SignOut,
}

/// The fence of one board read.
#[derive(Clone, Copy)]
pub struct Read {
    id: u64,
    epoch: u64,
}

/// Private: the token never reaches a view, a URL or a diagnostic.
#[derive(Default)]
pub(crate) struct Session {
    api_url: String,
    /// The count of `Start`s: the start generation.
    starts: u64,
    /// The start that waits for its restored session.
    restoring: Option<u64>,
    /// The restored session that answered while the core's sign-out was pending. The
    /// sign-out's result decides it.
    held: Option<Option<Credentials>>,
    /// The identity of this origin is known. Until then nothing is read.
    restored: bool,
    credentials: Option<Credentials>,
    /// The identity epoch, and the session generation while there are credentials.
    epoch: u64,
    /// The last accepted rotation sequence of this session.
    rotation: u64,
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

    pub(super) const fn identity(&self) -> u64 {
        self.epoch
    }

    /// The start generation that waits for its restored session.
    pub(crate) const fn restore(&self) -> Option<u64> {
        self.restoring
    }

    /// The session generation that refreshes echo, while signed in.
    pub(crate) fn generation(&self) -> Option<u64> {
        self.credentials.as_ref().map(|_| self.epoch)
    }

    /// Forget the identity: its token, its sign-in email and its pending work. Only the
    /// counters that fence old results stay.
    fn forget(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.credentials = None;
        self.rotation = 0;
        self.sign_in_email.clear();
        self.reading = None;
        self.held = None;
        self.sign_in = Submission::Idle;
        self.sign_in_outcome = SignInOutcome::None;
        // A pending sign-out outlives the identity: only its result ends it.
        if !self.signing_out() {
            self.sign_out = Submission::Idle;
        }
    }

    /// The core's own sign-out is pending.
    pub(super) fn signing_out(&self) -> bool {
        matches!(self.sign_out, Submission::Pending)
    }
}

/// Clear every private projection of the current identity, Home's and the inbox's included,
/// and stop the live stream. The inbox forgets its forms, drafts and outstanding work.
fn clear(model: &mut Model) -> Command<Effect, Event> {
    model.session.forget();
    model.board = BoardRegion::default();
    let command = live::reset(model);
    home::clear(&mut model.home);
    inbox::clear(&mut model.inbox);
    super::review::clear(&mut model.review);
    model.drafts.clear();
    model.thread.clear();
    super::team::clear(model);
    model.lead = super::lead::State::default();
    home::project(model);
    command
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

/// An owner command answered 401 or 403: end the identity as the board read does. Any other
/// failure is the command's own.
pub(crate) fn refused(
    model: &mut Model,
    failure: RequestFailure<NoError>,
) -> Command<Effect, Event> {
    match failure {
        RequestFailure::SignedOut { .. } => {
            teardown(model, Entrance::SignIn, messages::board_error(failure))
        }
        RequestFailure::Denied { .. } => deny(model),
        _ => Command::done(),
    }
}

/// Only a refusal of the current credential can end this identity. Callers first match
/// the operation, including its identity. Never interpret an older bearer as the new one.
pub(super) fn auth_refusal<D>(
    session: &Session,
    credential: u64,
    failure: &RequestFailure<D>,
) -> Option<RequestFailure<NoError>> {
    if credential != session.credential() {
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

/// The SDK reported a credential that the core cannot use: ask for sign-in with no bearer.
/// The SDK keeps its session; the core asks nothing of it.
fn require_sign_in(model: &mut Model) -> Command<Effect, Event> {
    teardown(model, Entrance::SignIn, signed_out())
}

pub(crate) fn start(model: &mut Model, api_url: String) -> Command<Effect, Event> {
    let command = clear(model);
    let session = &mut model.session;
    session.api_url = api_url;
    session.restored = false;
    session.starts = session.starts.wrapping_add(1);
    session.restoring = Some(session.starts);
    session.entrance = Entrance::Restoring;
    command.and(render())
}

/// The restored session of a start. Only the current start's first restore counts.
pub(crate) fn restore(
    model: &mut Model,
    start: u64,
    credentials: Option<Credentials>,
) -> Command<Effect, Event> {
    if model.session.restoring != Some(start) {
        return Command::done();
    }
    model.session.restoring = None;
    // The pending sign-out may end the SDK session that this restore read: hold it.
    if model.session.signing_out() {
        model.session.held = Some(credentials);
        return render();
    }
    install(model, credentials)
}

/// Apply a restored session: a new identity, or none.
fn install(model: &mut Model, credentials: Option<Credentials>) -> Command<Effect, Event> {
    let command = clear(model);
    model.session.restored = true;
    if credentials
        .as_ref()
        .is_some_and(|credentials| !credentials.usable())
    {
        return command.and(require_sign_in(model));
    }
    model.session.credentials = credentials;
    command.and(read_board(model)).and(render())
}

pub(crate) fn refresh(
    model: &mut Model,
    generation: u64,
    rotation: u64,
    credentials: Credentials,
) -> Command<Effect, Event> {
    let session = &mut model.session;
    let Some(current) = &session.credentials else {
        return Command::done();
    };
    // Only a newer rotation of the current session counts; any other changes nothing.
    if generation != session.epoch || rotation <= session.rotation {
        return Command::done();
    }
    // The SDK replaced the bearer: an unusable replacement cannot keep the old one alive.
    if !credentials.usable() || credentials.subject != current.subject {
        return require_sign_in(model);
    }
    session.rotation = rotation;
    session.credentials = Some(credentials);
    session.credential = session.credential.wrapping_add(1);
    // A pending read used the old credential: replace it now. Its answer does nothing.
    let replaced = session.reading.take().is_some();
    let live = live::renewed(model);
    let read = if replaced {
        read_board(model)
    } else {
        Command::done()
    };
    live.and(read).and(render())
}

/// Read the board with the current credential, unless a read is pending or the origin's
/// identity is not known yet.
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
    // Only the newest read of this identity decides. A refresh replaces a pending read, so
    // this one was sent with the current credential.
    if read.epoch != model.session.epoch || model.session.reading != Some(read.id) {
        return Command::done();
    }
    model.session.reading = None;
    match result {
        Ok((board, stamp)) => {
            model.session.entrance = Entrance::Portal;
            // The read ends its refresh with the newest board: its own, or a newer one.
            live::read_board(model, board, stamp);
            show_board(model);
            live::open(model)
                .and(live::probed(model, Probed::Accepted))
                .and(render())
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
            live::probed(model, Probed::Indeterminate).and(render())
        }
    }
}

pub(crate) fn sign_in(model: &mut Model, email: String) -> Command<Effect, Event> {
    // Only the sign-in entrance sends a link. A denied identity signs out instead.
    if model.session.entrance != Entrance::SignIn
        || model.session.credentials.is_some()
        || matches!(model.session.sign_in, Submission::Pending)
    {
        return Command::done();
    }
    model.session.sign_in_email.clone_from(&email);
    model.session.sign_in = Submission::Pending;
    model.session.sign_in_outcome = SignInOutcome::None;
    let epoch = model.session.epoch;
    Command::request_from_shell(AuthOperation::SendMagicLink { email })
        .then_send(move |result| Event::AuthDone {
            action: AuthAction::SignIn { epoch },
            result,
        })
        .and(render())
}

/// Ask the SDK to end its session. Only the user asks for this. One sign-out is pending at a
/// time, across identities, so its pending state fences its result.
pub(crate) fn sign_out(model: &mut Model) -> Command<Effect, Event> {
    if model.session.signing_out() {
        return Command::done();
    }
    model.session.sign_out = Submission::Pending;
    Command::request_from_shell(AuthOperation::SignOut)
        .then_send(move |result| Event::AuthDone {
            action: AuthAction::SignOut,
            result,
        })
        .and(render())
}

pub(crate) fn auth_done(
    model: &mut Model,
    action: AuthAction,
    result: AuthResult,
) -> Command<Effect, Event> {
    let current = match action {
        AuthAction::SignIn { epoch } => epoch == model.session.epoch,
        AuthAction::SignOut => model.session.signing_out(),
    };
    if !current {
        return Command::done();
    }
    match (action, result) {
        (AuthAction::SignIn { .. }, AuthResult::Ok) => {
            model.session.sign_in = Submission::Idle;
            model.session.sign_in_outcome = SignInOutcome::Sent(messages::LINK_SENT.into());
            render()
        }
        (AuthAction::SignOut, AuthResult::Ok) => {
            // The SDK has no session now: neither a held nor an outstanding restore can bring
            // one back.
            model.session.sign_out = Submission::Idle;
            let command = clear(model);
            model.session.restoring = None;
            model.session.restored = true;
            model.session.entrance = Entrance::SignIn;
            command.and(render())
        }
        (AuthAction::SignIn { .. }, AuthResult::Err(_)) => {
            // The SDK's text may hold anything; only the kind is logged.
            log::warn!(target: "core::session", "sign-in failed");
            model.session.sign_in = Submission::Failed(messages::auth_failed(Region::SignIn));
            render()
        }
        (AuthAction::SignOut, AuthResult::Err(_)) => {
            log::warn!(target: "core::session", "sign-out failed");
            // The SDK keeps its session: a held restore applies as if it had just arrived.
            model.session.sign_out = Submission::Idle;
            let command = model
                .session
                .held
                .take()
                .map_or_else(Command::done, |credentials| install(model, credentials));
            model.session.sign_out = Submission::Failed(messages::auth_failed(Region::SignOut));
            command.and(render())
        }
    }
}

pub(crate) fn recover(model: &mut Model, recovery: Recovery) -> Command<Effect, Event> {
    match recovery {
        // An explicit retry replaces a pending read, so a read that never answers does not
        // hold the region or a parked live socket.
        Recovery::Retry(Region::Board) => {
            model.session.reading = None;
            read_board(model).and(render())
        }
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
