//! The shell runs the `Dogsled` core in the page. It sends the core's events, performs
//! its Auth, HTTP and live effects, and copies each region of the view into its own
//! signal when that region changed. The core owns admission, identity, the board, the
//! live stream and every error; the shell only executes.
//!
//! Home's duties (`dogsled_core::app::home`): a clock before each live delivery and
//! once a second, the stored receipts on admission and on each change, a visible read
//! edge, and each accepted reply stored. `Observe` and "Check now" come from the frame.
//!
//! Browser callbacks never touch the core: they post a [`Job`] to the shell's mailbox,
//! and one task of the page drains it. No `RefCell` or signal borrow is held while the
//! pump runs again.
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    future::{Future, poll_fn},
    pin::pin,
    rc::Rc,
    task::{Poll, Waker},
    time::Duration,
};

use crux_core::{Core, Request, Resolvable};
use dioxus::{core::spawn_forever, prelude::*};
use gloo_timers::future::sleep;
use web_sys::wasm_bindgen::{JsCast, closure::Closure};

use dogsled_core::{
    AuthOperation, AuthResult,
    app::{
        BoardRegion, Dogsled, Effect, Entrance, Event, SignInOutcome, ViewModel,
        home::{Event as HomeEvent, ReceiptKey},
    },
    region::Submission,
};
use dogsled_web::{
    HomeRegions, InboxRegions, LeadRegions, ReviewRegions, TeamRegions, ThreadRegions,
};

use crate::{
    auth::{self, Auth, Redirect, Refreshed},
    config::Config,
    http,
    live::{self, Live},
    receipts::{self, Edge},
};

/// The bound of a restore (session duty 2).
const RESTORE_MS: u64 = 15_000;
/// The bound of an Auth operation (session duty 5) and of a renewal.
const AUTH_MS: u64 = 30_000;
/// The wait after a renewal that Auth did not answer.
const RENEW_RETRY_MS: u64 = 10_000;
/// The clock's period: the shortest age or countdown that Home shows is a second.
const CLOCK_MS: u64 = 1_000;

/// The regions of the view, each in its own signal. A signal changes only when its
/// region changed, so a publication does not render the entrance gate again.
#[derive(Clone, Copy)]
pub struct Regions {
    pub entrance: Signal<Entrance>,
    pub sign_in: Signal<Submission>,
    pub sign_in_outcome: Signal<SignInOutcome>,
    pub sign_out: Signal<Submission>,
    pub board: Signal<BoardRegion>,
    pub lead: LeadRegions,
    pub home: HomeRegions,
    pub inbox: InboxRegions,
    pub review: ReviewRegions,
    pub thread: ThreadRegions,
    pub team: TeamRegions,
}

impl Regions {
    fn new() -> Self {
        Self {
            entrance: Signal::new(Entrance::default()),
            sign_in: Signal::new(Submission::default()),
            sign_in_outcome: Signal::new(SignInOutcome::default()),
            sign_out: Signal::new(Submission::default()),
            board: Signal::new(BoardRegion::default()),
            lead: LeadRegions::default(),
            home: HomeRegions::new(),
            inbox: InboxRegions::new(),
            review: ReviewRegions::new(),
            thread: ThreadRegions::new(),
            team: TeamRegions::new(),
        }
    }

    fn update(mut self, view: ViewModel) {
        set(&mut self.entrance, view.entrance);
        set(&mut self.sign_in, view.sign_in);
        set(&mut self.sign_in_outcome, view.sign_in_outcome);
        set(&mut self.sign_out, view.sign_out);
        set(&mut self.board, view.board);
        self.home.update(view.home, view.live);
        self.team.update(view.team);
        self.lead.update(view.lead);
        self.thread.update(
            view.thread,
            view.selection.as_ref(),
            view.entrance == Entrance::Portal,
        );
        self.inbox.update(view.inbox, view.selection);
        set(&mut self.review.detail, view.review);
        set(&mut self.review.list_error, view.review_list_error);
        set(&mut self.review.draft, view.message_draft);
    }
}

fn set<T: PartialEq + 'static>(signal: &mut Signal<T>, value: T) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

/// The identity that a render shows: its entrance and its session generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub entrance: Entrance,
    pub session: Option<u64>,
}

impl Default for Identity {
    fn default() -> Self {
        Self {
            entrance: Entrance::Restoring,
            session: None,
        }
    }
}

/// The core ended the identity between two renders (session duty 8): a start, a 401, a
/// 403 or the result of its sign-out. A refresh keeps the session generation.
pub fn identity_ended(before: Identity, after: Identity) -> bool {
    before.session != after.session
        || (before.entrance != after.entrance
            && matches!(
                after.entrance,
                Entrance::Restoring | Entrance::SignIn | Entrance::Denied
            ))
}

/// Work that a browser callback or a timer posts to the shell.
pub enum Job {
    Live(live::Job),
    /// Another tab of this origin changed the stored session.
    Storage,
    /// The stored read receipts changed, or the identity was admitted.
    Receipts,
    /// A read edge of the shown conversation is visible.
    ReadEdge(Edge),
    /// The clock's period passed.
    Tick,
}

#[derive(Clone)]
pub struct Shell(Rc<Inner>);

struct Inner {
    core: Core<Dogsled>,
    regions: Regions,
    api_url: String,
    auth: Auth,
    http: reqwest::Client,
    live: Live,
    jobs: Rc<Mailbox<Job>>,
    /// The sign-in link's redirect, until the first restore takes it.
    redirect: RefCell<Option<Redirect>>,
    /// The identity of the last render.
    identity: Cell<Identity>,
    /// The start that waits for its restore, as the last render showed it.
    restore: Cell<Option<u64>>,
    /// Moves when the core ends an identity: the HTTP requests of the old one abort.
    requests: Fence,
    /// Moves when the session generation changes: the old renewal task stops.
    renewals: Fence,
    /// The session generation that the renewal task serves, and its rotation count.
    renewal: Cell<Option<(u64, u64)>>,
    /// Home's identity, as the last render showed it.
    home: Cell<Option<u64>>,
    /// The generation of the last `StoredReceipts`.
    receipts: Cell<u64>,
    /// The last accepted reply that the shell stored.
    accepted: RefCell<Option<ReceiptKey>>,
    /// Keeps the `storage` listener alive with the page.
    _storage: Option<Closure<dyn FnMut(web_sys::StorageEvent)>>,
    /// Keeps the receipt listeners alive with the page.
    _receipts: Option<receipts::Listeners>,
}

impl Shell {
    /// Creates the shell and removes a sign-in callback from the address. Call it once,
    /// in the root component, before the router reads the address.
    pub fn start() -> Self {
        let config = Config::current();
        let redirect = auth::take_redirect();
        let jobs = Rc::new(Mailbox::default());
        let shell = Self(Rc::new(Inner {
            core: Core::new(),
            regions: Regions::new(),
            auth: Auth::new(&config),
            http: reqwest::Client::new(),
            live: Live::new(jobs.clone()),
            _storage: listen_storage(jobs.clone()),
            _receipts: receipts::listen(&jobs),
            jobs,
            api_url: config.api_url,
            redirect: RefCell::new(redirect),
            identity: Cell::new(Identity::default()),
            restore: Cell::new(None),
            requests: Fence::default(),
            renewals: Fence::default(),
            renewal: Cell::new(None),
            home: Cell::new(None),
            receipts: Cell::new(0),
            accepted: RefCell::new(None),
        }));
        let pump = shell.clone();
        spawn_forever(async move {
            pump.begin();
            loop {
                let job = pump.0.jobs.next().await;
                match job {
                    Job::Live(job) => pump.0.live.handle(&pump, job),
                    Job::Storage => pump.storage_changed(),
                    Job::Receipts => pump.send_receipts(),
                    Job::ReadEdge(edge) => pump.read_edge(edge),
                    Job::Tick => pump.clock(),
                }
            }
        });
        let jobs = shell.0.jobs.clone();
        spawn_forever(async move {
            loop {
                until(deadline(CLOCK_MS)).await;
                jobs.push(Job::Tick);
            }
        });
        shell
    }

    pub fn regions(&self) -> Regions {
        self.0.regions
    }

    pub fn dispatch(&self, event: Event) {
        let effects = self.0.core.process_event(event);
        self.process(effects);
    }

    /// Sends `Start` and restores the SDK session for it (session duties 1 and 2).
    fn begin(&self) {
        self.dispatch(Event::Start {
            api_url: self.0.api_url.clone(),
        });
        // Read right after the dispatch: the restore task keeps it.
        let Some(start) = self.0.restore.get() else {
            return;
        };
        let shell = self.clone();
        spawn_forever(async move {
            let redirect = shell.0.redirect.borrow_mut().take();
            let restored = race(shell.0.auth.restore(redirect), until(deadline(RESTORE_MS))).await;
            // A restore that missed its bound reports no session; its late answer is dropped.
            let credentials = match restored {
                Either::Left(session) => session.as_ref().map(auth::credentials),
                Either::Right(()) => {
                    tracing::warn!("session: restore {start} timed out");
                    None
                }
            };
            shell.dispatch(Event::Session { start, credentials });
        });
    }

    fn process(&self, effects: Vec<Effect>) {
        // Render first: the identity fence moves before this batch's requests go out.
        if effects
            .iter()
            .any(|effect| matches!(effect, Effect::Render(_)))
        {
            self.render();
        }
        for effect in effects {
            match effect {
                Effect::Render(_) => {}
                Effect::Auth(request) => self.auth(request),
                Effect::Http(request) => self.http(request),
                Effect::Live(request) => self.0.live.perform(self, request),
            }
        }
    }

    /// Reads the view once and updates what changed.
    fn render(&self) {
        let view = self.0.core.view();
        self.0.restore.set(view.restore);
        let after = Identity {
            entrance: view.entrance,
            session: view.session,
        };
        let before = self.0.identity.replace(after);
        let home = view.home.as_ref().map(|home| home.identity);
        let accepted = view
            .home
            .as_ref()
            .and_then(|home| home.accepted_reply.clone());
        self.0.regions.update(view);
        // Admission: send the stored receipts of the new identity, from the pump.
        if home.is_some() && self.0.home.replace(home) != home {
            self.0.jobs.push(Job::Receipts);
        } else if home.is_none() {
            self.0.home.set(None);
        }
        if accepted.is_some() && *self.0.accepted.borrow() != accepted {
            if let Some(key) = &accepted
                && !receipts::store(&key.storage_key())
            {
                tracing::debug!("receipts: the adapter has not loaded");
            }
            *self.0.accepted.borrow_mut() = accepted;
        }
        if identity_ended(before, after) {
            self.0.requests.advance();
        }
        if before.session != after.session {
            self.renew(after.session);
        }
    }

    /// Binds one renewal task to the session generation that the core just accepted
    /// (session duty 4). The previous task stops.
    fn renew(&self, generation: Option<u64>) {
        self.0.renewals.advance();
        self.0
            .renewal
            .set(generation.map(|generation| (generation, 0)));
        if let Some(generation) = generation {
            let shell = self.clone();
            let ticket = self.0.renewals.current();
            spawn_forever(async move { shell.keep_fresh(generation, ticket).await });
        }
    }

    /// Renews the SDK session of `generation` until the generation changes.
    async fn keep_fresh(&self, generation: u64, ticket: u64) {
        let fence = &self.0.renewals;
        while let Some(wait) = self.0.auth.until_refresh().await {
            if !wait.is_zero() {
                if race(fence.moved(ticket), until(deadline_after(wait)))
                    .await
                    .is_left()
                {
                    return;
                }
                // Another tab may have renewed meanwhile: check the expiry again.
                continue;
            }
            let outcome = race(self.0.auth.refresh(), until(deadline(AUTH_MS))).await;
            if fence.current() != ticket {
                return;
            }
            match outcome {
                Either::Left(Refreshed::Session(session)) => {
                    self.rotated(generation, auth::credentials(&session));
                }
                Either::Left(Refreshed::Ended) => {
                    // The SDK ended its session by itself: an identity change.
                    self.begin();
                    return;
                }
                Either::Left(Refreshed::Retry) | Either::Right(()) => {
                    if race(fence.moved(ticket), until(deadline(RENEW_RETRY_MS)))
                        .await
                        .is_left()
                    {
                        return;
                    }
                }
            }
        }
    }

    /// Reports a rotation of the session of `generation`, counted from 1.
    fn rotated(&self, generation: u64, credentials: dogsled_core::app::Credentials) {
        let Some((current, rotation)) = self.0.renewal.get() else {
            return;
        };
        if current != generation {
            return;
        }
        let rotation = rotation + 1;
        self.0.renewal.set(Some((generation, rotation)));
        self.dispatch(Event::CredentialsRefreshed {
            session: generation,
            rotation,
            credentials,
        });
    }

    /// Sends the shell's clock (Home duty 1).
    pub fn clock(&self) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the Unix time in milliseconds is positive and fits"
        )]
        let now_ms = js_sys::Date::now() as u64;
        self.dispatch(Event::Home(HomeEvent::Clock { now_ms }));
    }

    /// Sends every stored receipt key with a higher generation (Home duty 3).
    fn send_receipts(&self) {
        let Some(identity) = self.0.home.get() else {
            return;
        };
        let Some(keys) = receipts::keys() else {
            // The script announces itself when it loads.
            return;
        };
        let entries = keys
            .iter()
            .filter_map(|key| ReceiptKey::from_storage_key(key))
            .collect();
        let generation = self.0.receipts.get() + 1;
        self.0.receipts.set(generation);
        self.dispatch(Event::Home(HomeEvent::StoredReceipts {
            identity,
            generation,
            entries,
        }));
    }

    /// Reports a visible read edge (Home duty 4).
    fn read_edge(&self, edge: Edge) {
        let Some(identity) = self.0.home.get() else {
            return;
        };
        self.dispatch(Event::Home(HomeEvent::VisibleReply {
            identity,
            target: edge.target,
            session: edge.session,
            id: edge.id,
        }));
    }

    /// Another tab changed the stored session. The same user's newer tokens are a
    /// rotation; any other change is an identity change, so the core starts again.
    fn storage_changed(&self) {
        let shell = self.clone();
        spawn_forever(async move {
            let stored = auth::stored();
            let current = shell.0.auth.session().await;
            match (stored, current) {
                (Some(stored), Some(current)) if stored.user.id == current.user.id => {
                    if stored.access_token == current.access_token {
                        return;
                    }
                    let credentials = auth::credentials(&stored);
                    shell.0.auth.adopt_stored(stored).await;
                    if let Some((generation, _)) = shell.0.renewal.get() {
                        shell.rotated(generation, credentials);
                    }
                }
                (None, None) => {}
                _ => shell.begin(),
            }
        });
    }

    fn auth(&self, mut request: Request<AuthOperation>) {
        let shell = self.clone();
        spawn_forever(async move {
            let auth = &shell.0.auth;
            let operation = async {
                match &request.operation {
                    AuthOperation::SendMagicLink { email } => auth.send_magic_link(email).await,
                    AuthOperation::SignOut => auth.sign_out().await,
                }
            };
            let result = match race(operation, until(deadline(AUTH_MS))).await {
                Either::Left(result) => result,
                Either::Right(()) => {
                    tracing::warn!("auth: the operation timed out");
                    AuthResult::Err("timeout".into())
                }
            };
            shell.resolve(&mut request, result);
        });
    }

    fn http(&self, mut request: Request<crux_http::protocol::HttpRequest>) {
        let shell = self.clone();
        let identity = self.0.requests.current();
        spawn_forever(async move {
            let ended = shell.0.requests.moved(identity);
            let result = http::send(&shell.0.http, &request.operation, ended).await;
            shell.resolve(&mut request, result);
        });
    }

    /// Resolves a one-shot request and runs the effects that follow.
    pub fn resolve<Output>(&self, request: &mut impl Resolvable<Output>, output: Output) {
        let effects = self.resolve_only(request, output);
        self.process(effects);
    }

    /// Resolves a request without running the effects: the caller runs them after it
    /// released its own borrows.
    pub fn resolve_only<Output>(
        &self,
        request: &mut impl Resolvable<Output>,
        output: Output,
    ) -> Vec<Effect> {
        self.0.core.resolve(request, output).unwrap_or_else(|_| {
            tracing::debug!("core: a result arrived for a finished request");
            Vec::new()
        })
    }

    pub fn run(&self, effects: Vec<Effect>) {
        self.process(effects);
    }
}

fn listen_storage(jobs: Rc<Mailbox<Job>>) -> Option<Closure<dyn FnMut(web_sys::StorageEvent)>> {
    let window = web_sys::window()?;
    let listener =
        Closure::<dyn FnMut(web_sys::StorageEvent)>::new(move |event: web_sys::StorageEvent| {
            // `None` is a clear of the whole storage.
            if event.key().is_none_or(|key| key == auth::STORAGE_KEY) {
                jobs.push(Job::Storage);
            }
        });
    window
        .add_event_listener_with_callback("storage", listener.as_ref().unchecked_ref())
        .ok()?;
    Some(listener)
}

/// A queue that browser callbacks fill and one task drains.
pub struct Mailbox<T> {
    queue: RefCell<VecDeque<T>>,
    waker: RefCell<Option<Waker>>,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Self {
            queue: RefCell::new(VecDeque::new()),
            waker: RefCell::new(None),
        }
    }
}

impl<T> Mailbox<T> {
    pub fn push(&self, job: T) {
        self.queue.borrow_mut().push_back(job);
        let waker = self.waker.borrow_mut().take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    async fn next(&self) -> T {
        poll_fn(|cx| {
            let job = self.queue.borrow_mut().pop_front();
            match job {
                Some(job) => Poll::Ready(job),
                None => {
                    *self.waker.borrow_mut() = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}

/// A counter that cancels the work of older values: `moved` resolves once it moves.
#[derive(Default)]
pub struct Fence {
    epoch: Cell<u64>,
    waiting: RefCell<Vec<Waker>>,
}

impl Fence {
    pub fn current(&self) -> u64 {
        self.epoch.get()
    }

    pub fn advance(&self) {
        self.epoch.set(self.epoch.get().wrapping_add(1));
        let waiting = std::mem::take(&mut *self.waiting.borrow_mut());
        for waker in waiting {
            waker.wake();
        }
    }

    pub async fn moved(&self, epoch: u64) {
        poll_fn(|cx| {
            if self.epoch.get() == epoch {
                let mut waiting = self.waiting.borrow_mut();
                if !waiting.iter().any(|waker| waker.will_wake(cx.waker())) {
                    waiting.push(cx.waker().clone());
                }
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
    }
}

/// The wall-clock time `ms` from now, in milliseconds.
pub fn deadline(ms: u64) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "the bounds are small")]
    let ms = ms as f64;
    js_sys::Date::now() + ms
}

fn deadline_after(wait: Duration) -> f64 {
    deadline(u64::try_from(wait.as_millis()).unwrap_or(u64::MAX))
}

/// Resolves at the first chance after the wall-clock `deadline`. It looks at the clock
/// at least once a second, so a deadline that passed while the tab was suspended fires
/// soon after it resumes, even where the timers did not count the suspension.
pub async fn until(deadline: f64) {
    loop {
        let left = deadline - js_sys::Date::now();
        if left <= 0.0 {
            return;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive wait of at most one second"
        )]
        let wait = left.min(1_000.0).ceil() as u64;
        sleep(Duration::from_millis(wait)).await;
    }
}

pub enum Either<A, B> {
    Left(A),
    Right(B),
}

impl<A, B> Either<A, B> {
    pub fn is_left(&self) -> bool {
        matches!(self, Self::Left(_))
    }
}

/// The first of two futures to finish. `a` is polled first; the other one is dropped.
pub async fn race<A: Future, B: Future>(a: A, b: B) -> Either<A::Output, B::Output> {
    let mut a = pin!(a);
    let mut b = pin!(b);
    poll_fn(|cx| {
        if let Poll::Ready(output) = a.as_mut().poll(cx) {
            return Poll::Ready(Either::Left(output));
        }
        if let Poll::Ready(output) = b.as_mut().poll(cx) {
            return Poll::Ready(Either::Right(output));
        }
        Poll::Pending
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(entrance: Entrance, session: Option<u64>) -> Identity {
        Identity { entrance, session }
    }

    #[test]
    fn an_ended_identity_aborts_its_requests() {
        let portal = at(Entrance::Portal, Some(3));
        // A 401, a 403, a sign-out and a new start.
        assert!(identity_ended(portal, at(Entrance::SignIn, None)));
        assert!(identity_ended(portal, at(Entrance::Denied, None)));
        assert!(identity_ended(portal, at(Entrance::Restoring, None)));
        // Loopback has no session: the entrance alone tells.
        let loopback = at(Entrance::Portal, None);
        assert!(identity_ended(loopback, at(Entrance::Denied, None)));
        assert!(identity_ended(loopback, at(Entrance::Restoring, None)));
    }

    #[test]
    fn a_refresh_or_a_retry_keeps_the_identity() {
        let portal = at(Entrance::Portal, Some(3));
        assert!(!identity_ended(portal, portal));
        assert!(!identity_ended(
            at(Entrance::Unavailable, None),
            at(Entrance::Checking, None)
        ));
        assert!(!identity_ended(
            at(Entrance::Checking, Some(3)),
            at(Entrance::Portal, Some(3))
        ));
    }
}
