//! Drive the real core and inspect the owner HTTP effects at the shell boundary.
use super::{Actions, Control, Diff, Event, Feedback, Intent, ReviewView, Status, Tab};
use crate::app::PortalHttp;
use crate::{
    app::{
        Effect, Event as AppEvent,
        inbox::{
            Demand, Event as InboxEvent, PendingRef,
            tests::{
                agent_event, agents, inbox, item, key, observe, one, portal, requests, select,
                summary,
            },
        },
    },
    region::{RequestError, Submission},
    test_shell::{self, Shell, reply},
};
use crux_core::Request;
use crux_http::protocol::{HttpResponse, HttpResult};
use serde_json::{Value, json};

const ID: &str = "plan /é";
const PATH: &str = "/api/hosts/peer/reviews/plan%20%2F%C3%A9";
fn row(id: &str, n: u32) -> Value {
    json!({"id":id,"host":"local","path":"plan.md","pane":"w1","session":"producer","annotations":0,"revisions":n})
}
fn list(rows: &[Value]) -> Value {
    json!({"reviews":rows,"gaps":[]})
}
fn doc(id: &str, n: u32) -> Value {
    json!({"id":id,"pane":"w1","session":"producer","cwd":"/work","path":"plan.md","revisions":(1..=n).map(|rev|json!({"n":rev,"content":format!("# Plan **{rev}**\nA passage.\nA second line."),"submitted_ms":rev})).collect::<Vec<_>>(),"general":"","annotations":[]})
}
fn answer(shell: &mut Shell, mut req: Request<PortalHttp>, value: &Value) -> Vec<Effect> {
    shell.answer(&mut req, reply(200, &serde_json::to_vec(value).unwrap()))
}
fn shown(shell: &Shell) -> ReviewView {
    shell.core.view().review.expect("selected review")
}
fn act_at(shell: &mut Shell, control: Control, intent: Intent) -> Vec<Effect> {
    shell.event(AppEvent::Review(Event::Act { control, intent }))
}
fn act(shell: &mut Shell, intent: Intent) -> Vec<Effect> {
    act_at(shell, shown(shell).control, intent)
}
fn approve() -> Intent {
    Intent::Approve { notes: None }
}
fn none(e: Vec<Effect>) {
    assert_eq!(test_shell::http_requests(&e), 0);
}
fn get(e: Vec<Effect>, path: &str) -> Request<PortalHttp> {
    let r = one(e);
    assert_eq!(summary(&r), ("GET".into(), path.into(), Value::Null));
    r
}
fn split(e: Vec<Effect>, path: &str) -> (Request<PortalHttp>, Request<PortalHttp>) {
    let mut rs = requests(e);
    assert_eq!(rs.len(), 2);
    let i = rs
        .iter()
        .position(|r| r.operation.url.ends_with("/reviews"))
        .unwrap();
    let list = rs.remove(i);
    assert_eq!(
        summary(&list),
        ("GET".into(), "/api/hosts/peer/reviews".into(), Value::Null)
    );
    let doc = rs.remove(0);
    assert_eq!(summary(&doc), ("GET".into(), path.into(), Value::Null));
    (list, doc)
}
fn direct(host: &str, id: &str) -> Demand {
    Demand::Review {
        host: host.into(),
        id: id.into(),
        pane: Some("w1".into()),
    }
}
fn open(n: u32) -> (Shell, u64, Value) {
    open_route(n, direct("peer", ID), true)
}
fn open_route(n: u32, route: Demand, list_first: bool) -> (Shell, u64, Value) {
    let link_without_pane = matches!(route, Demand::Review { pane: None, .. });
    let items = if link_without_pane {
        json!([])
    } else {
        json!([item("peer", "w1", "review", ID, u64::from(n))])
    };
    let mut shell = portal(&items, &agents());
    // use_detail observes the route before it selects the pane. Its agent frame and
    // the two HTTP replies can arrive in either order.
    let (list_request, document) = split(observe(&mut shell, route.clone()), PATH);
    let value = doc(ID, n);
    let rows = list(&[row(ID, n)]);
    let select_pane = |shell: &mut Shell| {
        let effects = shell.event(AppEvent::Select(Some(key("peer", "w1"))));
        let writes = test_shell::writes(&effects);
        let selection = writes[0].1[0]["id"].as_u64().unwrap();
        none(effects);
        selection
    };
    let selection = (!link_without_pane).then(|| select_pane(&mut shell));
    if list_first && let Some(id) = selection {
        none(shell.text(1, agent_event(id, "w1", "live-session", None)));
    }
    if list_first {
        none(answer(&mut shell, list_request, &rows));
        none(answer(&mut shell, document, &value));
    } else {
        none(answer(&mut shell, document, &value));
        none(answer(&mut shell, list_request, &rows));
    }
    let selection = selection.unwrap_or_else(|| select_pane(&mut shell));
    if !list_first || link_without_pane {
        none(shell.text(1, agent_event(selection, "w1", "live-session", None)));
    }
    none(observe(&mut shell, route));
    assert_eq!(shown(&shell).status, Status::Editable);
    (shell, selection, value)
}
#[test]
fn dismiss_review_reports_failure_and_closes_without_a_decision_on_success() {
    let (mut shell, _, mut value) = open(1);
    let control = shown(&shell).dismiss.expect("review Dismiss");
    assert!(control.allowed);
    let intent = AppEvent::Inbox(InboxEvent::Dismiss { item: control.key });
    let mut request = one(shell.event(intent.clone()));
    assert_eq!(
        summary(&request),
        ("POST".into(), format!("{PATH}/dismiss"), Value::Null)
    );
    none(act(&mut shell, approve()));
    none(shell.answer(&mut request, reply(500, b"")));
    assert!(matches!(
        shown(&shell).dismiss.unwrap().state,
        Submission::Failed(_)
    ));
    let request = one(shell.event(intent));
    value["dismissed_ms"] = json!(5);
    let (mut refreshed, document) = split(answer(&mut shell, request, &value), PATH);
    assert_eq!(shown(&shell).status, Status::Closed);
    assert!(shown(&shell).outcome.is_none());
    shell.answer(&mut refreshed, reply(200, br#"{"reviews":[],"gaps":[]}"#));
    answer(&mut shell, document, &value);
}

fn begin(shell: &mut Shell) -> u64 {
    none(act(
        shell,
        Intent::Begin {
            quote: "A passage.\nA second line.".into(),
            start_line: 2,
            end_line: 3,
        },
    ));
    shown(shell).editor.unwrap().instance
}
fn verify(req: &Request<PortalHttp>, method: &str, suffix: &str, body: &Value) {
    assert_eq!(
        summary(req),
        (method.into(), format!("{PATH}{suffix}"), body.clone())
    );
}

#[test]
fn opening_an_unchanged_review_issues_one_list_get_and_one_document_get() {
    for route in [
        direct("peer", ID),
        Demand::Lead(key("peer", "w1")),
        Demand::Review {
            host: "peer".into(),
            id: ID.into(),
            pane: None,
        },
    ] {
        for list_first in [true, false] {
            open_route(1, route.clone(), list_first);
        }
    }
}

#[test]
fn host_confirmation_orders_automatic_and_explicit_targets_and_dismisses_only_one() {
    let mut s = portal(&json!([item("local", "w1", "review", ID, 1)]), &agents());
    let lead = Demand::Lead(key("peer", "w1"));
    let request = get(observe(&mut s, lead), "/api/hosts/peer/reviews");
    assert!(s.core.view().review.is_none());
    let selection = select(&mut s, &key("peer", "w1"));
    none(s.text(1, agent_event(selection, "w1", "native", None)));
    let rows = list(&[row("new", 1), row(ID, 1)]);
    let request = get(
        answer(&mut s, request, &rows),
        "/api/hosts/peer/reviews/new",
    );
    answer(&mut s, request, &doc("new", 1));
    assert_eq!(shown(&s).control.key.id, "new");
    let explicit = get(observe(&mut s, direct("peer", ID)), PATH);
    answer(&mut s, explicit, &doc(ID, 1));
    let old = shown(&s).control;
    assert_eq!(old.key.id, ID);
    none(observe(
        &mut s,
        Demand::Conversation {
            target: key("peer", "w1"),
            instead_of: PendingRef::Review("new".into()),
        },
    ));
    assert!(s.core.view().review.is_none());
    let effects = observe(&mut s, Demand::Lead(key("local", "w1")));
    assert!(
        requests(effects)
            .iter()
            .all(|r| r.operation.url.contains("/hosts/local/"))
    );
    assert_eq!(shown(&s).control.key.host, "local");
    none(act_at(&mut s, old, approve()));
}

#[test]
fn diff_failures_distinguish_a_missing_diff_from_a_mismatched_revision() {
    let (mut s, _, _) = open(2);
    let path = format!("{PATH}/diff?from=1&to=2");
    let mut req = get(act(&mut s, Intent::Tab(Tab::Changes)), &path);
    none(s.answer(&mut req, reply(404, b"")));
    assert!(matches!(
        shown(&s).diff,
        Some(Diff::Failed(RequestError::NotFound { .. }))
    ));
    assert_eq!(shown(&s).status, Status::Editable);
    none(act(&mut s, Intent::Tab(Tab::Plan)));
    let req = get(act(&mut s, Intent::Tab(Tab::Changes)), &path);
    none(answer(&mut s, req, &json!({"from":2,"to":3,"changes":[]})));
    assert!(matches!(
        shown(&s).diff,
        Some(Diff::Failed(RequestError::InvalidReply { .. }))
    ));
}

#[test]
fn note_and_diff_use_the_selected_revision_then_only_a_general_success_can_release_the_decision() {
    let (mut s, _, mut d) = open(2);
    let req = get(
        act(&mut s, Intent::Tab(Tab::Changes)),
        &format!("{PATH}/diff?from=1&to=2"),
    );
    answer(
        &mut s,
        req,
        &json!({"from":1,"to":2,"changes":[{"kind":"added","new":3,"old":null,"text":"A second line."}]}),
    );
    assert!(matches!(
        shown(&s).diff,
        Some(Diff::Ready { from: 1, to: 2, .. })
    ));
    none(act(&mut s, Intent::Tab(Tab::Plan)));
    let editor = begin(&mut s);
    none(act(&mut s, approve()));
    none(act(
        &mut s,
        Intent::Comment {
            editor,
            text: "Keep it".into(),
        },
    ));
    let req = one(act(&mut s, Intent::Save { editor }));
    assert_eq!(shown(&s).write, Submission::Pending);
    none(act(&mut s, Intent::Save { editor }));
    let mut annotation = json!({"id":"","revision":2,"start_line":2,"end_line":3,"quote":"A passage.\nA second line.","comment":"Keep it","images":[]});
    verify(
        &req,
        "PUT",
        "/annotations",
        &json!({"annotations":[annotation]}),
    );
    annotation["id"] = json!("host-id");
    d["annotations"] = json!([annotation]);
    none(answer(&mut s, req, &d));
    assert_eq!(shown(&s).write, Submission::Idle);
    assert_eq!(shown(&s).notes[0].id, "host-id");
    let req = one(act(
        &mut s,
        Intent::Delete {
            id: "host-id".into(),
        },
    ));
    verify(&req, "PUT", "/annotations", &json!({"annotations":[]}));
    d["annotations"] = json!([]);
    none(answer(&mut s, req, &d));
    none(act(&mut s, Intent::RequestChanges));
    none(act(
        &mut s,
        Intent::EditGeneral {
            text: "whole plan".into(),
        },
    ));
    let put = one(act(&mut s, Intent::BlurGeneral));
    verify(&put, "PUT", "/general", &json!({"general":"whole plan"}));
    none(act(&mut s, Intent::RequestChanges));
    none(act(&mut s, approve()));
    d["general"] = json!("whole plan");
    let post = one(answer(&mut s, put, &d));
    verify(&post, "POST", "/request-changes", &Value::Null);
    assert!(post.operation.body.is_empty());
    none(act(&mut s, Intent::RequestChanges));
    d["decision"] = json!({"kind":"changes_requested","message":"whole plan"});
    none(answer(&mut s, post, &d));
    assert_eq!(shown(&s).status, Status::RecordedHere);
    none(act(&mut s, approve()));
}

#[test]
fn revision_and_live_session_retire_the_read_editor_and_general_permit() {
    let (mut s, selection, _) = open(1);
    let old = shown(&s).control;
    let editor = begin(&mut s);
    let upload = one(act(
        &mut s,
        Intent::Upload {
            editor,
            files: vec![vec![0xff, 0xd8, 0xff]; 2],
        },
    ));
    let publication = inbox(&json!([item("peer", "w1", "review", ID, 2)]));
    let (r, fresh) = split(s.text(1, publication), PATH);
    assert_eq!(shown(&s).status, Status::Stale);
    none(act_at(&mut s, old, approve()));
    none(answer(&mut s, r, &list(&[row(ID, 2)])));
    let mut d = doc(ID, 2);
    none(answer(&mut s, fresh, &d));
    let replacement = begin(&mut s);
    assert_ne!(editor, replacement);
    none(answer(&mut s, upload, &json!({"path":"/store/old.jpg"})));
    assert!(shown(&s).editor.unwrap().note.images.is_empty());
    none(act(&mut s, Intent::Cancel { editor }));
    assert_eq!(shown(&s).editor.unwrap().instance, replacement);
    none(act(
        &mut s,
        Intent::Cancel {
            editor: replacement,
        },
    ));
    none(act(
        &mut s,
        Intent::EditGeneral {
            text: "captured".into(),
        },
    ));
    let put = one(act(&mut s, approve()));
    verify(&put, "PUT", "/general", &json!({"general":"captured"}));
    let (r, fresh) = split(
        s.text(1, agent_event(selection, "w1", "replacement", None)),
        PATH,
    );
    answer(&mut s, r, &list(&[row(ID, 2)]));
    answer(&mut s, fresh, &d);
    d["general"] = json!("captured");
    let (r, fresh) = split(answer(&mut s, put, &d), PATH);
    answer(&mut s, r, &list(&[row(ID, 2)]));
    answer(&mut s, fresh, &d);
    assert_eq!(shown(&s).status, Status::Editable);
}

#[test]
fn refused_and_unconfirmed_decisions_reconcile_by_get_only_and_closed_or_recorded_never_write() {
    for (status, feedback) in [
        (409, Feedback::Refused),
        (502, Feedback::Unconfirmed),
        (200, Feedback::Unconfirmed),
    ] {
        let (mut s, _, mut d) = open(1);
        none(act(
            &mut s,
            Intent::EditGeneral {
                text: "not approval notes".into(),
            },
        ));
        let put = one(act(&mut s, approve()));
        d["general"] = json!("not approval notes");
        let mut post = one(answer(&mut s, put, &d));
        verify(&post, "POST", "/approve", &json!({"notes":null}));
        let (r, fresh) = split(s.answer(&mut post, reply(status, b"{}")), PATH);
        assert_eq!(shown(&s).feedback, Some(feedback));
        none(act(&mut s, approve()));
        answer(&mut s, r, &list(&[row(ID, 1)]));
        d["decision"] = json!({"kind":"approved","notes":null});
        answer(&mut s, fresh, &d);
        assert_eq!(shown(&s).status, Status::Closed);
        none(act(&mut s, approve()));
        none(observe(&mut s, Demand::None));
        let root = serde_json::to_vec(&s.core.view().review).unwrap();
        assert_eq!(root, b"null");
        let req = get(
            observe(
                &mut s,
                Demand::RecordedReview {
                    host: "peer".into(),
                    id: ID.into(),
                },
            ),
            PATH,
        );
        d["decision"] = Value::Null;
        d["revisions"][0]["content"] = json!("x".repeat(150_000));
        answer(&mut s, req, &d);
        assert_eq!(shown(&s).status, Status::Recorded);
        assert!(shown(&s).actions.is_empty());
        none(act(&mut s, approve()));
        none(observe(&mut s, Demand::None));
        assert_eq!(serde_json::to_vec(&s.core.view().review).unwrap(), root);
    }
}

#[test]
fn a_late_save_cannot_replace_the_new_plan_draft_or_dismiss_its_editor() {
    let (mut shell, _, mut d) = open(1);
    // Introduce another review on this pane. Reconfirm the list, but keep the explicit plan.
    let list_get = get(
        shell.text(
            1,
            inbox(&json!([
                item("peer", "w1", "review", ID, 1),
                item("peer", "w1", "review", "next", 1)
            ])),
        ),
        "/api/hosts/peer/reviews",
    );
    none(answer(
        &mut shell,
        list_get,
        &list(&[row("next", 1), row(ID, 1)]),
    ));
    let editor = begin(&mut shell);
    let late = one(act(&mut shell, Intent::Save { editor }));
    d["annotations"] = summary(&late).2["annotations"].clone();
    d["annotations"][0]["id"] = json!("host-id");
    let next = get(
        observe(&mut shell, direct("peer", "next")),
        "/api/hosts/peer/reviews/next",
    );
    answer(&mut shell, next, &doc("next", 1));
    none(act(
        &mut shell,
        Intent::EditGeneral {
            text: "new draft".into(),
        },
    ));
    let replacement = begin(&mut shell);
    none(answer(&mut shell, late, &d));
    assert_eq!(shown(&shell).editor.unwrap().instance, replacement);
    assert_eq!(shown(&shell).general.as_deref(), Some("new draft"));
}

#[test]
fn list_retry_without_a_card_never_claims_absence_and_local_gaps_do_not_freeze_a_peer() {
    let mut shell = portal(&json!([]), &agents());
    let selection = select(&mut shell, &key("peer", "w1"));
    shell.text(1, agent_event(selection, "w1", "live", None));
    let req = get(
        observe(&mut shell, Demand::Lead(key("peer", "w1"))),
        "/api/hosts/peer/reviews",
    );
    answer(
        &mut shell,
        req,
        &json!({"reviews":[],"gaps":[{"host":"peer","error":"private diagnostic"}]}),
    );
    let error = shell.core.view().review_list_error.unwrap();
    assert!(shell.core.view().review.is_none());
    let req = get(
        shell.event(AppEvent::Review(Event::RetryList {
            host: error.host,
            request: error.request,
        })),
        "/api/hosts/peer/reviews",
    );
    let mut rows = list(&[row(ID, 1)]);
    rows["gaps"] = json!([{"host":"local","error":"delayed"}]);
    let req = get(answer(&mut shell, req, &rows), PATH);
    answer(&mut shell, req, &doc(ID, 1));
    assert_eq!(shown(&shell).status, Status::Editable);
    let mut put = one(act(&mut shell, approve()));
    let (list_get, doc_get) = split(shell.answer(&mut put, reply(503, b"")), PATH);
    assert_eq!(shown(&shell).feedback, Some(Feedback::Unconfirmed));
    answer(&mut shell, list_get, &rows);
    none(answer(&mut shell, doc_get, &doc(ID, 1)));
    assert_eq!(shown(&shell).status, Status::Editable);
}

#[test]
fn images_belong_to_one_editor_quote_appends_only_to_the_selected_draft() {
    let (mut s, _, _) = open(1);
    let editor = begin(&mut s);
    let image = b"\x89PNG\r\n\x1a\n".to_vec();
    let req = one(act(
        &mut s,
        Intent::Upload {
            editor,
            files: vec![image.clone(), b"invalid".to_vec()],
        },
    ));
    assert_eq!(
        req.operation.url,
        format!("{}/api/hosts/peer/attachments", test_shell::ORIGIN)
    );
    assert_eq!(req.operation.method, "POST");
    assert_eq!(req.operation.body, image);
    none(act(&mut s, Intent::Cancel { editor }));
    none(answer(&mut s, req, &json!({"path":"/store/p 1.png"})));
    assert_eq!(shown(&s).feedback, Some(Feedback::InvalidImage));
    none(act(
        &mut s,
        Intent::ShowImage {
            name: "another.png".into(),
        },
    ));
    let mut req = get(
        act(
            &mut s,
            Intent::ShowImage {
                name: "p 1.png".into(),
            },
        ),
        "/api/hosts/peer/attachments/p%201%2Epng",
    );
    none(
        s.answer(
            &mut req,
            HttpResult::Ok(
                HttpResponse::status(200)
                    .header("Content-Type", "image/png")
                    .body(image)
                    .build(),
            ),
        ),
    );
    assert_eq!(shown(&s).images.len(), 1);
    let draft = s.core.view().message_draft.unwrap();
    none(s.event(AppEvent::EditMessageDraft {
        target: draft.target,
        generation: draft.generation,
        text: "Existing".into(),
    }));
    assert!(shown(&s).actions.contains(&Actions::Quote));
    none(act(&mut s, Intent::Quote { editor }));
    assert!(shown(&s).editor.is_none());
    assert_eq!(
        s.core.view().message_draft.unwrap().text,
        "Existing\n\n> A passage.\n> A second line.\n(plan lines 2–3)"
    );
    assert!(shown(&s).notes.is_empty());
    assert!(shown(&s).images.is_empty());
    assert!(shown(&s).actions.contains(&Actions::Annotate));
}

#[test]
fn a_quote_keeps_the_note_when_the_review_agents_draft_is_unwritable() {
    use dogsled_contract::live::{ConversationCursor, ConversationUpdate};

    let (mut shell, selection, _) = open(1);
    let editor = begin(&mut shell);
    none(act(
        &mut shell,
        Intent::Comment {
            editor,
            text: "Keep me".into(),
        },
    ));
    let note = shown(&shell).editor.unwrap();
    let board = |revision, reachable| {
        let mut snapshot = test_shell::snapshot("serve", revision);
        let peer = &mut snapshot.board.as_mut().unwrap().hosts[0];
        peer.label = "peer".into();
        peer.reachable = reachable;
        snapshot.agents = Some(serde_json::from_value(agents()).unwrap());
        test_shell::portal_snapshot(snapshot)
    };
    none(shell.text(1, board(2, false)));
    assert_eq!(shown(&shell).status, Status::Stale);
    assert!(!shown(&shell).actions.contains(&Actions::Quote));
    none(act(&mut shell, Intent::Quote { editor }));
    assert_eq!(shown(&shell).editor.as_ref(), Some(&note));

    let (list_get, doc_get) = split(shell.text(1, board(3, true)), PATH);
    none(answer(&mut shell, list_get, &list(&[row(ID, 1)])));
    none(answer(&mut shell, doc_get, &doc(ID, 1)));
    assert!(shown(&shell).actions.contains(&Actions::Quote));

    // The conversation has already switched occupants; the agent detail has not.
    none(shell.text(
        1,
        test_shell::conversation(
            selection,
            ConversationUpdate::Reset {
                session: "replacement".into(),
                cursor: ConversationCursor {
                    token: "next".into(),
                    revision: 1,
                },
                truncated: false,
                turns: vec![],
            },
        ),
    ));
    assert_eq!(shown(&shell).status, Status::Editable);
    assert!(!shown(&shell).actions.contains(&Actions::Quote));
    none(act(&mut shell, Intent::Quote { editor }));
    assert_eq!(shown(&shell).editor, Some(note));
    assert!(shell.core.view().message_draft.unwrap().text.is_empty());
}
