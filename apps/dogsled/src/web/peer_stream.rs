//! Share one local IPC follow per peer pane and stream across portal viewers.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use dogsled_contract::agents::{Conversation, DetailSession};
use serde::Deserialize as _;
use tokio::sync::{OnceCell, watch};

use super::AppState;
use super::agents::{PeerAgentEvent, PeerReply};
use crate::observation::{ipc, peer_channel::Stream};

type Key = (String, String, Stream);
pub(super) type Line = Result<Arc<Update>, String>;

#[derive(Debug)]
pub(super) struct Update {
    pub reply: PeerReply,
    pub conversation: Option<Arc<OnceCell<Conversation>>>,
}

type ConversationKey = (Option<String>, String, u64);

fn conversation_key(reply: &PeerReply) -> Option<ConversationKey> {
    if reply.status != 200 {
        return None;
    }
    let PeerAgentEvent { epoch, event } = PeerAgentEvent::deserialize(&reply.body).ok()?;
    if event.pending.is_some_and(|parts| parts.conversation) {
        return None;
    }
    let DetailSession::Available(session) = event.session else {
        return None;
    };
    Some((epoch, session, event.revisions?.conversation))
}
type Sender = watch::Sender<Option<Line>>;

#[derive(Debug, Clone, Default)]
pub(super) struct Followers {
    entries: Arc<Mutex<HashMap<Key, Sender>>>,
}

impl Followers {
    pub(super) fn subscribe(
        &self,
        state: &AppState,
        host: String,
        pane: String,
        stream: Stream,
    ) -> watch::Receiver<Option<Line>> {
        let key = (host, pane, stream);
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(sender) = entries.get(&key)
            && !sender.is_closed()
        {
            return sender.subscribe();
        }
        let (sender, receiver) = watch::channel(None);
        entries.insert(key.clone(), sender.clone());
        drop(entries);
        let followers = self.clone();
        let client = ipc::Client::at(&state.web.dir);
        let stop = state.stop.clone();
        tokio::spawn(async move {
            let result = tokio::select! {
                result = follow(client, key.clone(), &sender) => result,
                () = sender.closed() => Ok(()),
                () = stop.cancelled() => Ok(()),
            };
            if let Err(error) = result {
                sender.send_replace(Some(Err(error)));
            }
            let mut entries = followers
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if entries
                .get(&key)
                .is_some_and(|entry| entry.same_channel(&sender))
            {
                entries.remove(&key);
            }
        });
        receiver
    }
}

async fn follow(client: ipc::Client, key: Key, sender: &Sender) -> Result<(), String> {
    let stream = key.2;
    let (mut follow, _cancel) = tokio::task::spawn_blocking(move || {
        let follow = client.peer_follow(&key.0, &key.1, key.2)?;
        let cancel = follow.cancel_on_drop()?;
        Ok::<_, crate::error::Error>((follow, cancel))
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    let sender = sender.clone();
    tokio::task::spawn_blocking(move || {
        let mut current = None;
        loop {
            let reply = follow.recv().map_err(|error| error.to_string())?;
            // Apply every ordered detail event before replacing the latest view. A
            // screen/files-only revision keeps the conversation's shared read slot.
            let conversation = if stream == Stream::Detail {
                conversation_key(&reply).map(|key| {
                    let (cached, value) =
                        current.get_or_insert_with(|| (key.clone(), Arc::new(OnceCell::new())));
                    if *cached != key {
                        *cached = key;
                        *value = Arc::new(OnceCell::new());
                    }
                    value.clone()
                })
            } else {
                None
            };
            sender.send_replace(Some(Ok(Arc::new(Update {
                reply,
                conversation,
            }))));
        }
    })
    .await
    .map_err(|error| error.to_string())?
}
