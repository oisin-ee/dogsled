//! The inbox on a real core, with real portal, inbox and agent frames and real HTTP replies.

use crate::app::PortalHttp;
use crux_core::Request;
use crux_http::protocol::HttpResult;
use dogsled_contract::{
    agents::{AgentEvent, Role, Source, Turn},
    live::{ConversationCursor, ConversationUpdate, ServerFrame},
};
use serde_json::{Value, json};

use super::{
    Demand, DismissKey, DismissKind, Event, FieldInput, FormView, InboxView, ItemKey, PendingRef,
    QuestionKey, QuestionStatus,
};
use crate::{
    app::{AgentKey, Effect, Entrance, Event as AppEvent, home},
    region::Submission,
    test_shell::{self, ORIGIN, Shell, TOKEN, http_requests, reply, writes},
};

pub(in crate::app) fn key(host: &str, pane: &str) -> AgentKey {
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
pub(in crate::app) fn agents() -> Value {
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

pub(in crate::app) fn item(host: &str, pane: &str, kind: &str, id: &str, revision: u64) -> Value {
    json!({"host": host, "pane": pane, "kind": kind, "id": id, "revision": revision,
           "title": id, "agent_title": null, "repository": null, "age_ms": 0})
}

pub(in crate::app) fn inbox(items: &Value) -> String {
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
pub(in crate::app) fn portal(items: &Value, agents: &Value) -> Shell {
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

pub(in crate::app) fn observe(shell: &mut Shell, demand: Demand) -> Vec<Effect> {
    inbox_event(shell, Event::Observe { demand })
}

pub(in crate::app) fn requests(effects: Vec<Effect>) -> Vec<Request<PortalHttp>> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Http(request) => Some(request),
            _ => None,
        })
        .collect()
}

#[track_caller]
pub(in crate::app) fn one(effects: Vec<Effect>) -> Request<PortalHttp> {
    let mut all = requests(effects);
    assert_eq!(all.len(), 1, "exactly one HTTP request");
    all.remove(0)
}

/// A lead reads its reviews alongside the question list or terminal screen. Check that
/// additional GET and resolve it with the host's confirmed empty list.
fn confirm_no_reviews(shell: &mut Shell, mut effects: Vec<Effect>) -> Vec<Effect> {
    let at = effects
        .iter()
        .position(|e| matches!(e, Effect::Http(r) if r.operation.url.ends_with("/reviews")))
        .expect("host review list");
    let Effect::Http(mut list) = effects.remove(at) else {
        unreachable!()
    };
    assert_eq!(
        summary(&list),
        ("GET".into(), "/api/hosts/peer/reviews".into(), Value::Null)
    );
    effects.extend(shell.answer(&mut list, reply(200, br#"{"reviews":[],"gaps":[]}"#)));
    effects
}

/// Method, path and JSON body of a request.
pub(in crate::app) fn summary(request: &Request<PortalHttp>) -> (String, String, Value) {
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
pub(in crate::app) fn select(shell: &mut Shell, target: &AgentKey) -> u64 {
    let effects = shell.event(AppEvent::Select(Some(target.clone())));
    let written = writes(&effects);
    assert_eq!(written.len(), 1, "one selection frame");
    written[0].1[0]["id"].as_u64().expect("a selection ID")
}

/// An event of selection `id`: an available `session`, or an unavailable one for `None`. A
/// `pending` screen is not read yet.
fn detail_event(
    id: u64,
    pane: &str,
    session: Option<&str>,
    blocked: Option<Value>,
    pending: bool,
) -> String {
    let session = session.map_or_else(
        || json!({"availability": "unavailable"}),
        |key| json!({"availability": "available", "key": key}),
    );
    let event: AgentEvent = serde_json::from_value(json!({
        "session": session,
        "kind": "pane.agent_status_changed", "pane": pane,
        "state": if blocked.is_some() { "blocked" } else { "idle" }, "blocked": blocked,
        "pending": pending.then(|| json!({"conversation": false, "screen": true, "files": false})),
    }))
    .expect("an agent event");
    test_shell::text(&ServerFrame::Agent {
        id,
        event: Box::new(event),
    })
}

pub(in crate::app) fn agent_event(
    id: u64,
    pane: &str,
    session: &str,
    blocked: Option<Value>,
) -> String {
    detail_event(id, pane, Some(session), blocked, false)
}

/// Select `target` with an event of session `detail-1`, then show its question `id` and
/// answer the list read of that session with `questions`, so that it may be answered.
fn open(shell: &mut Shell, target: &AgentKey, id: &str, questions: &Value) -> u64 {
    let selection = select(shell, target);
    shell.text(1, agent_event(selection, &target.pane, "detail-1", None));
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
fn dismiss_question_closes_an_already_resolved_form_without_sending_answers() {
    let mut shell = peer_question();
    open(&mut shell, &key("peer", "w1"), "q1", &text_field());
    let dismiss = form(&shell).dismiss.expect("question Dismiss");
    assert!(dismiss.allowed);
    let intent = Event::Dismiss { item: dismiss.key };
    let mut request = one(inbox_event(&mut shell, intent.clone()));
    assert_eq!(
        summary(&request),
        (
            "POST".into(),
            "/api/hosts/peer/questions/q1/dismiss".into(),
            Value::Null
        )
    );
    assert_eq!(form(&shell).dismiss.unwrap().state, Submission::Pending);
    assert_eq!(http_requests(&inbox_event(&mut shell, intent.clone())), 0);
    assert_eq!(http_requests(&submit(&mut shell, "peer", "q1")), 0);
    shell.answer(&mut request, reply(409, br#"{"error":"already resolved"}"#));
    assert!(view(&shell).question.is_none());
    assert_eq!(http_requests(&inbox_event(&mut shell, intent)), 0);
}

#[test]
fn dismiss_derived_items_guards_the_occurrence_and_never_targets_prompts() {
    let blocked = |occurrence: &str| {
        let mut value = item("peer", "w1", "blocked", "turn", 0);
        value["occurrence"] = occurrence.into();
        value
    };
    let mut idle = item("peer", "w1", "unseen_worker", "worker", 0);
    idle["occurrence"] = "message".into();
    let prompt = item("peer", "w1", "prompt", "terminal", 0);
    let first = json!([blocked("first"), idle, prompt]);
    let mut shell = portal(&first, &agents());
    let dismiss = |kind, id: &str, occurrence: &str| Event::Dismiss {
        item: DismissKey {
            item: ItemKey {
                host: "peer".into(),
                pane: "w1".into(),
                id: id.into(),
                revision: 0,
            },
            kind,
            occurrence: Some(occurrence.into()),
        },
    };
    assert_eq!(
        http_requests(&inbox_event(
            &mut shell,
            dismiss(DismissKind::Blocked, "terminal", "first")
        )),
        0
    );
    let intent = dismiss(DismissKind::Blocked, "turn", "first");
    let mut request = one(inbox_event(&mut shell, intent.clone()));
    assert_eq!(
        summary(&request),
        (
            "POST".into(),
            "/api/inbox/dismissals".into(),
            json!({"host":"peer","kind":"blocked","id":"turn","occurrence":"first"})
        )
    );
    shell.answer(&mut request, reply(204, b""));
    assert_eq!(shell.core.view().home.unwrap().bar.need_count, Some(2));
    assert_eq!(http_requests(&inbox_event(&mut shell, intent.clone())), 0);
    shell.text(1, inbox(&json!([blocked("second"), first[1], first[2]])));
    assert_eq!(shell.core.view().home.unwrap().bar.need_count, Some(3));
    assert_eq!(http_requests(&inbox_event(&mut shell, intent)), 0);
    let request = one(inbox_event(
        &mut shell,
        dismiss(DismissKind::Idle, "worker", "message"),
    ));
    assert_eq!(
        summary(&request).2,
        json!({"host":"peer","kind":"unseen_worker","id":"worker","occurrence":"message"})
    );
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
    let effects = observe(&mut shell, Demand::Lead(key("peer", "w1")));
    let mut read = one(confirm_no_reviews(&mut shell, effects));
    assert_eq!(summary(&read).1, "/api/hosts/peer/questions");
    // The reply names another host: the host read wins.
    shell.answer(
        &mut read,
        list(&[pending("local", "qpeer", "w1", &text_field())]),
    );
    let selection = select(&mut shell, &key("peer", "w1"));
    // The detail session arrives: its own read confirms both lists.
    let effects = shell.text(1, agent_event(selection, "w1", "detail-1", None));
    let mut read = one(confirm_no_reviews(&mut shell, effects));
    assert_eq!(summary(&read).1, "/api/hosts/peer/questions");
    assert!(
        !form(&shell).writable,
        "a list read without the session confirms nothing for it"
    );
    shell.answer(
        &mut read,
        list(&[pending("local", "qpeer", "w1", &text_field())]),
    );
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

    let late = || {
        let mut late = pending("peer", "q1", "w1", &text_field());
        late["questions"]["title"] = json!("Late");
        list(&[late])
    };
    // The detail session arrives, then changes: each reads again; older replies are dropped.
    let selection = select(&mut shell, &target);
    let mut learned = one(shell.text(1, agent_event(selection, "w1", "detail-1", None)));
    let mut third = one(shell.text(1, inbox(&json!([item("peer", "w1", "question", "q1", 2)]))));
    let mut fourth = one(shell.text(1, agent_event(selection, "w1", "detail-2", None)));
    shell.answer(&mut learned, late());
    shell.answer(&mut third, late());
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

    // A loss ends the read window: the form stays readable but cannot write, and the read
    // that was out is retired. The next connection reads again in a new window.
    let mut outstanding =
        one(shell.text(1, inbox(&json!([item("peer", "w1", "question", "q1", 3)]))));
    let effects = shell.lost(1, None);
    shell.acknowledge(effects);
    let effects = shell.answer(&mut outstanding, late());
    assert_eq!(http_requests(&effects), 0);
    let stale = form(&shell);
    assert_eq!(stale.title, "Form q1", "the retired read is dropped");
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
    let mut fifth = one(shell.text(2, inbox(&json!([item("peer", "w1", "question", "q1", 3)]))));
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
    let shown = form(&shell);
    assert_eq!(shown.write, Submission::Idle);
    assert_eq!(shown.fields.len(), 1, "the last known form stays readable");
    assert!(!shown.writable);

    // Reconnect and reconfirm the same form in the same detail session.
    shell.opened(2);
    let effects = shell.text(2, snapshot(2, &agents()));
    let selection = writes(&effects)[0].1[0]["id"]
        .as_u64()
        .expect("a selection ID");
    let mut read = one(shell.text(2, inbox(&json!([item("peer", "w1", "question", "q1", 0)]))));
    shell.text(2, agent_event(selection, "w1", "detail-1", None));
    shell.answer(
        &mut read,
        list(&[pending("peer", "q1", "w1", &text_field())]),
    );
    assert!(form(&shell).writable, "reconfirmed");

    // An intent of the view before the loss is stale, though the form may answer again.
    let effects = inbox_event(
        &mut shell,
        Event::Submit {
            question: question("peer", "q1"),
            generation: old,
        },
    );
    assert_eq!(http_requests(&effects), 0, "a stale submit sends nothing");
    let effects = inbox_event(
        &mut shell,
        Event::Reject {
            question: question("peer", "q1"),
            generation: old,
        },
    );
    assert_eq!(http_requests(&effects), 0, "a stale reject sends nothing");
    assert_eq!(form(&shell).write, Submission::Idle);
    let request = one(submit(&mut shell, "peer", "q1"));
    assert_eq!(
        summary(&request).1,
        "/api/hosts/peer/questions/q1/answer",
        "the current generation answers"
    );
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
    shell.event(AppEvent::Home(home::Event::Observe {
        list_visible: true,
        detail_host: None,
    }));
    // Another thread is open.
    select(&mut shell, &key("local", "w1"));
    let card = |revision: u64| ItemKey {
        host: "peer".into(),
        pane: "w1".into(),
        id: "w1".into(),
        revision,
    };
    let press = |shell: &mut Shell, item: ItemKey, pressed: &str| {
        inbox_event(
            shell,
            Event::InlineKey {
                item,
                key: pressed.into(),
            },
        )
    };
    let send = |shell: &mut Shell, pressed: &str| press(shell, card(0), pressed);
    let effects = send(&mut shell, "enter");
    assert_eq!(
        http_requests(&effects),
        0,
        "only a published option is inline"
    );
    let effects = press(&mut shell, card(1), "y");
    assert_eq!(
        http_requests(&effects),
        0,
        "another revision of the item is not the card's item"
    );
    let generation = view(&shell).generation;
    let effects = inbox_event(
        &mut shell,
        Event::SendKey {
            target: key("peer", "w1"),
            key: "y".into(),
            generation,
        },
    );
    assert_eq!(
        http_requests(&effects),
        0,
        "a panel key needs its prompt shown"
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
fn a_current_writes_refusal_ends_the_identity() {
    let mut shell = peer_question();
    open(&mut shell, &key("peer", "w1"), "q1", &text_field());
    let mut request = one(submit(&mut shell, "peer", "q1"));
    shell.answer(&mut request, reply(401, b""));
    let root = shell.core.view();
    assert_eq!(
        root.entrance,
        Entrance::PairDevice,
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
    let effects = shell.text(1, agent_event(selection, "w1", "detail-1", Some(blocked)));
    let mut read = one(confirm_no_reviews(&mut shell, effects));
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

    edit_reply(&mut shell, "go");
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

fn send_key(shell: &mut Shell, pressed: &str, generation: u64) -> Vec<Effect> {
    inbox_event(
        shell,
        Event::SendKey {
            target: key("peer", "w1"),
            key: pressed.into(),
            generation,
        },
    )
}

fn send_reply(shell: &mut Shell, generation: u64) -> Vec<Effect> {
    inbox_event(
        shell,
        Event::SendReply {
            target: key("peer", "w1"),
            generation,
        },
    )
}

/// `peer/w1` blocked on "Allow?", with a prompt item, shown as its lead's detail.
fn blocked_prompt() -> (Shell, Value) {
    let blocked = json!({"question": "Allow?", "options": [{"key": "1", "label": "Yes"}]});
    let agents = json!([agent(
        "peer",
        "w1",
        &json!({"state": "blocked", "blocked": blocked})
    )]);
    let mut shell = portal(&json!([item("peer", "w1", "prompt", "w1", 0)]), &agents);
    observe(&mut shell, Demand::Lead(key("peer", "w1")));
    (shell, blocked)
}

#[test]
fn an_unavailable_detail_session_sends_no_answer_and_no_key() {
    // A question, confirmed by a list read of the unavailable session.
    let mut shell = peer_question();
    let selection = select(&mut shell, &key("peer", "w1"));
    shell.text(1, detail_event(selection, "w1", None, None, false));
    let mut read = one(observe(
        &mut shell,
        Demand::Question {
            host: "peer".into(),
            id: "q1".into(),
            pane: Some("w1".into()),
        },
    ));
    shell.answer(
        &mut read,
        list(&[pending("peer", "q1", "w1", &text_field())]),
    );
    assert_eq!(
        view(&shell).question.map(|detail| detail.status),
        Some(QuestionStatus::Ready),
        "the confirmed list shows the form"
    );
    assert!(!form(&shell).writable);
    assert_eq!(http_requests(&submit(&mut shell, "peer", "q1")), 0);
    assert_eq!(http_requests(&reject(&mut shell, "peer", "q1")), 0);

    // A terminal prompt of an unavailable session: no key, no reply, no screen read.
    let (mut shell, blocked) = blocked_prompt();
    let selection = select(&mut shell, &key("peer", "w1"));
    let effects = shell.text(1, detail_event(selection, "w1", None, Some(blocked), false));
    assert_eq!(
        http_requests(&confirm_no_reviews(&mut shell, effects)),
        0,
        "no screen without a session"
    );
    let prompt = view(&shell).prompt.expect("the prompt");
    assert!(!prompt.writable && prompt.keys.iter().all(|key| !key.allowed));
    let generation = view(&shell).generation;
    assert_eq!(http_requests(&send_key(&mut shell, "1", generation)), 0);
    assert_eq!(http_requests(&send_key(&mut shell, "enter", generation)), 0);
    edit_reply(&mut shell, "go");
    assert_eq!(http_requests(&send_reply(&mut shell, generation)), 0);
}

#[test]
fn a_replaced_agent_at_the_same_pane_takes_no_old_key_or_reply() {
    let (mut shell, blocked) = blocked_prompt();
    let selection = select(&mut shell, &key("peer", "w1"));
    shell.text(
        1,
        agent_event(selection, "w1", "detail-1", Some(blocked.clone())),
    );
    edit_reply(&mut shell, "old");
    let old = view(&shell).generation;
    let mut reply = one(send_reply(&mut shell, old));
    assert_eq!(summary(&reply).2, json!({"text": "old", "reply": true}));

    // Another agent blocks at the same pane on the same question: only its detail session
    // tells it apart.
    shell.text(1, agent_event(selection, "w1", "detail-2", Some(blocked)));
    assert_ne!(view(&shell).generation, old, "the new instance moves it");
    let prompt = view(&shell).prompt.expect("the new prompt");
    assert_eq!(prompt.reply_write, Submission::Idle, "not the old reply");

    // The old view's intents send nothing and change nothing.
    assert_eq!(http_requests(&send_key(&mut shell, "1", old)), 0);
    assert_eq!(http_requests(&send_reply(&mut shell, old)), 0);
    // The old reply fails: its text does not return into the new agent's empty draft.
    let effects = shell.answer(&mut reply, reply_failure());
    assert_eq!(http_requests(&effects), 0, "never replayed");
    let prompt = view(&shell).prompt.expect("the new prompt");
    assert_eq!(prompt.reply, "", "the new draft is untouched");
    assert_eq!(prompt.reply_write, Submission::Idle);
    assert_eq!(prompt.key_write, Submission::Idle);
    edit_reply(&mut shell, "new");
    inbox_event(
        &mut shell,
        Event::EditReply {
            target: key("peer", "w1"),
            text: "stale".into(),
            generation: old,
        },
    );
    let prompt = view(&shell).prompt.expect("the new prompt");
    assert_eq!(prompt.reply, "new", "an old edit changes nothing");
}

fn reply_failure() -> HttpResult {
    reply(502, br#"{"error":"herdr"}"#)
}

#[test]
fn read_recovery_screen_failure_retries_only_the_screen_and_ignores_a_departed_pane() {
    let (mut shell, blocked) = blocked_prompt();
    let selection = select(&mut shell, &key("peer", "w1"));
    let event = agent_event(selection, "w1", "native", Some(blocked));
    let effects = shell.text(1, event.clone());
    let mut read = one(confirm_no_reviews(&mut shell, effects));
    shell.answer(&mut read, reply_failure());
    let prompt = view(&shell).prompt.unwrap();
    assert!(matches!(
        prompt.screen_refresh,
        crate::region::Refresh::Failed(_)
    ));
    assert_eq!(prompt.screen_note, None, "failure is not an absent screen");
    assert!(!prompt.writable);
    let generation = view(&shell).generation;
    assert_eq!(http_requests(&send_key(&mut shell, "enter", generation)), 0);
    let mut retry = one(inbox_event(&mut shell, Event::Retry { generation }));
    assert_eq!(
        summary(&retry),
        (
            "GET".into(),
            "/api/agents/peer/w1/screen".into(),
            Value::Null
        )
    );
    assert!(!view(&shell).prompt.unwrap().writable);
    let screen = br#"{"pane":"w1","session":"native","text":"Current screen","revision":4}"#;
    shell.answer(&mut retry, reply(200, screen));
    let current = view(&shell).prompt.unwrap();
    assert!(current.writable);
    assert_eq!(current.screen.as_deref(), Some("Current screen"));
    let mut refresh = one(shell.text(1, event));
    shell.answer(&mut refresh, reply_failure());
    let stale = view(&shell).prompt.unwrap();
    assert_eq!(stale.screen, current.screen);
    assert!(!stale.writable);
    assert_eq!(
        http_requests(&inbox_event(&mut shell, Event::Retry { generation })),
        0
    );
    let generation = view(&shell).generation;
    let mut retry = one(inbox_event(&mut shell, Event::Retry { generation }));
    observe(&mut shell, Demand::Lead(key("peer", "w2")));
    select(&mut shell, &key("peer", "w2"));
    let effects = shell.answer(&mut retry, reply(401, b""));
    assert_eq!(http_requests(&effects), 0);
    assert_eq!(shell.core.view().entrance, Entrance::Portal);
    assert!(view(&shell).prompt.is_none());
    assert_eq!(
        http_requests(&inbox_event(&mut shell, Event::Retry { generation })),
        0
    );
}

#[test]
fn read_recovery_question_list_retries_only_the_current_failure_and_keeps_the_draft() {
    let mut shell = peer_question();
    let target = key("peer", "w1");
    let selection = select(&mut shell, &target);
    shell.text(1, agent_event(selection, "w1", "native", None));
    let effects = observe(&mut shell, Demand::Lead(target.clone()));
    let mut read = one(confirm_no_reviews(&mut shell, effects));
    shell.answer(&mut read, reply_failure());
    let first = view(&shell).question.unwrap();
    assert_eq!((first.host, first.pane), (target.host, Some(target.pane)));
    assert!(first.form.is_none() && matches!(first.status, QuestionStatus::Failed(_)));
    let generation = view(&shell).generation;
    let mut read = one(inbox_event(&mut shell, Event::Retry { generation }));
    let confirmed = || list(&[pending("peer", "q1", "w1", &text_field())]);
    assert_eq!(
        summary(&read),
        (
            "GET".into(),
            "/api/hosts/peer/questions".into(),
            Value::Null
        )
    );
    shell.answer(&mut read, confirmed());
    inbox_event(
        &mut shell,
        Event::EditText {
            question: question("peer", "q1"),
            field: "t".into(),
            text: "my draft".into(),
        },
    );
    let mut refresh = one(shell.text(1, inbox(&json!([item("peer", "w1", "question", "q1", 2)]))));
    shell.answer(&mut refresh, reply_failure());
    let retained = view(&shell).question.unwrap();
    assert!(matches!(retained.status, QuestionStatus::Failed(_)));
    let form = retained.form.unwrap();
    assert!(!form.writable && form.stale.is_some());
    assert_eq!(form.fields[0].input, FieldInput::Text("my draft".into()));
    assert_eq!(http_requests(&submit(&mut shell, "peer", "q1")), 0);
    assert_eq!(
        http_requests(&inbox_event(&mut shell, Event::Retry { generation })),
        0
    );
    let generation = view(&shell).generation;
    let mut read = one(inbox_event(&mut shell, Event::Retry { generation }));
    assert_eq!(summary(&read), summary(&refresh));
    shell.answer(&mut read, confirmed());
    let recovered = view(&shell).question.unwrap();
    assert_eq!(recovered.status, QuestionStatus::Ready);
    let recovered = recovered.form.unwrap();
    assert!(recovered.writable && recovered.stale.is_none());
    assert_eq!(recovered.fields[0].input, form.fields[0].input);
}

#[test]
fn read_recovery_direct_question_distinguishes_delay_and_confirmed_absence() {
    let mut shell = peer_question();
    let demand = Demand::Question {
        host: "peer".into(),
        pane: Some("w1".into()),
        id: "q1".into(),
    };
    let mut first = one(observe(&mut shell, demand));
    shell.answer(&mut first, reply_failure());
    let generation = view(&shell).generation;
    let effects = shell.lost(1, None);
    shell.acknowledge(effects);
    assert!(matches!(
        view(&shell).question.unwrap().status,
        QuestionStatus::Delayed(_)
    ));
    assert_eq!(
        http_requests(&inbox_event(&mut shell, Event::Retry { generation })),
        0
    );
    shell.opened(2);
    shell.text(2, snapshot(2, &agents()));
    let mut read = one(shell.text(2, inbox(&json!([]))));
    shell.answer(&mut read, list(&[]));
    let question = view(&shell).question.unwrap();
    assert!(matches!(question.status, QuestionStatus::Absent(_)) && question.form.is_none());
}

#[test]
fn a_screen_read_retired_by_a_loss_does_not_end_the_session() {
    let (mut shell, blocked) = blocked_prompt();
    let selection = select(&mut shell, &key("peer", "w1"));
    let effects = shell.text(
        1,
        detail_event(
            selection,
            "w1",
            Some("detail-1"),
            Some(blocked.clone()),
            true,
        ),
    );
    assert_eq!(
        http_requests(&confirm_no_reviews(&mut shell, effects)),
        0,
        "a pending screen is not read yet"
    );
    let mut read = one(shell.text(1, agent_event(selection, "w1", "detail-1", Some(blocked))));
    assert_eq!(summary(&read).1, "/api/agents/peer/w1/screen");
    let effects = shell.lost(1, None);
    shell.acknowledge(effects);
    let effects = shell.answer(&mut read, reply(401, b""));
    assert_eq!(http_requests(&effects), 0);
    let root = shell.core.view();
    assert_eq!(root.entrance, Entrance::Portal, "the session stays");
}

#[test]
fn a_question_closed_elsewhere_gives_way_to_the_next_pending_question() {
    let mut shell = portal(
        &json!([
            item("peer", "w1", "question", "q1", 0),
            item("peer", "w1", "question", "q2", 0)
        ]),
        &agents(),
    );
    let selection = select(&mut shell, &key("peer", "w1"));
    shell.text(1, agent_event(selection, "w1", "detail-1", None));
    let mut read = one(observe(
        &mut shell,
        Demand::Question {
            host: "peer".into(),
            id: "q1".into(),
            pane: Some("w1".into()),
        },
    ));
    shell.answer(
        &mut read,
        list(&[
            pending("peer", "q1", "w1", &text_field()),
            pending("peer", "q2", "w1", &text_field()),
        ]),
    );
    assert_eq!(form(&shell).question, question("peer", "q1"));

    // q1 is answered elsewhere. While the new list loads, q1 stays; a failure is not absence.
    let mut read = one(shell.text(1, inbox(&json!([item("peer", "w1", "question", "q2", 0)]))));
    assert_eq!(form(&shell).question, question("peer", "q1"));
    shell.answer(&mut read, reply(503, b""));
    assert_eq!(form(&shell).question, question("peer", "q1"));
    let generation = view(&shell).generation;
    let mut read = one(inbox_event(&mut shell, Event::Retry { generation }));
    shell.answer(
        &mut read,
        list(&[pending("peer", "q2", "w1", &text_field())]),
    );
    let shown = form(&shell);
    assert_eq!(shown.question, question("peer", "q2"), "the next one shows");
    assert!(shown.writable);
}

fn edit_reply(shell: &mut Shell, text: &str) {
    let generation = view(shell).generation;
    inbox_event(
        shell,
        Event::EditReply {
            target: key("peer", "w1"),
            text: text.into(),
            generation,
        },
    );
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

#[test]
fn an_attachment_read_sends_the_bearer_and_leaves_with_its_form() {
    let mut shell = peer_question();
    let fields = json!([{"id": "i", "type": "info", "question": "Look",
        "media": {"type": "image", "src": "/api/attachments/shot.png", "alt": "Shot"}}]);
    open(&mut shell, &key("peer", "w1"), "q1", &fields);
    let attachment = super::AttachmentKey {
        question: question("peer", "q1"),
        name: "shot.png".into(),
    };
    let unnamed = super::AttachmentKey {
        name: "other.png".into(),
        ..attachment.clone()
    };
    assert!(
        requests(inbox_event(
            &mut shell,
            Event::ShowAttachment {
                attachment: unnamed
            }
        ))
        .is_empty(),
        "only an attachment that the shown form names is read"
    );
    let mut first = one(inbox_event(
        &mut shell,
        Event::ShowAttachment {
            attachment: attachment.clone(),
        },
    ));
    assert_eq!(
        summary(&first),
        (
            "GET".into(),
            "/api/hosts/peer/attachments/shot%2Epng".into(),
            Value::Null
        )
    );
    assert!(!first.operation.url.contains(TOKEN), "no bearer in a URL");
    assert_eq!(
        test_shell::header(&first, "Authorization").as_deref(),
        Some(format!("Bearer {TOKEN}").as_str())
    );

    let image = crux_http::protocol::HttpResponse::status(200)
        .header("content-type", "image/png")
        .body(vec![0x89, b'P', b'N', b'G'])
        .build();
    shell.answer(&mut first, HttpResult::Ok(image));
    let shown = view(&shell).attachments;
    assert_eq!(shown.len(), 1);
    assert!(matches!(
        &shown[0].state,
        super::AttachmentState::Ready { content_type, bytes }
            if content_type == "image/png" && bytes.0.len() == 4
    ));

    // The form leaves: its attachment leaves the view with it.
    observe(&mut shell, Demand::None);
    assert!(view(&shell).attachments.is_empty());
}
