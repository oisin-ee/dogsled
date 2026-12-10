//! Exercise the real event reducer, live publications, and typed HTTP effects.
use super::*;
use crate::{
    app::{
        inbox::tests::{agent_event, agents, key, one, portal, requests, select, summary},
        thread,
    },
    test_shell::{self, Shell, reply},
};
use dogsled_contract::PortalSnapshot;
use serde_json::{Value, json};

fn fixture() -> PortalSnapshot {
    let mut s = test_shell::snapshot("serve", 2);
    s.agents = Some(
        serde_json::from_value(json!([
            {"host":"local","pane":"lead","state":"working","repository":"github.com/o/r"},
            {"host":"peer","pane":"lead","state":"idle","repository":"github.com/o/r"},
            {"host":"peer","pane":"w1","state":"working","repository":"github.com/o/r"},
            {"host":"local","pane":"w1","state":"idle","repository":"github.com/o/r"}
        ]))
        .unwrap(),
    );
    let board = s.board.as_mut().unwrap();
    let mut peer = board.hosts[0].clone();
    peer.label = "peer".into();
    board.hosts.push(peer);
    board.repos[0].rows.clear();
    board.repos[0].todos=serde_json::from_value(json!([{"session":"tasks","pane":"lead","revision":1,"current":"Review work","sections":[
        {"status":"completed","count":8,"items":[{"status":"completed","text":"First","unit":null,"review":false,"children":[]},{"status":"completed","text":"Last","unit":null,"review":false,"children":[]}]},
        {"status":"in_progress","count":2,"items":[{"status":"in_progress","text":"Inspect","unit":"w","review":false,"description":"Read the change","children":[]}]}
    ]}])).unwrap();
    s.lead_teams=Some(serde_json::from_value(json!([
        {"lead_id":"a","host":"local","pane":"lead","address":{"host":"local","pane":"lead"},"members":[
        {"item_id":"w","kind":"agent","address":{"host":"peer","pane":"w1"},"name":"Worker","state":"working","profile_role":"writer"},
        {"item_id":"closed","kind":"agent","name":"Old","state":"closed"},
        {"item_id":"j","kind":"job","address":{"host":"local","pane":"job"},"name":"Cmd","state":"ended"},
        {"item_id":"q","kind":"agent","name":"Help","state":"blocked"}],"receipts":[]},
        {"lead_id":"b","host":"peer","pane":"lead","address":{"host":"peer","pane":"lead"},"members":[{"item_id":"other","kind":"agent","address":{"host":"local","pane":"w1"},"name":"Other","state":"working"}],"receipts":[]}
    ])).unwrap());
    let row = |id: &str, member: Option<&str>, number: u64, title: &str, url: &str| json!({"lead_id":id,"member_id":member,"number":number,"title":title,"url":url,"state":"merged","checks":"success","head_repository":"o/r","head_ref":"topic","head_oid":"abc","base_ref":"main"});
    let sample = |ms, rows: Value| json!({"repository":"o/r","revision":1,"availability":"available","fetched_ms":ms,"pulls":rows});
    s.pull_requests = Some(
        serde_json::from_value(json!({"repositories":[
            sample(1, json!([row("a",Some("w"),9,"Old","https://github.com/o/r/pull/9"),
                row("b",None,10,"Other lead","https://github.com/o/r/pull/10")])),
            sample(2,json!([row("a",Some("w"),9,"New","https://github.com/o/r/pull/9"),
                row("a",None,1,"Lead","http://example.test/1")]))
        ]}))
        .unwrap(),
    );
    s.repository_decisions = Some(
        serde_json::from_value(json!([{
            "repository":"github.com/o/r", "branches":[
                {"host":"local","item":"i1","name":"one","ahead":1},
                {"host":"local","item":"i2","name":"two","ahead":2},
                {"host":"local","item":"i3","name":"three","ahead":3}]
        }]))
        .unwrap(),
    );
    s
}
fn publish(s: &mut Shell, f: &mut PortalSnapshot) -> Vec<Effect> {
    f.revision += 1;
    s.text(1, test_shell::portal_snapshot(f.clone()))
}
fn event(s: &mut Shell, e: Event) -> Vec<Effect> {
    s.event(AppEvent::Team(e))
}
fn observe(s: &mut Shell, region: Region) -> Vec<Effect> {
    event(s, Event::Observe { region })
}
fn panel(s: &mut Shell, t: &AgentKey, panel: Panel) -> Vec<Effect> {
    observe(
        s,
        Region::Detail {
            target: t.clone(),
            panel,
        },
    )
}
fn body(s: &Shell) -> Body {
    let Some(TeamView::Detail { body, .. }) = s.core.view().team else {
        panic!("detail expected")
    };
    body
}
fn none(e: Vec<Effect>) {
    assert!(requests(e).is_empty(), "no request")
}
fn open() -> (Shell, PortalSnapshot) {
    let mut s = portal(&json!([]), &agents());
    let mut f = fixture();
    none(publish(&mut s, &mut f));
    (s, f)
}
fn leftovers(s: &Shell) -> Option<Leftovers> {
    s.core.view().home.unwrap().bar.leftovers
}
fn row(s: &Shell, branch: &str) -> Leftover {
    leftovers(s)
        .unwrap()
        .rows
        .into_iter()
        .find(|r| r.branch == branch)
        .unwrap()
}
#[test]
fn a_wide_detail_keeps_its_tab_and_shows_team_and_todos() {
    let (mut shell, _) = open();
    let target = key("local", "lead");
    select(&mut shell, &target);
    none(observe(
        &mut shell,
        Region::WideDetail {
            target: target.clone(),
            panel: Panel::Chat,
        },
    ));
    assert!(matches!(body(&shell), Body::Chat));
    let side = shell.core.view().team_side_panel.expect("side panel");
    assert_eq!(side.target, target);
    assert!(!side.todos.sections.is_empty());
    assert_eq!(side.now.running_workers, Some(1));
    assert!(
        side.members
            .groups
            .iter()
            .flat_map(|g| &g.rows)
            .any(|r| r.role == MemberRole::Writer && r.kind == "Writer")
    );
    none(panel(&mut shell, &target, Panel::Chat));
    assert!(shell.core.view().team_side_panel.is_none());
}

#[test]
fn a_leftover_starts_one_lead_on_the_branch_host() {
    let (mut shell, _) = open();
    let start = Event::LandLeftover {
        instance: row(&shell, "one").instance,
        request_nonce: vec![0x31; 16],
    };
    let post = one(event(&mut shell, start.clone()));
    let (method, path, body) = summary(&post);
    assert_eq!((method.as_str(), path.as_str()), ("POST", "/api/leads"));
    assert_eq!(body["repo"], "o/r");
    assert_eq!(body["host"], "local");
    assert!(
        body["prompt"]
            .as_str()
            .is_some_and(|s| s.contains("\"one\""))
    );
    let row = row(&shell, "one");
    assert!(row.land.start.is_some());
    assert!(!row.can_drop && !row.land.enabled);
    none(event(&mut shell, start));
}

fn drop_it(s: &mut Shell, instance: u64) -> Vec<Effect> {
    event(s, Event::DropLeftover { instance })
}

#[test]
fn selected_workers_resolve_only_their_lead_and_hidden_history_stays_private() {
    let (mut s, mut f) = open();
    let t = key("peer", "w1");
    select(&mut s, &t);
    none(panel(&mut s, &t, Panel::Team));
    let Body::Team(team) = body(&s) else { panic!() };
    let groups: Vec<_> = team
        .groups
        .iter()
        .map(|g| {
            (
                g.label.as_str(),
                g.rows
                    .iter()
                    .map(|r| (r.id.as_str(), r.address.clone()))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(
        groups,
        vec![
            ("Needs you", vec![("q", None)]),
            ("Working", vec![("w", Some(t.clone()))]),
            ("Done", vec![("closed", None)]),
            ("Ended", vec![("j", None)])
        ]
    );
    none(panel(&mut s, &t, Panel::Pulls));
    let Body::Pulls(pr) = body(&s) else { panic!() };
    assert_eq!(
        pr.rows
            .iter()
            .map(|r| (&*r.title, r.link.as_deref(), &*r.attribution))
            .collect::<Vec<_>>(),
        vec![
            ("Lead", None, "The lead · Checks pass"),
            (
                "New",
                Some("https://github.com/o/r/pull/9"),
                "Worker · Checks pass"
            )
        ]
    );
    none(panel(&mut s, &t, Panel::Todos));
    let Body::Todos(todos) = body(&s) else {
        panic!("local lead todos")
    };
    assert_eq!((todos.completed, todos.total), (Some(8), Some(10)));
    assert_eq!(
        todos.sections[0].rows[0].line.worker.as_deref(),
        Some("Worker")
    );
    assert_eq!(todos.sections[1].rows[0].line.text, "Last");
    let other = key("local", "w1");
    select(&mut s, &other);
    none(panel(&mut s, &other, Panel::Todos));
    assert!(
        matches!(body(&s),Body::Todos(todos) if todos.total==Some(0) && todos.sections.is_empty())
    );
    none(panel(&mut s, &other, Panel::Pulls));
    let Body::Pulls(pr) = body(&s) else { panic!() };
    assert_eq!(pr.rows.iter().map(|r| r.number).collect::<Vec<_>>(), [10]);
    none(observe(&mut s, Region::Hidden));
    let size = bincode::serialized_size(&s.core.view()).unwrap();
    let t = &mut f.lead_teams.as_mut().unwrap()[0];
    t.members.extend(vec![t.members[0].clone(); 2000]);
    none(publish(&mut s, &mut f));
    assert_eq!(bincode::serialized_size(&s.core.view()).unwrap(), size);
}
#[test]
fn file_capture_serves_header_and_body_and_decision_reads_have_distinct_windows() {
    let (mut s, mut f) = open();
    let t = key("peer", "w1");
    let selection = select(&mut s, &t);
    none(s.text(1, agent_event(selection, "w1", "native", None)));
    let header = thread::Event::Observe {
        target: Some(t.clone()),
        regions: vec![thread::Region::Header],
    };
    let mut files = one(s.event(AppEvent::Thread(header)));
    assert_eq!(summary(&files).1, "/api/agents/peer/w1/files");
    none(panel(&mut s, &t, Panel::Files));
    none(s.answer(&mut files,reply(200,br#"{"current":{"root":"/r","head":{"branch":"main"},"entries":[{"path":{"text":"both"},"change":{"ordinary":{"index":"A","worktree":"M"}}}],"captured_ms":100}}"#)));
    let header = s.core.view().thread.unwrap().header.unwrap();
    assert_eq!(header.files, Some(1));
    assert_eq!(header.pulls, Some(2));
    let Body::Files(view) = body(&s) else {
        panic!()
    };
    assert_eq!(
        view.groups
            .iter()
            .map(|g| (&*g.label, &*g.rows[0].code))
            .collect::<Vec<_>>(),
        [("Staged", "A"), ("Unstaged", "M")]
    );
    let mut refresh = one(s.text(1, agent_event(selection, "w1", "native", None)));
    none(s.answer(&mut refresh, reply(502, b"")));
    let Body::Files(view) = body(&s) else {
        panic!()
    };
    assert!(view.notice.unwrap().contains("Last read at 100"));
    assert_eq!(view.groups.len(), 2);
    none(s.event(AppEvent::Thread(thread::Event::Observe {
        target: None,
        regions: vec![],
    })));
    let mut old = one(panel(&mut s, &t, Panel::Decisions));
    assert_eq!(
        summary(&old),
        (
            "GET".into(),
            "/api/agents/peer/w1/decisions".into(),
            Value::Null
        )
    );
    none(panel(&mut s, &t, Panel::Chat));
    let mut before = one(panel(&mut s, &t, Panel::Decisions));
    none(s.answer(&mut old, reply(401, b"")));
    let mut session = one(s.text(1, agent_event(selection, "w1", "replacement", None)));
    none(s.answer(&mut before, reply(403, b"")));
    f.board.as_mut().unwrap().hosts[1].reachable = false;
    none(publish(&mut s, &mut f));
    let Body::Decisions(view) = body(&s) else {
        panic!()
    };
    assert_eq!(
        view.notice.as_deref(),
        Some("Waiting for peer to load decisions.")
    );
    f.board.as_mut().unwrap().hosts[1].reachable = true;
    let mut current = one(publish(&mut s, &mut f));
    none(s.answer(&mut session, reply(401, b"")));
    none(s.answer(&mut current,reply(200,br#"{"decisions":[{"id":"d","host":"local","pane":"w1","source":"plan","title":"Plan","created_ms":1,"decision":"ok","why":"fits","review":"r"}],"gaps":[]}"#)));
    let Body::Decisions(view) = body(&s) else {
        panic!()
    };
    assert_eq!(view.rows[0].author, "worker w1");
    assert_eq!(
        view.rows[0].plan,
        Some(crate::app::ask::AskKey {
            host: "local".into(),
            id: "r".into()
        })
    );
}
#[test]
fn a_drop_sends_only_the_displayed_row_and_a_refusal_can_be_retried() {
    let (mut s, mut f) = open();
    let shown = row(&s, "one");
    assert_eq!(leftovers(&s).unwrap().label, "3 leftover branches");
    assert_eq!(
        (
            shown.label.as_str(),
            shown.repository.as_str(),
            shown.detail.as_str()
        ),
        ("r", "github.com/o/r", "local · 1 commit · PR not observed")
    );
    assert!(shown.can_drop && shown.status.is_none());
    // A row whose facts changed has a new instance; the old one sends nothing.
    let stale = row(&s, "two").instance;
    f.repository_decisions.as_mut().unwrap()[0].branches[1].item = Some("replacement".into());
    none(publish(&mut s, &mut f));
    none(drop_it(&mut s, stale));
    // Only a current host can drop its branch.
    f.board.as_mut().unwrap().hosts[0].reachable = false;
    none(publish(&mut s, &mut f));
    let unreachable = row(&s, "one");
    assert!(!unreachable.can_drop);
    assert_eq!(
        unreachable.status.as_deref(),
        Some("Drop is unavailable until local is current.")
    );
    none(drop_it(&mut s, unreachable.instance));
    f.board.as_mut().unwrap().hosts[0].reachable = true;
    none(publish(&mut s, &mut f));
    let id = row(&s, "one").instance;
    let mut first = one(drop_it(&mut s, id));
    none(drop_it(&mut s, id));
    assert_eq!(
        summary(&first),
        (
            "POST".into(),
            "/api/branches/drop".into(),
            json!({"host":"local","item":"i1","branch":"one"})
        )
    );
    assert!(row(&s, "one").dropping);
    none(s.answer(&mut first, reply(200, br#"{"branch":"one","discarded":7}"#)));
    let dropped = row(&s, "one");
    assert_eq!(dropped.status.as_deref(), Some("Dropped."));
    assert!(!dropped.can_drop);
    f.repository_decisions.as_mut().unwrap()[0]
        .branches
        .remove(0);
    none(publish(&mut s, &mut f));
    assert_eq!(leftovers(&s).unwrap().label, "2 leftover branches");
    let id = row(&s, "two").instance;
    let mut second = one(drop_it(&mut s, id));
    assert_eq!(
        summary(&second).2,
        json!({"host":"local","item":"replacement","branch":"two"})
    );
    none(s.answer(&mut second, reply(409, b"")));
    let refused = row(&s, "two");
    assert!(matches!(refused.failure, Some(DropFailure::Conflict(_))));
    assert!(refused.can_drop, "a refusal can be retried");
    f.repository_decisions = Some(Vec::new());
    none(publish(&mut s, &mut f));
    assert_eq!(leftovers(&s), None);
}
