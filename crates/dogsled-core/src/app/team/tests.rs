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
        {"item_id":"w","kind":"agent","address":{"host":"peer","pane":"w1"},"name":"Worker","state":"working"},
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
fn home(s: &mut Shell) {
    none(s.event(AppEvent::Home(home::Event::Observe {
        list_visible: true,
        detail_host: None,
    })));
    none(observe(s, Region::Home));
}
fn card(s: &Shell) -> CardActions {
    s.core
        .view()
        .home
        .unwrap()
        .list
        .unwrap()
        .decisions
        .remove(0)
        .actions
        .unwrap()
}
fn drop_it(s: &mut Shell, id: u64) -> Vec<Effect> {
    event(s, Event::DropRecorded { card_instance: id })
}
fn start(s: &mut Shell, id: u64, nonce: Vec<u8>) -> Vec<Effect> {
    event(
        s,
        Event::HaveLeadLand {
            card_instance: id,
            request_nonce: nonce,
        },
    )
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
        Some(crate::app::review::Key {
            host: "local".into(),
            id: "r".into()
        })
    );
}
#[test]
fn drop_rechecks_the_exact_card_and_stops_at_the_first_refusal() {
    let (mut s, mut f) = open();
    home(&mut s);
    let stale = card(&s).instance;
    f.repository_decisions.as_mut().unwrap()[0].branches[1].item = Some("replacement".into());
    none(publish(&mut s, &mut f));
    none(drop_it(&mut s, stale));
    let id = card(&s).instance;
    f.board.as_mut().unwrap().hosts[1].reachable = false;
    none(publish(&mut s, &mut f));
    assert_eq!(id, card(&s).instance);
    let mut first = one(drop_it(&mut s, id));
    none(drop_it(&mut s, id));
    none(start(&mut s, id, vec![1; 16]));
    assert_eq!(
        summary(&first),
        (
            "POST".into(),
            "/api/branches/drop".into(),
            json!({"host":"local","item":"i1","branch":"one"})
        )
    );
    f.repository_decisions.as_mut().unwrap()[0]
        .branches
        .remove(0);
    none(publish(&mut s, &mut f));
    let mut second = one(s.answer(&mut first, reply(200, br#"{"branch":"one","discarded":7}"#)));
    assert_eq!(
        summary(&second),
        (
            "POST".into(),
            "/api/branches/drop".into(),
            json!({"host":"local","item":"replacement","branch":"two"})
        )
    );
    none(s.answer(&mut second, reply(409, b"")));
    let progress = card(&s).drop_progress.unwrap();
    assert_eq!(progress.status, DropStatus::Refused);
    assert!(matches!(progress.failure, Some(DropFailure::Conflict(_))));
    assert_eq!(progress.confirmed, ["one on local"]);
    assert_eq!(progress.branch.as_deref(), Some("two on local"));
    assert_eq!(progress.unattempted, ["three on local"]);
}
#[test]
fn only_the_accepted_service_id_can_bind_the_opening_once() {
    let (mut s, mut f) = open();
    home(&mut s);
    let id = card(&s).instance;
    let mut post = one(start(&mut s, id, vec![4; 16]));
    let handle = card(&s).start.unwrap();
    let receipt = |id: &str, revision: u64, state: &str, pane: &str| json!({"id":id,"revision":revision,"state":state,"address":{"host":"peer","pane":pane},"created_ms":0});
    let show = |s: &Shell| match s.core.view().team.unwrap() {
        TeamView::Start(v) => v,
        _ => panic!("displayed start"),
    };
    none(observe(&mut s, Region::Start(handle)));
    f.lead_starts = Some(
        serde_json::from_value(json!([
            receipt("different", 5, "ready", "lead"),
            receipt("service", 1, "ready", "wrong")
        ]))
        .unwrap(),
    );
    none(publish(&mut s, &mut f));
    none(
        s.answer(
            &mut post,
            reply(
                202,
                receipt("service", 2, "dispatching", "launch")
                    .to_string()
                    .as_bytes(),
            ),
        ),
    );
    assert_eq!(show(&s).phase, StartPhase::Dispatching);
    assert_eq!(show(&s).bound, None);
    f.lead_starts =
        Some(serde_json::from_value(json!([receipt("service", 3, "ready", "new")])).unwrap());
    none(publish(&mut s, &mut f));
    assert_eq!(show(&s).bound, Some(key("peer", "new")));
    f.lead_starts =
        Some(serde_json::from_value(json!([receipt("service", 4, "ready", "elsewhere")])).unwrap());
    none(publish(&mut s, &mut f));
    assert_eq!(show(&s).bound, Some(key("peer", "new")));
    home(&mut s);
    let Some(TeamView::Home { starts, .. }) = s.core.view().team else {
        panic!()
    };
    assert_eq!(
        starts.iter().map(|p| p.handle).collect::<Vec<_>>(),
        [handle]
    );
    f.agents
        .as_mut()
        .unwrap()
        .push(serde_json::from_value(json!({"host":"peer","pane":"new","state":"idle"})).unwrap());
    none(publish(&mut s, &mut f));
    assert!(matches!(s.core.view().team,Some(TeamView::Home{starts,..}) if starts.is_empty()));
}

#[test]
fn a_lost_start_posts_once_and_cannot_bind_by_repository_or_nonce() {
    let (mut s, mut f) = open();
    home(&mut s);
    let id = card(&s).instance;
    none(start(&mut s, id, vec![]));
    let id = card(&s).instance;
    let mut r = one(start(&mut s, id, vec![0xab; 16]));
    none(start(&mut s, id, vec![0xcd; 16]));
    assert_eq!(
        summary(&r),
        (
            "POST".into(),
            "/api/leads".into(),
            json!({"repo":"o/r","prompt":"Review these unled branches in github.com/o/r. Land them if their changes are still needed, or drop them if they are not.\n\n- one on local: 1 commit\n- two on local: 2 commits\n- three on local: 3 commits\n"})
        )
    );
    let keys: Vec<_> = r
        .operation
        .headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("idempotency-key"))
        .map(|h| h.value.clone())
        .collect();
    assert_eq!(keys, ["ab".repeat(16)]);
    let handle = card(&s).start.unwrap();
    none(observe(&mut s, Region::Start(handle)));
    none(s.answer(
        &mut r,
        crux_http::protocol::HttpResult::Err(crux_http::HttpError::Timeout),
    ));
    f.lead_starts=Some(serde_json::from_value(json!([{"id":keys[0],"revision":2,"state":"ready","address":{"host":"local","pane":"lead"},"created_ms":0}])).unwrap());
    none(publish(&mut s, &mut f));
    let Some(TeamView::Start(view)) = s.core.view().team else {
        panic!()
    };
    assert_eq!(view.phase, StartPhase::NotConfirmed);
    assert!(view.bound.is_none());
    home(&mut s);
    let id = card(&s).instance;
    none(start(&mut s, id, vec![3; 16]));
}
