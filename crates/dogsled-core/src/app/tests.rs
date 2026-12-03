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
    AgentKey, BoardRegion, BoardSummary, Credentials, Dogsled, Effect, EffectFfi, Entrance, Event,
    ViewModel,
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
    let start = view(&bridge).restore.expect("a start");
    let read = update(
        &bridge,
        &Event::Session {
            start,
            credentials: None,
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

    // The core ends the stream: a new start resets private state.
    let replaced = update(
        &bridge,
        &Event::Start {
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
            start: 1,
            credentials: Some(credentials(TOKEN, 1)),
        },
        Event::CredentialsRefreshed {
            session: 1,
            rotation: 1,
            credentials: credentials(TOKEN, 1),
        },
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
    // 401 and 403: no later read carries the rejected bearer.
    for status in [401, 403] {
        let mut shell = Shell::new();
        shell.admit(Some(TOKEN));
        let mut read =
            test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
        shell.answer(&mut read, reply(status, b""));
        assert_eq!(
            shell.core.view().session,
            None,
            "{status}: the session ended"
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
fn a_magic_link_is_sent_only_from_the_sign_in_entrance() {
    for (status, sent) in [(401, true), (403, false)] {
        let mut shell = Shell::new();
        shell.admit(Some(TOKEN));
        let mut read =
            test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
        shell.answer(&mut read, reply(status, b""));
        let submitted = shell.event(Event::SignIn("owner@example.com".into()));
        let expected: &[&str] = if sent { &["owner@example.com"] } else { &[] };
        assert_eq!(auth_requests(&submitted), expected, "after {status}");
    }
}

#[test]
fn start_reads_nothing_until_its_origin_reports_a_session() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    let session = shell.core.view().session.expect("a session");
    let effects = shell.event(Event::Start {
        api_url: "https://other.test".into(),
    });
    assert_eq!(closes(&effects), 1, "the old origin's stream ends");
    for event in [
        Event::Recover(Recovery::Retry(Region::Board)),
        Event::CredentialsRefreshed {
            session,
            rotation: 1,
            credentials: credentials("renewed", 2_000),
        },
    ] {
        let effects = shell.event(event);
        assert_eq!(
            test_shell::http_requests(&effects),
            0,
            "no read before the origin's session"
        );
    }
    assert_eq!(shell.core.view().entrance, Entrance::Restoring);
    let start = shell.core.view().restore.expect("the start waits");
    let read = test_shell::http(shell.event(Event::Session {
        start,
        credentials: None,
    }));
    assert_eq!(read.operation.url, "https://other.test/api/board");
    assert_eq!(
        header(&read, "Authorization"),
        None,
        "the old JWT stays home"
    );
}

#[test]
fn a_refresh_of_an_older_session_or_rotation_changes_nothing() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    shell.opened(1);
    shell.text(1, test_shell::portal("serve", 1));
    let session = shell.core.view().session.expect("a session");
    shell.refresh("second");
    let before = shell.core.view();
    for (session, rotation) in [
        (session + 1, 9),
        (session - 1, 9),
        (session, 1),
        (session, 0),
    ] {
        let effects = shell.event(Event::CredentialsRefreshed {
            session,
            rotation,
            credentials: credentials("stale", 9_000),
        });
        assert!(effects.is_empty(), "a stale refresh emits nothing");
        assert_eq!(shell.core.view(), before);
    }
    let read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    assert_eq!(
        header(&read, "Authorization").as_deref(),
        Some("Bearer second")
    );
}

#[test]
fn a_refresh_replaces_a_pending_read_at_once() {
    for old in [
        board_reply(&board(), "serve", 1),
        reply(401, b""),
        reply(403, b""),
        reply(503, b""),
        HttpResult::Err(crux_http::HttpError::Io("reset".into())),
    ] {
        let mut shell = Shell::new();
        let mut read = shell.session(Some("expiring"));
        let again = test_shell::http(shell.refresh("renewed"));
        assert_eq!(
            header(&again, "Authorization").as_deref(),
            Some("Bearer renewed")
        );
        let effects = shell.answer(&mut read, old);
        assert!(effects.is_empty(), "the replaced read does nothing");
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
    let mut new = test_shell::http(shell.restart(Some("second-identity")));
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
    let start = view(&bridge).restore.expect("a start");
    let read = update(
        &bridge,
        &Event::Session {
            start,
            credentials: Some(credentials(SECRET, 1_000)),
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

#[test]
fn a_restore_of_an_older_start_changes_nothing() {
    let mut shell = Shell::new();
    shell.event(Event::Start {
        api_url: "https://a.test".into(),
    });
    let a = shell.core.view().restore.expect("start A waits");
    shell.event(Event::Start {
        api_url: ORIGIN.into(),
    });
    let b = shell.core.view().restore.expect("start B waits");
    assert_ne!(a, b);
    let before = shell.core.view();
    let effects = shell.event(Event::Session {
        start: a,
        credentials: Some(credentials("identity-a", 1_000)),
    });
    assert!(effects.is_empty(), "a late restore of A emits nothing");
    assert_eq!(shell.core.view(), before, "B still waits");
    assert_eq!(shell.opens(), 0);
    let read = test_shell::http(shell.event(Event::Session {
        start: b,
        credentials: None,
    }));
    assert_eq!(read.operation.url, "https://dogsled.test/api/board");
    assert_eq!(header(&read, "Authorization"), None);
    // The start is consumed: a second restore of B changes nothing.
    let effects = shell.event(Event::Session {
        start: b,
        credentials: Some(credentials("identity-b", 1_000)),
    });
    assert!(effects.is_empty(), "a restore is consumed once");
}

#[test]
fn a_refresh_of_a_replaced_session_changes_nothing() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    let old = shell.core.view().session.expect("a session");
    // The same user signs in again: a new session.
    let mut read = test_shell::http(shell.restart(Some("signed-in-again")));
    shell.answer(&mut read, board_reply(&board(), "serve", 1));
    shell.opened(1);
    assert_ne!(shell.core.view().session, Some(old));
    let effects = shell.event(Event::CredentialsRefreshed {
        session: old,
        rotation: 1,
        credentials: credentials("old-renewed", 5_000),
    });
    assert!(test_shell::writes(&effects).is_empty(), "no Authenticate");
    assert!(
        effects.is_empty(),
        "the old session's refresh emits nothing"
    );
    let read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    assert_eq!(
        header(&read, "Authorization").as_deref(),
        Some("Bearer signed-in-again")
    );
}

#[test]
fn a_newer_rotation_is_used_whatever_its_expiry() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    shell.opened(1);
    shell.text(1, test_shell::portal("serve", 1));
    let session = shell.core.view().session.expect("a session");
    for (rotation, token, expires_at) in [(1, "same-expiry", 1_000), (2, "lower-expiry", 500)] {
        let effects = shell.event(Event::CredentialsRefreshed {
            session,
            rotation,
            credentials: credentials(token, expires_at),
        });
        let written = test_shell::writes(&effects);
        assert_eq!(written.len(), 1, "{token}: the socket authenticates again");
        assert_eq!(written[0].1[0]["token"], token);
        let read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
        let bearer = format!("Bearer {token}");
        assert_eq!(header(&read, "Authorization"), Some(bearer));
    }
}

#[test]
fn only_the_current_restore_and_the_cores_own_sign_out_change_the_identity() {
    // A is installed and asks the SDK to sign out. The SDK reports another identity first, so
    // the shell starts again and restores B. The pending sign-out holds B's restore.
    let mut shell = Shell::new();
    shell.event(Event::Start {
        api_url: ORIGIN.into(),
    });
    let a = shell.core.view().restore.expect("start A waits");
    let mut read = test_shell::http(shell.event(Event::Session {
        start: a,
        credentials: Some(credentials("identity-a", 1_000)),
    }));
    shell.answer(&mut read, board_reply(&board(), "serve", 1));
    let mut sign_out_a = auth(shell.event(Event::SignOut));
    let effects = shell.restart(Some("identity-b"));
    assert_eq!(test_shell::http_requests(&effects), 0, "B is held");
    let held = shell.core.view();
    // A's restore answers late: it changes nothing.
    let effects = shell.event(Event::Session {
        start: a,
        credentials: Some(credentials("identity-a", 1_000)),
    });
    assert!(effects.is_empty(), "A's restore emits nothing");
    assert_eq!(shell.core.view(), held);
    // The sign-out ended the SDK session that B read: B is discarded.
    shell
        .core
        .resolve(&mut sign_out_a, AuthResult::Ok)
        .expect("the sign-out answers");
    assert_eq!(shell.core.view().entrance, Entrance::SignIn);
    let read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    assert_eq!(header(&read, "Authorization"), None);

    // A sign-out that succeeds while a restore is outstanding ends that restore.
    let mut shell = Shell::new();
    shell.event(Event::Start {
        api_url: ORIGIN.into(),
    });
    let start = shell.core.view().restore.expect("the start waits");
    let mut sign_out = auth(shell.event(Event::SignOut));
    shell
        .core
        .resolve(&mut sign_out, AuthResult::Ok)
        .expect("the sign-out succeeds");
    let signed_out = shell.core.view();
    assert_eq!(signed_out.entrance, Entrance::SignIn);
    let effects = shell.event(Event::Session {
        start,
        credentials: Some(credentials("identity-a", 1_000)),
    });
    assert!(effects.is_empty(), "the late restore installs nothing");
    assert_eq!(shell.core.view(), signed_out);
    assert_eq!(signed_out.restore, None, "no restore waits");
}

#[test]
fn an_expiry_is_optional_and_an_unusable_credential_asks_for_sign_in_without_the_sdk() {
    // A usable session without an SDK expiry is read with, and the SDK is left alone.
    let mut shell = Shell::new();
    shell.event(Event::Start {
        api_url: ORIGIN.into(),
    });
    let start = shell.core.view().restore.expect("a start");
    let effects = shell.event(Event::Session {
        start,
        credentials: Some(Credentials {
            token: TOKEN.into(),
            subject: "owner".into(),
            expires_at: None,
        }),
    });
    assert!(auth_requests(&effects).is_empty(), "no SDK call");
    let mut read = test_shell::http(effects);
    assert_eq!(
        header(&read, "Authorization").as_deref(),
        Some("Bearer owner-session-token")
    );
    shell.answer(&mut read, board_reply(&board(), "serve", 1));
    assert_eq!(shell.core.view().entrance, Entrance::Portal);
    // A refresh without an expiry is used as well.
    let session = shell.core.view().session.expect("a session");
    let effects = shell.event(Event::CredentialsRefreshed {
        session,
        rotation: 1,
        credentials: Credentials {
            token: "renewed".into(),
            subject: "owner".into(),
            expires_at: None,
        },
    });
    assert!(auth_requests(&effects).is_empty(), "no SDK call");
    let read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    assert_eq!(
        header(&read, "Authorization").as_deref(),
        Some("Bearer renewed")
    );

    // An empty token or subject: sign in, nothing read, no SDK call.
    let unusable = |token: &str, subject: &str| Credentials {
        token: token.into(),
        subject: subject.into(),
        expires_at: Some(2_000),
    };
    for credentials in [unusable("", "owner"), unusable("no-subject", "")] {
        let mut shell = Shell::new();
        shell.event(Event::Start {
            api_url: ORIGIN.into(),
        });
        let start = shell.core.view().restore.expect("a start");
        let effects = shell.event(Event::Session {
            start,
            credentials: Some(credentials),
        });
        assert_eq!(test_shell::http_requests(&effects), 0, "nothing is read");
        assert!(auth_requests(&effects).is_empty(), "no SDK call");
        assert_eq!(shell.core.view().entrance, Entrance::SignIn);
        assert_eq!(shell.core.view().session, None);
    }

    // A refresh for another subject: sign in, no bearer, no SDK call.
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    let session = shell.core.view().session.expect("a session");
    let effects = shell.event(Event::CredentialsRefreshed {
        session,
        rotation: 1,
        credentials: unusable("someone-else", "intruder"),
    });
    assert!(auth_requests(&effects).is_empty(), "no SDK call");
    assert_eq!(closes(&effects), 1);
    let view = shell.core.view();
    assert_eq!(view.entrance, Entrance::SignIn);
    assert!(matches!(
        view.board,
        BoardRegion::Failed(RequestError::SignedOut { .. })
    ));
    let read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    assert_eq!(
        header(&read, "Authorization"),
        None,
        "the old bearer is gone"
    );
}

#[test]
fn a_restore_behind_the_cores_sign_out_waits_for_its_result() {
    let outcome = |succeeds: bool| {
        if succeeds {
            AuthResult::Ok
        } else {
            AuthResult::Err("offline".into())
        }
    };
    // Start, sign-out, restore A, then the sign-out answers.
    for succeeds in [true, false] {
        let mut shell = Shell::new();
        shell.event(Event::Start {
            api_url: ORIGIN.into(),
        });
        let start = shell.core.view().restore.expect("the start waits");
        let mut sign_out = auth(shell.event(Event::SignOut));
        let effects = shell.event(Event::Session {
            start,
            credentials: Some(credentials("identity-a", 1_000)),
        });
        assert_eq!(test_shell::http_requests(&effects), 0, "A is held");
        assert_eq!(shell.core.view().session, None, "A is not installed");
        let effects = shell
            .core
            .resolve(&mut sign_out, outcome(succeeds))
            .expect("the sign-out answers");
        held_restore_decided(&mut shell, effects, succeeds, "identity-a");
    }

    // A new start while the sign-out is pending: B's restore is held by the same rule.
    for succeeds in [true, false] {
        let mut shell = Shell::new();
        shell.admit(Some("identity-a"));
        let mut sign_out = auth(shell.event(Event::SignOut));
        let effects = shell.restart(Some("identity-b"));
        assert_eq!(test_shell::http_requests(&effects), 0, "B is held");
        assert!(matches!(shell.core.view().sign_out, Submission::Pending));
        let effects = shell
            .core
            .resolve(&mut sign_out, outcome(succeeds))
            .expect("the sign-out answers");
        held_restore_decided(&mut shell, effects, succeeds, "identity-b");
    }
}

/// A successful sign-out discards the held restore; a failed one installs it.
fn held_restore_decided(shell: &mut Shell, effects: Vec<Effect>, succeeds: bool, token: &str) {
    if succeeds {
        assert_eq!(test_shell::http_requests(&effects), 0, "nothing is read");
        let view = shell.core.view();
        assert_eq!(view.entrance, Entrance::SignIn);
        assert_eq!(view.session, None);
        let read = test_shell::http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
        assert_eq!(
            header(&read, "Authorization"),
            None,
            "{token} is never sent"
        );
    } else {
        let read = test_shell::http(effects);
        let bearer = format!("Bearer {token}");
        assert_eq!(header(&read, "Authorization"), Some(bearer));
        assert!(matches!(shell.core.view().sign_out, Submission::Failed(_)));
    }
}
