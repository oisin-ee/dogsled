//! The entrance, the session, and the native bridge on one live stream.

use crux_core::{
    Core, ResolveError,
    bridge::{Bridge, BridgeError, EffectId, Request},
};
use crux_http::protocol::HttpResult;
use dogsled_contract::{
    PortalAvailability, PortalEvent, PortalStatus,
    live::{ConversationUpdate, ServerFrame},
};

use super::{
    AgentKey, BoardRegion, BoardSummary, Dogsled, Effect, EffectFfi, Entrance, Event, ViewModel,
};
use crate::{
    AuthOperation, AuthResult,
    live::{Freshness, LiveConnection, LiveOperation, LiveResult},
    region::{Recovery, Refresh, Region, RequestError, Submission},
    test_shell::{
        self, ORIGIN, Shell, TOKEN, board, board_reply, closes, credentials, header, reply,
    },
};

fn requests(bytes: &[u8]) -> Vec<Request<EffectFfi>> {
    bincode::deserialize(bytes).expect("bridge requests")
}

fn update(bridge: &Bridge<Dogsled>, event: &Event) -> Vec<Request<EffectFfi>> {
    let mut out = Vec::new();
    bridge
        .update(&bincode::serialize(event).expect("an event"), &mut out)
        .expect("the bridge accepts the event");
    requests(&out)
}

fn resolve<T: serde::Serialize>(
    bridge: &Bridge<Dogsled>,
    id: EffectId,
    output: &T,
) -> Result<Vec<Request<EffectFfi>>, BridgeError> {
    let mut out = Vec::new();
    bridge.resolve(
        id,
        &bincode::serialize(output).expect("an output"),
        &mut out,
    )?;
    Ok(requests(&out))
}

fn view_bytes(bridge: &Bridge<Dogsled>) -> Vec<u8> {
    let mut out = Vec::new();
    bridge.view(&mut out).expect("a view");
    out
}

fn view(bridge: &Bridge<Dogsled>) -> ViewModel {
    bincode::deserialize(&view_bytes(bridge)).expect("a view model")
}

fn frames(requests: &[Request<EffectFfi>]) -> Vec<serde_json::Value> {
    requests
        .iter()
        .filter_map(|request| match &request.effect {
            EffectFfi::Live(LiveOperation::Write { frames, .. }) => Some(frames),
            _ => None,
        })
        .flatten()
        .map(|frame| serde_json::from_str(frame).expect("a JSON frame"))
        .collect()
}

fn find(requests: &[Request<EffectFfi>], wanted: fn(&EffectFfi) -> bool) -> EffectId {
    requests
        .iter()
        .find(|request| wanted(&request.effect))
        .map(|request| request.id)
        .expect("the wanted request")
}

fn auth_requests(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Auth(request) => Some(match &request.operation {
                AuthOperation::SendMagicLink { email } => email.clone(),
                AuthOperation::SignOut => "sign-out".into(),
            }),
            _ => None,
        })
        .collect()
}

fn auth(effects: Vec<Effect>) -> crux_core::Request<AuthOperation> {
    effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Auth(request) => Some(request),
            _ => None,
        })
        .expect("an Auth request")
}

fn key(pane: &str) -> AgentKey {
    AgentKey {
        host: "local".into(),
        pane: pane.into(),
    }
}

#[test]
fn bridge_stream_id_three_times_then_end() {
    let bridge = Bridge::<Dogsled>::new(Core::new());
    update(
        &bridge,
        &Event::Start {
            api_url: ORIGIN.into(),
        },
    );
    let read = update(
        &bridge,
        &Event::Session {
            credentials: None,
            api_url: ORIGIN.into(),
        },
    );
    let read = find(&read, |effect| matches!(effect, EffectFfi::Http(_)));
    let admitted =
        resolve(&bridge, read, &board_reply(&board(), "serve", 1)).expect("the read resolves");
    let stream = admitted
        .iter()
        .find_map(|request| match &request.effect {
            EffectFfi::Live(LiveOperation::Open { url, .. }) => Some((request.id, url.clone())),
            _ => None,
        })
        .expect("the live stream");
    assert_eq!(stream.1, "wss://dogsled.test/api/live");
    let stream = stream.0;
    assert_eq!(view(&bridge).live.connection, LiveConnection::Connecting);

    // One: the connection opens. Without a token nothing is written.
    let opened = resolve(&bridge, stream, &LiveResult::Opened { socket: 1 }).expect("delivery 1");
    assert!(
        frames(&opened).is_empty(),
        "no write before the first publication"
    );
    assert_eq!(view(&bridge).live.connection, LiveConnection::Connected);

    // Two: a portal publication releases the selection.
    let published = resolve(
        &bridge,
        stream,
        &LiveResult::Text {
            socket: 1,
            text: test_shell::portal("serve", 3),
        },
    )
    .expect("delivery 2");
    let sent = frames(&published);
    assert_eq!(sent.len(), 1, "one selection frame: {sent:?}");
    assert_eq!(sent[0]["type"], "open");
    assert!(sent[0]["address"].is_null());
    assert_eq!(view(&bridge).live.portal, Freshness::Current);
    assert_eq!(view(&bridge).live.inbox, Freshness::Waiting);

    // Three: the inbox publication on the same effect ID.
    let inbox = resolve(
        &bridge,
        stream,
        &LiveResult::Text {
            socket: 1,
            text: test_shell::inbox(),
        },
    )
    .expect("delivery 3");
    assert!(frames(&inbox).is_empty(), "the selection goes out once");
    assert_eq!(view(&bridge).live.inbox, Freshness::Current);

    // The core ends the stream: another identity resets private state.
    let replaced = update(
        &bridge,
        &Event::Session {
            credentials: Some(credentials(TOKEN, 1_000)),
            api_url: ORIGIN.into(),
        },
    );
    assert!(
        replaced
            .iter()
            .any(|request| matches!(request.effect, EffectFfi::Live(LiveOperation::Close { .. })))
    );
    let after_end = view(&bridge);
    assert_eq!(after_end.live.connection, LiveConnection::Closed);

    // The registry keeps the stream entry, but its consumer is gone: refused.
    for _ in 0..2 {
        let late = resolve(
            &bridge,
            stream,
            &LiveResult::Text {
                socket: 1,
                text: test_shell::portal("serve", 4),
            },
        );
        assert!(
            matches!(
                late,
                Err(BridgeError::ProcessResponse(ResolveError::FinishedMany))
            ),
            "a delivery after the end is refused"
        );
        assert_eq!(view(&bridge), after_end, "and changes nothing");
    }
}

#[test]
fn public_events_keep_their_bincode_tags() {
    let public = [
        Event::Start {
            api_url: ORIGIN.into(),
        },
        Event::Session {
            credentials: None,
            api_url: ORIGIN.into(),
        },
        Event::CredentialsRefreshed(credentials(TOKEN, 1)),
        Event::SignIn("owner@example.com".into()),
        Event::SignOut,
        Event::Select(None),
        Event::Recover(Recovery::GoBack),
    ];
    for (tag, event) in (0_u32..).zip(&public) {
        let bytes = bincode::serialize(event).expect("a public event");
        assert_eq!(bytes[..4], tag.to_le_bytes(), "the tag of event {tag}");
    }
    // The first tag after them names no event: the skipped variants are unreachable.
    let mut out = Vec::new();
    let bridge = Bridge::<Dogsled>::new(Core::new());
    assert!(
        bridge.update(&7_u32.to_le_bytes(), &mut out).is_err(),
        "tag 7 is not an event"
    );
}

#[test]
fn the_loopback_entrance_shows_the_portal_without_a_header() {
    let mut shell = Shell::new();
    assert_eq!(shell.core.view().entrance, Entrance::Restoring);
    let mut read = shell.session(None);
    assert_eq!(read.operation.url, "https://dogsled.test/api/board");
    assert_eq!(header(&read, "Authorization"), None);
    assert_eq!(shell.core.view().entrance, Entrance::Checking);
    shell.answer(&mut read, board_reply(&board(), "serve", 1));
    let view = shell.core.view();
    assert_eq!(view.entrance, Entrance::Portal);
    assert_eq!(
        view.board,
        BoardRegion::Ready {
            data: BoardSummary {
                generated_ms: 1_700_000_000_000,
                hosts: 1,
                repositories: 1,
                rows: 1,
            },
            refresh: Refresh::Idle,
        }
    );
    assert_eq!(shell.opens(), 1, "the portal opens its stream");
}

#[test]
fn a_board_without_its_stamp_is_an_invalid_reply() {
    let mut shell = Shell::new();
    let mut read = shell.session(None);
    let body = serde_json::to_vec(&board()).expect("a board body");
    shell.answer(&mut read, reply(200, &body));
    let view = shell.core.view();
    assert_eq!(view.entrance, Entrance::Unavailable);
    assert!(matches!(
        view.board,
        BoardRegion::Failed(RequestError::InvalidReply { .. })
    ));
    assert_eq!(shell.opens(), 0);
}

#[test]
fn a_token_authorizes_the_first_read() {
    let mut shell = Shell::new();
    let read = shell.session(Some(TOKEN));
    assert_eq!(
        header(&read, "Authorization").as_deref(),
        Some("Bearer owner-session-token")
    );
}

#[test]
fn unauthorized_requires_sign_in_and_closes_live() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    shell.opened(1);
    shell.text(1, test_shell::portal("serve", 1));
    shell.event(Event::Select(Some(key("w1"))));
    let mut read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    for body in [&b""[..], br#"{"error":"unauthorized"}"#] {
        let mut attempt = read;
        let effects = shell.answer(&mut attempt, reply(401, body));
        let view = shell.core.view();
        assert_eq!(view.entrance, Entrance::SignIn);
        assert!(matches!(
            view.board,
            BoardRegion::Failed(RequestError::SignedOut { .. })
        ));
        assert_eq!(view.live.connection, LiveConnection::Closed);
        assert_eq!(view.live.portal, Freshness::Waiting);
        assert_eq!(view.selection, None);
        if body.is_empty() {
            assert_eq!(closes(&effects), 1, "sign-in required closes the stream");
        }
        // A plain read of the same entrance answers 401 again.
        read = shell.session(None);
    }
}

#[test]
fn a_rejected_or_ended_session_forgets_its_token_and_email() {
    // 401 and 403: a direct sign-in works and no later read carries the rejected bearer.
    for status in [401, 403] {
        let mut shell = Shell::new();
        shell.admit(Some(TOKEN));
        let mut read =
            test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
        shell.answer(&mut read, reply(status, b""));
        let submitted = shell.event(Event::SignIn("owner@example.com".into()));
        assert_eq!(
            auth_requests(&submitted),
            ["owner@example.com"],
            "{status}: a direct sign-in sends a link"
        );
        let read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
        assert_eq!(header(&read, "Authorization"), None, "{status}: no bearer");
    }

    // A successful sign-out forgets the email of an earlier failed submission.
    let mut shell = Shell::new();
    let mut read = shell.session(None);
    shell.answer(&mut read, reply(401, b""));
    let mut link = auth(shell.event(Event::SignIn("old@example.com".into())));
    shell
        .core
        .resolve(&mut link, AuthResult::Err("smtp down".into()))
        .expect("the link fails");
    let mut sign_out = auth(shell.event(Event::SignOut));
    shell
        .core
        .resolve(&mut sign_out, AuthResult::Ok)
        .expect("the sign-out succeeds");
    assert!(
        auth_requests(&shell.event(Event::Recover(Recovery::Retry(Region::SignIn)))).is_empty(),
        "no submission reuses the old email"
    );
}

#[test]
fn start_reads_nothing_until_its_origin_reports_a_session() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    let effects = shell.event(Event::Start {
        api_url: "https://other.test".into(),
    });
    assert_eq!(closes(&effects), 1, "the old origin's stream ends");
    for event in [
        Event::Recover(Recovery::Retry(Region::Board)),
        Event::CredentialsRefreshed(credentials("renewed", 2_000)),
    ] {
        let effects = shell.event(event);
        assert_eq!(
            test_shell::http_requests(&effects),
            0,
            "no read before the origin's session"
        );
    }
    assert_eq!(shell.core.view().entrance, Entrance::Restoring);
    let read = test_shell::http(shell.event(Event::Session {
        credentials: None,
        api_url: "https://other.test".into(),
    }));
    assert_eq!(read.operation.url, "https://other.test/api/board");
    assert_eq!(
        header(&read, "Authorization"),
        None,
        "the old JWT stays home"
    );
}

#[test]
fn a_refresh_of_another_identity_or_an_older_token_changes_nothing() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    shell.opened(1);
    shell.text(1, test_shell::portal("serve", 1));
    let before = shell.core.view();
    let foreign = super::Credentials {
        token: "someone-else".into(),
        subject: "intruder".into(),
        expires_at: 9_000,
    };
    for refresh in [
        foreign,
        credentials("older", 999),
        credentials("same", 1_000),
    ] {
        let effects = shell.event(Event::CredentialsRefreshed(refresh));
        assert!(effects.is_empty(), "a stale refresh emits nothing");
        assert_eq!(shell.core.view(), before);
    }
    let read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    assert_eq!(
        header(&read, "Authorization").as_deref(),
        Some("Bearer owner-session-token")
    );
    let effects = shell.event(Event::CredentialsRefreshed(credentials("renewed", 2_000)));
    assert_eq!(
        test_shell::writes(&effects)[0].1[0]["token"],
        "renewed",
        "a newer token of the same subject authenticates"
    );
}

#[test]
fn a_board_result_of_an_older_credential_is_read_again() {
    for old in [
        board_reply(&board(), "serve", 1),
        reply(401, b""),
        reply(403, b""),
        reply(503, b""),
        HttpResult::Err(crux_http::HttpError::Io("reset".into())),
    ] {
        let mut shell = Shell::new();
        let mut read = shell.session(Some("expiring"));
        shell.event(Event::CredentialsRefreshed(credentials("renewed", 2_000)));
        let effects = shell.answer(&mut read, old);
        let again = test_shell::http(effects);
        assert_eq!(
            header(&again, "Authorization").as_deref(),
            Some("Bearer renewed")
        );
        let view = shell.core.view();
        assert_eq!(
            view.entrance,
            Entrance::Checking,
            "only the new answer decides"
        );
        assert_eq!(view.board, BoardRegion::Loading);
        assert_eq!(shell.opens(), 0);
    }
}

#[test]
fn an_older_board_read_does_not_replace_a_newer_live_board() {
    let generated = |shell: &Shell| shell.core.view().board.data().map(|b| b.generated_ms);
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    shell.opened(1);
    let mut read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    let mut newer = test_shell::snapshot("serve", 6);
    if let Some(board) = &mut newer.board {
        board.generated_ms = 6;
    }
    shell.text(1, test_shell::portal_snapshot(newer));
    assert_eq!(generated(&shell), Some(6));
    let mut older = board();
    older.generated_ms = 5;
    shell.answer(&mut read, board_reply(&older, "serve", 5));
    assert_eq!(generated(&shell), Some(6), "the live board stays");
    assert!(matches!(
        shell.core.view().board,
        BoardRegion::Ready {
            refresh: Refresh::Idle,
            ..
        }
    ));

    // A newer read of the same epoch, or a read across epochs with no live board since it
    // was issued, is shown.
    for (epoch, revision, shown) in [("serve", 7, 7), ("restarted", 1, 8)] {
        let mut read =
            test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
        let mut board = board();
        board.generated_ms = shown;
        shell.answer(&mut read, board_reply(&board, epoch, revision));
        assert_eq!(generated(&shell), Some(shown));
    }
}

#[test]
fn forbidden_is_denied_not_sign_in() {
    let mut shell = Shell::new();
    let mut read = shell.session(Some(TOKEN));
    shell.answer(&mut read, reply(403, br#"{"error":"not an owner"}"#));
    let view = shell.core.view();
    assert_eq!(view.entrance, Entrance::Denied);
    let BoardRegion::Failed(RequestError::Denied { view: error, .. }) = view.board else {
        panic!("a denial");
    };
    assert_eq!(error.actions[0].recovery, Recovery::SignOut);
    assert_eq!(shell.opens(), 0, "no stream without access");
}

#[test]
fn a_failed_first_read_is_unavailable_until_a_retry_admits() {
    for failure in [
        reply(503, br#"{"error":"observation unavailable"}"#),
        HttpResult::Err(crux_http::HttpError::Io("refused".into())),
        reply(200, b"not json"),
    ] {
        let mut shell = Shell::new();
        let mut read = shell.session(Some(TOKEN));
        shell.answer(&mut read, failure);
        let view = shell.core.view();
        assert_eq!(view.entrance, Entrance::Unavailable);
        let BoardRegion::Failed(error) = view.board else {
            panic!("a failed board region");
        };
        let actions = match &error {
            RequestError::Unavailable { view, .. }
            | RequestError::Offline { view }
            | RequestError::InvalidReply { view } => &view.actions,
            _ => panic!("a retryable failure"),
        };
        assert_eq!(actions[0].recovery, Recovery::Retry(Region::Board));
        let mut retry =
            test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
        assert_eq!(shell.core.view().entrance, Entrance::Checking);
        shell.answer(&mut retry, board_reply(&board(), "serve", 1));
        assert_eq!(shell.core.view().entrance, Entrance::Portal);
    }
}

#[test]
fn unavailable_keeps_the_shown_board_and_offers_a_retry() {
    let mut shell = Shell::new();
    shell.admit(None);
    let shown = shell.core.view().board.data().cloned().expect("a board");
    for (result, offline) in [
        (reply(503, br#"{"error":"observation unavailable"}"#), false),
        (reply(500, b""), false),
        (
            HttpResult::Err(crux_http::HttpError::Io("connection refused".into())),
            true,
        ),
    ] {
        let mut read =
            test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
        let effects = shell.answer(&mut read, result);
        assert_eq!(closes(&effects), 0, "the stream stays");
        let view = shell.core.view();
        assert_eq!(view.entrance, Entrance::Portal);
        let BoardRegion::Ready {
            data,
            refresh: Refresh::Failed(error),
        } = view.board
        else {
            panic!("the board stays with a failed refresh");
        };
        assert_eq!(data, shown);
        let actions = match &error {
            RequestError::Offline { view } if offline => &view.actions,
            RequestError::Unavailable { view, .. } if !offline => &view.actions,
            _ => panic!("unavailable or offline"),
        };
        assert_eq!(actions[0].recovery, Recovery::Retry(Region::Board));
    }
}

#[test]
fn a_late_result_of_an_old_identity_is_ignored() {
    let mut shell = Shell::new();
    let mut old = shell.session(Some("first-identity"));
    let mut new = test_shell::http(shell.event(Event::Session {
        credentials: Some(credentials("second-identity", 1_000)),
        api_url: ORIGIN.into(),
    }));
    shell.answer(&mut old, board_reply(&board(), "serve", 1));
    assert_eq!(shell.core.view().entrance, Entrance::Checking);
    assert_eq!(shell.opens(), 0, "the old identity's reply opens nothing");
    shell.answer(&mut new, reply(401, b""));
    assert_eq!(shell.core.view().entrance, Entrance::SignIn);
}

#[test]
fn no_reply_frame_or_auth_text_reaches_the_bridge_view() {
    const SECRET: &str = "sentinel-secret-token";
    let leaks = |bridge: &Bridge<Dogsled>| {
        let bytes = view_bytes(bridge);
        bytes
            .windows(SECRET.len())
            .any(|window| window == SECRET.as_bytes())
    };
    let bridge = Bridge::<Dogsled>::new(Core::new());
    update(
        &bridge,
        &Event::Start {
            api_url: ORIGIN.into(),
        },
    );
    let read = update(
        &bridge,
        &Event::Session {
            credentials: Some(credentials(SECRET, 1_000)),
            api_url: ORIGIN.into(),
        },
    );
    let read = find(&read, |effect| matches!(effect, EffectFfi::Http(_)));
    let echo = format!(r#"{{"error":"Bearer {SECRET} {{\"type\":\"portal\"}}"}}"#);
    resolve(&bridge, read, &reply(503, echo.as_bytes())).expect("the failure resolves");
    assert!(!leaks(&bridge), "a failure body stays out of the view");

    let retry = update(&bridge, &Event::Recover(Recovery::Retry(Region::Board)));
    let retry = find(&retry, |effect| matches!(effect, EffectFfi::Http(_)));
    let admitted = resolve(&bridge, retry, &board_reply(&board(), "serve", 1)).expect("admitted");
    let stream = find(&admitted, |effect| {
        matches!(effect, EffectFfi::Live(LiveOperation::Open { .. }))
    });
    resolve(&bridge, stream, &LiveResult::Opened { socket: 1 }).expect("opened");
    update(&bridge, &Event::Select(Some(key("w1"))));
    let selection = resolve(
        &bridge,
        stream,
        &LiveResult::Text {
            socket: 1,
            text: test_shell::inbox(),
        },
    )
    .expect("published");
    let id = frames(&selection)[0]["id"]
        .as_u64()
        .expect("a selection ID");
    for frame in [
        ServerFrame::Portal {
            event: PortalEvent::Status(PortalStatus {
                observation: PortalAvailability::Unavailable,
                error: SECRET.into(),
            }),
        },
        ServerFrame::Inbox {
            result: Err(SECRET.into()),
        },
        ServerFrame::AgentUnavailable {
            id,
            error: SECRET.into(),
        },
        ServerFrame::Conversation {
            id,
            update: Box::new(ConversationUpdate::Unavailable {
                error: SECRET.into(),
            }),
        },
    ] {
        resolve(
            &bridge,
            stream,
            &LiveResult::Text {
                socket: 1,
                text: test_shell::text(&frame),
            },
        )
        .expect("a frame");
        assert!(!leaks(&bridge), "a frame's text stays out of the view");
    }
    let shown = view(&bridge);
    assert!(matches!(shown.live.inbox, Freshness::Unavailable(_)));
    assert!(
        shown
            .conversation
            .is_some_and(|conversation| conversation.unavailable.is_some())
    );

    let sign_out = update(&bridge, &Event::SignOut);
    let sign_out = find(&sign_out, |effect| matches!(effect, EffectFfi::Auth(_)));
    resolve(&bridge, sign_out, &AuthResult::Err(SECRET.into())).expect("the SDK fails");
    assert!(matches!(view(&bridge).sign_out, Submission::Failed(_)));
    assert!(!leaks(&bridge), "the SDK's text stays out of the view");
}
