//! The continuous service's action clock and worker lifetimes.

use super::{Event, LANES, Lane, LaneDiagnostics, Workers};
use crate::config::Policy;
use crate::error::{Error, Result};
use crate::node::Node;
use crate::observation::{Frame, Published};
use crate::shell::System;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::watch;

pub(super) struct Scheduler {
    send: mpsc::Sender<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Scheduler {
    pub(super) fn start(
        node: &Node<'_>,
        policy: &Policy,
        interval: Duration,
        frames: watch::Receiver<Option<Arc<Frame>>>,
        diagnostics: Arc<Mutex<LaneDiagnostics>>,
        main: mpsc::Sender<Event>,
    ) -> Self {
        let (send, receive) = mpsc::channel();
        let actions = send.clone();
        let mut ledger = node.ledger.clone();
        ledger.budget = crate::budget::Budget::default();
        let home = node.home.to_owned();
        let policy = policy.clone();
        let thread = thread::spawn(move || {
            let shell = System::default();
            let node = Node::new(&shell, &ledger, &policy, &home);
            let mut schedule = Schedule {
                frames,
                diagnostics,
                workers: Workers::new(Arc::default()),
                interval,
                next: None,
                quota_next: None,
            };
            let result = schedule.run(&node, &policy, &actions, &receive, &main);
            let _ = main.send(Event::LanesFinished(result));
        });
        #[cfg(debug_assertions)]
        restart_fixture(&send);
        Self {
            send,
            thread: Some(thread),
        }
    }

    pub(super) fn sender(&self) -> &mpsc::Sender<Event> {
        &self.send
    }

    pub(super) fn finished(mut self) -> Result<()> {
        self.join()
    }

    fn join(&mut self) -> Result<()> {
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| Error::Invalid("service lane scheduler failed".into()))?;
        }
        Ok(())
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        let _ = self.send.send(Event::StopLanes);
        let _ = self.join();
    }
}

struct Schedule {
    frames: watch::Receiver<Option<Arc<Frame>>>,
    diagnostics: Arc<Mutex<LaneDiagnostics>>,
    workers: Workers,
    interval: Duration,
    next: Option<Instant>,
    quota_next: Option<Instant>,
}

impl Schedule {
    fn frame(&self) -> Option<Arc<Published>> {
        // Clone the complete frame's input, not the watch borrow. Collection must never
        // wait on a lane that is using an earlier publication.
        self.frames
            .borrow()
            .as_ref()
            .map(|frame| Arc::clone(&frame.published))
    }

    /// If a request arrives during a quota pass, check again when that pass completes.
    fn quota(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        send: &mpsc::Sender<Event>,
    ) -> Result<bool> {
        if self.next.is_none() || !crate::quota::pending(node.ledger)? {
            return Ok(false);
        }
        let index = LANES
            .iter()
            .position(|lane| *lane == Lane::Quota)
            .ok_or_else(|| Error::Invalid("quota lane missing".into()))?;
        if self.workers.handles[index].is_some() {
            return Ok(true);
        }
        if let Some(published) = self.frame() {
            self.workers.spawn(index, node, policy, send, &published);
            self.quota_next = Some(Instant::now() + self.interval);
        }
        Ok(false)
    }

    fn dispatch(&mut self, node: &Node<'_>, policy: &Policy, send: &mpsc::Sender<Event>) {
        let now = Instant::now();
        if self.next.is_none_or(|at| now < at) {
            return;
        }
        if let Some(published) = self.frame() {
            for (index, lane) in LANES.iter().enumerate() {
                // A manual quota start must not be followed immediately by a routine one.
                if *lane != Lane::Quota || self.quota_next.is_none_or(|at| now >= at) {
                    self.workers.spawn(index, node, policy, send, &published);
                }
            }
        }
        // Schedule from the dispatch, never from missed deadlines.
        self.next = Some(Instant::now() + self.interval);
    }

    fn run(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        send: &mpsc::Sender<Event>,
        receive: &mpsc::Receiver<Event>,
        main: &mpsc::Sender<Event>,
    ) -> Result<()> {
        use mpsc::RecvTimeoutError::{Disconnected, Timeout};

        let mut draining = false;
        let mut quota_wake = false;
        let mut failure = None;
        while !draining || !self.workers.idle() {
            let event = match self.next {
                Some(at) => receive.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => receive.recv().map_err(|_| Disconnected),
            };
            let handled = match event {
                Ok(Event::LanesReady) if !draining => {
                    self.next = Some(Instant::now());
                    Ok(())
                }
                Ok(event @ (Event::Wake | Event::CheckQuota)) if !draining => {
                    if matches!(event, Event::Wake) {
                        // The main loop still owns cleanup and lead launches.
                        let _ = main.send(Event::Wake);
                    }
                    self.quota(node, policy, send)
                        .map(|pending| quota_wake = pending)
                }
                Ok(Event::Restart) => {
                    let _ = main.send(Event::Restart);
                    eprintln!("dogsled service: draining action lanes for restart");
                    draining = true;
                    Ok(())
                }
                Ok(Event::StopLanes) => {
                    draining = true;
                    Ok(())
                }
                Ok(Event::Finished(lane, result, cost)) => {
                    self.workers.finished(lane).and_then(|()| {
                        let mut diagnostics = self
                            .diagnostics
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        diagnostics.action(node.ledger, LANES[lane], result);
                        diagnostics.spent(LANES[lane], cost);
                        drop(diagnostics);
                        if LANES[lane] == Lane::Quota && quota_wake && !draining {
                            quota_wake = self.quota(node, policy, send)?;
                        }
                        Ok(())
                    })
                }
                Ok(Event::LanesReady | Event::Wake | Event::CheckQuota) | Err(Timeout) => Ok(()),
                Err(Disconnected) => {
                    return Err(Error::Invalid("service lane scheduler disconnected".into()));
                }
                Ok(_) => Err(Error::Invalid("unexpected lane scheduler event".into())),
            };
            if let Err(error) = handled {
                failure.get_or_insert(error);
                draining = true;
            }
            if draining {
                self.next = None;
            } else {
                self.dispatch(node, policy, send);
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

/// Feed the same restart event as the updater, without accessing the release feed in CLI tests.
#[cfg(debug_assertions)]
fn restart_fixture(send: &mpsc::Sender<Event>) {
    const PHASE: &str = "SERVICE_RESTART";
    if std::env::var_os("DOGSLED_TEST_LAUNCH_SERVICE_RESTART").is_some() {
        let send = send.clone();
        thread::spawn(move || match crate::work::launch_test_barrier(PHASE) {
            Ok(()) => {
                let _ = send.send(Event::Restart);
            }
            Err(error) => eprintln!("dogsled service restart fixture: {error}"),
        });
    }
}
