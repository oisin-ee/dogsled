//! The shell runs the `Dogsled` core in the page. It sends the core's events, performs
//! its HTTP and live effects, and copies each region of the view into its own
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

use dogsled_core::app::{
    BoardRegion, Dogsled, Effect, Entrance, Event, ViewModel,
    home::{Event as HomeEvent, ReceiptKey},
};
use dogsled_web::{
    HomeRegions, InboxRegions, LeadRegions, ReviewRegions, TeamRegions, ThreadRegions,
};

use crate::{
    config, http,
    live::{self, Live},
    pairing,
    receipts::{self, Edge},
};

/// The clock's period: the shortest age or countdown that Home shows is a second.
const CLOCK_MS: u64 = 1_000;

/// The regions of the view, each in its own signal. A signal changes only when its
/// region changed, so a publication does not render the entrance gate again.
#[derive(Clone, Copy)]
pub struct Regions {
    pub entrance: Signal<Entrance>,
    pub pairing_problem: Signal<Option<pairing::Problem>>,
    pub stored_device: Signal<bool>,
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
            pairing_problem: Signal::new(None),
            stored_device: Signal::new(false),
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
        set(&mut self.inbox.ask, view.ask);
        set(&mut self.review.list_error, view.review_list_error);
        set(&mut self.review.draft, view.message_draft);
    }
}

fn set<T: PartialEq + 'static>(signal: &mut Signal<T>, value: T) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

/// Work that a browser callback or a timer posts to the shell.
pub enum Job {
    Live(live::Job),
    /// Another tab of this origin changed the stored session.
    Storage,
    /// This page's address got a pairing fragment without a new document load.
    Pair,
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
    http: reqwest::Client,
    live: Live,
    jobs: Rc<Mailbox<Job>>,
    /// The epoch of the last render, for HTTP cancellation.
    identity: Cell<u64>,
    /// The start that waits for its restore, as the last render showed it.
    restore: Cell<Option<u64>>,
    /// Moves when the core ends an identity: the HTTP requests of the old one abort.
    requests: Fence,
    /// Home's identity, as the last render showed it.
    home: Cell<Option<u64>>,
    /// The generation of the last `StoredReceipts`.
    receipts: Cell<u64>,
    /// The last accepted reply that the shell stored.
    accepted: RefCell<Option<ReceiptKey>>,
    /// Keeps the `storage` listener alive with the page.
    _storage: Option<Closure<dyn FnMut(web_sys::StorageEvent)>>,
    /// Keeps the `hashchange` listener alive with the page.
    _pair: Option<Closure<dyn FnMut(web_sys::Event)>>,
    /// Keeps the receipt listeners alive with the page.
    _receipts: Option<receipts::Listeners>,
}

impl Shell {
    /// Creates the shell and removes a pairing token from the address. Call it once,
    /// in the root component, before the router reads the address.
    pub fn start() -> Self {
        let pairing = pairing::initialize();
        let jobs = Rc::new(Mailbox::default());
        let shell = Self(Rc::new(Inner {
            core: Core::new(),
            regions: Regions::new(),
            http: reqwest::Client::new(),
            live: Live::new(jobs.clone()),
            // An address failure leaves a secret in the fragment. Do not let a later
            // storage event admit the router on that URL. Recovery is a fresh page load.
            _storage: if matches!(pairing, Err(pairing::Problem::Address)) {
                None
            } else {
                listen_storage(jobs.clone())
            },
            _pair: if matches!(pairing, Err(pairing::Problem::Address)) {
                None
            } else {
                listen_pair(jobs.clone())
            },
            _receipts: receipts::listen(&jobs),
            jobs,
            identity: Cell::new(0),
            restore: Cell::new(None),
            requests: Fence::default(),
            home: Cell::new(None),
            receipts: Cell::new(0),
            accepted: RefCell::new(None),
        }));
        let pump = shell.clone();
        spawn_forever(async move {
            pump.begin(pairing);
            loop {
                let job = pump.0.jobs.next().await;
                match job {
                    Job::Live(job) => pump.0.live.handle(&pump, job),
                    Job::Storage => pump.begin(pairing::restored()),
                    Job::Pair => pump.begin(pairing::initialize()),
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

    /// A storage change or local forget starts a new identity, even with no credential.
    fn begin(&self, restored: Result<Option<String>, pairing::Problem>) {
        let mut regions = self.regions();
        regions
            .pairing_problem
            .set(restored.as_ref().err().copied());
        let credential = restored.ok().flatten();
        regions.stored_device.set(credential.is_some());
        self.dispatch(Event::Start {
            api_url: config::api_url(credential.is_some()),
        });
        if let Some(start) = self.0.restore.get() {
            self.dispatch(Event::Session { start, credential });
        }
    }

    pub fn forget(&self) {
        self.begin(pairing::forget().map(|()| None));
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
                Effect::Http(request) => self.http(request),
                Effect::Live(request) => self.0.live.perform(self, request),
            }
        }
    }

    /// Reads the view once and updates what changed.
    fn render(&self) {
        let view = self.0.core.view();
        self.0.restore.set(view.restore);
        if self.0.identity.replace(view.identity) != view.identity {
            self.0.requests.advance();
        }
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

    fn http(&self, mut request: Request<dogsled_core::app::PortalHttp>) {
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
            if event.key().is_none_or(|key| key == pairing::STORAGE_KEY) {
                jobs.push(Job::Storage);
            }
        });
    window
        .add_event_listener_with_callback("storage", listener.as_ref().unchecked_ref())
        .ok()?;
    Some(listener)
}

/// Opening a pairing link in a tab of this origin and path changes only the fragment.
/// The page then has no new load, so it takes the token here.
fn listen_pair(jobs: Rc<Mailbox<Job>>) -> Option<Closure<dyn FnMut(web_sys::Event)>> {
    let window = web_sys::window()?;
    let listener = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
        if pairing::pending() {
            jobs.push(Job::Pair);
        }
    });
    window
        .add_event_listener_with_callback("hashchange", listener.as_ref().unchecked_ref())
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
