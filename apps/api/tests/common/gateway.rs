// The gateway against a real `dogsled web` (common/dogsled.rs).

use dogsled_contract::agents::AgentAddress;
use dogsled_contract::live::{ClientFrame, ServerFrame};
use futures_util::{SinkExt, StreamExt};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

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
        failure::<GetGreeting>(&anonymous),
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
        failure::<GetGreeting>(&refused),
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
    // HEAD is not in the route table, even for a GET row.
    api.server
        .method(axum::http::Method::HEAD, "/api/board")
        .authorization_bearer(&owner.token)
        .await
        .assert_status(StatusCode::METHOD_NOT_ALLOWED);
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
async fn gateway_live_publishes_only_after_an_owner_frame_and_relays() {
    let (_dogsled, api, address) = gateway().await;
    let owner = api.user().await;
    let mut live = socket(&address).await;
    assert_eq!(hear(&mut live, Duration::from_secs(2)).await, Heard::Silent);
    admitted(&mut live, &owner.token).await;
    // A relayed frame reaches the entrance: it closes on an invalid address,
    // and the gateway closes the browser socket with it.
    let open = ClientFrame::Open {
        id: 1,
        address: Some(AgentAddress {
            host: String::new(),
            pane: "%1".into(),
        }),
        conversation: None,
    };
    live.send(Message::text(serde_json::to_string(&open).unwrap()))
        .await
        .unwrap();
    assert!(closes_within(&mut live, Duration::from_secs(5)).await);
    // A client frame over the entrance's limit is not relayed.
    let mut live = socket(&address).await;
    admitted(&mut live, &owner.token).await;
    live.send(Message::text("x".repeat(1025))).await.unwrap();
    assert!(closes_within(&mut live, Duration::from_secs(5)).await);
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
    assert_eq!(hear(&mut live, Duration::from_secs(5)).await, Heard::Closed);
    let outsider = api.sign_in("outsider@example.test", 600).await;
    let mut live = socket(&address).await;
    live.send(authenticate(&outsider.token)).await.unwrap();
    assert_eq!(hear(&mut live, Duration::from_secs(5)).await, Heard::Closed);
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
    assert!(closes_within(&mut live, Duration::from_secs(5)).await);
}

#[tokio::test]
async fn gateway_live_closes_at_the_expiry() {
    let (_dogsled, api, address) = gateway().await;
    let owner = api.sign_in(OWNER, 3).await;
    let mut live = socket(&address).await;
    let started = Instant::now();
    admitted(&mut live, &owner.token).await;
    assert!(alive(&mut live).await);
    assert!(closes_within(&mut live, Duration::from_secs(6)).await);
    // `exp` has whole seconds, so the socket lives between two and three seconds.
    assert!(started.elapsed() >= Duration::from_millis(1500));
}
