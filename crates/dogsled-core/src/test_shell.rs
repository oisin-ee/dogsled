//! A test shell for the `Dogsled` app: a real core, real contract payloads, no mocks.

use crux_core::{Core, Request};
use crux_http::protocol::{HttpRequest, HttpResponse, HttpResult};
use dogsled_contract::{
    BoardView, PORTAL_VERSION, PortalEvent, PortalSnapshot,
    inbox::InboxView,
    live::{ConversationUpdate, ServerFrame},
};
use serde_json::json;

use crate::{
    app::{Dogsled, Effect, Event},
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

pub(crate) fn opens(effects: &[Effect]) -> usize {
    effects
        .iter()
        .filter(|effect| {
            matches!(effect, Effect::Live(request)
                if matches!(request.operation, LiveOperation::Open { .. }))
        })
        .count()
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

pub(crate) fn http_requests(effects: &[Effect]) -> usize {
    effects
        .iter()
        .filter(|effect| matches!(effect, Effect::Http(_)))
        .count()
}

pub(crate) struct Shell {
    pub(crate) core: Core<Dogsled>,
    /// The `Open` stream request, kept to deliver on it many times.
    pub(crate) stream: Option<Request<LiveOperation>>,
}

impl Shell {
    pub(crate) fn new() -> Self {
        Self {
            core: Core::new(),
            stream: None,
        }
    }

    pub(crate) fn event(&mut self, event: Event) -> Vec<Effect> {
        let effects = self.core.process_event(event);
        self.keep_stream(effects)
    }

    fn keep_stream(&mut self, effects: Vec<Effect>) -> Vec<Effect> {
        effects
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Live(request)
                    if matches!(request.operation, LiveOperation::Open { .. }) =>
                {
                    self.stream = Some(request);
                    None
                }
                effect => Some(effect),
            })
            .collect()
    }

    /// Start, then restore a session; returns the first read.
    pub(crate) fn session(&mut self, token: Option<&str>) -> Request<HttpRequest> {
        self.event(Event::Start {
            api_url: ORIGIN.into(),
        });
        let effects = self.event(Event::Session {
            token: token.map(str::to_owned),
            api_url: ORIGIN.into(),
        });
        http(effects)
    }

    pub(crate) fn answer(
        &mut self,
        request: &mut Request<HttpRequest>,
        result: HttpResult,
    ) -> Vec<Effect> {
        let effects = self.core.resolve(request, result).expect("an HTTP reply");
        self.keep_stream(effects)
    }

    /// Admit the portal: the first read answers 200 and the stream opens.
    pub(crate) fn admit(&mut self, token: Option<&str>) {
        let mut read = self.session(token);
        let body = serde_json::to_vec(&board()).expect("a board body");
        self.answer(&mut read, reply(200, &body));
        assert!(self.stream.is_some(), "the portal opens its live stream");
    }

    pub(crate) fn deliver(&mut self, result: LiveResult) -> Vec<Effect> {
        let stream = self.stream.as_mut().expect("an open stream");
        let effects = self.core.resolve(stream, result).expect("a live delivery");
        self.keep_stream(effects)
    }

    pub(crate) fn opened(&mut self, socket: u64) -> Vec<Effect> {
        self.deliver(LiveResult::Opened { socket })
    }

    pub(crate) fn text(&mut self, socket: u64, text: String) -> Vec<Effect> {
        self.deliver(LiveResult::Text { socket, text })
    }
}

pub(crate) fn http(effects: Vec<Effect>) -> Request<HttpRequest> {
    effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Http(request) => Some(request),
            _ => None,
        })
        .expect("an HTTP request")
}
