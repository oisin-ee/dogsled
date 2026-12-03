//! The inbox on a real core, with real portal, inbox and agent frames and real HTTP replies.

use crux_core::Request;
use crux_http::protocol::{HttpRequest, HttpResult};
use dogsled_contract::{
    agents::{AgentEvent, Role, Source, Turn},
    live::{ConversationCursor, ConversationUpdate, ServerFrame},
};
use serde_json::{Value, json};

use super::{
    Demand, Event, FieldInput, FormView, InboxView, PendingRef, QuestionKey, QuestionStatus,
};
use crate::{
    app::{AgentKey, Effect, Entrance, Event as AppEvent},
    region::Submission,
    test_shell::{self, ORIGIN, Shell, TOKEN, http_requests, reply, writes},
};

fn key(host: &str, pane: &str) -> AgentKey {
    AgentKey {
        host: host.into(),
        pane: pane.into(),
    }
}

fn question(host: &str, id: &str) -> QuestionKey {
    QuestionKey {
        host: host.into(),
        id: id.into(),
    }
}

fn hosts() -> Value {
    json!([
        {"host_id": "local", "label": "local", "service": "up", "reachable": true, "cores": 8,
         "eligible": true},
        {"host_id": "peer-id", "label": "peer", "service": "up", "reachable": true, "cores": 8,
         "eligible": true}
    ])
}

fn agent(host: &str, pane: &str, extra: &Value) -> Value {
    let mut agent = json!({"host": host, "pane": pane, "state": "idle"});
    if let (Some(agent), Some(extra)) = (agent.as_object_mut(), extra.as_object()) {
        agent.extend(extra.clone());
    }
    agent
}

/// `w1` on both hosts.
fn agents() -> Value {
    json!([
        agent("local", "w1", &json!({})),
        agent("peer", "w1", &json!({}))
    ])
}

fn snapshot(revision: u64, agents: &Value) -> String {
    let mut snapshot = test_shell::snapshot("serve", revision);
    snapshot.board = Some(
        serde_json::from_value(json!({"hosts": hosts(), "repos": [], "generated_ms": 1}))
            .expect("a board"),
    );
    snapshot.agents = Some(serde_json::from_value(agents.clone()).expect("agents"));
    test_shell::portal_snapshot(snapshot)
}

fn item(host: &str, pane: &str, kind: &str, id: &str, revision: u64) -> Value {
    json!({"host": host, "pane": pane, "kind": kind, "id": id, "revision": revision,
           "title": id, "agent_title": null, "repository": null, "age_ms": 0})
}

fn inbox(items: &Value) -> String {
    let count = items.as_array().map_or(0, Vec::len);
    test_shell::text(&ServerFrame::Inbox {
        result: Ok(
            serde_json::from_value(json!({"count": count, "items": items, "gaps": []}))
                .expect("an inbox"),
        ),
    })
}

fn pending(host: &str, id: &str, pane: &str, questions: &Value) -> Value {
    json!({"host": host, "id": id, "pane": pane, "session": "producer", "cwd": "/work",
           "created_ms": 1_000, "questions": {"title": format!("Form {id}"), "questions": questions}})
}

fn list(pending: &[Value]) -> HttpResult {
    let body = json!({"pending": pending, "gaps": []}).to_string();
    reply(200, body.as_bytes())
}

/// One text field.
fn text_field() -> Value {
    json!([{"id": "t", "type": "text", "question": "Why?"}])
}

/// An admitted portal on socket 1, with `items` in the inbox and `agents` published.
fn portal(items: &Value, agents: &Value) -> Shell {
    let mut shell = Shell::new();
    shell.admit(Some(TOKEN));
    shell.opened(1);
    shell.text(1, snapshot(1, agents));
    shell.text(1, inbox(items));
    shell
}

fn view(shell: &Shell) -> InboxView {
    shell.core.view().inbox.expect("the inbox at the portal")
}

fn form(shell: &Shell) -> FormView {
    view(shell)
        .question
        .and_then(|detail| detail.form)
        .expect("a form")
}

fn inbox_event(shell: &mut Shell, event: Event) -> Vec<Effect> {
    shell.event(AppEvent::Inbox(event))
}

fn observe(shell: &mut Shell, demand: Demand) -> Vec<Effect> {
    inbox_event(shell, Event::Observe { demand })
}

fn requests(effects: Vec<Effect>) -> Vec<Request<HttpRequest>> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Http(request) => Some(request),
            _ => None,
        })
        .collect()
}

#[track_caller]
fn one(effects: Vec<Effect>) -> Request<HttpRequest> {
    let mut all = requests(effects);
    assert_eq!(all.len(), 1, "exactly one HTTP request");
    all.remove(0)
}

/// Method, path and JSON body of a request.
fn summary(request: &Request<HttpRequest>) -> (String, String, Value) {
    let operation = &request.operation;
    let path = operation
        .url
        .strip_prefix(ORIGIN)
        .expect("the API origin")
        .to_owned();
    let body = if operation.body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&operation.body).expect("a JSON body")
    };
    (operation.method.clone(), path, body)
}

/// Select `target`; returns the selection ID that its `Open` frame carries.
fn select(shell: &mut Shell, target: &AgentKey) -> u64 {
    let effects = shell.event(AppEvent::Select(Some(target.clone())));
    let written = writes(&effects);
    assert_eq!(written.len(), 1, "one selection frame");
    written[0].1[0]["id"].as_u64().expect("a selection ID")
}

fn agent_event(id: u64, pane: &str, session: &str, blocked: Option<Value>) -> String {
    let event: AgentEvent = serde_json::from_value(json!({
        "session": {"availability": "available", "key": session},
        "kind": "pane.agent_status_changed", "pane": pane,
        "state": if blocked.is_some() { "blocked" } else { "idle" }, "blocked": blocked,
    }))
    .expect("an agent event");
    test_shell::text(&ServerFrame::Agent {
        id,
        event: Box::new(event),
    })
}

/// Show question `id` of `target`, answer its list read with `questions`, and select its
/// agent with an event, so that it may be answered.
fn open(shell: &mut Shell, target: &AgentKey, id: &str, questions: &Value) -> u64 {
    let effects = observe(
        shell,
        Demand::Question {
            host: target.host.clone(),
            id: id.into(),
            pane: Some(target.pane.clone()),
        },
    );
    let mut read = one(effects);
    assert_eq!(
        summary(&read),
        (
            "GET".into(),
            format!("/api/hosts/{}/questions", target.host),
            Value::Null
        )
    );
    shell.answer(
        &mut read,
        list(&[pending(&target.host, id, &target.pane, questions)]),
    );
    let selection = select(shell, target);
    let effects = shell.text(1, agent_event(selection, &target.pane, "detail-1", None));
    assert_eq!(
        http_requests(&effects),
        0,
        "a learned session reads nothing"
    );
    assert!(form(shell).writable, "the confirmed form may answer");
    selection
}

fn choose(shell: &mut Shell, field: &str, label: &str) {
    inbox_event(
        shell,
        Event::Choose {
            question: question("peer", "q1"),
            field: field.into(),
            label: label.into(),
        },
    );
}

fn note(shell: &mut Shell, field: &str, label: &str, note: &str) {
    inbox_event(
        shell,
        Event::EditNote {
            question: question("peer", "q1"),
            field: field.into(),
            label: label.into(),
            note: note.into(),
        },
    );
}

fn submit(shell: &mut Shell, host: &str, id: &str) -> Vec<Effect> {
    let generation = view(shell).generation;
    inbox_event(
        shell,
        Event::Submit {
            question: question(host, id),
            generation,
        },
    )
}

fn reject(shell: &mut Shell, host: &str, id: &str) -> Vec<Effect> {
    let generation = view(shell).generation;
    inbox_event(
        shell,
        Event::Reject {
            question: question(host, id),
            generation,
        },
    )
}

fn peer_question() -> Shell {
    portal(&json!([item("peer", "w1", "question", "q1", 0)]), &agents())
}

#[test]
fn a_form_serializes_every_answer_field_in_order_with_notes_and_other() {
    let mut shell = peer_question();
    let fields = json!([
        {"id": "s", "type": "single", "question": "Pick", "options": ["A", "B"],
         "recommended": "A"},
        {"id": "m", "type": "multi", "question": "Many",
         "options": ["X", {"label": "Y", "content": "y"}, "Z"], "recommended": ["X", "Y"]},
        {"id": "i", "type": "info", "question": "Read this"},
        {"id": "t", "type": "text", "question": "Why?"},
        {"id": "img", "type": "image", "question": "Upload"},
        {"id": "o", "type": "single", "question": "Else?", "options": ["P"],
         "recommended": "P", "conviction": "slight"}
    ]);
    open(&mut shell, &key("peer", "w1"), "q1", &fields);
    let shown = form(&shell);
    assert_eq!(shown.title, "Form q1");
    assert_eq!(
        shown
            .fields
            .iter()
            .map(|field| field.number)
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6],
        "every field is numbered"
    );
    assert_eq!((shown.answered, shown.total), (2, 4), "s and m are seeded");
    let FieldInput::Single(options) = &shown.fields[5].input else {
        panic!("a single field");
    };
    assert!(
        options[0].recommended && !options[0].selected,
        "slight seeds nothing"
    );
    assert_eq!(
        options
            .iter()
            .filter(|option| option.label == "Other")
            .count(),
        1
    );

    choose(&mut shell, "s", "B");
    note(&mut shell, "s", "B", "because");
    choose(&mut shell, "m", "X");
    note(&mut shell, "m", "Y", "y-note");
    choose(&mut shell, "m", "Z");
    note(&mut shell, "m", "Z", "dropped");
    note(&mut shell, "m", "Z", "");
    inbox_event(
        &mut shell,
        Event::EditText {
            question: question("peer", "q1"),
            field: "t".into(),
            text: "reason".into(),
        },
    );
    choose(&mut shell, "o", "Other");
    let effects = submit(&mut shell, "peer", "q1");
    assert_eq!(http_requests(&effects), 0, "Other needs its answer first");
    let FieldInput::Single(options) = &form(&shell).fields[5].input else {
        panic!("a single field");
    };
    let other = options[1].note.as_ref().expect("Other's note");
    assert!(other.required && other.missing, "{other:?}");

    note(&mut shell, "o", "Other", "custom");
    let request = one(submit(&mut shell, "peer", "q1"));
    let (method, path, body) = summary(&request);
    assert_eq!(
        (method.as_str(), path.as_str()),
        ("POST", "/api/hosts/peer/questions/q1/answer")
    );
    assert_eq!(
        body,
        json!({"responses": [
            {"id": "s", "value": {"option": "B", "note": "because"}},
            {"id": "m", "value": [{"option": "Y", "note": "y-note"}, "Z"]},
            {"id": "t", "value": "reason"},
            {"id": "o", "value": {"option": "Other", "note": "custom"}}
        ]})
    );
    assert_eq!(
        test_shell::header(&request, "Authorization").as_deref(),
        Some("Bearer owner-session-token")
    );
}

#[test]
fn a_rejection_is_separate_sends_only_its_empty_reason_and_closes_the_form() {
    let mut shell = peer_question();
    let fields = json!([{"id": "o", "type": "single", "question": "Else?", "options": ["P"]}]);
    open(&mut shell, &key("peer", "w1"), "q1", &fields);
    choose(&mut shell, "o", "Other");
    let mut request = one(reject(&mut shell, "peer", "q1"));
    assert_eq!(
        summary(&request),
        (
            "POST".into(),
            "/api/hosts/peer/questions/q1/reject".into(),
            json!({"reason": ""})
        ),
        "no answers, and no Other check"
    );
    assert!(form(&shell).rejecting);
    shell.answer(&mut request, reply(200, br#"{"id":"q1","rejected":true}"#));
    let shown = view(&shell);
    assert!(
        shown.question.is_none(),
        "the settled question leaves: {shown:?}"
    );
}

#[test]
fn the_same_pane_on_two_hosts_reads_and_answers_only_its_own_host() {
    let mut shell = portal(
        &json!([
            item("local", "w1", "question", "qlocal", 0),
            item("peer", "w1", "question", "qpeer", 0)
        ]),
        &agents(),
    );
    let mut read = one(observe(&mut shell, Demand::Lead(key("peer", "w1"))));
    assert_eq!(summary(&read).1, "/api/hosts/peer/questions");
    // The reply names another host: the host read wins.
    shell.answer(
        &mut read,
        list(&[pending("local", "qpeer", "w1", &text_field())]),
    );
    let selection = select(&mut shell, &key("peer", "w1"));
    shell.text(1, agent_event(selection, "w1", "detail-1", None));
    let shown = form(&shell);
    assert_eq!(shown.question, question("peer", "qpeer"));
    let request = one(submit(&mut shell, "peer", "qpeer"));
    assert_eq!(
        summary(&request).1,
        "/api/hosts/peer/questions/qpeer/answer"
    );
    // Showing the conversation instead of it leaves the detail empty.
    let effects = observe(
        &mut shell,
        Demand::Conversation {
            target: key("peer", "w1"),
            instead_of: PendingRef::Question("qpeer".into()),
        },
    );
    assert_eq!(http_requests(&effects), 0, "the same list stays");
    assert!(view(&shell).question.is_none());
}

#[test]
fn a_changed_request_session_or_read_window_drops_the_late_reply() {
    let mut shell = peer_question();
    let target = key("peer", "w1");
    let demand = Demand::Question {
        host: "peer".into(),
        id: "q1".into(),
        pane: Some("w1".into()),
    };
    let mut first = one(observe(&mut shell, demand));
    // A new revision of the item: a new request replaces the first.
    let mut second = one(shell.text(1, inbox(&json!([item("peer", "w1", "question", "q1", 1)]))));
    shell.answer(
        &mut first,
        list(&[pending("peer", "q1", "w1", &text_field())]),
    );
    let status = view(&shell).question.map(|detail| detail.status);
    assert_eq!(
        status,
        Some(QuestionStatus::Loading),
        "the older request is dropped"
    );
    shell.answer(
        &mut second,
        list(&[pending("peer", "q1", "w1", &text_field())]),
    );
    assert_eq!(form(&shell).title, "Form q1");

    // Another detail session of the same agent: a new read; the old one's reply is dropped.
    let selection = select(&mut shell, &target);
    shell.text(1, agent_event(selection, "w1", "detail-1", None));
    let mut third = one(shell.text(1, inbox(&json!([item("peer", "w1", "question", "q1", 2)]))));
    let mut fourth = one(shell.text(1, agent_event(selection, "w1", "detail-2", None)));
    let mut late = pending("peer", "q1", "w1", &text_field());
    late["questions"]["title"] = json!("Late");
    shell.answer(&mut third, list(&[late]));
    assert_eq!(
        form(&shell).title,
        "Form q1",
        "the old session's reply is dropped"
    );
    assert!(
        !form(&shell).writable,
        "unconfirmed while the new read is out"
    );
    shell.answer(
        &mut fourth,
        list(&[pending("peer", "q1", "w1", &text_field())]),
    );
    assert!(form(&shell).writable);

    // A loss ends the read window: the form stays readable but cannot write. The next
    // connection reads again in a new window.
    let effects = shell.lost(1, None);
    shell.acknowledge(effects);
    let stale = form(&shell);
    assert!(!stale.writable);
    assert_eq!(
        stale.stale.as_deref(),
        Some("Last known question. Answers are disabled until it is confirmed.")
    );
    shell.opened(2);
    let effects = shell.text(2, snapshot(2, &agents()));
    assert_eq!(
        http_requests(&effects),
        0,
        "the inbox lane is not current yet"
    );
    // The first publication sends the selection again, under a fresh ID.
    let written = writes(&effects);
    let selection = written[0].1[0]["id"].as_u64().expect("a selection ID");
    let mut fifth = one(shell.text(2, inbox(&json!([item("peer", "w1", "question", "q1", 2)]))));
    shell.text(2, agent_event(selection, "w1", "detail-2", None));
    shell.answer(
        &mut fifth,
        list(&[pending("peer", "q1", "w1", &text_field())]),
    );
    assert!(form(&shell).writable, "reconfirmed in the new window");
}

#[test]
fn a_stale_submit_or_reject_sends_nothing_and_the_form_stays_readable() {
    let mut shell = peer_question();
    open(&mut shell, &key("peer", "w1"), "q1", &text_field());
    let old = view(&shell).generation;
    let effects = shell.lost(1, None);
    shell.acknowledge(effects);
    assert_ne!(
        view(&shell).generation,
        old,
        "the loss moves the generation"
    );
    for generation in [old, view(&shell).generation] {
        let effects = inbox_event(
            &mut shell,
            Event::Submit {
                question: question("peer", "q1"),
                generation,
            },
        );
        assert_eq!(http_requests(&effects), 0, "a stale submit sends nothing");
        let effects = inbox_event(
            &mut shell,
            Event::Reject {
                question: question("peer", "q1"),
                generation,
            },
        );
        assert_eq!(http_requests(&effects), 0, "a stale reject sends nothing");
    }
    let shown = form(&shell);
    assert_eq!(shown.write, Submission::Idle);
    assert_eq!(shown.fields.len(), 1, "the last known form stays readable");
}

#[test]
fn one_inline_key_goes_to_its_items_host_and_pane_without_navigation() {
    let blocked = json!({"blocked": {"question": "Continue?",
        "options": [{"key": "y", "label": "Yes"}, {"key": "n", "label": "No"}]}});
    let agents = json!([
        agent("local", "w1", &json!({})),
        agent("peer", "w1", &blocked)
    ]);
    let mut shell = portal(&json!([item("peer", "w1", "prompt", "w1", 0)]), &agents);
    // Another thread is open.
    select(&mut shell, &key("local", "w1"));
    let send = |shell: &mut Shell, pressed: &str| {
        let generation = view(shell).generation;
        inbox_event(
            shell,
            Event::SendKey {
                target: key("peer", "w1"),
                key: pressed.into(),
                generation,
            },
        )
    };
    let effects = send(&mut shell, "enter");
    assert_eq!(
        http_requests(&effects),
        0,
        "only a published option is inline"
    );
    let effects = send(&mut shell, "y");
    assert!(writes(&effects).is_empty(), "no selection frame");
    let mut request = one(effects);
    assert_eq!(
        summary(&request),
        (
            "POST".into(),
            "/api/agents/peer/w1/keys".into(),
            json!({"keys": ["y"]})
        )
    );
    assert_eq!(shell.core.view().selection, Some(key("local", "w1")));
    let effects = send(&mut shell, "y");
    assert_eq!(
        http_requests(&effects),
        0,
        "a repeated tap waits for the first"
    );
    assert_eq!(view(&shell).keys[0].state, Submission::Pending);
    shell.answer(&mut request, reply(202, b""));
    assert!(view(&shell).keys.is_empty(), "accepted: no feedback");
}

#[test]
fn a_blocked_ending_opens_work_and_types_nothing() {
    let ended = json!({"ending": "blocked", "said": "Need a token"});
    let agents = json!([agent("peer", "w1", &ended)]);
    let mut shell = portal(&json!([item("peer", "w1", "blocked", "w1", 0)]), &agents);
    observe(&mut shell, Demand::Lead(key("peer", "w1")));
    let selection = select(&mut shell, &key("peer", "w1"));
    shell.text(1, agent_event(selection, "w1", "detail-1", None));
    let shown = view(&shell);
    assert!(
        shown.prompt.is_none() && shown.question.is_none(),
        "{shown:?}"
    );
    let generation = shown.generation;
    let effects = inbox_event(
        &mut shell,
        Event::SendKey {
            target: key("peer", "w1"),
            key: "enter".into(),
            generation,
        },
    );
    assert_eq!(http_requests(&effects), 0);
}

#[test]
fn a_closed_question_leaves_and_an_uncertain_delivery_keeps_the_draft() {
    for status in [409, 410] {
        let mut shell = peer_question();
        open(&mut shell, &key("peer", "w1"), "q1", &text_field());
        let mut request = one(submit(&mut shell, "peer", "q1"));
        shell.answer(&mut request, reply(status, br#"{"error":"closed"}"#));
        assert!(view(&shell).question.is_none(), "{status} closes the form");
    }
    for (status, body) in [
        (503, &br#"{"error":"down"}"#[..]),
        (200, &br#"{"id":"other","answered":true}"#[..]),
    ] {
        let mut shell = peer_question();
        open(&mut shell, &key("peer", "w1"), "q1", &text_field());
        inbox_event(
            &mut shell,
            Event::EditText {
                question: question("peer", "q1"),
                field: "t".into(),
                text: "kept".into(),
            },
        );
        let mut request = one(submit(&mut shell, "peer", "q1"));
        let effects = shell.answer(&mut request, reply(status, body));
        assert_eq!(http_requests(&effects), 0, "{status}: never replayed");
        let shown = form(&shell);
        let Submission::Failed(error) = &shown.write else {
            panic!("{status}: a failed write: {shown:?}");
        };
        let text = serde_json::to_string(error).expect("an error");
        assert!(text.contains("not confirmed"), "{text}");
        assert!(!text.contains("down"), "no raw body text");
        assert_eq!(shown.fields[0].input, FieldInput::Text("kept".into()));
    }
}

#[test]
fn repeated_taps_and_late_replies_write_once_keep_other_drafts_and_stay_settled() {
    let mut shell = portal(
        &json!([
            item("local", "w1", "question", "q2", 0),
            item("peer", "w1", "question", "q1", 0)
        ]),
        &agents(),
    );
    open(&mut shell, &key("local", "w1"), "q2", &text_field());
    inbox_event(
        &mut shell,
        Event::EditText {
            question: question("local", "q2"),
            field: "t".into(),
            text: "draft two".into(),
        },
    );
    open(&mut shell, &key("peer", "w1"), "q1", &text_field());
    let mut request = one(submit(&mut shell, "peer", "q1"));
    assert_eq!(
        http_requests(&submit(&mut shell, "peer", "q1")),
        0,
        "one write"
    );
    assert_eq!(
        http_requests(&reject(&mut shell, "peer", "q1")),
        0,
        "one latch"
    );
    // An edit addressed to another form changes nothing here.
    inbox_event(
        &mut shell,
        Event::EditText {
            question: question("local", "q2"),
            field: "t".into(),
            text: "lost".into(),
        },
    );
    // A list read goes out while the answer is in flight.
    let items = json!([
        item("local", "w1", "question", "q2", 0),
        item("peer", "w1", "question", "q1", 1)
    ]);
    let mut late = one(shell.text(1, inbox(&items)));
    shell.answer(&mut request, reply(200, br#"{"id":"q1","answered":true}"#));
    assert!(view(&shell).question.is_none(), "the settled form leaves");
    // Its late reply still lists the question: it does not reopen it.
    shell.answer(
        &mut late,
        list(&[pending("peer", "q1", "w1", &text_field())]),
    );
    assert!(
        view(&shell).question.is_none(),
        "a settled form never reopens"
    );
    assert_eq!(http_requests(&submit(&mut shell, "peer", "q1")), 0);

    let mut read = one(observe(
        &mut shell,
        Demand::Question {
            host: "local".into(),
            id: "q2".into(),
            pane: Some("w1".into()),
        },
    ));
    shell.answer(
        &mut read,
        list(&[pending("local", "q2", "w1", &text_field())]),
    );
    assert_eq!(
        form(&shell).fields[0].input,
        FieldInput::Text("draft two".into()),
        "the other draft is kept"
    );
}

#[test]
fn a_superseded_credentials_refusal_settles_and_a_current_one_ends_the_identity() {
    let mut shell = peer_question();
    open(&mut shell, &key("peer", "w1"), "q1", &text_field());
    let mut request = one(submit(&mut shell, "peer", "q1"));
    let effects = shell.refresh("second");
    assert_eq!(http_requests(&effects), 0, "a rotation resends nothing");
    shell.acknowledge(effects);
    let effects = shell.answer(&mut request, reply(401, b""));
    assert_eq!(http_requests(&effects), 0, "no replay");
    let root = shell.core.view();
    assert_eq!(root.entrance, Entrance::Portal, "the renewed session stays");
    assert!(root.session.is_some());
    assert!(matches!(form(&shell).write, Submission::Failed(_)));

    let mut request = one(submit(&mut shell, "peer", "q1"));
    assert_eq!(
        test_shell::header(&request, "Authorization").as_deref(),
        Some("Bearer second")
    );
    shell.answer(&mut request, reply(401, b""));
    let root = shell.core.view();
    assert_eq!(
        root.entrance,
        Entrance::SignIn,
        "the current credential's 401 ends it"
    );
    assert!(root.inbox.is_none());
}

#[test]
fn a_blocked_prompt_reads_its_screen_and_sends_a_reply_once() {
    let blocked = json!({"question": "Allow?", "options": [{"key": "1", "label": "Yes"}]});
    let agents = json!([agent(
        "peer",
        "w1",
        &json!({"state": "blocked", "blocked": blocked})
    )]);
    let mut shell = portal(&json!([item("peer", "w1", "prompt", "w1", 0)]), &agents);
    observe(&mut shell, Demand::Lead(key("peer", "w1")));
    let selection = select(&mut shell, &key("peer", "w1"));
    let mut read = one(shell.text(1, agent_event(selection, "w1", "detail-1", Some(blocked))));
    assert_eq!(
        summary(&read),
        (
            "GET".into(),
            "/api/agents/peer/w1/screen".into(),
            Value::Null
        )
    );
    let screen =
        json!({"pane": "w1", "session": "detail-1", "text": "Allow? [1] Yes", "revision": 4});
    shell.answer(&mut read, reply(200, screen.to_string().as_bytes()));
    let prompt = view(&shell).prompt.expect("the prompt");
    assert_eq!(prompt.title, "Allow?");
    assert_eq!(prompt.screen.as_deref(), Some("Allow? [1] Yes"));
    let keys: Vec<&str> = prompt.keys.iter().map(|key| key.text.as_str()).collect();
    assert_eq!(keys, ["1 · Yes", "Esc", "Enter", "↑", "↓"]);

    inbox_event(
        &mut shell,
        Event::EditReply {
            target: key("peer", "w1"),
            text: "go".into(),
        },
    );
    let send = |shell: &mut Shell| {
        let generation = view(shell).generation;
        inbox_event(
            shell,
            Event::SendReply {
                target: key("peer", "w1"),
                generation,
            },
        )
    };
    let mut request = one(send(&mut shell));
    assert_eq!(
        summary(&request),
        (
            "POST".into(),
            "/api/agents/peer/w1/prompt".into(),
            json!({"text": "go", "reply": true})
        )
    );
    assert_eq!(
        http_requests(&send(&mut shell)),
        0,
        "the draft went with it"
    );
    shell.answer(&mut request, reply(502, br#"{"error":"herdr"}"#));
    let prompt = view(&shell).prompt.expect("the prompt");
    assert_eq!(prompt.reply, "go", "a failure restores the draft");
    assert!(matches!(prompt.reply_write, Submission::Failed(_)));
}

fn turn(id: usize) -> Turn {
    Turn {
        id: format!("t{id}"),
        role: Role::Assistant,
        text: "x".repeat(2_000),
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

#[test]
fn the_root_view_stays_small_and_an_inactive_inbox_does_not_grow() {
    let mut shell = peer_question();
    let size = |shell: &Shell| {
        let root = shell.core.view();
        let inbox = bincode::serialize(&root.inbox)
            .expect("an inbox view")
            .len();
        (bincode::serialize(&root).expect("a view").len(), inbox)
    };
    let (none, idle) = size(&shell);
    let fields = json!([
        {"id": "s", "type": "single", "question": "Pick", "options": ["A", "B"]},
        {"id": "m", "type": "multi", "question": "Many", "options": ["X", "Y"]},
        {"id": "t", "type": "text", "question": "Why?"}
    ]);
    let selection = open(&mut shell, &key("peer", "w1"), "q1", &fields);
    let (open, _) = size(&shell);
    let shown = serde_json::to_string(&shell.core.view()).expect("a view");
    assert!(!shown.contains(TOKEN), "no bearer in the root view");
    assert!(
        !shown.contains("producer"),
        "no PendingList in the root view"
    );
    observe(
        &mut shell,
        Demand::Conversation {
            target: key("peer", "w1"),
            instead_of: PendingRef::Question("q1".into()),
        },
    );
    let turns: Vec<Turn> = (0..700).map(turn).collect();
    let history: usize = turns.iter().map(|turn| turn.text.len()).sum();
    assert!(history >= 1_400_000);
    let update = ConversationUpdate::Reset {
        cursor: ConversationCursor {
            token: "serve".into(),
            revision: 1,
        },
        session: "detail-1".into(),
        turns,
        truncated: false,
    };
    shell.text(1, test_shell::conversation(selection, update));
    let root = shell.core.view();
    assert_eq!(
        root.conversation
            .and_then(|view| view.history)
            .map(|h| h.turns),
        Some(700)
    );
    let (after, inactive) = size(&shell);
    println!(
        "root view: {none} bytes with no detail, {open} with a 3-field form, {after} after a {history}-byte conversation"
    );
    assert!(open < 4_096, "an open form: {open} bytes");
    assert!(after < 1_024, "after the conversation: {after} bytes");
    assert_eq!(inactive, idle, "the inactive inbox view does not grow");
}
