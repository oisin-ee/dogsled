//! A real S5-A subprocess and origin observation socket for portal callers.

use super::{Connection, Registry, Session, Start, Stream, lock};
use crate::hosts::Host;
use crate::ledger::Ledger;
use crate::observation::{Domains, Publication, Publisher, Sources, ipc};
use serde_json::json;
use std::process::Command;

pub(crate) struct Fixture {
    _server: ipc::Server,
    _publisher: Publisher,
    session: Option<Box<Session>>,
    registry: Registry,
    host: Host,
}

impl Fixture {
    pub(crate) fn new(origin: &Ledger, remote: Option<&Ledger>, older: bool) -> Self {
        let host = Host {
            id: "peer-id".into(),
            label: "netcup".into(),
            target: Some("netcup-dev".into()),
        };
        let registry = Registry::default();
        let (connection, session) = if let Some(remote) = remote {
            let mut command = Command::new("sh");
            command
                .args([
                    "-c",
                    r#"exec "$1" --ignored --exact "$2" --nocapture 3>&1 1>&2"#,
                    "channel-test",
                ])
                .arg(std::env::current_exe().unwrap())
                .arg("observation::tests::peer::channel_child")
                .env("DOGSLED_STATE", &remote.dir);
            if older {
                command.env("DOGSLED_TEST_OLD_PEER", "1");
            }
            match Session::start(&host, command).unwrap() {
                Start::Ready(session) if !older => {
                    (Connection::Ready(session.link.clone()), Some(session))
                }
                Start::Older if older => (Connection::Older, None),
                _ => panic!("unexpected peer channel capability"),
            }
        } else {
            (Connection::Unavailable, None)
        };
        registry.set(&host, connection);
        let mut publisher = Publisher::new().unwrap();
        publisher.replace(Publication {
            published_ms: 1,
            sources: Sources::default(),
            local: Domains::new(),
            views: Domains::from([("hosts".into(), json!({"data":[{
                "id":host.id, "label":host.label, "target":host.target, "service":"up", "reachable":true,
                "sampled_ms":1, "probe":null, "headroom":null, "error":null, "jobs":[]
            }], "gaps":[]}))]).into(),
            gaps: Vec::new(),
        }).unwrap();
        let mut server = ipc::Server::new(&origin.dir).unwrap();
        server.peers(registry.clone());
        server.bind(publisher.subscribe()).unwrap();
        Self {
            _server: server,
            _publisher: publisher,
            session,
            registry,
            host,
        }
    }

    pub(crate) fn disconnect(&mut self) {
        self.session.take();
        self.registry.set(&self.host, Connection::Unavailable);
    }

    pub(crate) fn detail_subscribers(&self) -> Option<usize> {
        let state = lock(&self.session.as_ref()?.link.state);
        let id = state.follows.get(&("w1:p1".into(), Stream::Detail))?;
        match state.requests.get(id)? {
            super::Pending::Follow(group) => Some(group.subscribers),
            super::Pending::Read { .. } => None,
        }
    }
}
