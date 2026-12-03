//! Home on a real core with real portal and inbox frames.

use dogsled_contract::{
    PortalAvailability, PortalEvent, PortalSnapshot, PortalStatus,
    agents::{Role, Source, Turn},
    live::{ConversationCursor, ConversationUpdate, ServerFrame},
};
use serde_json::{Value, json};

use super::{
    CheckState, Event, HomeList, HomeView, HostStatus, ListState, LiveStatus, NeedKind, NeedsBadge,
    NoticeKind, Pip, Progress, ReceiptKey, Unread,
};
use crate::{
    app::{AgentKey, Effect, Event as AppEvent},
    test_shell::{self, Shell, conversation, http, reply, writes},
};

/// A board host. The local host's ID is `local`, as `dogsled serve` publishes it.
fn host(label: &str, reachable: bool, busy: Option<f64>) -> Value {
    let id = if label == "local" {
        "local".to_owned()
    } else {
        format!("{label}-id")
    };
    json!({"host_id": id, "label": label, "service": "up",
           "reachable": reachable, "busy": busy, "cores": 8, "eligible": reachable,
           "sampled_ms": 1_000, "retry_ms": 9_500})
}

fn agent(host: &str, pane: &str, extra: &Value) -> Value {
    let mut agent = json!({"host": host, "pane": pane, "state": "idle"});
    if let (Some(agent), Some(extra)) = (agent.as_object_mut(), extra.as_object()) {
        agent.extend(extra.clone());
    }
    agent
}

fn item(host: &str, pane: &str, kind: &str, id: &str, age_ms: u64) -> Value {
    json!({"host": host, "pane": pane, "kind": kind, "id": id, "title": format!("{kind} {id}"),
           "agent_title": null, "repository": null, "age_ms": age_ms})
}

/// A snapshot of `hosts`, board `repos`, `agents` and `teams`.
fn snapshot(revision: u64, hosts: &Value, repos: &Value, agents: &Value, teams: &Value) -> String {
    let mut snapshot: PortalSnapshot = test_shell::snapshot("serve", revision);
    snapshot.board = Some(
        serde_json::from_value(json!({"hosts": hosts, "repos": repos, "generated_ms": 1}))
            .expect("a board"),
    );
    snapshot.agents = Some(serde_json::from_value(agents.clone()).expect("agents"));
    snapshot.lead_teams = Some(serde_json::from_value(teams.clone()).expect("teams"));
    test_shell::portal_snapshot(snapshot)
}

fn inbox(items: &Value, gaps: &Value) -> String {
    let count = items.as_array().map_or(0, Vec::len);
    test_shell::text(&ServerFrame::Inbox {
        result: Ok(
            serde_json::from_value(json!({"count": count, "items": items, "gaps": gaps}))
                .expect("an inbox"),
        ),
    })
}

/// An admitted portal that shows the Home list, with socket 1 open.
fn shown() -> Shell {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.event(AppEvent::Home(Event::Observe {
        list_visible: true,
        detail_host: None,
    }));
    shell.opened(1);
    shell
}

fn home(shell: &Shell) -> HomeView {
    shell.core.view().home.expect("Home at the portal")
}

fn list(shell: &Shell) -> HomeList {
    home(shell).list.expect("the observed list")
}

fn key(host: &str, pane: &str) -> AgentKey {
    AgentKey {
        host: host.into(),
        pane: pane.into(),
    }
}

#[test]
fn the_same_pane_on_two_hosts_is_two_leads_and_each_item_finds_its_own_host() {
    let mut shell = shown();
    let hosts = json!([
        host("local", true, Some(2.0)),
        host("peer", true, Some(1.0))
    ]);
    let agents = json!([
        agent(
            "local",
            "w1",
            &json!({"name": "local lead", "repository": "github.com/o/zeta"})
        ),
        agent(
            "peer",
            "w1",
            &json!({"name": "peer lead", "repository": "github.com/o/Alpha"})
        ),
    ]);
    shell.text(1, snapshot(1, &hosts, &json!([]), &agents, &json!([])));
    shell.text(
        1,
        inbox(
            &json!([item("peer", "w1", "question", "q1", 0)]),
            &json!([]),
        ),
    );
    let list = list(&shell);
    let rows: Vec<(String, &str)> = list
        .repos
        .iter()
        .flat_map(|repo| {
            repo.rows
                .iter()
                .map(move |row| (row.key.host.clone(), repo.label.as_str()))
        })
        .collect();
    assert_eq!(
        rows,
        [("peer".into(), "Alpha"), ("local".into(), "zeta")],
        "two leads, by case-folded repository name"
    );
    assert_eq!(list.needs.len(), 1);
    assert_eq!(
        list.needs[0].owner,
        key("peer", "w1"),
        "never the local pane"
    );
    assert_eq!(list.needs[0].items[0].kind, NeedKind::Question);
    assert_eq!(list.needs_badge, NeedsBadge::Exact(1));
    assert_eq!(home(&shell).bar.need_count, Some(1));
}

#[test]
fn a_worker_request_rolls_up_under_its_lead_and_the_lead_keeps_its_row() {
    let mut shell = shown();
    let agents = json!([
        agent(
            "local",
            "lead",
            &json!({"name": "core lead", "ending": "waiting", "state": "working"})
        ),
        agent(
            "local",
            "worker",
            &json!({"name": "u-123", "launch": "confirmed"})
        ),
        agent(
            "local",
            "other",
            &json!({"name": "unowned", "launch": "confirmed"})
        ),
    ]);
    let teams = json!([{"lead_id": "L1", "host": "local", "address": {"host": "local", "pane": "lead"},
        "members": [
            {"item_id": "i1", "kind": "agent", "address": {"host": "local", "pane": "worker"},
             "name": "worker", "state": "working", "branch": null, "closed_ms": null},
            {"item_id": "i2", "kind": "job", "address": null, "name": "job",
             "state": "working", "branch": null, "closed_ms": null},
            {"item_id": "i3", "kind": "agent", "address": null, "name": "gone",
             "state": "dropped", "branch": null, "closed_ms": null}],
        "receipts": []}]);
    shell.text(
        1,
        snapshot(
            1,
            &json!([host("local", true, None)]),
            &json!([]),
            &agents,
            &teams,
        ),
    );
    shell.text(
        1,
        inbox(
            &json!([
                item("local", "lead", "review", "r1", 90_000),
                item("local", "worker", "question", "q1", 1_000),
                item("local", "other", "blocked", "b1", 500),
            ]),
            &json!([]),
        ),
    );
    let list = list(&shell);
    let rows: Vec<&AgentKey> = list
        .repos
        .iter()
        .flat_map(|repo| &repo.rows)
        .map(|row| &row.key)
        .collect();
    assert_eq!(
        rows,
        [&key("local", "lead")],
        "workers are not leads; the lead stays"
    );
    let lead = &list.repos[0].rows[0];
    assert_eq!(lead.lead_id.as_deref(), Some("L1"));
    assert_eq!(
        lead.pips,
        [Pip::NeedsYou, Pip::Running],
        "member order, dropped omitted"
    );
    assert_eq!(
        list.needs.len(),
        1,
        "an unowned worker's item makes no lead"
    );
    let card = &list.needs[0];
    assert_eq!(card.owner, key("local", "lead"));
    assert!(card.worker, "the newest item targets the worker");
    let titles: Vec<&str> = card.items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["question q1", "review r1"], "increasing age");
    assert_eq!(
        card.items
            .iter()
            .map(|item| item.age.as_str())
            .collect::<Vec<_>>(),
        ["now", "1 m"]
    );
    // The clock relabels ages from the inbox's arrival; it does not re-sort.
    shell.event(AppEvent::Home(Event::Clock { now_ms: 10_000 }));
    shell.text(
        1,
        inbox(
            &json!([
                item("local", "worker", "question", "q1", 1_000),
                item("local", "lead", "review", "r1", 90_000)
            ]),
            &json!([]),
        ),
    );
    shell.event(AppEvent::Home(Event::Clock {
        now_ms: 10_000 + 3_600_000,
    }));
    let ages: Vec<String> = list_ages(&shell);
    assert_eq!(ages, ["1 h", "1 h"]);
    assert_eq!(home(&shell).bar.working, Some(1));
    assert_eq!(home(&shell).bar.idle, Some(2));
}

fn list_ages(shell: &Shell) -> Vec<String> {
    list(shell).needs[0]
        .items
        .iter()
        .map(|item| item.age.clone())
        .collect()
}

#[test]
fn partial_paused_and_delayed_are_different_states() {
    let mut shell = shown();
    let hosts = json!([
        host("local", true, Some(4.0)),
        host("peer", false, Some(6.0)),
        host("mac", true, None)
    ]);
    let agents = json!([agent("local", "w1", &json!({"name": "lead"}))]);
    shell.text(1, snapshot(1, &hosts, &json!([]), &agents, &json!([])));
    let items = json!([item("local", "w1", "question", "q1", 0)]);
    // Delayed: a peer is unreachable, the inbox is complete.
    shell.text(1, inbox(&items, &json!([])));
    let view = home(&shell);
    assert_eq!(view.bar.live, LiveStatus::Delayed(vec!["peer".into()]));
    assert_eq!(
        view.bar.need_count,
        Some(1),
        "a delayed host alone is not partial"
    );
    let status: Vec<HostStatus> = view.hosts.iter().map(|host| host.status).collect();
    assert_eq!(
        status,
        [HostStatus::Live, HostStatus::Delayed, HostStatus::Live]
    );
    assert_eq!(
        view.hosts[1].reading.map(|reading| reading.percent),
        Some(75)
    );
    assert_eq!(
        view.hosts[2].reading, None,
        "unknown CPU is unknown, never 0"
    );
    assert!(
        view.list
            .as_ref()
            .is_some_and(|list| list.notices.is_empty())
    );
    // Partial: the delayed peer's gap goes on its meter; another host's gap is a notice.
    shell.text(
        1,
        inbox(&items, &json!([{"host": "peer", "error": "timeout"}])),
    );
    let list_now = list(&shell);
    assert_eq!(list_now.needs_badge, NeedsBadge::Partial(Some(1)));
    assert!(
        list_now.notices.is_empty(),
        "the delayed host's gap is on its meter"
    );
    assert_eq!(
        home(&shell).bar.need_count,
        None,
        "no definitive count when partial"
    );
    shell.text(
        1,
        inbox(&items, &json!([{"host": "mac", "error": "refused"}])),
    );
    let kinds: Vec<NoticeKind> = list(&shell)
        .notices
        .iter()
        .map(|notice| notice.kind)
        .collect();
    assert_eq!(kinds, [NoticeKind::InboxHosts]);
    // Paused: one status for everything; lanes keep their rows, tagged stale.
    shell.text(
        1,
        test_shell::text(&ServerFrame::Portal {
            event: PortalEvent::Status(PortalStatus {
                observation: PortalAvailability::Unavailable,
                error: "observer down".into(),
            }),
        }),
    );
    let view = home(&shell);
    assert_eq!(view.bar.live, LiveStatus::Paused);
    assert_eq!(view.bar.need_count, None);
    assert_eq!(view.bar.fleet, None, "the switch is unknown while paused");
    assert!(
        view.hosts
            .iter()
            .all(|host| host.status == HostStatus::Paused)
    );
    let paused = view.list.expect("a list");
    assert!(paused.notices.is_empty(), "a pause suppresses lane alerts");
    assert_eq!(paused.needs_badge, NeedsBadge::Partial(Some(1)));
    assert!(paused.repos[0].rows[0].stale);
}

#[test]
fn not_received_differs_from_empty_and_a_missing_board_keeps_the_retained_one() {
    let mut shell = shown();
    let before = home(&shell);
    assert_eq!(before.bar.working, None, "the inventory has not arrived");
    let loading = before.list.expect("a list");
    assert_eq!(loading.state, ListState::Loading);
    assert_eq!(loading.lead_count, None);
    let hosts = json!([host("local", true, Some(1.0))]);
    shell.text(1, snapshot(1, &hosts, &json!([]), &json!([]), &json!([])));
    let empty = list(&shell);
    assert_eq!(empty.state, ListState::Empty, "observed empty");
    assert_eq!(empty.lead_count, Some(0));
    assert_eq!(home(&shell).bar.working, Some(0));
    let agents = json!([agent("local", "w1", &json!({"said": "Merged #12"}))]);
    shell.text(1, snapshot(2, &hosts, &json!([]), &agents, &json!([])));
    // The next snapshot omits the board: its last value stays, its lane is unavailable.
    let mut missing = test_shell::snapshot("serve", 3);
    missing.board = None;
    missing.agents = Some(serde_json::from_value(agents).expect("agents"));
    shell.text(1, test_shell::portal_snapshot(missing));
    let view = home(&shell);
    assert_eq!(
        view.hosts.len(),
        1,
        "the retained board still has its meter"
    );
    let kept = view.list.expect("a list");
    assert_eq!(kept.state, ListState::Populated);
    assert_eq!(kept.repos[0].rows[0].secondary, "Merged #12");
    assert_eq!(kept.notices[0].kind, NoticeKind::Board);
}

#[test]
fn progress_joins_only_a_local_todo_of_the_same_pane() {
    let mut shell = shown();
    let todo = json!({"session": "s", "branch": null, "revision": 1, "current": "Ship Home",
        "pane": "w1", "sections": [
            {"status": "completed", "count": 2, "items": []},
            {"status": "pending", "count": 3, "items": []}]});
    let repos = json!([{"repository": null, "rows": [], "todos": [todo]}]);
    let agents = json!([
        agent("local", "w1", &json!({})),
        agent("peer", "w1", &json!({}))
    ]);
    let hosts = json!([host("local", true, None), host("peer", true, None)]);
    shell.text(1, snapshot(1, &hosts, &repos, &agents, &json!([])));
    let list = list(&shell);
    let rows = &list.repos[0].rows;
    assert_eq!(list.repos[0].label, "Other");
    assert_eq!(rows[0].title, "Ship Home");
    assert_eq!(rows[0].progress, Some(Progress { done: 2, total: 5 }));
    assert_eq!(rows[1].title, "Agent · w1");
    assert_eq!(
        rows[1].progress, None,
        "a peer's pane is not the local todo's pane"
    );
}

#[test]
fn a_receipt_marks_only_its_exact_reply_read() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.event(AppEvent::Home(Event::Observe {
        list_visible: true,
        detail_host: None,
    }));
    shell.event(AppEvent::Select(Some(key("local", "w1"))));
    shell.opened(1);
    let stamp = json!({"reply": {"session": "s1", "id": "r1"}});
    let agents = json!([agent("local", "w1", &stamp), agent("peer", "w1", &stamp)]);
    let hosts = json!([host("local", true, None), host("peer", true, None)]);
    let effects = shell.text(1, snapshot(1, &hosts, &json!([]), &agents, &json!([])));
    let open = writes(&effects)[0].1[0]["id"]
        .as_u64()
        .expect("a selection ID");
    let unread = |shell: &Shell| -> Vec<Unread> {
        list(shell)
            .repos
            .iter()
            .flat_map(|repo| &repo.rows)
            .filter_map(|row| row.reply.as_ref().map(|reply| reply.unread))
            .collect()
    };
    assert_eq!(
        unread(&shell),
        [Unread::Unknown, Unread::Unknown],
        "no dot before storage"
    );
    let receipt = |host: &str, session: &str, id: &str| ReceiptKey {
        host: host.into(),
        pane: "w1".into(),
        session: session.into(),
        id: id.into(),
    };
    let exact = receipt("local", "s1", "r1");
    assert_eq!(
        exact.storage_key(),
        r#"dogsled:seen-reply:["local","w1","s1","r1"]"#,
        "the legacy key"
    );
    assert_eq!(
        ReceiptKey::from_storage_key(&exact.storage_key()),
        Some(exact.clone())
    );
    let stored = |shell: &mut Shell, generation, entries| {
        shell.event(AppEvent::Home(Event::StoredReceipts {
            generation,
            entries,
        }));
    };
    stored(
        &mut shell,
        2,
        vec![receipt("local", "s0", "r1"), receipt("local", "s1", "r0")],
    );
    assert_eq!(unread(&shell), [Unread::Unread, Unread::Unread]);
    stored(&mut shell, 3, vec![exact.clone()]);
    stored(&mut shell, 1, Vec::new());
    assert_eq!(
        unread(&shell),
        [Unread::Read, Unread::Unread],
        "the same pane on another host is another reply; an older generation is ignored"
    );
    // A read edge counts only for the exact reply that the confirmed history shows.
    let visible = |shell: &mut Shell, id: &str| {
        shell.event(AppEvent::Home(Event::VisibleReply {
            target: key("local", "w1"),
            session: "s1".into(),
            id: id.into(),
        }));
        home(shell).accepted_reply
    };
    stored(&mut shell, 4, Vec::new());
    assert_eq!(visible(&mut shell, "r1"), None, "no history is shown yet");
    let turn = Turn {
        id: "r1".into(),
        role: Role::Assistant,
        text: "Done.".into(),
        source: Source::Harness {
            harness: "pi".into(),
            model: None,
            provider: None,
        },
        timestamp: None,
        tool: None,
        end_turn: None,
    };
    let reset = ConversationUpdate::Reset {
        cursor: ConversationCursor {
            token: "serve-session".into(),
            revision: 1,
        },
        session: "s1".into(),
        turns: vec![turn],
        truncated: false,
    };
    shell.text(1, conversation(open, reset));
    assert_eq!(visible(&mut shell, "r0"), None, "another reply");
    assert_eq!(visible(&mut shell, "r1"), Some(exact));
    assert_eq!(unread(&shell), [Unread::Read, Unread::Unread]);
}

#[test]
fn a_check_is_acknowledged_with_202_and_recovers_nothing() {
    let mut shell = shown();
    let mut peer = host("peer", false, Some(2.0));
    peer["host_id"] = json!("peer/1");
    let hosts = json!([host("local", true, None), peer]);
    shell.text(1, snapshot(1, &hosts, &json!([]), &json!([]), &json!([])));
    shell.event(AppEvent::Home(Event::Clock { now_ms: 5_000 }));
    shell.event(AppEvent::Home(Event::Observe {
        list_visible: false,
        detail_host: Some("peer/1".into()),
    }));
    let details = home(&shell).host_details.expect("open details");
    assert_eq!(details.next_check.as_deref(), Some("In 5s"));
    assert_eq!(details.sampled.as_deref(), Some("4s ago"));
    assert!(details.check.as_ref().is_some_and(|check| check.enabled));
    let local = shell.event(AppEvent::Home(Event::CheckHost { id: "local".into() }));
    assert!(
        local
            .iter()
            .all(|effect| !matches!(effect, Effect::Http(_))),
        "never the local host"
    );
    let effects = shell.event(AppEvent::Home(Event::CheckHost {
        id: "peer/1".into(),
    }));
    let mut request = http(effects);
    assert_eq!(request.operation.method, "POST");
    assert_eq!(
        request.operation.url,
        format!("{}/api/hosts/peer%2F1/retry", test_shell::ORIGIN)
    );
    assert!(request.operation.body.is_empty(), "an empty body");
    let check = |shell: &Shell| home(shell).host_details.and_then(|details| details.check);
    assert_eq!(
        check(&shell).map(|check| check.state),
        Some(CheckState::Requesting)
    );
    let again = shell.event(AppEvent::Home(Event::CheckHost {
        id: "peer/1".into(),
    }));
    assert!(
        again
            .iter()
            .all(|effect| !matches!(effect, Effect::Http(_))),
        "one at a time"
    );
    // A 202 without observation headers is the acknowledgment.
    let effects = shell.answer(&mut request, reply(202, br#"{"retry_token":"t-1"}"#));
    assert!(
        effects
            .iter()
            .all(|effect| !matches!(effect, Effect::Http(_))),
        "no replay"
    );
    let view = home(&shell);
    assert_eq!(
        view.hosts[1].status,
        HostStatus::Delayed,
        "the peer is still delayed"
    );
    let details = view.host_details.expect("open details");
    assert_eq!(
        details.check.map(|check| check.state),
        Some(CheckState::Requested)
    );
    assert_eq!(details.next_check.as_deref(), Some("In 5s"));
    assert_eq!(view.bar.live, LiveStatus::Delayed(vec!["peer".into()]));
}

/// Report the size of a 20-lead, 3-host Home and show that a conversation does not grow it.
#[test]
fn the_home_view_stays_small_and_ignores_conversation_growth() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.event(AppEvent::Home(Event::Observe {
        list_visible: true,
        detail_host: Some("peer-a-id".into()),
    }));
    shell.event(AppEvent::Select(Some(key("local", "w0"))));
    shell.opened(1);
    let agents: Vec<Value> = (0..20)
        .map(|index| {
            agent(
                ["local", "peer-a", "peer-b"][index % 3],
                &format!("w{index}"),
                &json!({"name": format!("lead number {index}"), "state": "working",
                    "repository": format!("github.com/oisin-ee/repo-{}", index % 4),
                    "said": "Opened the pull request and waiting for checks to finish.",
                    "reply": {"session": "0193b8a2-7f4e-7c1a-9b1d-3c2e4f5a6b7c",
                              "id": "0193b8a2-8000-7000-8000-000000000001"}}),
            )
        })
        .collect();
    let hosts = json!([
        host("local", true, Some(3.2)),
        host("peer-a", true, Some(7.9)),
        host("peer-b", false, None)
    ]);
    let effects = shell.text(
        1,
        snapshot(1, &hosts, &json!([]), &json!(agents), &json!([])),
    );
    let open = writes(&effects)[0].1[0]["id"]
        .as_u64()
        .expect("a selection ID");
    shell.event(AppEvent::Home(Event::StoredReceipts {
        generation: 1,
        entries: Vec::new(),
    }));
    let size = |shell: &Shell| {
        let view = shell.core.view();
        let home = bincode::serialize(&view.home).expect("a Home view").len();
        (bincode::serialize(&view).expect("a view").len(), home)
    };
    let (root, home_bytes) = size(&shell);
    println!("20 leads, 3 hosts, open host details: root view {root} B, Home {home_bytes} B");
    shell.text(
        1,
        inbox(
            &json!([
                item("local", "w0", "question", "q1", 0),
                item("peer-a", "w1", "review", "r1", 0),
                item("peer-b", "w2", "blocked", "b1", 0)
            ]),
            &json!([]),
        ),
    );
    let (with_cards, _) = size(&shell);
    println!("with 3 Needs you cards: root view {with_cards} B");
    let turns: Vec<Turn> = (0..700)
        .map(|index| Turn {
            id: format!("t{index}"),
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
        })
        .collect();
    let reset = ConversationUpdate::Reset {
        cursor: ConversationCursor {
            token: "serve-session".into(),
            revision: 1,
        },
        session: "s".into(),
        turns,
        truncated: false,
    };
    let before = home(&shell);
    shell.text(1, conversation(open, reset));
    let (grown, grown_home) = size(&shell);
    println!("after a 1.4 MB conversation: root view {grown} B");
    assert_eq!(home(&shell), before, "a conversation does not change Home");
    assert_eq!(grown_home, size_of_home(&before));
    assert!(
        with_cards < 8_192,
        "Home stays a small projection: {with_cards} B"
    );
}

fn size_of_home(home: &HomeView) -> usize {
    bincode::serialize(&Some(home)).expect("a Home view").len()
}
