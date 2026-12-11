//! Restart operations drain on their own thread: a start waits up to two minutes for Pi, and
//! an open operation is checked every second, which no publication or routine lane can wait for.
//! The host publishes its open restarts, so a change to them refreshes the ledger observation.

use super::Event;
use crate::config::Policy;
use crate::error::{Error, Result};
use crate::node::Node;
use crate::shell::System;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

pub(super) struct RestartWorker {
    wake: mpsc::SyncSender<()>,
    stop: Arc<AtomicBool>,
    pub(super) thread: Option<std::thread::JoinHandle<()>>,
}

impl RestartWorker {
    pub(super) fn start(
        node: &Node<'_>,
        policy: &Policy,
        once: bool,
        send: &mpsc::Sender<Event>,
        dirty: super::wake::Dirty,
    ) -> Self {
        let (wake, pending) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let send = send.clone();
        let mut ledger = node.ledger.clone();
        ledger.budget = crate::budget::Budget::default();
        let home = node.home.to_owned();
        let policy = policy.clone();
        let thread = std::thread::spawn(move || {
            let shell = System::default();
            let fleet = crate::hosts::Fleet::cold(
                &shell,
                &ledger,
                &policy,
                home,
                vec![crate::hosts::Host::local()],
            );
            let mut published = None;
            let result = (|| {
                // The stop check is the admission point for one pass. Once admitted, a start
                // runs through its durable result write; a new serve resumes the rest.
                while !stopping.load(Ordering::Acquire) {
                    let open = match crate::restart::driver::pass(&fleet) {
                        Ok(open) => {
                            // A request or a retry from another process, or this pass.
                            if published.as_ref() != Some(&open.operations) {
                                dirty.mark(super::wake::LEDGER);
                                published = Some(open.operations.clone());
                            }
                            open.any()
                        }
                        Err(error) if once => return Err(error),
                        Err(error) => {
                            eprintln!("dogsled service restarts: {error}");
                            true
                        }
                    };
                    if once || stopping.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    let connected = if open {
                        !matches!(
                            pending.recv_timeout(crate::restart::driver::POLL),
                            Err(mpsc::RecvTimeoutError::Disconnected)
                        )
                    } else {
                        pending.recv().is_ok()
                    };
                    if !connected {
                        return Ok(());
                    }
                }
                Ok(())
            })();
            let _ = send.send(Event::RestartsFinished(result));
        });
        Self {
            wake,
            stop,
            thread: Some(thread),
        }
    }

    pub(super) fn wake(&self) {
        let _ = self.wake.try_send(());
    }

    pub(super) fn drain(&self) {
        self.stop.store(true, Ordering::Release);
        self.wake();
    }

    pub(super) fn finished(&mut self, result: Result<()>) -> Result<()> {
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| Error::Invalid("service restart worker failed".into()))?;
        }
        result
    }
}

impl Drop for RestartWorker {
    fn drop(&mut self) {
        self.drain();
        let _ = self.finished(Ok(()));
    }
}
