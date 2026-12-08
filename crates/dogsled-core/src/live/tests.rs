//! The live protocol and the conversation history, on a real core and real frames.

use crux_core::App;
use dogsled_contract::{
    PORTAL_VERSION,
    agents::{AgentAddress, RepoChoice, RepoList, Role, Source, Turn},
    autonomy::AutonomyView,
    live::{
        CLOSE_FORBIDDEN, CLOSE_UNAUTHENTICATED, ConversationCursor, ConversationUpdate, ServerFrame,
    },
};
use serde_json::{Value, json};

use super::{
    Freshness, LiveConnection, LiveOperation, LiveResult, MAX_UNPROVEN_RECONNECTS, selection::Gap,
};
use crate::{
    app::{AgentKey, BoardRegion, Dogsled, Entrance, Event, Model},
    messages,
    region::{Recovery, Refresh, Region, RequestError},
    test_shell::{
        self, Shell, TOKEN, board, board_reply, closes, conversation, http, http_requests, portal,
        reconnects, reply, writes,
    },
};

fn key(pane: &str) -> AgentKey {
    AgentKey {
        host: "local".into(),
        pane: pane.into(),
    }
}

fn only_frame(effects: &[crate::app::Effect], socket: u64) -> Value {
    let written = writes(effects);
    assert_eq!(written.len(), 1, "one write: {written:?}");
    assert_eq!(written[0].0, socket, "on the current socket");
    assert_eq!(written[0].1.len(), 1, "one frame: {written:?}");
    written[0].1[0].clone()
}

fn selection_id(frame: &Value) -> u64 {
    assert_eq!(frame["type"], "open");
    frame["id"].as_u64().expect("a selection ID")
}

fn turn(id: &str, text: String) -> Turn {
    Turn {
        id: id.into(),
        role: Role::Assistant,
        text,
        source: Source::Harness {
            harness: "pi".into(),
            model: None,
            provider: None,
        },
        timestamp: None,
        tool: None,
        end_turn: None,
    }
}

fn cursor(revision: u64) -> ConversationCursor {
    ConversationCursor {
        token: "serve-session".into(),
        revision,
    }
}

fn reset(turns: Vec<Turn>) -> ConversationUpdate {
    ConversationUpdate::Reset {
        cursor: cursor(1),
        session: "native".into(),
        turns,
        truncated: false,
    }
}

/// A portal shown at `pane`, with the selection sent on socket 1. Returns its ID.
fn selected(shell: &mut Shell, pane: &str) -> u64 {
    shell.admit(None);
    shell.event(Event::Select(Some(key(pane))));
    shell.opened(1);
    selection_id(&only_frame(&shell.text(1, portal("serve", 1)), 1))
}

#[test]
fn with_a_token_authenticate_is_the_first_write_and_the_selection_waits() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    assert!(writes(&shell.event(Event::Select(Some(key("w1"))))).is_empty());
    let first = only_frame(&shell.opened(1), 1);
    assert_eq!(first, json!({"type": "authenticate", "token": TOKEN}));
    // A newer selection before the first publication replaces the older one.
    assert!(writes(&shell.event(Event::Select(Some(key("w2"))))).is_empty());
    let open = only_frame(&shell.text(1, test_shell::inbox()), 1);
    assert_eq!(open["address"], json!({"host": "local", "pane": "w2"}));
    assert!(open["conversation"].is_null());
    assert!(writes(&shell.text(1, portal("serve", 1))).is_empty());
}

#[test]
fn without_a_token_nothing_is_written_before_the_first_publication() {
    let mut shell = Shell::new();
    shell.admit(None);
    assert!(writes(&shell.opened(1)).is_empty());
    let open = only_frame(&shell.text(1, portal("serve", 1)), 1);
    assert!(open["address"].is_null());
    assert_eq!(shell.core.view().live.connection, LiveConnection::Connected);
}

#[test]
fn a_loss_before_the_first_text_retries_with_a_fresh_id() {
    let baseline = {
        let mut shell = Shell::new();
        shell.admit(None);
        shell.opened(1);
        selection_id(&only_frame(&shell.text(1, portal("serve", 1)), 1))
    };
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    let effects = shell.lost(1, None);
    assert_eq!(
        reconnects(&effects),
        [1],
        "the core asks for the next connection"
    );
    assert_eq!(
        shell.core.view().live.connection,
        LiveConnection::Reconnecting
    );
    assert!(writes(&shell.opened(2)).is_empty());
    let id = selection_id(&only_frame(&shell.text(2, portal("serve", 1)), 2));
    assert_eq!(id, baseline + 1);
}

/// A portal snapshot whose board is marked with `generated_ms`.
fn at(epoch: &str, revision: u64, generated_ms: u64) -> String {
    let mut snapshot = test_shell::snapshot(epoch, revision);
    if let Some(board) = &mut snapshot.board {
        board.generated_ms = generated_ms;
    }
    test_shell::portal_snapshot(snapshot)
}

fn generated(shell: &Shell) -> Option<u64> {
    shell
        .core
        .view()
        .board
        .data()
        .map(|board| board.generated_ms)
}

#[test]
fn an_equal_revision_and_a_new_epoch_are_accepted() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    shell.text(1, at("serve", 5, 5));
    shell.text(1, at("serve", 5, 6));
    assert_eq!(generated(&shell), Some(6), "an equal revision is applied");
    shell.text(1, at("restarted", 1, 7));
    assert_eq!(generated(&shell), Some(7), "a new epoch may be lower");
    assert_eq!(shell.core.view().live.connection, LiveConnection::Connected);
}

#[test]
fn a_rejected_frame_retires_the_connection_and_reconnects() {
    let mut invalid = test_shell::snapshot("serve", 0);
    invalid.revision = 0;
    let mut unsupported = test_shell::snapshot("serve", 9);
    unsupported.version = PORTAL_VERSION + 1;
    for rejected in [
        LiveResult::Text {
            socket: 1,
            text: at("serve", 4, 4),
        },
        LiveResult::Text {
            socket: 1,
            text: "not a frame".into(),
        },
        LiveResult::Text {
            socket: 1,
            text: test_shell::portal_snapshot(invalid.clone()),
        },
        LiveResult::Text {
            socket: 1,
            text: test_shell::portal_snapshot(unsupported.clone()),
        },
        LiveResult::InvalidReply { socket: 1 },
    ] {
        let mut shell = Shell::new();
        shell.admit(None);
        shell.opened(1);
        let first = selection_id(&only_frame(&shell.text(1, at("serve", 5, 5)), 1));
        let effects = shell.deliver(rejected);
        assert_eq!(reconnects(&effects), [1], "the connection is retired");
        assert_eq!(closes(&effects), 0, "the logical stream stays");
        let view = shell.core.view();
        assert_eq!(view.live.connection, LiveConnection::Reconnecting);
        assert!(matches!(view.live.portal, Freshness::Stale(_)));
        assert_eq!(generated(&shell), Some(5), "the board stays");
        // The next connection of the same stream starts unstamped and selects afresh.
        shell.opened(2);
        let open = only_frame(&shell.text(2, at("serve", 5, 5)), 2);
        assert!(selection_id(&open) > first);
        assert_eq!(shell.opens(), 1, "no new logical stream");
    }
}

#[test]
fn a_late_result_of_an_old_socket_changes_nothing() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    shell.opened(1);
    shell.text(1, portal("serve", 1));
    shell.lost(1, None);
    assert!(matches!(shell.core.view().live.portal, Freshness::Stale(_)));
    shell.opened(2);
    let before = shell.core.view();
    for late in [
        LiveResult::Text {
            socket: 1,
            text: portal("serve", 2),
        },
        LiveResult::InvalidReply { socket: 1 },
        LiveResult::Opened { socket: 1 },
        LiveResult::Disconnected {
            socket: 1,
            code: Some(CLOSE_FORBIDDEN),
        },
    ] {
        let effects = shell.deliver(late);
        assert!(effects.is_empty(), "an old socket emits nothing");
        assert_eq!(shell.core.view(), before, "an old attempt changes nothing");
    }
    let open = only_frame(&shell.text(2, portal("serve", 2)), 2);
    assert_eq!(open["type"], "open");
    assert_eq!(shell.core.view().live.portal, Freshness::Current);
}

#[test]
fn an_auth_close_ends_the_current_identity_without_a_probe_or_reconnect() {
    for (code, entrance) in [
        (CLOSE_UNAUTHENTICATED, Entrance::PairDevice),
        (CLOSE_FORBIDDEN, Entrance::Denied),
    ] {
        let mut shell = Shell::new();
        shell.admit(Some(TOKEN));
        shell.opened(1);
        shell.text(1, portal("serve", 1));
        let effects = shell.lost(1, Some(code));
        assert_eq!(shell.core.view().entrance, entrance);
        assert_eq!(closes(&effects), 1);
        assert_eq!(http_requests(&effects), 0);
        assert!(reconnects(&effects).is_empty());
    }
}

/// Drive the app's own reducer on an owned model: `Core` does not lend its model, and the
/// test must look at the retained private state itself.
fn deliver(model: &mut Model, result: LiveResult) {
    let stream = model.live.stream.as_ref().expect("an open stream").id;
    drop(Dogsled.update(Event::LiveDone { stream, result }, model));
}

fn owned_portal() -> Model {
    let mut model = Model::default();
    model.session.entrance = Entrance::Portal;
    drop(super::open(&mut model));
    model
}

fn send(model: &mut Model, socket: u64, frame: &ServerFrame) {
    deliver(
        model,
        LiveResult::Text {
            socket,
            text: test_shell::text(frame),
        },
    );
}

#[test]
fn a_snapshot_without_projections_keeps_their_last_values_and_marks_gaps() {
    let mut model = owned_portal();
    deliver(&mut model, LiveResult::Opened { socket: 1 });
    let mut first = test_shell::snapshot("serve", 1);
    first.repos = Some(RepoList {
        repos: vec![RepoChoice {
            slug: "oisin-ee/dogsled".into(),
            description: None,
            pushed_at: None,
            private: false,
        }],
        error: None,
    });
    deliver(
        &mut model,
        LiveResult::Text {
            socket: 1,
            text: test_shell::portal_snapshot(first),
        },
    );
    let mut second = test_shell::snapshot("serve", 2);
    second.board = None;
    second.agents = None;
    second.dogsled = String::new();
    second.repos = Some(RepoList {
        repos: Vec::new(),
        error: Some("GitHub unavailable".into()),
    });
    deliver(
        &mut model,
        LiveResult::Text {
            socket: 1,
            text: test_shell::portal_snapshot(second),
        },
    );
    let kept = &model.live.publications;
    assert!(kept.board().is_some(), "the board stays");
    assert_eq!(
        kept.agents.as_ref().map(Vec::len),
        Some(0),
        "the agents stay"
    );
    let catalogue = kept.catalogue.as_ref().expect("a catalogue");
    assert_eq!(catalogue.repos.len(), 1, "the choices stay");
    assert!(catalogue.error.is_some(), "beside the new error");
    assert_eq!(kept.version.as_deref(), Some("0.42.0"));
    let view = Dogsled.view(&model).live;
    assert_eq!(view.portal, Freshness::Current);
    assert!(matches!(view.board, Freshness::Unavailable(_)));
    assert!(matches!(view.agents, Freshness::Unavailable(_)));
    assert_eq!(view.catalogue, Freshness::Current);
    assert!(Dogsled.view(&model).board.data().is_some());
}

#[test]
fn a_loss_marks_lanes_and_detail_and_moves_the_selection_once() {
    let mut model = owned_portal();
    drop(Dogsled.update(Event::Select(Some(key("w1"))), &mut model));
    deliver(&mut model, LiveResult::Opened { socket: 1 });
    let mut snapshot = test_shell::snapshot("serve", 1);
    snapshot.autonomy = Some(AutonomyView {
        fleet: vec!["local".into()],
        unsupported: Vec::new(),
    });
    deliver(
        &mut model,
        LiveResult::Text {
            socket: 1,
            text: test_shell::portal_snapshot(snapshot),
        },
    );
    let id = model.live.selection.id;
    send(
        &mut model,
        1,
        &ServerFrame::AgentUnavailable {
            id,
            error: "busy".into(),
        },
    );
    send(&mut model, 1, &ServerFrame::ActivityUnavailable { id });
    assert!(model.live.publications.autonomy.is_some());

    // Lost before the inbox's first result.
    deliver(
        &mut model,
        LiveResult::Disconnected {
            socket: 1,
            code: None,
        },
    );
    let view = Dogsled.view(&model).live;
    assert!(matches!(view.portal, Freshness::Stale(_)));
    assert!(matches!(
        view.inbox,
        Freshness::Unavailable(RequestError::Offline { .. })
    ));
    let selection = &model.live.selection;
    assert_eq!(
        selection.agent.as_ref().map(|agent| agent.as_ref().err()),
        Some(Some(&Gap::Lost))
    );
    assert_eq!(
        selection
            .activity
            .as_ref()
            .map(|activity| activity.as_ref().err()),
        Some(Some(&Gap::Lost))
    );
    assert!(
        model.live.publications.autonomy.is_none(),
        "autonomy is unknown"
    );
    assert_eq!(
        selection.id,
        id + 1,
        "a fresh selection for the next connection"
    );

    // The next connection clears the old detail and keeps that one fresh ID.
    deliver(&mut model, LiveResult::Opened { socket: 2 });
    assert!(model.live.selection.agent.is_none());
    assert_eq!(model.live.selection.id, id + 1);
    // A newer connection without a reported loss retires the old one the same way.
    deliver(&mut model, LiveResult::Opened { socket: 3 });
    assert_eq!(model.live.selection.id, id + 2);
}

#[test]
fn a_selected_history_failure_is_shown_without_a_history() {
    let mut shell = Shell::new();
    let id = selected(&mut shell, "w1");
    let unavailable = ConversationUpdate::Unavailable {
        error: "read failed".into(),
    };
    shell.text(1, conversation(id, unavailable));
    let view = shell.core.view().conversation.expect("a conversation");
    assert_eq!(view.history, None, "no turns and no cursor");
    assert!(matches!(
        view.unavailable,
        Some(RequestError::Unavailable { .. })
    ));
}

#[test]
fn each_step_writes_once_so_a_fifo_shell_keeps_the_core_order() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    let mut sent: Vec<Value> = Vec::new();
    let mut step = |effects: Vec<crate::app::Effect>, shell: &mut Shell| {
        let written = writes(&effects);
        assert!(written.len() <= 1, "one write per step: {written:?}");
        // A FIFO shell sends each write's frames in order, after the previous write.
        sent.extend(written.into_iter().flat_map(|(_, frames)| frames));
        shell.acknowledge(effects);
    };
    let effects = shell.event(Event::Select(Some(key("w1"))));
    step(effects, &mut shell);
    let effects = shell.opened(1);
    step(effects, &mut shell);
    let effects = shell.event(Event::Select(Some(key("w2"))));
    step(effects, &mut shell);
    let effects = shell.text(1, portal("serve", 1));
    step(effects, &mut shell);
    let effects = shell.event(Event::Select(Some(key("w3"))));
    step(effects, &mut shell);
    let kinds: Vec<(String, Value)> = sent
        .iter()
        .map(|frame| {
            let detail = if frame["type"] == "authenticate" {
                frame["token"].clone()
            } else {
                frame["address"]["pane"].clone()
            };
            (
                frame["type"].as_str().unwrap_or_default().to_owned(),
                detail,
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("authenticate".to_owned(), json!(TOKEN)),
            ("open".to_owned(), json!("w2")),
            ("open".to_owned(), json!("w3")),
        ]
    );
    let ops = shell
        .live
        .iter()
        .filter(|op| matches!(op, LiveOperation::Write { .. }))
        .count();
    assert_eq!(ops, 3, "every write was recorded");
}

#[test]
fn a_stream_that_the_shell_drops_ends_with_one_close_and_a_retry() {
    for dropped in [true, false] {
        stopped_by_the_shell(dropped);
    }
}

/// The shell ends the stream: it drops the request, or delivers `Stopped`.
fn stopped_by_the_shell(dropped: bool) {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    shell.text(1, portal("serve", 1));
    let effects = if dropped {
        drop(shell.streams.pop());
        // Any event drives the core, which now sees the end of the stream.
        shell.event(Event::Select(Some(key("w1"))))
    } else {
        shell.deliver(LiveResult::Stopped)
    };
    assert_eq!(closes(&effects), 1, "one Close");
    let LiveConnection::Ended(RequestError::Offline { view }) = shell.core.view().live.connection
    else {
        panic!("the stream ended");
    };
    assert_eq!(view.actions[0].recovery, Recovery::Retry(Region::Live));
    assert_eq!(
        closes(&shell.event(Event::Select(None))),
        0,
        "only one Close"
    );
    shell.event(Event::Recover(Recovery::Retry(Region::Live)));
    assert_eq!(shell.opens(), if dropped { 1 } else { 2 }, "a new stream");
    assert_eq!(
        shell.core.view().live.connection,
        LiveConnection::Connecting
    );
}

#[test]
fn unsupported_ends_the_stream_without_a_retry() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    shell.text(1, portal("serve", 1));
    let effects = shell.deliver(LiveResult::Unsupported);
    assert_eq!(closes(&effects), 1, "the shell stops connecting");
    let view = shell.core.view();
    let LiveConnection::Ended(RequestError::Unavailable { view: error, .. }) = view.live.connection
    else {
        panic!("unsupported ends the stream");
    };
    assert!(error.actions.is_empty(), "a retry cannot help");
    assert!(matches!(view.live.portal, Freshness::Stale(_)));
    assert!(view.board.data().is_some(), "the board stays");
    // The old consumer is gone: the shell cannot deliver on it any more.
    let old = shell.streams.last_mut().expect("the old stream");
    assert!(
        old.resolve(LiveResult::Opened { socket: 2 }).is_err(),
        "the ended stream refuses deliveries"
    );
}

#[test]
fn history_resets_then_splices_then_confirms() {
    let mut shell = Shell::new();
    let id = selected(&mut shell, "w1");
    let short = |name: &str| turn(name, name.into());
    shell.text(
        1,
        conversation(id, reset(vec![short("a"), short("b"), short("c")])),
    );
    let history = |shell: &Shell| {
        shell
            .core
            .view()
            .conversation
            .and_then(|view| view.history)
            .expect("a history")
    };
    let view = history(&shell);
    assert_eq!((view.turns, view.revision), (3, 1));
    let splice = ConversationUpdate::Splice {
        base: cursor(1),
        cursor: cursor(2),
        drop_front: 1,
        keep: 2,
        turns: vec![short("d")],
        truncated: true,
    };
    assert!(writes(&shell.text(1, conversation(id, splice))).is_empty());
    let view = history(&shell);
    assert_eq!((view.turns, view.revision, view.truncated), (3, 2, true));
    let confirm = ConversationUpdate::Confirm { cursor: cursor(2) };
    assert!(writes(&shell.text(1, conversation(id, confirm))).is_empty());
    // A frame for another ID changes nothing.
    shell.text(1, conversation(id + 7, reset(Vec::new())));
    assert_eq!(history(&shell).turns, 3);

    // After a loss the cached cursor is offered again, under a fresh ID.
    shell.lost(1, None);
    shell.opened(2);
    let open = only_frame(&shell.text(2, portal("serve", 1)), 2);
    assert!(selection_id(&open) > id);
    assert_eq!(
        open["conversation"],
        json!({"token": "serve-session", "revision": 2})
    );
}

#[test]
fn a_bad_range_reopens_without_a_cursor_and_unavailable_keeps_the_history() {
    let mut shell = Shell::new();
    let id = selected(&mut shell, "w1");
    shell.text(1, conversation(id, reset(vec![turn("a", "a".into())])));
    let splice = ConversationUpdate::Splice {
        base: cursor(1),
        cursor: cursor(2),
        drop_front: 0,
        keep: 5,
        turns: Vec::new(),
        truncated: false,
    };
    let open = only_frame(&shell.text(1, conversation(id, splice)), 1);
    let fresh = selection_id(&open);
    assert!(fresh > id);
    assert!(open["conversation"].is_null(), "reopen without a cursor");
    let turns = |shell: &Shell| {
        shell
            .core
            .view()
            .conversation
            .and_then(|view| view.history)
            .map(|history| (history.turns, history.revision))
    };
    assert_eq!(turns(&shell), Some((1, 1)), "the history stays");
    // The old subscription's late frames cannot change it.
    shell.text(1, conversation(id, reset(Vec::new())));
    assert_eq!(turns(&shell), Some((1, 1)));

    let unavailable = ConversationUpdate::Unavailable {
        error: "read failed".into(),
    };
    shell.text(1, conversation(fresh, unavailable));
    let view = shell.core.view().conversation.expect("a conversation");
    assert_eq!(view.history.map(|history| history.turns), Some(1));
    assert!(matches!(
        view.unavailable,
        Some(RequestError::Unavailable { .. })
    ));
}

#[test]
fn a_large_history_is_spliced_in_place_and_the_view_stays_small() {
    let mut model = owned_portal();
    drop(Dogsled.update(Event::Select(Some(key("w1"))), &mut model));
    deliver(&mut model, LiveResult::Opened { socket: 1 });
    deliver(
        &mut model,
        LiveResult::Text {
            socket: 1,
            text: portal("serve", 1),
        },
    );
    let id = model.live.selection.id;
    let turns: Vec<Turn> = (0..700)
        .map(|index| turn(&format!("t{index}"), "x".repeat(2_000)))
        .collect();
    let history_bytes: usize = turns.iter().map(|turn| turn.text.len()).sum();
    assert!(history_bytes >= 1_400_000);
    let address = AgentAddress::local("w1");
    deliver(
        &mut model,
        LiveResult::Text {
            socket: 1,
            text: conversation(id, reset(turns)),
        },
    );
    let kept = |model: &Model| {
        let history = model
            .live
            .conversations
            .history(&address)
            .expect("a history");
        (
            history.turns.len(),
            history.turns[1].text.as_ptr(),
            history.turns[699].text.as_ptr(),
        )
    };
    let (count, second, last) = kept(&model);
    assert_eq!(count, 700);
    let splice = ConversationUpdate::Splice {
        base: cursor(1),
        cursor: cursor(2),
        drop_front: 1,
        keep: 699,
        turns: vec![turn("t700", "new".into())],
        truncated: false,
    };
    deliver(
        &mut model,
        LiveResult::Text {
            socket: 1,
            text: conversation(id, splice),
        },
    );
    let history = model
        .live
        .conversations
        .history(&address)
        .expect("a history");
    assert_eq!(history.turns.len(), 700);
    assert_eq!(
        history.turns[0].text.as_ptr(),
        second,
        "kept turns are moved, not copied"
    );
    assert_eq!(history.turns[698].text.as_ptr(), last);
    assert_eq!(history.turns[699].text, "new");

    let view = Dogsled.view(&model);
    assert_eq!(
        view.conversation
            .as_ref()
            .and_then(|view| view.history.as_ref())
            .map(|history| history.turns),
        Some(700)
    );
    let bytes = bincode::serialize(&view).expect("a view").len();
    println!("root view: {bytes} bytes for a {history_bytes}-byte history");
    assert!(bytes < 1_024, "the root view is small: {bytes} bytes");
    assert!(matches!(view.board, BoardRegion::Ready { .. }));
}

#[test]
fn a_live_board_older_than_the_retained_one_keeps_it() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    shell.text(1, at("serve", 5, 5));
    let mut read = http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    let mut newer = board();
    newer.generated_ms = 7;
    shell.answer(&mut read, board_reply(&newer, "serve", 7));
    assert_eq!(generated(&shell), Some(7));
    // The socket's E/6 was in flight: its board is older, its other projections still apply.
    let mut older = test_shell::snapshot("serve", 6);
    if let Some(board) = &mut older.board {
        board.generated_ms = 6;
    }
    older.repos = Some(RepoList {
        repos: Vec::new(),
        error: None,
    });
    shell.text(1, test_shell::portal_snapshot(older));
    let view = shell.core.view();
    assert_eq!(generated(&shell), Some(7), "the newer board stays");
    assert_eq!(
        view.live.catalogue,
        Freshness::Current,
        "the catalogue applies"
    );
    assert_eq!(view.live.connection, LiveConnection::Connected);

    // A live board of another epoch arrives while a read is in flight: the read does not
    // roll it back.
    let mut read = http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    shell.text(1, at("restarted", 1, 8));
    assert_eq!(generated(&shell), Some(8));
    let mut late = board();
    late.generated_ms = 9;
    shell.answer(&mut read, board_reply(&late, "serve", 9));
    assert_eq!(
        generated(&shell),
        Some(8),
        "the live board of the new epoch stays"
    );
}

#[test]
fn a_lost_connection_keeps_each_lane_with_its_loss_reason() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    let mut snapshot = test_shell::snapshot("serve", 1);
    snapshot.agents = None;
    shell.text(1, test_shell::portal_snapshot(snapshot));
    shell.text(1, test_shell::inbox());
    let view = shell.core.view().live;
    assert_eq!(view.inbox, Freshness::Current);
    assert!(matches!(view.agents, Freshness::Unavailable(_)));
    shell.lost(1, None);
    let view = shell.core.view();
    let lost = messages::connection_lost();
    assert_eq!(view.live.portal, Freshness::Stale(lost.clone()));
    assert_eq!(view.live.inbox, Freshness::Stale(lost.clone()));
    assert_eq!(view.live.board, Freshness::Stale(lost.clone()));
    assert_eq!(view.live.agents, Freshness::Unavailable(lost));
    assert!(view.board.data().is_some(), "the board is kept");
}

fn board_at(generated_ms: u64) -> dogsled_contract::BoardView {
    let mut board = board();
    board.generated_ms = generated_ms;
    board
}

#[test]
fn a_board_of_a_replaced_epoch_never_wins_again() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    shell.text(1, at("serve", 3, 3));
    assert_eq!(generated(&shell), Some(3));
    // A read reaches the restarted backend: its epoch is new, so its lower revision wins.
    let mut read = http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    shell.answer(&mut read, board_reply(&board_at(20), "restarted", 1));
    assert_eq!(generated(&shell), Some(20), "a new epoch may start lower");
    // The reconnected socket still reaches the old backend.
    shell.lost(1, None);
    shell.opened(2);
    shell.text(2, at("serve", 4, 4));
    assert_eq!(
        generated(&shell),
        Some(20),
        "the live board of the old epoch loses"
    );
    assert_eq!(shell.core.view().live.portal, Freshness::Current);
    // A read of the old epoch loses too, and shows the retained private board.
    let mut read = http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    shell.answer(&mut read, board_reply(&board_at(9), "serve", 9));
    assert_eq!(
        generated(&shell),
        Some(20),
        "the private board is the new epoch's"
    );
    // Inside the new epoch the revision decides.
    shell.text(2, at("restarted", 2, 21));
    assert_eq!(generated(&shell), Some(21));
}

#[test]
fn a_rejected_live_board_keeps_the_board_lane_and_its_failed_refresh() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    shell.text(1, at("serve", 5, 5));
    let mut read = http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    shell.answer(&mut read, board_reply(&board_at(7), "serve", 7));
    let mut read = http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    shell.answer(&mut read, reply(503, b""));
    shell.lost(1, None);
    shell.opened(2);
    // E/6 was cut before E/7: its board is rejected, its catalogue applies.
    let mut older = test_shell::snapshot("serve", 6);
    if let Some(board) = &mut older.board {
        board.generated_ms = 6;
    }
    older.repos = Some(RepoList {
        repos: Vec::new(),
        error: None,
    });
    shell.text(2, test_shell::portal_snapshot(older));
    let view = shell.core.view();
    assert_eq!(generated(&shell), Some(7));
    assert!(
        matches!(
            view.board,
            BoardRegion::Ready {
                refresh: Refresh::Failed(_),
                ..
            }
        ),
        "the failed refresh stays: {:?}",
        view.board
    );
    assert_eq!(
        view.live.board,
        Freshness::Stale(messages::connection_lost()),
        "the board lane stays stale"
    );
    assert_eq!(view.live.catalogue, Freshness::Current);
    assert_eq!(view.live.portal, Freshness::Current);
}

#[test]
fn a_retired_epoch_never_wins_again_after_many_restarts() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    for index in 0..10 {
        shell.text(1, at(&format!("e{index}"), 1, 100 + index));
    }
    assert_eq!(generated(&shell), Some(109));
    // E0 again, by the current socket and by the current read: both lose to E9.
    shell.text(1, at("e0", 2, 1));
    assert_eq!(generated(&shell), Some(109), "the live board of E0 loses");
    let mut read = http(shell.event(Event::Recover(Recovery::Retry(Region::Board))));
    shell.answer(&mut read, board_reply(&board_at(2), "e0", 3));
    assert_eq!(generated(&shell), Some(109), "the read of E0 loses");
}

/// One failed start of socket `socket`, before its first publication.
type Failure = (&'static str, bool, fn(u64) -> LiveResult);

#[test]
fn every_failed_start_of_a_socket_spends_the_budget_and_ends_with_a_retry() {
    let failures: [Failure; 5] = [
        ("dial", false, |socket| LiveResult::Disconnected {
            socket,
            code: None,
        }),
        ("close code", true, |socket| LiveResult::Disconnected {
            socket,
            code: Some(1011),
        }),
        ("rejected frame", true, |socket| LiveResult::Text {
            socket,
            text: "not a frame".into(),
        }),
        ("binary", true, |socket| LiveResult::InvalidReply { socket }),
        ("not a publication", true, |socket| LiveResult::Text {
            socket,
            text: test_shell::text(&ServerFrame::ActivityUnavailable { id: 1 }),
        }),
    ];
    for token in [None, Some(TOKEN)] {
        for (name, opens, failure) in failures {
            let mut shell = Shell::new();
            shell.admit(token);
            for socket in 1..=u64::from(MAX_UNPROVEN_RECONNECTS) {
                if opens {
                    shell.opened(socket);
                }
                let effects = shell.deliver(failure(socket));
                assert_eq!(
                    reconnects(&effects),
                    [socket],
                    "{name}: one unproven reconnect"
                );
                assert_eq!(http_requests(&effects), 0, "{name}: no probe");
            }
            let last = u64::from(MAX_UNPROVEN_RECONNECTS) + 1;
            if opens {
                shell.opened(last);
            }
            let effects = shell.deliver(failure(last));
            assert!(
                reconnects(&effects).is_empty(),
                "{name}: the budget is spent"
            );
            assert_eq!(closes(&effects), 1, "{name}: the stream ends");
            let LiveConnection::Ended(RequestError::Unavailable { view, .. }) =
                shell.core.view().live.connection
            else {
                panic!("{name}: the stream ends with an error");
            };
            assert_eq!(view.actions[0].recovery, Recovery::Retry(Region::Live));
        }
    }
}

#[test]
fn a_reselected_pane_shows_no_history_until_its_session_is_confirmed() {
    let mut shell = Shell::new();
    let first = selected(&mut shell, "w1");
    shell.text(1, conversation(first, reset(vec![turn("a", "a".into())])));
    let turns = |shell: &Shell| {
        shell
            .core
            .view()
            .conversation
            .and_then(|view| view.history)
            .map(|history| history.turns)
    };
    assert_eq!(turns(&shell), Some(1));
    shell.event(Event::Select(Some(key("w2"))));
    // Another agent may now run at w1: its old history stays private, its cursor is offered.
    let open = only_frame(&shell.event(Event::Select(Some(key("w1")))), 1);
    assert_eq!(
        open["conversation"],
        json!({"token": "serve-session", "revision": 1})
    );
    assert_eq!(
        shell.core.view().conversation,
        None,
        "no unconfirmed history"
    );
    let confirm = ConversationUpdate::Confirm { cursor: cursor(1) };
    shell.text(1, conversation(selection_id(&open), confirm));
    assert_eq!(turns(&shell), Some(1), "the confirmed history is shown");
}
