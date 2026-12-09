//! Durable portal questions and in-process wake-ups for long polls.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dogsled_contract::questions::{AskBody, Pending, Rejection, ResponseItem, Responses};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::error::{Error, Result};
use crate::ledger::{self, Ledger};

use crate::web_store::questions as records;
/// A durable question, its resolution, and the resolution time.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub(crate) pending: Pending,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) answers: Option<Vec<ResponseItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rejection: Option<Rejection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) answered_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) released: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) dismissed: bool,
    /// Set when `end_turn` ask posted the question. The `interview` tool waits for its own
    /// answers, so its questions have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) asked: Option<Asked>,
}

/// The turn that asked a question with `end_turn` ask, and the inbox that gets the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Asked {
    pub(crate) terminal: String,
    pub(crate) turn: crate::done::Turn,
}

impl Entry {
    fn resolved(&self) -> bool {
        self.released || self.dismissed || self.answers.is_some() || self.rejection.is_some()
    }

    /// The answers or the rejection, with the text the agent reads.
    fn outcome(&self) -> Responses {
        let responses = self.answers.clone().unwrap_or_default();
        Responses {
            id: self.pending.id.clone(),
            text: dogsled_contract::questions::outcome_text(
                &self.pending.questions,
                &responses,
                self.rejection.as_ref(),
            ),
            responses,
            rejection: self.rejection.clone(),
        }
    }

    /// The inbox record that takes the outcome to the agent that asked with `end_turn` ask.
    /// The record id comes from the question, so the record is put once.
    fn answer_record(&self, now: u64) -> Option<crate::inbox::Record> {
        let asked = self.asked.as_ref()?;
        Some(crate::inbox::Record {
            id: format!("answer-{}", self.pending.id),
            terminal: asked.terminal.clone(),
            pane: self.pending.pane.clone(),
            from: crate::inbox::Sender {
                name: Some("your owner".into()),
                ..crate::inbox::Sender::dogsled()
            },
            kind: "answer".into(),
            text: self.outcome().text,
            ask: None,
            created_ms: now,
            state: crate::inbox::State::Pending,
            lease: crate::backoff::Backoff::default(),
            reason: None,
            done_ms: None,
        })
    }
}

enum Resolution {
    Answers(Vec<ResponseItem>),
    Rejected(Rejection),
    Dismissed,
}

/// What a long poll found.
#[derive(Debug, Clone, PartialEq)]
pub enum Poll {
    /// The owner answered or rejected the interview. The outcome is retained.
    Answered(Responses),
    /// Autonomous mode ended the wait without an owner response.
    Released,
    /// The owner closed the question without an answer.
    Dismissed,
    /// Nothing changed before the time ended.
    Timeout,
    /// The question was withdrawn, or it is not there.
    Gone,
}

/// What an answer found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answered {
    /// The answers are saved.
    Saved,
    /// The question is not there: it was withdrawn or never existed.
    Gone,
    /// The question is already resolved.
    Already,
}

/// The questions the portal holds, with the waiters of the long polls.
#[derive(Debug, Clone)]
pub struct Store {
    ledger: Ledger,
    waiters: Arc<Mutex<HashMap<String, watch::Sender<()>>>>,
}

impl Store {
    /// A store over the directory of the given ledger.
    #[must_use]
    pub fn new(ledger: Ledger) -> Self {
        Self {
            ledger,
            waiters: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Insert a fixture without reading the service publication.
    #[cfg(test)]
    pub async fn create(&self, body: AskBody) -> Result<String> {
        let ledger = self.ledger.clone();
        run(move || Self::insert(&ledger, body)).await
    }

    pub(super) async fn create_interactive(&self, body: AskBody) -> Result<Option<String>> {
        let ledger = self.ledger.clone();
        run(move || {
            ledger.with_lock(crate::autonomy::REQUEST_LOCK, || {
                if crate::autonomy::cause_of(&ledger, &body.pane)?.is_some() {
                    return Ok(None);
                }
                Self::insert(&ledger, body).map(Some)
            })
        })
        .await
    }

    fn insert(ledger: &Ledger, body: AskBody) -> Result<String> {
        crate::store::write(ledger, |tx| insert(tx, body, None, ledger::now_ms()))
    }

    /// The questions that wait for an answer, oldest first.
    pub async fn list(&self) -> Result<Vec<Pending>> {
        let ledger = self.ledger.clone();
        run(move || pending(&ledger)).await
    }

    /// Keep the owner's answers and wake the long poll of the question.
    pub async fn answer(&self, id: &str, responses: Vec<ResponseItem>) -> Result<Answered> {
        self.resolve(id, Resolution::Answers(responses)).await
    }

    /// Keep a rejection through the same lock and wake-up as submitted answers.
    pub async fn reject(&self, id: &str, rejection: Rejection) -> Result<Answered> {
        self.resolve(id, Resolution::Rejected(rejection)).await
    }

    /// Close a question and wake its long poll without writing to the agent’s inbox.
    pub async fn dismiss(&self, id: &str) -> Result<Answered> {
        self.resolve(id, Resolution::Dismissed).await
    }

    async fn resolve(&self, id: &str, resolution: Resolution) -> Result<Answered> {
        if !valid_id(id) {
            return Ok(Answered::Gone);
        }
        let ledger = self.ledger.clone();
        let owned = id.to_owned();
        let outcome = run(move || {
            let (outcome, put) = crate::store::write(&ledger, |tx| {
                let Some(mut entry) = records::get(tx, &owned)? else {
                    return Ok((Answered::Gone, false));
                };
                if entry.resolved() {
                    return Ok((Answered::Already, false));
                }
                match resolution {
                    Resolution::Answers(responses) => entry.answers = Some(responses),
                    Resolution::Rejected(rejection) => entry.rejection = Some(rejection),
                    Resolution::Dismissed => entry.dismissed = true,
                }
                let now = ledger::now_ms();
                entry.answered_ms = Some(now);
                records::put(tx, &entry)?;
                let answer = if entry.dismissed {
                    None
                } else {
                    entry.answer_record(now)
                };
                let put = answer.is_some();
                if let Some(record) = answer {
                    crate::inbox::put_in(tx, record)?;
                }
                Ok((Answered::Saved, put))
            })?;
            if put {
                crate::inbox::signal(&ledger);
            }
            Ok(outcome)
        })
        .await?;
        if outcome == Answered::Saved {
            self.wake(id);
        }
        Ok(outcome)
    }

    /// Release a pending question and wake every poll after the commit.
    pub(crate) fn release(&self, id: &str, now: u64) -> Result<bool> {
        let released = crate::store::write(&self.ledger, |tx| records::release(tx, id, now))?;
        if released {
            self.wake(id);
        }
        Ok(released)
    }

    /// Cancel only a pending question. A racing answer or rejection must survive.
    pub async fn withdraw_pending(&self, id: &str) -> Result<Answered> {
        if !valid_id(id) {
            return Ok(Answered::Gone);
        }
        let ledger = self.ledger.clone();
        let owned = id.to_owned();
        let outcome = run(move || {
            crate::store::write(&ledger, |tx| {
                let Some(entry) = records::get(tx, &owned)? else {
                    return Ok(Answered::Gone);
                };
                if entry.resolved() {
                    return Ok(Answered::Already);
                }
                records::remove(tx, &owned)?;
                Ok(Answered::Saved)
            })
        })
        .await?;
        if outcome == Answered::Saved {
            self.wake(id);
            self.forget(id);
        }
        Ok(outcome)
    }

    /// Withdraw a question and wake its long poll. Return whether it was there.
    pub async fn withdraw(&self, id: &str) -> Result<bool> {
        if !valid_id(id) {
            return Ok(false);
        }
        let ledger = self.ledger.clone();
        let owned = id.to_owned();
        let removed =
            run(move || crate::store::write(&ledger, |tx| records::remove(tx, &owned))).await?;
        self.wake(id);
        self.forget(id);
        Ok(removed)
    }

    /// Wait for the answers of a question, for at most `limit`.
    ///
    /// The answers stay in the store until the question is withdrawn, so a
    /// second poll gets them again.
    pub async fn wait(&self, id: &str, limit: Duration) -> Result<Poll> {
        if !valid_id(id) {
            return Ok(Poll::Gone);
        }
        let deadline = tokio::time::Instant::now() + limit;
        // The receiver comes first, so a write between the read and the sleep
        // is not missed.
        let mut receiver = self.sender(id).subscribe();
        let poll = loop {
            if let Some(poll) = self.take(id).await? {
                break poll;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break Poll::Timeout;
            }
            match tokio::time::timeout(remaining, receiver.changed()).await {
                Ok(Ok(())) => {}
                // The sender is gone, so no wake-up comes. The poll reads again
                // after a short sleep.
                Ok(Err(_)) => tokio::time::sleep(Duration::from_millis(50)).await,
                Err(_) => break Poll::Timeout,
            }
        };
        // The waiter lets go of the sender before the store drops it, so the
        // store keeps no entry for a question nobody waits on.
        drop(receiver);
        self.forget(id);
        Ok(poll)
    }

    /// Read the question once. `None` means it still waits.
    async fn take(&self, id: &str) -> Result<Option<Poll>> {
        let ledger = self.ledger.clone();
        let owned = id.to_owned();
        run(move || {
            crate::store::read(&ledger, |tx| {
                let Some(entry) = records::get(tx, &owned)? else {
                    return Ok(Some(Poll::Gone));
                };
                if entry.released {
                    return Ok(Some(Poll::Released));
                }
                if entry.dismissed {
                    return Ok(Some(Poll::Dismissed));
                }
                if !entry.resolved() {
                    return Ok(None);
                }
                Ok(Some(Poll::Answered(entry.outcome())))
            })
        })
        .await
    }

    /// The sender that wakes the waiters of a question.
    fn sender(&self, id: &str) -> watch::Sender<()> {
        self.waiters
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(id.to_owned())
            .or_insert_with(|| watch::channel(()).0)
            .clone()
    }

    /// Wake the waiters of a question.
    pub(super) fn wake(&self, id: &str) {
        let sender = self
            .waiters
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned();
        if let Some(sender) = sender {
            sender.send_replace(());
        }
    }

    /// Drop the sender of a question that no waiter holds any more.
    fn forget(&self, id: &str) {
        let mut waiters = self.waiters.lock().unwrap_or_else(PoisonError::into_inner);
        let unused = waiters
            .get(id)
            .is_some_and(|sender| sender.receiver_count() == 0);
        if unused {
            waiters.remove(id);
        }
    }
}

/// A form that an agent asks with `end_turn` ask, with its local images read and checked.
/// Nothing is saved until `Form::save`.
#[cfg(test)]
pub(crate) struct Form {
    body: AskBody,
    images: Vec<(usize, crate::web::reviews::LocalImage)>,
}

#[cfg(test)]
impl Form {
    /// Read the images that the form names by a path on this host. A relative path starts
    /// at `body.cwd`. Refuse a form with no question, or with an image that cannot be used.
    pub(crate) fn read(body: AskBody) -> Result<Self> {
        use dogsled_contract::questions::Media;
        if body.questions.questions.is_empty() {
            return Err(Error::Invalid(
                "questions has no question; give at least one".into(),
            ));
        }
        let mut images = Vec::new();
        for (index, question) in body.questions.questions.iter().enumerate() {
            let Some(Media::Image { src, .. }) = &question.media else {
                continue;
            };
            if let Some(path) = local_path(src, &body.cwd) {
                images.push((index, crate::web::reviews::local_image(&path)?));
            }
        }
        Ok(Self { body, images })
    }

    /// Save the images and the pending question in the caller's transaction. Return the
    /// question id.
    pub(crate) fn save(
        mut self,
        tx: &rusqlite::Transaction<'_>,
        web: &Ledger,
        asked: Asked,
        now: u64,
    ) -> Result<String> {
        use dogsled_contract::questions::Media;
        for (index, image) in &self.images {
            let url = crate::web::reviews::save_image(tx, web, image)?;
            if let Some(Media::Image { src, .. }) = &mut self.body.questions.questions[*index].media
            {
                *src = url;
            }
        }
        insert(tx, self.body, Some(asked), now)
    }
}

/// The file an image source names on this host, or `None` for a URL the browser loads.
pub(crate) fn local_path(src: &str, cwd: &str) -> Option<std::path::PathBuf> {
    let lower = src.to_ascii_lowercase();
    if src.is_empty()
        || ["http:", "https:", "data:"]
            .iter()
            .any(|s| lower.starts_with(s))
    {
        return None;
    }
    let path = match src.strip_prefix("~/") {
        Some(rest) => std::path::PathBuf::from(std::env::var_os("HOME")?).join(rest),
        None => std::path::PathBuf::from(src),
    };
    Some(std::path::Path::new(cwd).join(path))
}

/// Save a new pending question in the caller's transaction and return its id.
pub(crate) fn insert(
    tx: &rusqlite::Transaction<'_>,
    body: AskBody,
    asked: Option<Asked>,
    now: u64,
) -> Result<String> {
    let id = ledger::new_id();
    let entry = Entry {
        pending: Pending {
            host: crate::hosts::LOCAL.into(),
            id: id.clone(),
            pane: body.pane,
            session: body.session,
            cwd: body.cwd,
            created_ms: now,
            questions: body.questions,
        },
        answers: None,
        rejection: None,
        answered_ms: None,
        released: false,
        dismissed: false,
        asked,
    };
    records::put(tx, &entry)?;
    Ok(id)
}

/// The result of work that reads or writes the question files, run on a
/// blocking thread so it never holds a runtime thread while it waits for the
/// disk.
pub(crate) fn pending(ledger: &Ledger) -> Result<Vec<Pending>> {
    crate::store::read(ledger, records::pending)
}

async fn run<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => Err(Error::Invalid(format!(
            "the portal's own work failed: {error}"
        ))),
    }
}

/// Whether an id belongs to the portal question namespace.
pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use dogsled_contract::questions::QuestionSet;

    fn store() -> Store {
        Store::new(Ledger::temporary())
    }

    fn ask() -> AskBody {
        AskBody {
            questions: QuestionSet {
                title: None,
                description: None,
                questions: Vec::new(),
                extra: serde_json::Map::new(),
            },
            pane: "%1".to_owned(),
            session: "s".to_owned(),
            cwd: "/tmp".to_owned(),
        }
    }

    #[tokio::test]
    async fn a_hostile_id_is_gone() {
        let store = store();
        assert_eq!(
            store
                .wait("../x", Duration::from_millis(10))
                .await
                .expect("wait"),
            Poll::Gone
        );
        assert!(!store.withdraw("../x").await.expect("withdraw"));
    }

    #[tokio::test]
    async fn two_waiters_of_one_question_both_get_the_answers() {
        let store = store();
        let id = store.create(ask()).await.expect("create");
        let first = {
            let store = store.clone();
            let id = id.clone();
            tokio::spawn(async move { store.wait(&id, crate::test_support::WAIT_DEADLINE).await })
        };
        let second = {
            let store = store.clone();
            let id = id.clone();
            tokio::spawn(async move { store.wait(&id, crate::test_support::WAIT_DEADLINE).await })
        };
        // The waiters are up before the answer comes.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            store.answer(&id, Vec::new()).await.expect("answer"),
            Answered::Saved
        );
        assert!(matches!(
            first.await.expect("the waiter").expect("the poll"),
            Poll::Answered(_)
        ));
        assert!(matches!(
            second.await.expect("the waiter").expect("the poll"),
            Poll::Answered(_)
        ));
    }

    #[tokio::test]
    async fn the_answers_stay_until_the_question_is_withdrawn() {
        let store = store();
        let id = store.create(ask()).await.expect("create");
        assert_eq!(store.list().await.expect("list").len(), 1);
        assert_eq!(
            store
                .wait(&id, Duration::from_millis(20))
                .await
                .expect("wait"),
            Poll::Timeout
        );
        assert_eq!(
            store.answer(&id, Vec::new()).await.expect("answer"),
            Answered::Saved
        );
        assert_eq!(
            store.answer(&id, Vec::new()).await.expect("answer"),
            Answered::Already
        );
        // The question is answered, so it is not pending any more.
        assert_eq!(store.list().await.expect("list").len(), 0);
        // A poll that lost its answer gets it again.
        for _ in 0..2 {
            assert!(matches!(
                store
                    .wait(&id, Duration::from_millis(20))
                    .await
                    .expect("wait"),
                Poll::Answered(_)
            ));
        }
        // A withdrawn question is gone.
        assert!(store.withdraw(&id).await.expect("withdraw"));
        assert_eq!(
            store
                .wait(&id, Duration::from_millis(20))
                .await
                .expect("wait"),
            Poll::Gone
        );
    }
}
