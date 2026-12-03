//! A test shell for the `Dogsled` app: a real core, real contract payloads, no mocks.

use crux_core::{Core, Request};
use crux_http::protocol::{HttpRequest, HttpResponse, HttpResult};
use dogsled_contract::{
    BoardView, PORTAL_VERSION, PortalEvent, PortalSnapshot, endpoints,
    inbox::InboxView,
    live::{ConversationUpdate, ServerFrame},
};
use serde_json::json;

use crate::{
    app::{Credentials, Dogsled, Effect, Event, SessionCause},
    live::{LiveOperation, LiveResult},
};

pub(crate) const ORIGIN: &str = "https://dogsled.test";
pub(crate) const TOKEN: &str = "owner-session-token";

/// A board as `dogsled web` serializes it: one host and one repository with one row.
pub(crate) fn board() -> BoardView {
    serde_json::from_value(json!({
        "hosts": [{"label": "local", "service": "up", "reachable": true, "cores": 8,
                   "eligible": true}],
        "repos": [{"repository": "github.com/oisin-ee/dogsled", "todos": [], "rows": [{
            "group": "running", "kind": "lead", "id": "lead-1", "name": "core", "what": "F1",
            "host": "local", "pane": "w1", "state": "working", "activity": "editing",
            "age_ms": 5000}]}],
        "generated_ms": 1_700_000_000_000_u64,
    }))
    .expect("a board payload")
}

pub(crate) fn reply(status: u16, body: &[u8]) -> HttpResult {
    HttpResult::Ok(HttpResponse::status(status).body(body.to_vec()).build())
}

pub(crate) fn snapshot(epoch: &str, revision: u64) -> PortalSnapshot {
    PortalSnapshot {
        version: PORTAL_VERSION,
        dogsled: "0.42.0".into(),
        epoch: epoch.into(),
        revision,
        published_ms: 1_700_000_000_100,
        board: Some(board()),
        agents: Some(Vec::new()),
        inbox: None,
        repos: None,
        pull_requests: None,
        lead_teams: None,
        repository_decisions: None,
        autonomy: None,
        lead_starts: None,
        gaps: Vec::new(),
    }
}

pub(crate) fn text(frame: &ServerFrame) -> String {
    serde_json::to_string(frame).expect("a server frame")
}

pub(crate) fn portal(epoch: &str, revision: u64) -> String {
    portal_snapshot(snapshot(epoch, revision))
}

pub(crate) fn portal_snapshot(snapshot: PortalSnapshot) -> String {
    text(&ServerFrame::Portal {
        event: PortalEvent::Snapshot(Box::new(snapshot)),
    })
}

pub(crate) fn inbox() -> String {
    text(&ServerFrame::Inbox {
        result: Ok(InboxView {
            count: 0,
            items: Vec::new(),
            gaps: Vec::new(),
        }),
    })
}

pub(crate) fn conversation(id: u64, update: ConversationUpdate) -> String {
    text(&ServerFrame::Conversation {
        id,
        update: Box::new(update),
    })
}

pub(crate) fn header(request: &Request<HttpRequest>, name: &str) -> Option<String> {
    request
        .operation
        .headers
        .iter()
        .find(|header| header.name.eq_ignore_ascii_case(name))
        .map(|header| header.value.clone())
}

/// The frames of each `Write`, by socket, as JSON values.
pub(crate) fn writes(effects: &[Effect]) -> Vec<(u64, Vec<serde_json::Value>)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Live(request) => match &request.operation {
                LiveOperation::Write { socket, frames, .. } => Some((
                    *socket,
                    frames
                        .iter()
                        .map(|frame| serde_json::from_str(frame).expect("a JSON frame"))
                        .collect(),
                )),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

pub(crate) fn closes(effects: &[Effect]) -> usize {
    effects
        .iter()
        .filter(|effect| {
            matches!(effect, Effect::Live(request)
                if matches!(request.operation, LiveOperation::Close { .. }))
        })
        .count()
}

/// The sockets of each `Reconnect`.
pub(crate) fn reconnects(effects: &[Effect]) -> Vec<u64> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Live(request) => match request.operation {
                LiveOperation::Reconnect { socket, .. } => Some(socket),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

pub(crate) fn http_requests(effects: &[Effect]) -> usize {
    effects
        .iter()
        .filter(|effect| matches!(effect, Effect::Http(_)))
        .count()
}

/// Credentials of the test owner, expiring at `expires_at`.
pub(crate) fn credentials(token: &str, expires_at: u64) -> Credentials {
    Credentials {
        token: token.into(),
        subject: "owner".into(),
        expires_at: Some(expires_at),
    }
}

/// A 200 board reply stamped with its publication, as `dogsled web` sends it.
pub(crate) fn board_reply(board: &BoardView, epoch: &str, revision: u64) -> HttpResult {
    HttpResult::Ok(
        HttpResponse::status(200)
            .header(endpoints::OBSERVATION_VERSION, PORTAL_VERSION.to_string())
            .header(endpoints::OBSERVATION_EPOCH, epoch)
            .header(endpoints::OBSERVATION_REVISION, revision.to_string())
            .body(serde_json::to_vec(board).expect("a board body"))
            .build(),
    )
}

/// A test shell. Each step returns its effects, except each `Open`, which the shell keeps
/// to deliver on. Every live operation is also recorded, in order.
pub(crate) struct Shell {
    pub(crate) core: Core<Dogsled>,
    /// Every `Open` stream request, oldest first. `deliver` resolves the newest.
    pub(crate) streams: Vec<Request<LiveOperation>>,
    /// Every live operation that the core emitted, in order.
    pub(crate) live: Vec<LiveOperation>,
    /// The SDK's last rotation sequence.
    rotation: u64,
}

impl Shell {
    pub(crate) fn new() -> Self {
        Self {
            core: Core::new(),
            streams: Vec::new(),
            live: Vec::new(),
            rotation: 0,
        }
    }

    pub(crate) fn event(&mut self, event: Event) -> Vec<Effect> {
        let effects = self.core.process_event(event);
        self.record(effects)
    }

    fn record(&mut self, effects: Vec<Effect>) -> Vec<Effect> {
        effects
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Live(request) => {
                    self.live.push(request.operation.clone());
                    if matches!(request.operation, LiveOperation::Open { .. }) {
                        self.streams.push(request);
                        None
                    } else {
                        Some(Effect::Live(request))
                    }
                }
                effect => Some(effect),
            })
            .collect()
    }

    /// The count of recorded `Open`s.
    pub(crate) fn opens(&self) -> usize {
        self.streams.len()
    }

    /// Acknowledge each `Write`, `Reconnect` and `Close` of a step, as a shell does. The
    /// acknowledgement changes nothing.
    pub(crate) fn acknowledge(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            if let Effect::Live(mut request) = effect {
                let result = if matches!(request.operation, LiveOperation::Close { .. }) {
                    LiveResult::Closed
                } else {
                    LiveResult::Sent
                };
                let effects = self.core.resolve(&mut request, result).expect("an ack");
                assert!(effects.is_empty(), "an acknowledgement emits nothing");
            }
        }
    }

    /// Start, then restore a session; returns the first read.
    pub(crate) fn session(&mut self, token: Option<&str>) -> Request<HttpRequest> {
        self.event(Event::Start {
            api_url: ORIGIN.into(),
        });
        let start = self
            .core
            .view()
            .restore
            .expect("the start waits for its session");
        let effects = self.event(Event::Session {
            cause: SessionCause::Restored { start },
            credentials: token.map(|token| credentials(token, 1_000)),
            api_url: ORIGIN.into(),
        });
        http(effects)
    }

    /// The SDK's next rotation of the current session, to `token`.
    pub(crate) fn refresh(&mut self, token: &str) -> Vec<Effect> {
        let session = self.core.view().session.expect("a signed-in session");
        self.rotation += 1;
        self.event(Event::CredentialsRefreshed {
            session,
            rotation: self.rotation,
            credentials: credentials(token, 1_000),
        })
    }

    /// Replace the session for the current origin, as a sign-in does.
    pub(crate) fn replace(&mut self, token: Option<&str>) -> Vec<Effect> {
        self.event(Event::Session {
            cause: SessionCause::Replaced,
            credentials: token.map(|token| credentials(token, 1_000)),
            api_url: ORIGIN.into(),
        })
    }

    pub(crate) fn answer(
        &mut self,
        request: &mut Request<HttpRequest>,
        result: HttpResult,
    ) -> Vec<Effect> {
        let effects = self.core.resolve(request, result).expect("an HTTP reply");
        self.record(effects)
    }

    /// Admit the portal: the first read answers 200 and the stream opens.
    pub(crate) fn admit(&mut self, token: Option<&str>) {
        let mut read = self.session(token);
        self.answer(&mut read, board_reply(&board(), "serve", 1));
        assert_eq!(self.opens(), 1, "the portal opens its live stream");
    }

    pub(crate) fn deliver(&mut self, result: LiveResult) -> Vec<Effect> {
        let stream = self.streams.last_mut().expect("an open stream");
        let effects = self.core.resolve(stream, result).expect("a live delivery");
        self.record(effects)
    }

    pub(crate) fn opened(&mut self, socket: u64) -> Vec<Effect> {
        self.deliver(LiveResult::Opened { socket })
    }

    pub(crate) fn text(&mut self, socket: u64, text: String) -> Vec<Effect> {
        self.deliver(LiveResult::Text { socket, text })
    }

    pub(crate) fn lost(&mut self, socket: u64, code: Option<u16>) -> Vec<Effect> {
        self.deliver(LiveResult::Disconnected { socket, code })
    }
}

#[track_caller]
pub(crate) fn http(effects: Vec<Effect>) -> Request<HttpRequest> {
    effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Http(request) => Some(request),
            _ => None,
        })
        .expect("an HTTP request")
}
