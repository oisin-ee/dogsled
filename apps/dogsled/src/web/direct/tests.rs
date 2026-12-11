use super::*;
use crate::web::{guard, live, router, test_support};
use axum::body::Body;
use axum::http::Request;
use futures_util::{SinkExt as _, StreamExt as _};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tower::ServiceExt as _;

fn state(address: SocketAddrV4) -> AppState {
    let ledger = Ledger::temporary();
    let (_, portal) = watch::channel(test_support::empty(&ledger));
    let mut state = AppState::new(
        portal,
        address.port(),
        None,
        guard::Token::new("portal".into()),
        ledger,
    );
    state.entrance = Entrance::Direct(Arc::new(Direct::new(vec![address])));
    state
}

fn request(method: Method, path: &str, tokens: &[&str]) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "127.0.0.1:17467");
    for token in tokens {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    request.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn only_paired_owner_methods_reach_the_router() {
    let state = state("127.0.0.1:17467".parse().unwrap());
    let token = pairing::mint(&state.web, "phone").unwrap();
    let app = router(state);
    for (method, path, status) in [
        (Method::GET, "/api/board", StatusCode::OK),
        (Method::HEAD, "/api/board", StatusCode::METHOD_NOT_ALLOWED),
        (
            Method::PUT,
            "/api/agents/local/pane/activity",
            StatusCode::METHOD_NOT_ALLOWED,
        ),
        (
            Method::GET,
            "/api/sessions/id/decisions",
            StatusCode::NOT_FOUND,
        ),
        (
            Method::GET,
            "/api/hosts/local/reviews/id%2fdiff",
            StatusCode::NOT_FOUND,
        ),
    ] {
        let reply = app
            .clone()
            .oneshot(request(method, path, &[&token]))
            .await
            .unwrap();
        assert_eq!(reply.status(), status, "{path}");
    }
}

#[tokio::test]
async fn guard_requires_one_device_bearer_but_not_for_assets() {
    let state = state("127.0.0.1:17467".parse().unwrap());
    let token = pairing::mint(&state.web, "tablet").unwrap();
    let app = router(state);
    for tokens in [&[][..], &["portal"], &[token.as_str(), token.as_str()]] {
        let denied = app
            .clone()
            .oneshot(request(Method::GET, "/api/board", tokens))
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(denied.headers()[header::CACHE_CONTROL], "no-store");
    }
    let asset = app
        .clone()
        .oneshot(request(Method::GET, "/index.html", &[]))
        .await
        .unwrap();
    assert_eq!(asset.status(), StatusCode::OK);
    for path in ["/api/x", "/auth/callback", "/_health"] {
        let miss = app
            .clone()
            .oneshot(request(Method::GET, path, &[&token]))
            .await
            .unwrap();
        assert_eq!(miss.status(), StatusCode::NOT_FOUND);
    }
    let mut write = request(Method::POST, "/api/questions/id/reject", &[&token]);
    write
        .headers_mut()
        .insert(header::ORIGIN, "null".parse().unwrap());
    assert_eq!(
        app.oneshot(write).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn the_loopback_entrance_admits_the_simulator_and_the_emulator_hosts_only() {
    let addresses = ["127.0.0.1:17467", "10.0.2.2:17467"].map(|text| text.parse().unwrap());
    let mut state = state(addresses[0]);
    state.entrance = Entrance::Direct(Arc::new(Direct::new(addresses.to_vec())));
    let token = pairing::mint(&state.web, "emulator").unwrap();
    let app = router(state);
    let send = |method: Method, path: &str, host: &str, origin: Option<&str>| {
        let mut request = request(method, path, &[&token]);
        let headers = request.headers_mut();
        headers.insert(header::HOST, host.parse().unwrap());
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, origin.parse().unwrap());
        }
        app.clone().oneshot(request)
    };
    for (host, status) in [
        ("127.0.0.1:17467", StatusCode::OK),
        ("10.0.2.2:17467", StatusCode::OK),
        ("100.64.0.1:17467", StatusCode::FORBIDDEN),
    ] {
        let reply = send(Method::GET, "/api/board", host, None).await.unwrap();
        assert_eq!(reply.status(), status, "{host}");
    }
    let path = "/api/questions/id/reject";
    let crossed = send(
        Method::POST,
        path,
        "10.0.2.2:17467",
        Some("http://127.0.0.1:17467"),
    );
    assert_eq!(crossed.await.unwrap().status(), StatusCode::FORBIDDEN);
    let own = send(
        Method::POST,
        path,
        "10.0.2.2:17467",
        Some("http://10.0.2.2:17467"),
    );
    assert_ne!(own.await.unwrap().status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn paired_devices_share_exact_host_receipts_and_keep_their_own_device_date() {
    let mut state = state("127.0.0.1:17467".parse().unwrap());
    let mut publication = test_support::empty(&state.web);
    let key = serde_json::json!({"host":"local","pane":"w1","session":"s1","id":"r1"});
    publication.snapshot.as_mut().unwrap().agents = Some(
        serde_json::from_value(serde_json::json!([
            {"host":"local","pane":"w1","state":"idle","reply":{"session":"s1","id":"r1"}}
        ]))
        .unwrap(),
    );
    let (_sender, portal) = watch::channel(publication);
    state.portal = portal;
    state.owner_display_name = Some("Example Owner".into());
    let phone = pairing::mint(&state.web, "phone").unwrap();
    let tablet = pairing::mint(&state.web, "tablet").unwrap();
    let app = router(state);
    let get = |path, token| request(Method::GET, path, &[token]);
    let denied = app
        .clone()
        .oneshot(request(Method::GET, "/api/reply-receipts", &[]))
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    let mark = |key: &serde_json::Value| {
        let mut r = request(Method::POST, "/api/reply-receipts", &[&phone]);
        r.headers_mut()
            .insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        *r.body_mut() = Body::from(key.to_string());
        r
    };
    let mut wrong = key.clone();
    wrong["session"] = serde_json::json!("other");
    assert_eq!(
        app.clone().oneshot(mark(&wrong)).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    for _ in 0..2 {
        assert_eq!(
            app.clone().oneshot(mark(&key)).await.unwrap().status(),
            StatusCode::OK
        );
    }
    let read = app
        .clone()
        .oneshot(get("/api/reply-receipts", tablet.as_str()))
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::OK);
    assert_eq!(read.headers()[header::CACHE_CONTROL], "no-store");
    let body = axum::body::to_bytes(read.into_body(), 4096).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({"entries":[key]})
    );
    let meta = app
        .oneshot(get("/api/owner-session", tablet.as_str()))
        .await
        .unwrap();
    let body = axum::body::to_bytes(meta.into_body(), 4096).await.unwrap();
    let meta: dogsled_contract::portal_owner::OwnerSession = serde_json::from_slice(&body).unwrap();
    assert_eq!(meta.display_name.as_deref(), Some("Example Owner"));
    assert!(meta.paired_on.is_some());
}

async fn authenticate(socket: &mut live::tests::Socket, token: &str) {
    let frame = dogsled_contract::live::ClientFrame::Authenticate {
        token: token.into(),
    };
    socket
        .send(Message::Text(serde_json::to_string(&frame).unwrap().into()))
        .await
        .unwrap();
}

async fn refused(socket: &mut live::tests::Socket) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(frame) = socket.next().await {
            if let Message::Close(Some(close)) = frame.unwrap() {
                assert_eq!(u16::from(close.code), CLOSE_UNAUTHENTICATED);
                return;
            }
        }
        panic!("socket ended without close code");
    })
    .await
    .expect("revocation deadline");
}

#[tokio::test]
async fn live_authenticates_before_publishing_and_closes_an_idle_revoked_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let std::net::SocketAddr::V4(address) = listener.local_addr().unwrap() else {
        unreachable!()
    };
    let state = state(address);
    let token = pairing::mint(&state.web, "phone").unwrap();
    let id = pairing::verify(&state.web, &token).unwrap().unwrap();
    let server = tokio::spawn(serve(listener, state.clone(), vec![address], 64));
    let url = format!("ws://{address}/api/live");
    let (mut socket, _) = connect_async(&url).await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(100), socket.next())
            .await
            .is_err()
    );
    authenticate(&mut socket, "wrong").await;
    refused(&mut socket).await;
    let (mut socket, _) = connect_async(&url).await.unwrap();
    authenticate(&mut socket, &token).await;
    live::tests::next(&mut socket, |f| {
        matches!(f, dogsled_contract::live::ServerFrame::Portal { .. }).then_some(())
    })
    .await;
    assert!(pairing::revoke(&state.web, &id).unwrap());
    refused(&mut socket).await;
    state.stop.cancel();
    server.await.unwrap().unwrap();
}
