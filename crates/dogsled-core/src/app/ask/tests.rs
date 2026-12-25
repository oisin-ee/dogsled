//! Drive Ask through the real core and inspect the requests at the shell boundary.

use crux_core::Request;
use dogsled_contract::{
    asks::{document_blocks, form_blocks},
    questions::QuestionSet,
};
use serde_json::{Value, json};

use super::{
    AskAction, AskBlock, AskControl, AskFailure, AskOutcomeKind, AskRefusal, AskSettled,
    AskSubmission, AskView, Event, ImageSource, Intent, MediaView,
};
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
/// Revision 2 turns the answered question into plan text.
const REVISED: &str = "# Plan\n\nFirst passage.\n\nKeep the data.\n\nLast passage.";

fn document(n: u32) -> Value {
    let content = |rev| if rev == 1 { PLAN } else { REVISED };
    json!({
        "id": "a/1", "pane": "w1", "session": "producer", "cwd": "/work", "path": "plan.md", "title": "Plan",
        "revisions": (1..=n).map(|rev| json!({"n": rev, "content": content(rev), "blocks": document_blocks(content(rev)).unwrap(), "submitted_ms": rev})).collect::<Vec<_>>(),
        "answers": if n > 1 { json!([{"id": "why", "value": "Keep the data."}]) } else { json!([]) },
    })
}

/// An ask without plan text: one text question.
fn form() -> Value {
    let set: QuestionSet = serde_json::from_value(
        json!({"questions": [{"id": "why", "type": "text", "question": "Why?"}]}),
    )
    .unwrap();
    json!({
        "id": "a/1", "pane": "w1", "session": "producer", "cwd": "/work", "title": "Questions",
        "revisions": [{"n": 1, "content": "", "blocks": form_blocks(&set).unwrap(), "submitted_ms": 1}],
    })
}

fn action(shell: &Shell, kind: AskOutcomeKind) -> AskAction {
    shown(shell)
        .outcomes
        .into_iter()
        .find(|action| action.kind == kind)
        .expect("listed outcome")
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
    open_with(document(1))
}

fn open_with(doc: Value) -> (Shell, Value) {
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
    assert_eq!(
        action(&shell, AskOutcomeKind::Approve),
        AskAction {
            kind: AskOutcomeKind::Approve,
            enabled: false,
            hint: Some("Approve needs every answer.".into()),
        }
    );
    assert!(action(&shell, AskOutcomeKind::RequestChanges).enabled);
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
    assert!(action(&shell, AskOutcomeKind::Approve).enabled);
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
        AskSubmission::Failed(AskFailure::Declared {
            error: AskRefusal::Stale,
            ..
        })
    ));
    verify(&read, "GET", "", Value::Null);
    no_http(&loaded(&mut shell, read, &document(2)));
    let data = shown(&shell).document.data().unwrap().clone();
    assert_eq!(data.revision, 2);
    assert_eq!(
        data.settled,
        vec![AskSettled {
            id: "why".into(),
            question: "Why?".into(),
            answer: Some("Keep the data.".into()),
        }],
        "the question that revision 2 turned into plan text is settled with its answer"
    );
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

#[test]
fn ask_plan_pictures_show_in_place_and_the_core_reads_them() {
    let content = "# Plan\n\nFirst passage.\n\n![Coach view](shots/coach.png)\n\n```question\n{\"id\":\"why\",\"type\":\"text\",\"question\":\"Why?\"}\n```\n\nLast passage ![Remote](https://example.com/a.png).";
    let mut blocks = serde_json::to_value(document_blocks(content).unwrap()).unwrap();
    blocks[0]["images"] =
        json!([{"src": "shots/coach.png", "attachment": "/api/attachments/coach1.png"}]);
    let mut doc = document(1);
    doc["revisions"][0]["content"] = json!(content);
    doc["revisions"][0]["blocks"] = blocks;
    let (mut shell, _) = open_with(doc);
    let data = shown(&shell).document.data().unwrap().clone();
    let shape: Vec<String> = data
        .blocks
        .iter()
        .map(|block| match block {
            AskBlock::Prose {
                start_line,
                end_line,
                text,
                images,
                ..
            } => format!("{start_line}-{end_line} {text:?} {}", images.len()),
            AskBlock::Question { field, .. } => field.id.clone(),
        })
        .collect();
    assert_eq!(
        shape,
        [
            "1-3 \"# Plan\\n\\nFirst passage.\" 0",
            "5-5 \"\" 1",
            "why",
            "11-11 \"Last passage ![Remote](https://example.com/a.png).\" 0",
        ],
        "the picture is its own block in place; a remote image stays in the text"
    );
    let AskBlock::Prose { images, .. } = &data.blocks[1] else {
        panic!("the picture block")
    };
    assert_eq!(
        images,
        &[MediaView::Image {
            source: ImageSource::HostAttachment {
                host: "peer".into(),
                name: "coach1.png".into(),
            },
            alt: Some("Coach view".into()),
            caption: None,
        }]
    );
    let read = one(act(
        &mut shell,
        Intent::ShowImage {
            name: "coach1.png".into(),
        },
    ));
    assert_eq!(summary(&read).1, "/api/hosts/peer/attachments/coach1%2Epng");
}

#[test]
fn ask_form_sends_answers_with_an_empty_field_as_the_question_form_does() {
    let (mut shell, _) = open_with(form());
    let kinds: Vec<_> = shown(&shell)
        .outcomes
        .iter()
        .map(|action| (action.kind, action.enabled))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (AskOutcomeKind::SendAnswers, true),
            (AskOutcomeKind::Reject, true)
        ]
    );
    let outcome = one(act(
        &mut shell,
        Intent::SendOutcome(AskOutcomeKind::SendAnswers),
    ));
    verify(
        &outcome,
        "POST",
        "/outcome",
        json!({"kind": "send_answers", "revision": 1, "reason": ""}),
    );
}

#[test]
fn ask_shows_its_title_once() {
    let heading = |doc: Value| {
        let (shell, _) = open_with(doc);
        shown(&shell).document.data().unwrap().heading.clone()
    };
    assert_eq!(
        heading(document(1)),
        None,
        "the plan opens with its heading"
    );
    let mut untitled = document(1);
    let content = "Intro.\n\n# Plan\n\nLast passage.";
    untitled["revisions"][0]["content"] = json!(content);
    untitled["revisions"][0]["blocks"] = json!(document_blocks(content).unwrap());
    assert_eq!(heading(untitled), Some("Plan".into()));
    assert_eq!(heading(form()), None, "one question names itself");
    let set: QuestionSet = serde_json::from_value(json!({"title": "Two things", "questions": [
        {"id": "why", "type": "text", "question": "Why?"},
        {"id": "when", "type": "text", "question": "When?"},
    ]}))
    .unwrap();
    let mut pair = form();
    pair["title"] = json!("Two things");
    pair["revisions"][0]["blocks"] = json!(form_blocks(&set).unwrap());
    assert_eq!(heading(pair), Some("Two things".into()));
}

#[test]
fn ask_names_its_agent_as_the_thread_header_does() {
    let (mut shell, _) = open();
    // A worker's pane title is its task; its board row has the name its lead gave it.
    let mut snapshot = crate::test_shell::snapshot("serve", 2);
    snapshot.board = Some(
        serde_json::from_value(json!({"generated_ms": 2, "hosts": [
            {"host_id": "local", "label": "local", "service": "up", "reachable": true,
             "cores": 8, "eligible": true},
            {"host_id": "peer-id", "label": "peer", "service": "up", "reachable": true,
             "cores": 8, "eligible": true}
        ], "repos": [{"repository": null, "todos": [], "rows": [
            {"group": "running", "kind": "agent", "id": "row-w1", "lead_id": "L",
             "name": "tactic-redo", "what": "work", "host": "peer", "pane": "w1",
             "state": "working", "activity": "editing", "age_ms": 1000}
        ]}]}))
        .unwrap(),
    );
    snapshot.agents = Some(
        serde_json::from_value(json!([{"host": "peer", "pane": "w1", "state": "idle",
            "launch": "confirmed", "title": "Read your brief in /tmp before you start"}]))
        .unwrap(),
    );
    shell.text(1, crate::test_shell::portal_snapshot(snapshot));
    assert_eq!(shown(&shell).lead.as_deref(), Some("tactic-redo"));
}
