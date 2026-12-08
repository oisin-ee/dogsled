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

use super::{AgentKey, BoardRegion, BoardSummary, Dogsled, EffectFfi, Entrance, Event, ViewModel};
use crate::{
    live::{Freshness, LiveConnection, LiveOperation, LiveResult},
    region::{Recovery, Refresh, Region, RequestError},
    test_shell::{self, ORIGIN, Shell, TOKEN, board, board_reply, closes, header, reply},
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
            credential: None,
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
            credential: Some(TOKEN.into()),
        },
        Event::Select(None),
        Event::Recover(Recovery::GoBack),
    ];
    for (tag, event) in (0_u32..).zip(&public) {
        let bytes = bincode::serialize(event).expect("a public event");
        assert_eq!(bytes[..4], tag.to_le_bytes(), "the tag of event {tag}");
    }
    // An unknown tag names no event.
    let mut out = Vec::new();
    let bridge = Bridge::<Dogsled>::new(Core::new());
    assert!(
        bridge.update(&u32::MAX.to_le_bytes(), &mut out).is_err(),
        "an unknown tag is not an event"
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
    assert!(!format!("{read:?}").contains(TOKEN));
    assert_eq!(
        header(&read, "Authorization").as_deref(),
        Some("Bearer owner-session-token")
    );
}

#[test]
fn unauthorized_requires_pairing_and_closes_live() {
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
        assert_eq!(view.entrance, Entrance::PairDevice);
        assert!(matches!(
            view.board,
            BoardRegion::Failed(RequestError::SignedOut { .. })
        ));
        assert_eq!(view.live.connection, LiveConnection::Closed);
        assert_eq!(view.live.portal, Freshness::Waiting);
        assert_eq!(view.selection, None);
        assert!(test_shell::reconnects(&effects).is_empty());
        if body.is_empty() {
            assert_eq!(closes(&effects), 1, "pairing required closes the stream");
        }
        // A plain read of the same entrance answers 401 again.
        read = shell.session(None);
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
fn forbidden_is_denied_not_pairing() {
    let mut shell = Shell::new();
    let mut read = shell.session(Some(TOKEN));
    shell.answer(&mut read, reply(403, br#"{"error":"not an owner"}"#));
    let view = shell.core.view();
    assert_eq!(view.entrance, Entrance::Denied);
    let BoardRegion::Failed(RequestError::Denied { view: error, .. }) = view.board else {
        panic!("a denial");
    };
    assert_eq!(error.title, "No access");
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
        assert_eq!(
            header(&retry, "Authorization"),
            Some(format!("Bearer {TOKEN}"))
        );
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
    assert_eq!(shell.core.view().entrance, Entrance::PairDevice);
}

#[test]
fn no_reply_frame_or_token_reaches_the_bridge_view() {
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
            credential: Some(SECRET.into()),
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
        credential: Some("identity-a".into()),
    });
    assert!(effects.is_empty(), "a late restore of A emits nothing");
    assert_eq!(shell.core.view(), before, "B still waits");
    assert_eq!(shell.opens(), 0);
    let read = test_shell::http(shell.event(Event::Session {
        start: b,
        credential: None,
    }));
    assert_eq!(read.operation.url, "https://dogsled.test/api/board");
    assert_eq!(header(&read, "Authorization"), None);
    // The start is consumed: a second restore of B changes nothing.
    let effects = shell.event(Event::Session {
        start: b,
        credential: Some("identity-b".into()),
    });
    assert!(effects.is_empty(), "a restore is consumed once");
}
