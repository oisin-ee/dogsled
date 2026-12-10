use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::sync::mpsc;

use serde_json::{Value, json};
use tokio::sync::watch;

use super::super::{PortalState, listen, serve_until};
use crate::ledger::Ledger;
use crate::observation::{Domains, Publication, Publisher, Sources, ipc, peers};
use crate::service::wake::Dirty;
use crate::test_support::WAIT_DEADLINE;

fn request(
    port: u16,
    method: &str,
    host: &str,
    headers: &str,
    path: &str,
    body: &str,
) -> (u16, String, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(WAIT_DEADLINE)).unwrap();
    stream.set_write_timeout(Some(WAIT_DEADLINE)).unwrap();
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    let status = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(body).unwrap()
    };
    (status, headers.to_owned(), body)
}

fn observed_hosts() -> Publication {
    Publication {
        published_ms: 1,
        sources: Sources::default(),
        local: Domains::new(),
        views: [("hosts".into(), json!({"data": [
            {"id":"local", "label":"local", "service":"up", "reachable":true, "jobs":[]},
            {"id":"one", "label":"runner", "target":"runner.invalid", "service":"down", "reachable":false, "jobs":[]},
            {"id":"two", "label":"other", "target":"other.invalid", "service":"down", "reachable":false, "jobs":[]}
        ], "gaps":[]}))].into_iter().collect::<Domains>().into(),
        gaps: Vec::new(),
    }
}

const BY_LABEL: &str = "/api/hosts/runner/retry";
const BY_ID: &str = "/api/hosts/one/retry";

fn refusals(port: u16, host: &str, origin: &str, bearer: &str) {
    for headers in ["", "Origin: https://foreign.invalid\r\n"] {
        assert_eq!(request(port, "POST", host, headers, BY_LABEL, "").0, 403);
    }
    assert_eq!(
        request(port, "POST", "foreign.invalid", bearer, BY_LABEL, "").0,
        403
    );
    assert_eq!(request(port, "GET", host, origin, BY_LABEL, "").0, 405);
    assert_eq!(request(port, "POST", host, origin, BY_LABEL, "{}").0, 400);
    assert_eq!(
        request(port, "POST", host, origin, "/api/hosts/unknown/retry", "").0,
        404
    );
}

#[tokio::test]
async fn retry_is_guarded_local_ipc_and_shares_an_active_host_attempt() {
    let ledger = Ledger::temporary();
    let (send, wakes) = mpsc::channel();
    let dirty = Dirty::new(send);
    let mut publisher = Publisher::new().unwrap();
    let mut observer = ipc::Server::new(&ledger.dir).unwrap();
    observer.branches(peers::Interests::default(), dirty.clone());
    observer.bind(publisher.subscribe()).unwrap();
    let (_portal, portal) = watch::channel(PortalState::default());
    let (listener, state) = listen(&ledger, 0, portal).await.unwrap();
    let port = state.port;
    let token = state.token.as_str().to_owned();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve_until(listener, state, async move {
        stopped.await.unwrap_or_default();
    }));

    tokio::task::spawn_blocking(move || {
        let host = format!("127.0.0.1:{port}");
        let origin = format!("Origin: http://{host}\r\n");
        let bearer = format!("Authorization: Bearer {token}\r\n");
        let public_post = || request(port, "POST", &host, &origin, BY_LABEL, "");
        assert_eq!(public_post().0, 503);
        publisher.replace(observed_hosts()).unwrap();
        refusals(port, &host, &origin, &bearer);
        assert!(dirty.take_peers().is_empty());
        assert!(wakes.try_recv().is_err());
        assert_eq!(
            request(port, "POST", &host, &origin, "/api/hosts/local/retry", "").0,
            202
        );
        assert!(matches!(
            wakes.recv_timeout(WAIT_DEADLINE).unwrap(),
            crate::service::Event::Observe
        ));
        assert_eq!(dirty.take(), crate::service::wake::LOCAL);
        assert!(dirty.take_peers().is_empty());

        let (status, headers, first) = public_post();
        assert_eq!(status, 202, "{first}");
        assert!(
            headers.contains("content-type: application/json"),
            "{headers}"
        );
        assert!(headers.contains("cache-control: no-store"), "{headers}");
        let attempt = first["retry_token"].as_str().unwrap();
        assert!(matches!(
            wakes.recv_timeout(WAIT_DEADLINE).unwrap(),
            crate::service::Event::Observe
        ));
        assert_eq!(dirty.take_peers().into_iter().collect::<Vec<_>>(), ["one"]);
        assert_eq!(dirty.take_peer("one").as_deref(), Some(attempt));

        std::thread::scope(|scope| {
            let authenticated = scope.spawn(|| request(port, "POST", &host, &bearer, BY_ID, ""));
            for (status, _, joined) in [public_post(), authenticated.join().unwrap()] {
                assert_eq!(status, 202, "{joined}");
                assert_eq!(first, joined);
            }
        });
        assert!(dirty.take_peers().is_empty());
        dirty.finish_peer("one", attempt);
        assert!(
            dirty.take_peers().is_empty(),
            "the joined request queued a second probe"
        );
        let (status, _, next) = public_post();
        assert_eq!(status, 202, "{next}");
        assert_ne!(first, next);
        assert_eq!(dirty.take_peers().into_iter().collect::<Vec<_>>(), ["one"]);

        drop(observer);
        assert_eq!(public_post().0, 503);
    })
    .await
    .unwrap();

    stop.send(()).unwrap();
    server.await.unwrap().unwrap();
}
