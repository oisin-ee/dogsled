//! The live protocol and the conversation history, on a real core and real frames.

use crux_core::App;
use dogsled_contract::{
    agents::{AgentAddress, Role, Source, Turn},
    live::{ConversationCursor, ConversationUpdate},
};
use serde_json::{Value, json};

use super::{Freshness, LiveConnection, LiveResult};
use crate::{
    app::{AgentKey, BoardRegion, Dogsled, Entrance, Event, Model},
    region::{Recovery, Region, RequestError},
    test_shell::{self, Shell, TOKEN, closes, conversation, opens, portal, writes},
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
fn a_refresh_authenticates_the_open_socket_and_keeps_the_selection() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    shell.event(Event::Select(Some(key("w1"))));
    shell.opened(1);
    shell.text(1, portal("serve", 1));
    let effects = shell.event(Event::CredentialsRefreshed {
        token: "renewed".into(),
    });
    assert_eq!(
        only_frame(&effects, 1),
        json!({"type": "authenticate", "token": "renewed"})
    );
    assert_eq!(opens(&effects) + closes(&effects), 0, "the socket stays");
    assert!(test_shell::http_requests(&effects) == 0, "no new read");
    assert_eq!(shell.core.view().selection, Some(key("w1")));
    assert!(writes(&shell.text(1, portal("serve", 2))).is_empty());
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
    shell.deliver(LiveResult::Disconnected { socket: 1 });
    assert_eq!(
        shell.core.view().live.connection,
        LiveConnection::Reconnecting
    );
    assert!(writes(&shell.opened(2)).is_empty());
    let id = selection_id(&only_frame(&shell.text(2, portal("serve", 1)), 2));
    assert_eq!(id, baseline + 1);
}

#[test]
fn a_lower_revision_of_one_epoch_is_rejected_and_a_new_epoch_is_accepted() {
    let generated = |shell: &Shell| {
        shell
            .core
            .view()
            .board
            .data()
            .map(|board| board.generated_ms)
    };
    let at = |epoch: &str, revision: u64, generated_ms: u64| {
        let mut snapshot = test_shell::snapshot(epoch, revision);
        if let Some(board) = &mut snapshot.board {
            board.generated_ms = generated_ms;
        }
        test_shell::portal_snapshot(snapshot)
    };
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    shell.text(1, at("serve", 5, 5));
    assert_eq!(generated(&shell), Some(5));
    shell.text(1, at("serve", 4, 4));
    assert_eq!(generated(&shell), Some(5), "an older revision is dropped");
    assert_eq!(shell.core.view().live.connection, LiveConnection::Connected);
    shell.text(1, at("serve", 5, 6));
    assert_eq!(generated(&shell), Some(6), "an equal revision is applied");
    shell.text(1, at("restarted", 1, 7));
    assert_eq!(generated(&shell), Some(7), "a new epoch may be lower");
}

#[test]
fn a_frame_of_an_old_attempt_is_dropped() {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    shell.opened(1);
    shell.text(1, portal("serve", 1));
    shell.deliver(LiveResult::Disconnected { socket: 1 });
    assert_eq!(shell.core.view().live.portal, Freshness::Stale);
    shell.opened(2);
    let before = shell.core.view();
    for late in [
        LiveResult::Text {
            socket: 1,
            text: portal("serve", 2),
        },
        LiveResult::Opened { socket: 1 },
        LiveResult::Disconnected { socket: 1 },
    ] {
        assert!(writes(&shell.deliver(late)).is_empty());
        assert_eq!(shell.core.view(), before, "an old attempt changes nothing");
    }
    let open = only_frame(&shell.text(2, portal("serve", 2)), 2);
    assert_eq!(open["type"], "open");
    assert_eq!(shell.core.view().live.portal, Freshness::Current);
}

#[test]
fn a_terminal_error_is_shown_and_stops_the_retries() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.opened(1);
    shell.text(1, portal("serve", 1));
    let effects = shell.text(1, "not a frame".into());
    assert_eq!(closes(&effects), 1, "the shell stops connecting");
    let view = shell.core.view();
    let LiveConnection::Ended(RequestError::InvalidReply { view: error }) = view.live.connection
    else {
        panic!("an ended stream");
    };
    assert_eq!(error.actions[0].recovery, Recovery::Retry(Region::Live));
    assert_eq!(view.live.portal, Freshness::Stale);
    assert!(view.board.data().is_some(), "the board stays");

    // Only an explicit retry opens a new stream.
    shell.stream = None;
    shell.event(Event::Recover(Recovery::Retry(Region::Live)));
    assert!(shell.stream.is_some());
    assert_eq!(
        shell.core.view().live.connection,
        LiveConnection::Connecting
    );

    let effects = shell.deliver(LiveResult::Unsupported);
    assert_eq!(closes(&effects), 1);
    let LiveConnection::Ended(RequestError::Unavailable { view: error, .. }) =
        shell.core.view().live.connection
    else {
        panic!("unsupported ends the stream");
    };
    assert!(error.actions.is_empty(), "a retry cannot help");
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
    let view = shell.core.view().conversation.expect("a conversation");
    assert_eq!(
        (view.session.as_str(), view.turns, view.cursor.revision),
        ("native", 3, 1)
    );
    let splice = ConversationUpdate::Splice {
        base: cursor(1),
        cursor: cursor(2),
        drop_front: 1,
        keep: 2,
        turns: vec![short("d")],
        truncated: true,
    };
    assert!(writes(&shell.text(1, conversation(id, splice))).is_empty());
    let view = shell.core.view().conversation.expect("a conversation");
    assert_eq!(
        (view.turns, view.cursor.revision, view.truncated),
        (3, 2, true)
    );
    let confirm = ConversationUpdate::Confirm { cursor: cursor(2) };
    assert!(writes(&shell.text(1, conversation(id, confirm))).is_empty());
    // A frame for another ID changes nothing.
    shell.text(1, conversation(id + 7, reset(Vec::new())));
    assert_eq!(
        shell.core.view().conversation.map(|view| view.turns),
        Some(3)
    );

    // After a loss the cached cursor is offered again, under a fresh ID.
    shell.deliver(LiveResult::Disconnected { socket: 1 });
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
    let view = shell.core.view().conversation.expect("the history stays");
    assert_eq!((view.turns, view.cursor.revision), (1, 1));
    // The old subscription's late frames cannot change it.
    shell.text(1, conversation(id, reset(Vec::new())));
    assert_eq!(
        shell.core.view().conversation.map(|view| view.turns),
        Some(1)
    );

    let unavailable = ConversationUpdate::Unavailable {
        error: "read failed".into(),
    };
    shell.text(1, conversation(fresh, unavailable));
    let view = shell.core.view().conversation.expect("the history stays");
    assert_eq!(view.turns, 1);
    assert!(matches!(
        view.unavailable,
        Some(RequestError::Unavailable { message, .. }) if message == "read failed"
    ));
}

/// Drive the app's own reducer on an owned model: `Core` does not lend its model, and the
/// test must look at the retained turns themselves.
fn deliver(model: &mut Model, result: LiveResult) {
    let stream = model.live.stream.as_ref().expect("an open stream").id;
    drop(Dogsled.update(Event::LiveDone { stream, result }, model));
}

#[test]
fn a_large_history_is_spliced_in_place_and_the_view_stays_small() {
    let mut model = Model::default();
    model.session.entrance = Entrance::Portal;
    drop(super::open(&mut model));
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
    assert_eq!(view.conversation.as_ref().map(|view| view.turns), Some(700));
    let bytes = bincode::serialize(&view).expect("a view").len();
    println!("root view: {bytes} bytes for a {history_bytes}-byte history");
    assert!(bytes < 1_024, "the root view is small: {bytes} bytes");
    assert!(matches!(view.board, BoardRegion::Ready { .. }));
}
