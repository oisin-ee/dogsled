//! The inbox on a real core, with real portal, inbox and agent frames and real HTTP replies.

use crate::app::PortalHttp;
use crux_core::Request;
use crux_http::protocol::HttpResult;
use dogsled_contract::{
    agents::{AgentEvent, Role, Source, Turn},
    live::{ConversationCursor, ConversationUpdate, ServerFrame},
};
use serde_json::{Value, json};

use super::{Demand, DismissKey, DismissKind, Event, InboxView, ItemKey, PendingRef};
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

pub(in crate::app) fn snapshot(revision: u64, agents: &Value) -> String {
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
    assert!(shown.prompt.is_none(), "{shown:?}");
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
    let mut read = one(effects);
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
fn an_unavailable_detail_session_sends_no_key() {
    // A terminal prompt of an unavailable session: no key, no reply, no screen read.
    let (mut shell, blocked) = blocked_prompt();
    let selection = select(&mut shell, &key("peer", "w1"));
    let effects = shell.text(1, detail_event(selection, "w1", None, Some(blocked), false));
    assert_eq!(http_requests(&effects), 0, "no screen without a session");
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
    let mut read = one(effects);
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
        http_requests(&effects),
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
    let (mut shell, blocked) = blocked_prompt();
    let size = |shell: &Shell| {
        let root = shell.core.view();
        let inbox = bincode::serialize(&root.inbox)
            .expect("an inbox view")
            .len();
        (bincode::serialize(&root).expect("a view").len(), inbox)
    };
    let selection = select(&mut shell, &key("peer", "w1"));
    let effects = shell.text(1, agent_event(selection, "w1", "detail-1", Some(blocked)));
    let mut read = one(effects);
    let screen =
        json!({"pane": "w1", "session": "detail-1", "text": "Allow? [1] Yes", "revision": 4});
    shell.answer(&mut read, reply(200, screen.to_string().as_bytes()));
    let (open, _) = size(&shell);
    let shown = serde_json::to_string(&shell.core.view()).expect("a view");
    assert!(!shown.contains(TOKEN), "no bearer in the root view");
    observe(
        &mut shell,
        Demand::Conversation {
            target: key("peer", "w1"),
            instead_of: PendingRef::Prompt,
        },
    );
    let (_, idle) = size(&shell);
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
    println!("root view: {open} bytes with a prompt, {after} after a {history}-byte conversation");
    assert!(open < 4_096, "an open prompt: {open} bytes");
    assert!(after < 1_024, "after the conversation: {after} bytes");
    assert_eq!(inactive, idle, "the inactive inbox view does not grow");
}
