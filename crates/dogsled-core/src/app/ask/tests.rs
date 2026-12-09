//! Drive Ask through the real core and inspect the requests at the shell boundary.

use crux_core::Request;
use dogsled_contract::asks::document_blocks;
use serde_json::{Value, json};

use super::{AskControl, AskFailure, AskOutcomeKind, AskSubmission, AskView, Event, Intent};
use crate::{
    app::{
        Effect, Event as AppEvent, PortalHttp,
        inbox::{
            Demand, Event as InboxEvent,
            tests::{agent_event, agents, inbox, item, key, observe, one, portal, select, summary},
        },
    },
    test_shell::{Shell, http_requests, reply},
};

const PATH: &str = "/api/hosts/peer/asks/a%2F1";
const PLAN: &str = r#"# Plan

First passage.

```question
{"id":"why","type":"text","question":"Why?"}
```

Last passage."#;

fn document(n: u32) -> Value {
    json!({
        "id": "a/1", "pane": "w1", "session": "producer", "cwd": "/work", "path": "plan.md", "title": "Plan",
        "revisions": (1..=n).map(|rev| json!({"n": rev, "content": PLAN, "blocks": document_blocks(PLAN).unwrap(), "submitted_ms": rev})).collect::<Vec<_>>(),
    })
}

fn publication(n: u32) -> Value {
    json!([item("peer", "w1", "ask", "a/1", u64::from(n))])
}

fn loaded(shell: &mut Shell, mut request: Request<PortalHttp>, doc: &Value) -> Vec<Effect> {
    shell.answer(&mut request, reply(200, &serde_json::to_vec(doc).unwrap()))
}

fn shown(shell: &Shell) -> AskView {
    shell.core.view().ask.expect("selected ask")
}

fn open() -> (Shell, Value) {
    let mut shell = portal(&publication(1), &agents());
    let selection = select(&mut shell, &key("peer", "w1"));
    let detail = r#"{"terminal":"term-1","session":"producer","harness":"pi","transcript":null}"#;
    no_http(&shell.text(1, agent_event(selection, "w1", detail, None)));
    let request = one(observe(
        &mut shell,
        Demand::Ask {
            host: "peer".into(),
            id: "a/1".into(),
            pane: Some("w1".into()),
        },
    ));
    verify(&request, "GET", "", Value::Null);
    let doc = document(1);
    no_http(&loaded(&mut shell, request, &doc));
    assert!(shown(&shell).writable);
    (shell, doc)
}

fn verify(request: &Request<PortalHttp>, method: &str, suffix: &str, body: Value) {
    assert_eq!(
        summary(request),
        (method.into(), format!("{PATH}{suffix}"), body)
    );
}

#[track_caller]
fn no_http(effects: &[Effect]) {
    assert_eq!(http_requests(effects), 0);
}

fn act_at(shell: &mut Shell, control: AskControl, intent: Intent) -> Vec<Effect> {
    shell.event(AppEvent::Ask(Event::Act { control, intent }))
}

fn act(shell: &mut Shell, intent: Intent) -> Vec<Effect> {
    let control = shown(shell).control;
    act_at(shell, control, intent)
}

#[test]
fn ask_approve_waits_for_answers_and_saves_dirty_drafts_before_outcome() {
    let (mut shell, mut doc) = open();
    assert!(!shown(&shell).outcomes.contains(&AskOutcomeKind::Approve));
    no_http(&act(
        &mut shell,
        Intent::SendOutcome(AskOutcomeKind::Approve),
    ));
    no_http(&act(
        &mut shell,
        Intent::EditText {
            field: "why".into(),
            text: "Keep the data.".into(),
        },
    ));
    no_http(&act(
        &mut shell,
        Intent::EditGeneral {
            text: "Check the import.".into(),
        },
    ));
    let answers = one(act(
        &mut shell,
        Intent::SendOutcome(AskOutcomeKind::Approve),
    ));
    doc["answers"] = json!([{"id": "why", "value": "Keep the data."}]);
    verify(
        &answers,
        "PUT",
        "/answers",
        json!({"answers": doc["answers"]}),
    );
    no_http(&act(
        &mut shell,
        Intent::SendOutcome(AskOutcomeKind::Approve),
    ));
    let general = one(loaded(&mut shell, answers, &doc));
    doc["general"] = json!("Check the import.");
    verify(
        &general,
        "PUT",
        "/general",
        json!({"general": doc["general"]}),
    );
    let outcome = one(loaded(&mut shell, general, &doc));
    verify(
        &outcome,
        "POST",
        "/outcome",
        json!({"kind": "approve", "revision": 1, "reason": ""}),
    );
    doc["outcome"] = json!({"kind": "approve", "text": "User approved the plan.", "decided_ms": 4});
    no_http(&loaded(&mut shell, outcome, &doc));
    let view = shown(&shell);
    assert!(!view.writable);
    assert_eq!(
        view.document.data().unwrap().outcome.as_ref().unwrap().kind,
        AskOutcomeKind::Approve
    );
}

#[test]
fn ask_stale_outcome_loads_new_revision_without_replaying() {
    let (mut shell, _) = open();
    let control = shown(&shell).control;
    let mut outcome = one(act(
        &mut shell,
        Intent::SendOutcome(AskOutcomeKind::RequestChanges),
    ));
    verify(
        &outcome,
        "POST",
        "/outcome",
        json!({"kind": "request_changes", "revision": 1, "reason": ""}),
    );
    let read = one(shell.answer(&mut outcome, reply(412, br#"{"error":"new revision"}"#)));
    assert!(matches!(
        shown(&shell).submission,
        AskSubmission::Failed(AskFailure::Stale(_))
    ));
    verify(&read, "GET", "", Value::Null);
    no_http(&loaded(&mut shell, read, &document(2)));
    assert_eq!(shown(&shell).document.data().unwrap().revision, 2);
    no_http(&act_at(
        &mut shell,
        control,
        Intent::SendOutcome(AskOutcomeKind::Reject),
    ));
    let read = one(shell.text(1, inbox(&publication(2))));
    no_http(&loaded(&mut shell, read, &document(2)));
    let next = one(act(&mut shell, Intent::SendOutcome(AskOutcomeKind::Reject)));
    verify(
        &next,
        "POST",
        "/outcome",
        json!({"kind": "reject", "revision": 2, "reason": ""}),
    );
}

#[test]
fn ask_saves_prose_note_and_dismisses_the_exact_revision_without_an_outcome() {
    let (mut shell, mut doc) = open();
    no_http(&act(
        &mut shell,
        Intent::BeginNote {
            start_line: 3,
            end_line: 9,
        },
    ));
    assert!(shown(&shell).editor.is_none());
    no_http(&act(
        &mut shell,
        Intent::BeginNote {
            start_line: 3,
            end_line: 3,
        },
    ));
    let editor = shown(&shell).editor.expect("prose note editor").instance;
    no_http(&act(
        &mut shell,
        Intent::NoteComment {
            editor,
            text: "Check this.".into(),
        },
    ));
    let note = one(act(&mut shell, Intent::SaveNote { editor }));
    let body = json!({"notes": [{"id": "", "revision": 1, "start_line": 3, "end_line": 3, "quote": "First passage.", "comment": "Check this.", "images": []}]});
    verify(&note, "PUT", "/notes", body.clone());
    doc["notes"] = body["notes"].clone();
    doc["notes"][0]["id"] = json!("note-1");
    no_http(&loaded(&mut shell, note, &doc));
    assert_eq!(shown(&shell).document.data().unwrap().notes.len(), 1);
    let item = shown(&shell).dismiss.expect("published ask to dismiss").key;
    let dismiss = one(shell.event(AppEvent::Inbox(InboxEvent::Dismiss { item })));
    verify(&dismiss, "POST", "/dismiss", json!({"revision": 1}));
    no_http(&act(
        &mut shell,
        Intent::SendOutcome(AskOutcomeKind::Reject),
    ));
    doc["dismissed_ms"] = json!(5);
    let read = one(loaded(&mut shell, dismiss, &doc));
    no_http(&loaded(&mut shell, read, &doc));
    let view = shown(&shell);
    assert!(view.dismiss.is_none());
    assert!(view.document.data().unwrap().dismissed);
    assert!(view.document.data().unwrap().outcome.is_none());
}
