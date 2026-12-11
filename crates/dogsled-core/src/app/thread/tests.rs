//! Drive the real core with accepted live frames and resolve its actual HTTP effects.
use super::*;
use crate::app::PortalHttp;
use crate::{
    app::{
        MessageDraft,
        inbox::tests::{
            agent_event, agents, key, one, portal, requests, select, snapshot, summary,
        },
    },
    test_shell::{self, Shell, reply},
};
use crux_core::Request;
use dogsled_contract::{
    agents::Turn,
    live::{ConversationCursor, ConversationUpdate},
};
use serde_json::json;

fn target() -> AgentKey {
    key("peer", "w1")
}
fn observe(s: &mut Shell, regions: Vec<Region>) -> Vec<Effect> {
    s.event(AppEvent::Thread(Event::Observe {
        target: Some(target()),
        regions,
    }))
}
fn open() -> (Shell, u64) {
    let mut s = portal(&json!([]), &agents());
    let id = select(&mut s, &target());
    s.text(1, agent_event(id, "w1", "native", None));
    observe(&mut s, vec![Region::History, Region::Composer]);
    (s, id)
}
fn draft(s: &Shell) -> MessageDraft {
    s.core.view().message_draft.unwrap()
}
fn shown(s: &Shell) -> ThreadView {
    s.core.view().thread.unwrap()
}
fn composer(s: &Shell) -> Composer {
    shown(s).composer.unwrap()
}
fn act(s: &mut Shell, i: Intent) -> Vec<Effect> {
    let generation = shown(s).generation;
    s.event(AppEvent::Thread(Event::Act {
        generation,
        intent: i,
    }))
}
fn send(s: &mut Shell) -> Vec<Effect> {
    let revision = draft(s).revision;
    act(s, Intent::Send { revision })
}
fn edit(s: &mut Shell, text: &str) {
    none(act(s, Intent::EditDraft(text.into())))
}
fn none(e: Vec<Effect>) {
    assert!(requests(e).is_empty(), "no HTTP request")
}
fn upload(s: &mut Shell) -> Request<PortalHttp> {
    let bytes = b"\x89PNG\r\n\x1a\n";
    let r = one(act(
        s,
        Intent::AttachImage {
            content_type: "image/png".into(),
            bytes: bytes.to_vec(),
        },
    ));
    assert_eq!(r.operation.body, bytes);
    assert!(r.operation.url.ends_with("/api/hosts/peer/attachments"));
    r
}
fn image(s: &mut Shell, path: &str) {
    let mut r = upload(s);
    none(s.answer(
        &mut r,
        reply(200, json!({"path":path}).to_string().as_bytes()),
    ))
}
fn turn(id: &str, text: &str) -> Turn {
    serde_json::from_value(
        json!({"id":id,"text":text,"role":"user","source":{"kind":"harness","harness":"pi"}}),
    )
    .unwrap()
}
fn cursor(revision: u64) -> ConversationCursor {
    ConversationCursor {
        revision,
        token: "history".into(),
    }
}
fn reset(s: &mut Shell, id: u64, session: &str, turns: Vec<Turn>) {
    none(s.text(
        1,
        test_shell::conversation(
            id,
            ConversationUpdate::Reset {
                session: session.into(),
                cursor: cursor(1),
                truncated: false,
                turns,
            },
        ),
    ))
}
fn splice(s: &mut Shell, id: u64, base: u64, keep: usize, turns: Vec<Turn>) {
    none(s.text(
        1,
        test_shell::conversation(
            id,
            ConversationUpdate::Splice {
                base: cursor(base),
                cursor: cursor(base + 1),
                drop_front: 0,
                keep,
                turns,
                truncated: false,
            },
        ),
    ))
}
fn page(s: &Shell) -> HistoryPage {
    shown(s).history.unwrap()
}
#[test]
fn read_recovery_keeps_confirmed_history_until_the_live_reader_recovers() {
    let (mut shell, id) = open();
    reset(
        &mut shell,
        id,
        "native",
        vec![turn("one", "Original history.")],
    );
    let rows = page(&shell).rows;
    edit(&mut shell, "not sent");
    none(shell.text(
        1,
        test_shell::conversation(
            id,
            ConversationUpdate::Unavailable {
                error: "private reader path".into(),
            },
        ),
    ));
    assert_eq!(shown(&shell).availability, Availability::HistoryUnavailable);
    assert_eq!(page(&shell).rows, rows);
    assert!(!composer(&shell).writable);
    none(send(&mut shell));
    assert_eq!(draft(&shell).text, "not sent");
    splice(&mut shell, id, 1, 1, vec![turn("two", "Recovered.")]);
    assert_eq!(shown(&shell).availability, Availability::Current);
    assert!(composer(&shell).writable);
    assert_eq!(page(&shell).rows.len(), 2);
    none(shell.text(
        1,
        test_shell::conversation(
            id,
            ConversationUpdate::Unavailable {
                error: "private".into(),
            },
        ),
    ));
    none(shell.text(1, agent_event(id, "w1", "replacement", None)));
    assert_eq!(shown(&shell).availability, Availability::Loading);
    assert!(
        shown(&shell).history.is_none(),
        "the replacement inherits neither history nor failure"
    );
}

#[test]
fn a_page_tracks_accepted_splices_and_not_off_page_history_or_another_session() {
    let (mut s, id) = open();
    let suffix = (1..=151)
        .map(|i| turn(&format!("user{i}"), "visible"))
        .collect::<Vec<_>>();
    reset(&mut s, id, "native", suffix.clone());
    let size = bincode::serialized_size(&s.core.view()).unwrap();
    let rows = page(&s).rows;
    assert_eq!(rows.len(), 150);
    let turns = (0..1000)
        .map(|i| turn(&format!("older{i}"), "off page"))
        .chain(suffix)
        .collect();
    reset(&mut s, id, "native", turns);
    assert_eq!(bincode::serialized_size(&s.core.view()).unwrap(), size);
    assert_eq!(page(&s).rows, rows);
    let earlier = page(&s).earlier.unwrap();
    none(act(&mut s, Intent::Page(earlier)));
    assert_ne!(page(&s).rows, rows);
    none(act(&mut s, Intent::Latest));
    splice(&mut s, id, 1, 1151, vec![turn("new", "newest")]);
    let rows = page(&s).rows;
    assert!(matches!(rows.last(),Some(HistoryRow::Message(r)) if r.text=="newest"));
    reset(&mut s, id - 1, "obsolete", vec![]);
    assert_eq!(page(&s).rows, rows);
    edit(&mut s, "private");
    let stale = draft(&s);
    none(s.text(1, agent_event(id, "w1", "replacement", None)));
    assert!(shown(&s).history.is_none());
    assert_eq!(draft(&s).text, "");
    none(s.event(AppEvent::EditMessageDraft {
        target: stale.target,
        generation: stale.generation,
        text: "late".into(),
    }));
    assert_eq!(draft(&s).text, "");
    reset(
        &mut s,
        id,
        "native",
        vec![turn("wrong", "not for replacement")],
    );
    assert!(shown(&s).history.is_none());
}
#[test]
fn identical_sends_serialize_and_two_distinct_records_settle_them() {
    let (mut s, id) = open();
    reset(&mut s, id, "native", vec![turn("anchor", "same")]);
    edit(&mut s, "same");
    let stale = draft(&s).revision;
    let mut first = one(send(&mut s));
    none(act(&mut s, Intent::Send { revision: stale }));
    edit(&mut s, "same");
    none(send(&mut s));
    assert_eq!(composer(&s).outbox.len(), 2);
    let mut second = one(s.answer(&mut first, reply(202, b"")));
    assert_eq!(summary(&first), summary(&second));
    assert_eq!(
        summary(&second),
        (
            "POST".into(),
            "/api/agents/peer/w1/prompt".into(),
            json!({"text":"same","reply":false})
        )
    );
    splice(&mut s, id, 1, 1, vec![turn("first", "same")]);
    none(s.answer(&mut second, reply(202, b"")));
    assert_eq!(composer(&s).outbox.len(), 1);
    assert_eq!(composer(&s).outbox[0].delivery, Delivery::Queued);
    splice(&mut s, id, 2, 2, vec![]);
    assert_eq!(composer(&s).outbox.len(), 1);
    splice(&mut s, id, 3, 2, vec![turn("second", "same")]);
    assert!(composer(&s).outbox.is_empty());
}
#[test]
fn failures_restore_only_empty_input_and_a_block_is_not_a_terminal_reply() {
    let (mut s, _) = open();
    edit(&mut s, "first");
    image(&mut s, "/store/a.png");
    let mut first = one(send(&mut s));
    assert_eq!(
        summary(&first).2,
        json!({"text":"first\n\nReference images:\n- /store/a.png","reply":false})
    );
    none(s.answer(&mut first, reply(503, b"")));
    assert_eq!(draft(&s).text, "first");
    assert_eq!(composer(&s).images[0].name, "a.png");
    assert!(
        matches!(composer(&s).error,Some(ThreadError::Common(RequestError::Unavailable{view,..})) if view.description.as_deref().is_some_and(|s|s.starts_with("Delivery unknown")))
    );
    let mut second = one(send(&mut s));
    edit(&mut s, "second");
    image(&mut s, "/store/b.png");
    none(s.answer(&mut second, reply(409, b"")));
    let c = composer(&s);
    assert_eq!(draft(&s).text, "second");
    assert_eq!(c.images[0].name, "b.png");
    assert!(
        matches!(c.error, Some(ThreadError::BlockedNonReply(view)) if view.description.as_deref().is_some_and(|s|s.contains("Needs you")))
    );
    assert!(!c.can_send);
    none(send(&mut s));
    assert_eq!(c.outbox[0].delivery, Delivery::NotConfirmed);
}
#[test]
fn back_reconnect_and_late_completions_never_replay_owner_sends() {
    let (mut s, id) = open();
    edit(&mut s, "original");
    let mut sent = one(send(&mut s));
    edit(&mut s, "waiting");
    none(send(&mut s));
    let mut late = upload(&mut s);
    let stale = draft(&s);
    none(s.event(AppEvent::Select(None)));
    none(s.answer(&mut sent, reply(503, b"")));
    none(s.answer(&mut late, reply(200, br#"{"path":"/store/late.png"}"#)));
    let next = select(&mut s, &target());
    none(s.text(1, agent_event(next, "w1", "native", None)));
    none(observe(
        &mut s,
        vec![Region::Composer, Region::History, Region::Now],
    ));
    assert_eq!(draft(&s).text, "waiting");
    assert!(composer(&s).images.is_empty());
    none(s.event(AppEvent::Thread(Event::Act {
        generation: stale.generation,
        intent: Intent::Send {
            revision: stale.revision,
        },
    })));
    reset(&mut s, next, "native", vec![turn("old", "retained")]);
    none(s.lost(1, None));
    assert_eq!(shown(&s).availability, Availability::LastKnown);
    assert_eq!(
        shown(&s).now.unwrap().phase.as_deref(),
        Some("Disconnected")
    );
    assert!(!composer(&s).writable);
    none(send(&mut s));
    assert!(shown(&s).history.is_some());
    none(s.opened(2));
    none(s.text(2, test_shell::portal("serve", 2)));
    none(s.text(2, agent_event(id, "w1", "obsolete", None)));
}

#[test]
fn a_composer_shows_read_only_model_and_effort_for_claude() {
    let (mut shell, _) = open();
    let mut snapshot = test_shell::snapshot("serve", 3);
    snapshot.agents = Some(serde_json::from_value(json!([
        {"host":"peer","pane":"w1","state":"working","agent":"claude","model":"Fable","effort":"high"}
    ])).unwrap());
    none(shell.text(1, test_shell::portal_snapshot(snapshot)));
    let settings = composer(&shell).settings.expect("harness settings");
    assert!(settings.read_only);
    assert!(settings.read_only_reason.is_some());
    assert_eq!(settings.recorded_model.as_deref(), Some("Fable"));
    assert_eq!(settings.recorded_effort.as_deref(), Some("high"));
    assert!(settings.picker.is_none());
}

#[test]
fn now_uses_the_previous_turn_while_the_next_one_runs() {
    use dogsled_contract::agents::{Role, TimeMeaning, Timestamp};
    let (mut shell, id) = open();
    let mut snapshot = test_shell::snapshot("serve", 3);
    snapshot.agents = Some(
        serde_json::from_value(json!([{"host":"peer","pane":"w1","state":"working"}])).unwrap(),
    );
    shell.text(1, test_shell::portal_snapshot(snapshot));
    shell.text(1, json!({"type":"agent", "id":id,"event":{"kind":"pane.agent_status_changed","pane":"w1","state":"working","session":{"availability":"available","key":"native"}}}).to_string());
    none(observe(&mut shell, vec![Region::History, Region::Now]));
    let mut started = turn("a", "First task");
    started.timestamp = Some(Timestamp {
        ms: 1_000,
        meaning: TimeMeaning::Message,
    });
    let mut finished = turn("b", "Finished first task");
    finished.role = Role::Assistant;
    finished.timestamp = Some(Timestamp {
        ms: 558_000,
        meaning: TimeMeaning::Recorded,
    });
    reset(
        &mut shell,
        id,
        "native",
        vec![started, finished, turn("c", "Next task")],
    );
    let now = shown(&shell).now.expect("now");
    assert_eq!(now.last_turn_seconds, Some(557));
    assert_eq!(now.last_turn.as_deref(), Some("9m 17s last turn"));
}

#[test]
fn header_state_follows_published_changes_without_reading_files() {
    let mut s = Shell::new();
    s.admit(None);
    s.opened(1);
    let mut snapshot = test_shell::snapshot("serve", 1);
    snapshot.agents = Some(serde_json::from_value(agents()).unwrap());
    let agent = &mut snapshot.agents.as_mut().unwrap()[0];
    agent.agent = Some("pi".into());
    agent.model = Some("Claude Fable 5.2".into());
    agent.repository = Some("github.com/o/r".into());
    s.text(1, test_shell::portal_snapshot(snapshot.clone()));
    let target = key("local", "w1");
    let id = select(&mut s, &target);
    none(s.event(AppEvent::Thread(Event::Observe {
        target: Some(target),
        regions: vec![Region::Header],
    })));
    let header = shown(&s).header.unwrap();
    assert_eq!(header.model.as_deref(), Some("Claude Fable 5.2"));
    assert_eq!(header.repository.as_deref(), Some("github.com/o/r"));
    let ask = json!({"type":"inbox","result":{"Ok":{"count":1,"items":[{"host":"local","pane":"w1","kind":"ask","id":"ask1","title":"Review", "age_ms":720000}],"gaps":[]}}});
    none(s.text(1, ask.to_string()));
    assert_eq!(
        shown(&s).header.unwrap().ask_age.as_deref(),
        Some("Asked 12m ago")
    );
    let state = |s: &Shell| shown(s).header.unwrap().state;
    assert_eq!(state(&s).as_deref(), Some("idle"));
    let detail = |state: &str| {
        json!({"type":"agent","id":id,"event":{"kind":"pane.agent_status_changed","pane":"w1",
            "state":state,"session":{"availability":"unavailable"}}})
        .to_string()
    };
    let publish = |s: &mut Shell, frame| {
        let effects = s.text(1, frame);
        assert!(effects.iter().any(|e| matches!(e, Effect::Render(_))));
        none(effects);
    };
    publish(&mut s, detail(" "));
    assert_eq!(state(&s).as_deref(), Some("idle"));
    publish(&mut s, detail("working"));
    assert_eq!(state(&s).as_deref(), Some("working"));
    snapshot.revision += 1;
    snapshot.agents.as_mut().unwrap()[0].state = "waiting".into();
    publish(&mut s, test_shell::portal_snapshot(snapshot));
    assert_eq!(state(&s).as_deref(), Some("waiting"));
    publish(&mut s, detail("done"));
    assert_eq!(state(&s).as_deref(), Some("done"));
}

#[test]
fn a_header_reads_only_the_files_part_and_actions_stay_with_their_native_session() {
    let (mut s, id) = open();
    let event = |session: &str, conversation: u64, files: u64| {
        json!({"type":"agent","id":id,"event":{"kind":"pane.agent_status_changed","pane":"w1","state":"working","session":{"availability":"available","key":session},"revisions":{"conversation":conversation,"screen":1,"files":files}}}).to_string()
    };
    none(s.text(1, event("native", 1, 1)));
    let mut read = one(observe(&mut s, vec![Region::Header]));
    assert_eq!(
        summary(&read),
        (
            "GET".into(),
            "/api/agents/peer/w1/files".into(),
            serde_json::Value::Null
        )
    );
    assert!(shown(&s).history.is_none());
    assert!(shown(&s).composer.is_none());
    assert_eq!(shown(&s).header.unwrap().state.as_deref(), Some("working"));
    none(s.answer(&mut read,reply(200,br#"{"current":{"root":"/checkout","head":{"branch":"main"},"entries":[{"path":{"text":"dog"},"change":{"ordinary":{"index":"M","worktree":"M"}}}],"captured_ms":500}}"#)));
    assert_eq!(shown(&s).header.unwrap().files, Some(1));
    none(s.text(1, event("native", 2, 1)));
    let mut refresh = one(s.text(1, event("native", 2, 2)));
    none(s.answer(&mut refresh, reply(502, b"")));
    assert_eq!(shown(&s).header.unwrap().files, Some(1));
    for (action, route, body) in [
        (Action::Interrupt, "keys", json!({"keys":["ctrl+c"]})),
        (Action::Focus, "focus", json!(null)),
    ] {
        let mut write = one(act(&mut s, Intent::Action(action)));
        none(act(&mut s, Intent::Action(action)));
        assert_eq!(
            summary(&write),
            ("POST".into(), format!("/api/agents/peer/w1/{route}"), body)
        );
        none(s.answer(&mut write, reply(202, b"")));
    }
    let mut close = one(act(&mut s, Intent::Action(Action::Close)));
    assert_eq!(summary(&close).1, "/api/agents/peer/w1/close");
    let _new_files = one(s.text(1, event("replacement", 3, 2)));
    none(s.answer(&mut close, reply(202, b"")));
    assert_eq!(s.core.view().selection, Some(target()));
    assert_eq!(shown(&s).header.unwrap().files, None);
}
#[test]
fn a_pi_session_restarts_from_its_header_and_retries_while_pi_is_away() {
    let pi = |state: &str, restart: serde_json::Value| json!([{"host": "peer", "pane": "w1", "state": state, "agent": "pi", "restart": restart}]);
    let mut s = portal(&json!([]), &pi("working", json!(null)));
    let id = select(&mut s, &target());
    s.text(1, agent_event(id, "w1", "native", None));
    let _files = observe(&mut s, vec![Region::Header]);
    let header = |s: &Shell| shown(s).header.unwrap();
    assert!(header(&s).allowed.contains(&Action::Restart));
    // The agent's host refused, and said why.
    let mut refused = one(act(&mut s, Intent::Action(Action::Restart)));
    assert_eq!(
        summary(&refused),
        (
            "POST".into(),
            "/api/agents/peer/w1/restart".into(),
            json!(null)
        )
    );
    let reason = "w1 runs a session Pi has not saved yet";
    let body = json!({"RestartRefused": {"reason": reason}}).to_string();
    none(s.answer(&mut refused, reply(409, body.as_bytes())));
    let Some(ThreadError::NotSent(view)) = header(&s).feedback else {
        panic!("a refused restart")
    };
    assert_eq!(view.description.as_deref(), Some(reason));
    // Accepted: the header waits for the turn to end, as the host published.
    let mut accepted = one(act(&mut s, Intent::Action(Action::Restart)));
    none(s.answer(&mut accepted, reply(202, b"")));
    let resume = "pi --session /s/a.jsonl";
    let quitting = json!({"phase": "quitting", "attempts": 1, "resume": resume});
    s.text(1, snapshot(2, &pi("working", quitting)));
    let waiting = header(&s);
    assert_eq!(waiting.restart.unwrap().title, "Restarts after this turn");
    assert!(waiting.allowed.contains(&Action::Interrupt));
    assert!(!waiting.allowed.contains(&Action::Restart));
    // Pi did not start again. Its pane has no session, and only a retry applies.
    let failed = json!({"phase": "failed", "attempts": 1, "error": "Pi did not start",
        "output": "Invalid mode", "resume": resume});
    s.text(1, snapshot(3, &pi("stopped", failed)));
    let away = json!({"type": "agent", "id": id, "event": {"kind": "pane.agent_status_changed",
        "pane": "w1", "state": "stopped", "session": {"availability": "unavailable"}}});
    s.text(1, away.to_string());
    let stopped = header(&s);
    assert_eq!(stopped.allowed, vec![Action::Restart]);
    let notice = stopped.restart.unwrap();
    assert_eq!(notice.cause.as_deref(), Some("Pi did not start"));
    assert_eq!(notice.output.as_deref(), Some("Invalid mode"));
    assert_eq!(notice.resume.as_deref(), Some(resume));
    let mut retry = one(act(&mut s, Intent::Action(Action::Restart)));
    assert_eq!(summary(&retry).1, "/api/agents/peer/w1/restart");
    assert_eq!(header(&s).pending, Some(Action::Restart));
    assert!(header(&s).allowed.is_empty());
    none(s.answer(&mut retry, reply(202, b"")));
    assert_eq!(header(&s).pending, None);
}
#[test]
fn sibling_continuations_keep_their_page_and_expire_on_a_splice() {
    let (mut s, id) = open();
    let reply = |id, text: &str| Turn {
        role: dogsled_contract::agents::Role::Assistant,
        ..turn(id, text)
    };
    let a = "A".repeat(7000);
    let b = "B".repeat(3000);
    reset(&mut s, id, "native", vec![reply("a", &a), reply("b", &b)]);
    let containing = page(&s);
    let [HistoryRow::Message(first), HistoryRow::Message(second)] = containing.rows.as_slice()
    else {
        panic!("two messages")
    };
    let old_a = first.continuation.clone().unwrap();
    let old_b = second.continuation.clone().unwrap();
    let mut next = Some(old_a.clone());
    let mut assembled = first.text.clone();
    while let Some(anchor) = next {
        none(act(&mut s, Intent::Page(anchor)));
        assert_eq!(page(&s), containing);
        let HistoryRow::Message(part) = shown(&s).history_detail.unwrap().page.rows.pop().unwrap()
        else {
            panic!("a message")
        };
        assembled.push_str(&part.text);
        next = part.continuation;
    }
    assert_eq!(assembled, a);
    none(act(&mut s, Intent::Page(old_b.clone())));
    assert_eq!(page(&s), containing);
    let HistoryRow::Message(part) = shown(&s).history_detail.unwrap().page.rows.pop().unwrap()
    else {
        panic!("a message")
    };
    assert_eq!(second.text.clone() + &part.text, b);
    splice(&mut s, id, 1, 2, vec![turn("new", "newest")]);
    for anchor in [old_a, old_b] {
        none(act(&mut s, Intent::Page(anchor)));
        assert!(shown(&s).history_detail.is_none());
    }
}

#[test]
fn live_detail_expires_without_extending_a_duplicate_and_long_records_continue() {
    let (mut s, id) = open();
    none(observe(&mut s, vec![Region::History, Region::Now]));
    let body = "🐕".repeat(1800);
    reset(&mut s, id, "native", vec![turn("long", &body)]);
    let mut text = String::new();
    loop {
        let view = shown(&s);
        let window = view
            .history_detail
            .map(|d| d.page)
            .or(view.history)
            .unwrap();
        let HistoryRow::Message(r) = window.rows.into_iter().last().unwrap() else {
            panic!("a message")
        };
        text.push_str(&r.text);
        let Some(next) = r.continuation else { break };
        none(act(&mut s, Intent::Page(next)));
    }
    assert_eq!(text, body);
    let clock = |now_ms| AppEvent::Home(crate::app::home::Event::Clock { now_ms });
    none(s.event(clock(1000)));
    let activity=json!({"type":"activity","id":id,"view":{"version":1,"pane":"w1","epoch":"serve","revision":1,"producer":{"generation":1,"id":"pi"},"session":"native","detail":{"availability":"available","state":{"phase":"thinking","active_tools":[],"reasoning":"Checking"},"received_at_ms":1000,"sequence":1,"valid_for_ms":500}}}).to_string();
    none(s.text(1, activity.clone()));
    assert_eq!(
        shown(&s).live_edge.unwrap().reasoning.as_deref(),
        Some("Checking")
    );
    none(s.event(clock(1200)));
    none(s.text(1, activity));
    none(s.event(clock(1500)));
    assert!(shown(&s).live_edge.is_none());
    assert_eq!(shown(&s).now.unwrap().detail, "Detailed activity expired");
}

#[test]
fn a_slash_asks_pi_once_for_its_commands_and_a_sent_command_settles_on_acceptance() {
    let mut s = portal(
        &json!([]),
        &json!([{"host":"peer","pane":"w1","state":"idle","agent":"pi"}]),
    );
    let id = select(&mut s, &target());
    s.text(1, agent_event(id, "w1", "native", None));
    observe(&mut s, vec![Region::History, Region::Composer]);
    let mut refresh = one(act(&mut s, Intent::EditDraft("/".into())));
    assert_eq!(
        summary(&refresh),
        (
            "POST".into(),
            "/api/agents/peer/w1/settings/refresh".into(),
            serde_json::Value::Null
        )
    );
    assert!(composer(&s).commands.unwrap().loading);
    edit(&mut s, "/re");
    let commands = json!([
        {"name":"review","description":"Review the diff","source":"extension"},
        {"name":"skill:research","source":"skill"},
        {"name":"dogsled","source":"extension"}
    ]);
    let settings = json!({"model":null,"thinking":"high","models":[],"commands":commands});
    none(s.answer(&mut refresh, reply(200, settings.to_string().as_bytes())));
    let menu = composer(&s).commands.unwrap();
    assert!(!menu.loading);
    assert_eq!(menu.query, "re");
    assert_eq!(
        menu.choices
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["review", "skill:research"]
    );
    assert_eq!(menu.choices[1].kind, CommandKind::Skill);
    edit(&mut s, "/review now");
    assert!(composer(&s).commands.is_none());
    let mut sent = one(send(&mut s));
    none(s.answer(&mut sent, reply(202, b"")));
    assert!(
        composer(&s).outbox.is_empty(),
        "Pi never records the typed command"
    );
    let _reopened = one(act(&mut s, Intent::EditDraft("/d".into())));
    assert_eq!(composer(&s).commands.unwrap().choices[0].name, "dogsled");
}
