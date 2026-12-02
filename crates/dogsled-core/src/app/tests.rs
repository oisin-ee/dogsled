//! The entrance, the session, and the native bridge on one live stream.

use crux_core::{
    Core, ResolveError,
    bridge::{Bridge, BridgeError, EffectId, Request},
};
use crux_http::protocol::HttpResult;

use super::{BoardRegion, BoardSummary, Dogsled, EffectFfi, Entrance, Event, ViewModel};
use crate::{
    live::{Freshness, LiveConnection, LiveOperation, LiveResult},
    region::{Recovery, Refresh, Region, RequestError},
    test_shell::{self, ORIGIN, Shell, TOKEN, board, closes, header, reply},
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

fn view(bridge: &Bridge<Dogsled>) -> ViewModel {
    let mut out = Vec::new();
    bridge.view(&mut out).expect("a view");
    bincode::deserialize(&out).expect("a view model")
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
            token: None,
            api_url: ORIGIN.into(),
        },
    )
    .into_iter()
    .find(|request| matches!(request.effect, EffectFfi::Http(_)))
    .expect("the first read");
    let body = serde_json::to_vec(&board()).expect("a board body");
    let admitted = resolve(&bridge, read.id, &reply(200, &body)).expect("the read resolves");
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
    let before = view(&bridge);
    assert_eq!(before.live.inbox, Freshness::Current);

    // The core ends the stream: another identity resets private state.
    let replaced = update(
        &bridge,
        &Event::Session {
            token: Some(TOKEN.into()),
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
fn the_loopback_entrance_shows_the_portal_without_a_header() {
    let mut shell = Shell::new();
    assert_eq!(shell.core.view().entrance, Entrance::Restoring);
    let mut read = shell.session(None);
    assert_eq!(read.operation.url, "https://dogsled.test/api/board");
    assert_eq!(header(&read, "Authorization"), None);
    assert_eq!(shell.core.view().entrance, Entrance::Checking);
    let body = serde_json::to_vec(&board()).expect("a board body");
    shell.answer(&mut read, reply(200, &body));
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
    assert!(shell.stream.is_some(), "the portal opens its stream");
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
    shell.event(Event::Select(Some(super::AgentKey {
        host: "local".into(),
        pane: "w1".into(),
    })));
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
fn forbidden_is_denied_not_sign_in() {
    let mut shell = Shell::new();
    let mut read = shell.session(Some(TOKEN));
    shell.answer(&mut read, reply(403, br#"{"error":"not an owner"}"#));
    let view = shell.core.view();
    assert_eq!(view.entrance, Entrance::Denied);
    let BoardRegion::Failed(RequestError::Denied {
        view: error,
        message,
    }) = view.board
    else {
        panic!("a denial");
    };
    assert_eq!(message, "not an owner");
    assert_eq!(error.actions[0].recovery, Recovery::SignOut);
    assert!(shell.stream.is_none(), "no stream without access");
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
    let body = serde_json::to_vec(&board()).expect("a board body");
    let mut shell = Shell::new();
    let mut old = shell.session(Some("first-identity"));
    let mut new = test_shell::http(shell.event(Event::Session {
        token: Some("second-identity".into()),
        api_url: ORIGIN.into(),
    }));
    shell.answer(&mut old, reply(200, &body));
    assert_eq!(shell.core.view().entrance, Entrance::Checking);
    assert!(
        shell.stream.is_none(),
        "the old identity's reply opens nothing"
    );
    shell.answer(&mut new, reply(401, b""));
    assert_eq!(shell.core.view().entrance, Entrance::SignIn);

    // A refresh of the same identity while its read is in flight: its 401 reads again.
    let mut shell = Shell::new();
    let mut read = shell.session(Some("expiring"));
    shell.event(Event::CredentialsRefreshed {
        token: "renewed".into(),
    });
    let again = test_shell::http(shell.answer(&mut read, reply(401, b"")));
    assert_eq!(
        header(&again, "Authorization").as_deref(),
        Some("Bearer renewed")
    );
    assert_eq!(shell.core.view().entrance, Entrance::Checking);
}
