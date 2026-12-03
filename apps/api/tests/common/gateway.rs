// The gateway against a real `dogsled web` (common/dogsled.rs). The tests
// that must prove where a frame or a request went put a recorder
// (common/recorder.rs) between the gateway and `dogsled web`.
// These tests run `dogsled web` without `dogsled serve`, and Auth is the
// template's double; the dev stack unit proves the owner's path with real
// Auth and a running `serve`.

use axum::response::IntoResponse;
use dogsled_contract::agents::AgentAddress;
use dogsled_contract::live::{CLOSE_FORBIDDEN, CLOSE_UNAUTHENTICATED, ClientFrame, ServerFrame};
use futures_util::{SinkExt, StreamExt};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

impl TestApi {
    /// An API whose gateway forwards to a real `dogsled web`.
    async fn start_gateway(dogsled: &Dogsled) -> Self {
        Self::start_with(&dogsled.entrance(), &dogsled.token_path()).await
    }

    /// The app router on a real loopback listener, for sockets and streams.
    async fn listen(&self) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let service = self
            .router
            .clone()
            .into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, service).await });
        address
    }

    /// A new token of the same user, as a session refresh gives.
    async fn renew(&self, user: &User, lifetime: u64) -> String {
        let live = confirmed(&user.id, &user.email);
        self.token(&user.id, &user.email, lifetime, live).await.0
    }

    /// The number of `/user` requests that Auth received.
    async fn user_requests(&self) -> usize {
        self.auth
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.url.path() == "/auth/v1/user")
            .count()
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Status, content type and body of a reply.
async fn reply(response: reqwest::Response) -> (u16, Option<String>, Vec<u8>) {
    let status = response.status().as_u16();
    let kind = response
        .headers()
        .get("content-type")
        .map(|value| value.to_str().unwrap().to_owned());
    (status, kind, response.bytes().await.unwrap().to_vec())
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// A gateway on a real listener, before a real `dogsled web`.
async fn gateway() -> (Dogsled, TestApi, String) {
    let dogsled = Dogsled::start();
    let api = TestApi::start_gateway(&dogsled).await;
    let address = format!("http://{}", api.listen().await);
    (dogsled, api, address)
}

#[tokio::test]
async fn gateway_board_needs_an_owner_and_equals_the_entrance() {
    let (dogsled, api, address) = gateway().await;
    let anonymous = api.server.get("/api/board").await;
    anonymous.assert_status(StatusCode::UNAUTHORIZED);
    assert!(matches!(
        failure::<GetBoard>(&anonymous),
        Failure::Common(CommonError::Unauthorized(_))
    ));
    let outsider = api.sign_in("outsider@example.test", 600).await;
    let refused = api
        .server
        .get("/api/board")
        .authorization_bearer(&outsider.token)
        .await;
    refused.assert_status(StatusCode::FORBIDDEN);
    assert!(matches!(
        failure::<GetBoard>(&refused),
        Failure::Common(CommonError::Forbidden(_))
    ));
    let owner = api.user().await;
    let through = reply(
        client()
            .get(format!("{address}/api/board"))
            .bearer_auth(&owner.token)
            .send()
            .await
            .unwrap(),
    )
    .await;
    let direct = reply(
        dogsled
            .direct(reqwest::Method::GET, "/api/board")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(through, direct);
    // HEAD is not in the route table, even for a GET row. It is refused
    // before the token is read and before Auth is asked.
    let asked = api.user_requests().await;
    api.server
        .method(axum::http::Method::HEAD, "/api/board")
        .authorization_bearer(&owner.token)
        .await
        .assert_status(StatusCode::METHOD_NOT_ALLOWED);
    api.server
        .method(axum::http::Method::HEAD, "/api/board")
        .await
        .assert_status(StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(api.user_requests().await, asked, "HEAD asked Auth");
}

/// A development fault answers one request with its typed error, and the next
/// request reaches the running entrance. An Auth outage is the gateway's typed
/// unavailable reply, not one of `dogsled web`.
#[tokio::test]
async fn gateway_board_failures_are_typed_and_a_fault_is_one_shot() {
    let (dogsled, api, address) = gateway().await;
    let owner = api.user().await;
    let direct = || async {
        reply(
            dogsled
                .direct(reqwest::Method::GET, "/api/board")
                .send()
                .await
                .unwrap(),
        )
        .await
    };
    for (error, status) in [
        ("Unauthorized", 401),
        ("Forbidden", 403),
        ("NotFound", 404),
        ("BadInput", 400),
        ("TooManyRequests", 429),
        ("ServiceUnavailable", 503),
    ] {
        api.server
            .post("/_dev/faults")
            .json(&json!({"path": "/api/board", "error": error}))
            .await
            .assert_status(StatusCode::NO_CONTENT);
        // A different path must not consume the armed fault.
        api.server
            .get("/api/unrelated")
            .authorization_bearer(&owner.token)
            .await
            .assert_status_not_found();
        let failed = api
            .server
            .get("/api/board")
            .authorization_bearer(&owner.token)
            .await;
        assert_eq!(failed.status_code().as_u16(), status);
        assert!(matches!(
            failure::<GetBoard>(&failed),
            Failure::Common(_)
        ));
        assert_eq!(
            failed
                .json::<serde_json::Value>()
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            vec![error]
        );
        let recovered = reply(
            client()
                .get(format!("{address}/api/board"))
                .bearer_auth(&owner.token)
                .send()
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(recovered, direct().await, "after {error}");
    }
    // The same token, while Auth fails every request: it refused no
    // credential.
    api.auth.reset().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(503))
        .mount(&api.auth)
        .await;
    let outage = api
        .server
        .get("/api/board")
        .authorization_bearer(&owner.token)
        .await;
    outage.assert_status(StatusCode::SERVICE_UNAVAILABLE);
    assert!(matches!(
        failure::<GetBoard>(&outage),
        Failure::Common(CommonError::ServiceUnavailable(_))
    ));
}

#[tokio::test]
async fn gateway_refuses_a_token_whose_email_is_not_the_current_owner_email() {
    let (dogsled, api, address) = gateway().await;
    let owner = api.user().await;
    // The owner changed the email. The unexpired token still claims the old
    // one. Each token has its own lifetime: ES256 signatures of equal claims
    // are equal, and Auth answers each token by its header.
    let (moved, _) = api
        .token(&owner.id, OWNER, 599, confirmed(&owner.id, "moved@example.test"))
        .await;
    // The email of the live user is not confirmed.
    let (unconfirmed, _) = api
        .token(&owner.id, OWNER, 598, json!({ "id": owner.id, "email": OWNER }))
        .await;
    let mut refused_tokens = vec![moved.clone(), unconfirmed];
    // A confirmation that is not an RFC 3339 timestamp confirms nothing.
    for (lifetime, confirmation) in (590..).zip([
        json!(true),
        json!(""),
        json!("yesterday"),
        json!({}),
        json!(1_767_225_600),
    ]) {
        let live = json!({ "id": owner.id, "email": OWNER, "email_confirmed_at": confirmation });
        refused_tokens.push(api.token(&owner.id, OWNER, lifetime, live).await.0);
    }
    for token in &refused_tokens {
        let refused = client()
            .get(format!("{address}/api/board"))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_eq!(refused.status(), 403);
    }
    // Case and surrounding space do not make two emails different.
    let (spelled, _) = api
        .token(
            &owner.id,
            &OWNER.to_uppercase(),
            600,
            confirmed(&owner.id, &format!(" {OWNER} ")),
        )
        .await;
    let through = client()
        .get(format!("{address}/api/board"))
        .bearer_auth(&spelled)
        .send()
        .await
        .unwrap();
    let direct = dogsled
        .direct(reqwest::Method::GET, "/api/board")
        .send()
        .await
        .unwrap();
    assert_eq!(through.status(), direct.status());
    // The socket refuses the moved token as a first frame and as a renewal.
    let mut live = socket(&address).await;
    live.send(authenticate(&moved)).await.unwrap();
    assert_eq!(closed_with(&mut live).await, Some(CLOSE_FORBIDDEN));
    let mut live = socket(&address).await;
    admitted(&mut live, &owner.token).await;
    live.send(authenticate(&moved)).await.unwrap();
    assert_eq!(closed_with(&mut live).await, Some(CLOSE_FORBIDDEN));
}

#[tokio::test]
async fn gateway_refuses_encoded_separators_in_host_rows() {
    let dogsled = Dogsled::start();
    let recorder = Recorder::start(dogsled.entrance()).await;
    let api = TestApi::start_with(&recorder.entrance(), &dogsled.token_path()).await;
    let address = format!("http://{}", api.listen().await);
    let owner = api.user().await;
    let id = dogsled.submit("session-diff", "diff").await;
    // `dogsled web` decodes the wildcard of `/api/hosts/{host}/{*resource}`
    // and splits it at `/` again, so `%2F` would dispatch the diff row. The
    // gateway refuses an encoded `\` there as well.
    for path in [
        format!("/api/hosts/local/reviews/{id}%2Fdiff"),
        format!("/api/hosts/local/reviews/{id}%2fdiff"),
        format!("/api/hosts/local/reviews/{id}%5Cdiff"),
    ] {
        let refused = client()
            .get(format!("{address}{path}"))
            .bearer_auth(&owner.token)
            .send()
            .await
            .unwrap();
        assert_eq!(refused.status(), 404, "{path}");
        assert_eq!(
            refused.json::<serde_json::Value>().await.unwrap(),
            json!({"NotFound": {}}),
            "{path}"
        );
    }
    assert!(
        recorder.connections().is_empty(),
        "a request went upstream: {}",
        recorder.connections()[0].upstream()
    );
}

#[tokio::test]
async fn gateway_refuses_a_body_on_an_asset_request() {
    // An entrance that accepts and never answers: a forwarded request would hang.
    let entrance = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let token = std::env::temp_dir().join(format!("gw-body-{}", std::process::id()));
    std::fs::write(&token, "test-portal-token\n").unwrap();
    let api = TestApi::start_with(&entrance.local_addr().unwrap().to_string(), &token).await;
    let address = api.listen().await;
    for head in [
        "GET /index.js HTTP/1.1\r\nHost: gateway\r\nContent-Length: 100\r\n\r\npartial",
        "HEAD /index.js HTTP/1.1\r\nHost: gateway\r\nTransfer-Encoding: chunked\r\n\r\n7\r\npartial",
    ] {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream.write_all(head.as_bytes()).await.unwrap();
        let mut reply = Vec::new();
        let mut buffer = [0; 1024];
        while !reply.windows(4).any(|end| end == b"\r\n\r\n") {
            let read = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buffer))
                .await
                .expect("the gateway did not answer a partial upload")
                .unwrap();
            assert!(read > 0, "the gateway closed without a reply");
            reply.extend_from_slice(&buffer[..read]);
        }
        let reply = String::from_utf8_lossy(&reply);
        assert!(reply.starts_with("HTTP/1.1 400"), "{reply}");
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(500), entrance.accept())
            .await
            .is_err(),
        "the gateway dialled the entrance"
    );
}

/// The forwarder holds a real upstream event stream open across two chunks.
/// Through the public router this URL is a producer route and is refused
/// (see `gateway_refuses_producer_and_unknown_routes`).
#[tokio::test]
async fn gateway_forward_streams_one_open_sse_reply() {
    let dogsled = Dogsled::start();
    let gateway = api::gateway::Gateway::load(Some(&json!({
        "gateway": {
            "owners": [OWNER],
            "entrance": dogsled.entrance(),
            "token_path": dogsled.token_path(),
        }
    })))
    .unwrap();
    dogsled.decide("session-sse", "first").await;
    let request = axum::extract::Request::get("/api/sessions/session-sse/decisions")
        .body(axum::body::Body::empty())
        .unwrap();
    let response = api::gateway::http::forward(&gateway, request)
        .await
        .unwrap()
        .into_response();
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()["content-type"].to_str().unwrap(),
        "text/event-stream"
    );
    let mut body = response.into_body().into_data_stream();
    let mut next = async || {
        let mut text = String::new();
        // One SSE event ends with an empty line.
        while !text.contains("\n\n") {
            let chunk = tokio::time::timeout(Duration::from_secs(10), body.next())
                .await
                .expect("a chunk before the deadline")
                .expect("the stream stays open")
                .unwrap();
            text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
        text
    };
    let first = next().await;
    assert!(first.contains("first"), "{first}");
    // The second decision is made while the reply is open.
    dogsled.decide("session-sse", "second").await;
    let second = next().await;
    assert!(second.contains("second"), "{second}");
}

#[tokio::test]
async fn gateway_forwards_an_owner_post_body_and_query() {
    let (dogsled, api, address) = gateway().await;
    let owner = api.user().await;
    let id = dogsled.submit("session-post", "post").await;
    // No owner POST reads its query, so the GET row below proves the query.
    let approved = client()
        .post(format!("{address}/api/reviews/{id}/approve?trace=1&trace=2"))
        .bearer_auth(&owner.token)
        .json(&json!({ "notes": "through the gateway" }))
        .send()
        .await
        .unwrap();
    assert_eq!(approved.status(), 200);
    let review: serde_json::Value = dogsled
        .direct(reqwest::Method::GET, &format!("/api/reviews/{id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        review.to_string().matches("through the gateway").count(),
        1,
        "{review}"
    );
    for query in ["from=1&to=1", "from=1&to=9", "to=x"] {
        let path = format!("/api/reviews/{id}/diff?{query}");
        let through = reply(
            client()
                .get(format!("{address}{path}"))
                .bearer_auth(&owner.token)
                .send()
                .await
                .unwrap(),
        )
        .await;
        let direct = reply(
            dogsled
                .direct(reqwest::Method::GET, &path)
                .send()
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(through, direct, "{query}");
    }
}

#[tokio::test]
async fn gateway_refuses_producer_and_unknown_routes() {
    let (dogsled, api, address) = gateway().await;
    let owner = api.user().await;
    let pending = || async {
        dogsled
            .direct(reqwest::Method::GET, "/api/questions")
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap()["pending"]
            .as_array()
            .unwrap()
            .len()
    };
    let ask = json!({
        "questions": {"title": "Choice", "questions": [
            {"id": "q1", "type": "single", "question": "Which one?", "options": ["A", "B"]}
        ]},
        "pane": "%1",
        "session": "session-ask",
        "cwd": "/tmp",
    });
    // Pi's create: the path is an owner row only for GET.
    let created = client()
        .post(format!("{address}/api/questions"))
        .bearer_auth(&owner.token)
        .json(&ask)
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), 405);
    assert_eq!(pending().await, 0, "the question reached the entrance");
    // Pi's withdraw of a real pending question.
    let asked: serde_json::Value = dogsled
        .direct(reqwest::Method::POST, "/api/questions")
        .json(&ask)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let question = asked["id"].as_str().unwrap();
    let withdrawn = client()
        .delete(format!("{address}/api/questions/{question}"))
        .bearer_auth(&owner.token)
        .send()
        .await
        .unwrap();
    assert_eq!(withdrawn.status(), 404);
    assert_eq!(
        withdrawn.json::<serde_json::Value>().await.unwrap(),
        json!({"NotFound": {}})
    );
    assert_eq!(pending().await, 1, "the withdrawal reached the entrance");
    // Pi's activity publication: the path is an owner row only for GET.
    let published = client()
        .put(format!("{address}/api/agents/local/%251/activity"))
        .bearer_auth(&owner.token)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(published.status(), 405);
    // The session decision stream, which has an event to replay, and an
    // unknown path: the entrance answers each with a different body, so the
    // gateway's own 404 did not come from it.
    dogsled.decide("session-ask", "decided").await;
    for path in ["/api/sessions/session-ask/decisions", "/api/unknown"] {
        let refused = client()
            .get(format!("{address}{path}"))
            .bearer_auth(&owner.token)
            .send()
            .await
            .unwrap();
        assert_eq!(refused.status(), 404, "{path}");
        assert_eq!(
            refused.json::<serde_json::Value>().await.unwrap(),
            json!({"NotFound": {}}),
            "{path}"
        );
    }
    let upstream = dogsled
        .direct(reqwest::Method::GET, "/api/unknown")
        .send()
        .await
        .unwrap();
    assert_ne!(
        upstream.json::<serde_json::Value>().await.ok(),
        Some(json!({"NotFound": {}}))
    );
}

#[tokio::test]
async fn gateway_serves_the_bundle_without_a_session() {
    let (dogsled, _api, address) = gateway().await;
    let through = reply(client().get(format!("{address}/")).send().await.unwrap()).await;
    let direct = reply(
        dogsled
            .direct(reqwest::Method::GET, "/")
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(through.0, 200);
    assert!(!through.2.is_empty());
    assert_eq!(through, direct);
    // A zero length in another decimal spelling is still no body.
    let mut stream =
        tokio::net::TcpStream::connect(address.trim_start_matches("http://"))
            .await
            .unwrap();
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: gateway\r\nContent-Length: 000\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut head = [0; 12];
    tokio::time::timeout(Duration::from_secs(10), stream.read_exact(&mut head))
        .await
        .expect("the gateway did not answer")
        .unwrap();
    assert_eq!(&head, b"HTTP/1.1 200", "{}", String::from_utf8_lossy(&head));
    // The entrance itself refuses the page without the portal token.
    let bare = client()
        .get(format!("http://{}/", dogsled.entrance()))
        .send()
        .await
        .unwrap();
    assert_eq!(bare.status(), 401);
}

async fn socket(address: &str) -> Socket {
    let url = format!("{}/api/live", address.replacen("http", "ws", 1));
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

fn authenticate(token: &str) -> Message {
    Message::text(
        serde_json::to_string(&ClientFrame::Authenticate {
            token: token.to_owned(),
        })
        .unwrap(),
    )
}

/// What a socket says next.
#[derive(Debug, PartialEq)]
enum Heard {
    Text(String),
    Closed,
    Silent,
}

async fn hear(socket: &mut Socket, wait: Duration) -> Heard {
    let until = tokio::time::Instant::now() + wait;
    loop {
        match tokio::time::timeout_at(until, socket.next()).await {
            Err(_) => return Heard::Silent,
            Ok(Some(Ok(Message::Text(text)))) => return Heard::Text(text.to_string()),
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
            Ok(_) => return Heard::Closed,
        }
    }
}

/// Wait for the close, past any publication.
async fn closes_within(socket: &mut Socket, wait: Duration) -> bool {
    let until = tokio::time::Instant::now() + wait;
    loop {
        match hear(socket, until - tokio::time::Instant::now()).await {
            Heard::Text(_) => {}
            Heard::Closed => return true,
            Heard::Silent => return false,
        }
    }
}

/// The gateway answers a ping while the socket is open.
async fn alive(socket: &mut Socket) -> bool {
    if socket.send(Message::Ping(b"alive"[..].into())).await.is_err() {
        return false;
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        match tokio::time::timeout_at(until, socket.next()).await {
            Ok(Some(Ok(Message::Pong(data)))) if &data[..] == b"alive" => return true,
            Ok(Some(Ok(Message::Text(_) | Message::Ping(_) | Message::Pong(_)))) => {}
            _ => return false,
        }
    }
}

/// The code of the close frame that ends the socket: `None` for a close frame
/// without a code, or for an end without a close frame.
async fn closed_with(socket: &mut Socket) -> Option<u16> {
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        match tokio::time::timeout_at(until, socket.next()).await {
            Err(_) => panic!("the socket is still open"),
            Ok(Some(Ok(Message::Close(frame)))) => return frame.map(|frame| frame.code.into()),
            Ok(Some(Ok(_))) => {}
            Ok(_) => return None,
        }
    }
}

/// The first publication after a valid owner frame is a real portal frame.
async fn admitted(socket: &mut Socket, token: &str) {
    socket.send(authenticate(token)).await.unwrap();
    let Heard::Text(text) = hear(socket, Duration::from_secs(10)).await else {
        panic!("no publication after Authenticate");
    };
    assert!(
        matches!(serde_json::from_str(&text), Ok(ServerFrame::Portal { .. })),
        "{text}"
    );
}

#[tokio::test]
async fn gateway_live_relays_only_open_frames_upstream() {
    let dogsled = Dogsled::start();
    let recorder = Recorder::start(dogsled.entrance()).await;
    let api = TestApi::start_with(&recorder.entrance(), &dogsled.token_path()).await;
    let address = format!("http://{}", api.listen().await);
    let owner = api.user().await;
    let mut live = socket(&address).await;
    assert_eq!(hear(&mut live, Duration::from_secs(2)).await, Heard::Silent);
    assert!(recorder.connections().is_empty());
    admitted(&mut live, &owner.token).await;
    let relayed = recorder.next(0).await;
    // An `Open` frame goes upstream as the gateway serializes it: a nested
    // field outside the schema stays behind.
    let marker = format!("marker-{}", Uuid::new_v4());
    let sent = json!({
        "type": "open",
        "id": 1,
        "address": {"host": "local", "pane": "%1", marker.clone(): 1},
    });
    let open = serde_json::to_string(&ClientFrame::Open {
        id: 1,
        address: Some(AgentAddress::local("%1")),
        conversation: None,
    })
    .unwrap();
    live.send(Message::text(sent.to_string())).await.unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while !relayed.upstream().contains(&open) {
        assert!(Instant::now() < until, "{}", relayed.upstream());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !relayed.upstream().contains(&marker),
        "{}",
        relayed.upstream()
    );
    assert!(!relayed.upstream().contains(&owner.token));
    // An `Open` frame with an address that `dogsled web` refuses ends the
    // socket at the gateway, as `dogsled web` would end it, and does not go
    // upstream.
    live.send(Message::text(
        json!({"type": "open", "id": 2, "address": {"host": "", "pane": "%2"}}).to_string(),
    ))
    .await
    .unwrap();
    assert_eq!(closed_with(&mut live).await, None);
    assert!(relayed.ends_within(Duration::from_secs(5)).await);
    assert!(!relayed.upstream().contains("%2"), "{}", relayed.upstream());
    // An `Open` frame over the entrance's limit does not go upstream.
    let mut live = socket(&address).await;
    admitted(&mut live, &owner.token).await;
    let relayed = recorder.next(1).await;
    let pane = format!("oversized-{}", "x".repeat(1024));
    let open = ClientFrame::Open {
        id: 2,
        address: Some(AgentAddress {
            host: "local".into(),
            pane: pane.clone(),
        }),
        conversation: None,
    };
    live.send(Message::text(serde_json::to_string(&open).unwrap()))
        .await
        .unwrap();
    assert!(closes_within(&mut live, Duration::from_secs(5)).await);
    assert!(relayed.ends_within(Duration::from_secs(5)).await);
    assert!(!relayed.upstream().contains("oversized-"));
    // An `Authenticate` frame of an unknown shape is neither a renewal nor
    // an `Open` frame: the gateway closes, and nothing of it goes upstream.
    let mut live = socket(&address).await;
    admitted(&mut live, &owner.token).await;
    let relayed = recorder.next(2).await;
    let marker = format!("marker-{}", Uuid::new_v4());
    live.send(Message::text(
        json!({"type": "authenticate", "token": marker, "extra": 1}).to_string(),
    ))
    .await
    .unwrap();
    assert!(closes_within(&mut live, Duration::from_secs(5)).await);
    assert!(relayed.ends_within(Duration::from_secs(5)).await);
    assert!(
        !relayed.upstream().contains(&marker),
        "{}",
        relayed.upstream()
    );
}

#[tokio::test]
async fn gateway_live_closes_a_wrong_first_frame_an_outsider_and_silence() {
    let (_dogsled, api, address) = gateway().await;
    let mut live = socket(&address).await;
    let open = ClientFrame::Open {
        id: 1,
        address: None,
        conversation: None,
    };
    live.send(Message::text(serde_json::to_string(&open).unwrap()))
        .await
        .unwrap();
    assert_eq!(closed_with(&mut live).await, Some(CLOSE_UNAUTHENTICATED));
    let outsider = api.sign_in("outsider@example.test", 600).await;
    let mut live = socket(&address).await;
    live.send(authenticate(&outsider.token)).await.unwrap();
    assert_eq!(closed_with(&mut live).await, Some(CLOSE_FORBIDDEN));
    let mut live = socket(&address).await;
    let started = Instant::now();
    assert_eq!(hear(&mut live, Duration::from_secs(13)).await, Heard::Closed);
    assert!(started.elapsed() >= Duration::from_millis(9500));
}

#[tokio::test]
async fn gateway_live_renewal_keeps_the_socket_past_the_old_expiry() {
    let (_dogsled, api, address) = gateway().await;
    let owner = api.sign_in(OWNER, 3).await;
    let mut live = socket(&address).await;
    admitted(&mut live, &owner.token).await;
    let renewed = api.renew(&owner, 60).await;
    live.send(authenticate(&renewed)).await.unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(alive(&mut live).await, "the socket closed at the old expiry");
    // A renewal of another user closes the socket.
    let other = api.sign_in(OWNER, 60).await;
    live.send(authenticate(&other.token)).await.unwrap();
    assert_eq!(closed_with(&mut live).await, Some(CLOSE_UNAUTHENTICATED));
}

#[tokio::test]
async fn gateway_decides_expiry_and_subject_before_the_owner() {
    let (_dogsled, api, address) = gateway().await;
    // Auth answers 429: it refused no credential, so the gateway is
    // unavailable, and the socket closes without an auth code.
    let busy_id = Uuid::new_v4().to_string();
    let (busy, _) = api
        .token_answered(&busy_id, OWNER, 600, ResponseTemplate::new(429))
        .await;
    let answer = client()
        .get(format!("{address}/api/board"))
        .bearer_auth(&busy)
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 503);
    let mut live = socket(&address).await;
    live.send(authenticate(&busy)).await.unwrap();
    assert_eq!(closed_with(&mut live).await, None);
    // A non-owner's token that expires while Auth answers is unauthenticated,
    // not forbidden.
    let late_id = Uuid::new_v4().to_string();
    let outsider = "outsider@example.test";
    let (late, _) = api
        .token_answered(
            &late_id,
            outsider,
            2,
            ResponseTemplate::new(200)
                .set_body_json(confirmed(&late_id, outsider))
                .set_delay(Duration::from_secs(3)),
        )
        .await;
    let answer = client()
        .get(format!("{address}/api/board"))
        .bearer_auth(&late)
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 401);
    // A renewal of another subject is unauthenticated, owner or not.
    let owner = api.user().await;
    for other in [
        api.sign_in(OWNER, 600).await,
        api.sign_in(outsider, 600).await,
    ] {
        let mut live = socket(&address).await;
        admitted(&mut live, &owner.token).await;
        live.send(authenticate(&other.token)).await.unwrap();
        assert_eq!(
            closed_with(&mut live).await,
            Some(CLOSE_UNAUTHENTICATED),
            "{}",
            other.email
        );
    }
}

#[tokio::test]
async fn gateway_live_releases_the_upstream_when_the_browser_leaves() {
    // A blocked connect: the entrance accepts and never answers the upgrade.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = silent.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = silent.accept().await {
            held.push(stream);
        }
    });
    let recorder = Recorder::start(target).await;
    let token = std::env::temp_dir().join(format!("gw-leave-{}", std::process::id()));
    std::fs::write(&token, "test-portal-token\n").unwrap();
    let api = TestApi::start_with(&recorder.entrance(), &token).await;
    let address = format!("http://{}", api.listen().await);
    let owner = api.user().await;
    let mut live = socket(&address).await;
    live.send(authenticate(&owner.token)).await.unwrap();
    let connecting = recorder.next(0).await;
    drop(live);
    assert!(
        connecting.ends_within(Duration::from_secs(3)).await,
        "a blocked connect held the upstream after the browser left"
    );
    // A blocked write: the recorder stops reading the gateway, and the
    // browser sends far more `Open` frames than the socket buffers hold.
    let dogsled = Dogsled::start();
    let recorder = Recorder::start(dogsled.entrance()).await;
    let api = TestApi::start_with(&recorder.entrance(), &dogsled.token_path()).await;
    let address = format!("http://{}", api.listen().await);
    let owner = api.user().await;
    let mut live = socket(&address).await;
    admitted(&mut live, &owner.token).await;
    let relayed = recorder.next(0).await;
    relayed.stall();
    // The longest pane that `dogsled web` accepts.
    let pane = format!("%{}", "9".repeat(127));
    let sending = async {
        for id in 0..163_840 {
            let open = ClientFrame::Open {
                id,
                address: Some(AgentAddress {
                    host: "local".into(),
                    pane: pane.clone(),
                }),
                conversation: None,
            };
            live.send(Message::text(serde_json::to_string(&open).unwrap()))
                .await
                .unwrap();
        }
    };
    // A gateway that stops reading the browser during its blocked write
    // blocks this browser too: then the browser leaves at the timeout.
    drop(tokio::time::timeout(Duration::from_secs(20), sending).await);
    drop(live);
    // The gateway first reads the frames that the browser sent before it
    // left; the token lives ten minutes.
    assert!(
        relayed.ends_within(Duration::from_secs(10)).await,
        "a blocked write held the upstream after the browser left"
    );
}

#[tokio::test]
async fn gateway_live_closes_at_the_expiry() {
    let (_dogsled, api, address) = gateway().await;
    let owner = api.sign_in(OWNER, 3).await;
    let mut live = socket(&address).await;
    let started = Instant::now();
    admitted(&mut live, &owner.token).await;
    assert!(alive(&mut live).await);
    assert_eq!(closed_with(&mut live).await, Some(CLOSE_UNAUTHENTICATED));
    // `exp` has whole seconds, so the socket lives between two and three seconds.
    assert!(started.elapsed() >= Duration::from_millis(1500));
}

#[tokio::test]
async fn gateway_live_expiry_drops_a_blocked_publication() {
    let dogsled = Dogsled::start();
    let recorder = Recorder::start(dogsled.entrance()).await;
    let api = TestApi::start_with(&recorder.entrance(), &dogsled.token_path()).await;
    let address = api.listen().await;
    let owner = api.sign_in(OWNER, 3).await;
    // A browser with a small receive buffer, which stops reading after admission.
    let browser = tokio::net::TcpSocket::new_v4().unwrap();
    browser.set_recv_buffer_size(4096).unwrap();
    let browser = browser.connect(address).await.unwrap();
    let (mut live, _) = tokio_tungstenite::client_async(
        format!("ws://{address}/api/live"),
        tokio_tungstenite::MaybeTlsStream::Plain(browser),
    )
    .await
    .unwrap();
    admitted(&mut live, &owner.token).await;
    let relayed = recorder.next(0).await;
    // One publication from upstream, larger than every buffer between the
    // gateway and the browser, so the gateway's send to the browser blocks.
    let marker = format!("publication-{}", Uuid::new_v4());
    let payload = format!("{marker}{}", "x".repeat(14 << 20));
    let mut frame = vec![0x81, 127];
    frame.extend_from_slice(&u64::try_from(payload.len()).unwrap().to_be_bytes());
    frame.extend_from_slice(payload.as_bytes());
    let injected = std::sync::Arc::clone(&relayed);
    tokio::spawn(async move { injected.inject(&frame).await });
    // Release the browser just after the deadline: within the second in
    // which a graceful close would still flush the publication.
    let release = UNIX_EPOCH + Duration::from_secs(owner.exp) + Duration::from_millis(200);
    tokio::time::sleep(release.duration_since(SystemTime::now()).unwrap()).await;
    loop {
        match hear(&mut live, Duration::from_secs(10)).await {
            Heard::Text(text) => assert!(
                !text.contains(&marker),
                "the queued publication arrived after the expiry"
            ),
            Heard::Closed => break,
            Heard::Silent => panic!("the browser socket is still open after the expiry"),
        }
    }
    assert!(
        relayed.ends_within(Duration::from_secs(1)).await,
        "the upstream socket is still open after the expiry"
    );
}

#[tokio::test]
async fn gateway_limits_pending_admissions() {
    let api = TestApi::start().await;
    let address = format!("http://{}", api.listen().await);
    // `PENDING_ADMISSIONS` in src/gateway/live.rs.
    let mut waiting = Vec::new();
    for _ in 0..32 {
        waiting.push(socket(&address).await);
    }
    let url = format!("{}/api/live", address.replacen("http", "ws", 1));
    let Err(tokio_tungstenite::tungstenite::Error::Http(refused)) =
        tokio_tungstenite::connect_async(&url).await
    else {
        panic!("an upgrade beyond the limit was accepted");
    };
    assert_eq!(refused.status(), 503);
    // A socket that leaves gives its place back.
    waiting.pop().unwrap().close(None).await.unwrap();
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio_tungstenite::connect_async(&url).await.is_err() {
        assert!(tokio::time::Instant::now() < until, "the place was not given back");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A log sink that keeps every line.
#[derive(Clone, Default)]
struct Captured(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl tracing_subscriber::fmt::MakeWriter<'_> for Captured {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

#[tokio::test]
async fn gateway_logs_no_credential_at_trace() {
    let captured = Captured::default();
    let mut logger = App::load_config(&Environment::Test).await.unwrap().logger;
    logger.override_filter = Some("trace".into());
    let layer = loco_rs::logger::init_layer(captured.clone(), &logger.format, false);
    // The test runtime has one thread, so the gateway logs to this subscriber.
    let _logger =
        tracing::subscriber::set_default(api::logging::subscriber::<App>(&logger, vec![layer]));
    // Tungstenite logs through `log`; this bridge shows what would pass.
    drop(tracing_log::LogTracer::init());
    let (dogsled, api, address) = gateway().await;
    let owner = api.user().await;
    let mut live = socket(&address).await;
    admitted(&mut live, &owner.token).await;
    live.close(None).await.unwrap();
    assert!(closes_within(&mut live, Duration::from_secs(5)).await);
    let output = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(output.contains("TRACE"), "nothing was logged at trace");
    for canary in [&owner.token, &dogsled.token] {
        let hex: String = canary.bytes().map(|byte| format!("{byte:02x}")).collect();
        assert!(!output.contains(canary.as_str()), "a credential is in the log");
        assert!(!output.contains(&hex), "a credential is in the log as hex");
    }
}
