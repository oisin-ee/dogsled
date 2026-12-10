//! Home on a real core with real portal and inbox frames.

use dogsled_contract::{
    PortalAvailability, PortalEvent, PortalSnapshot, PortalStatus,
    agents::{Role, Source, Turn},
    live::{ConversationCursor, ConversationUpdate, ServerFrame},
};
use serde_json::{Value, json};

use super::{
    CheckState, Event, HomeList, HomeView, HostStatus, LeadGrouping, LegacyLink, LegacyResolution,
    ListState, LiveStatus, NeedKind, NeedPreviewKind, NeedsBadge, NoticeKind, Pip, Progress,
    ReceiptKey, Unread,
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

/// An ask with plan text.
fn plan(host: &str, pane: &str, id: &str, age_ms: u64) -> Value {
    let mut plan = item(host, pane, "ask", id, age_ms);
    plan["plan"] = true.into();
    plan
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

fn host_receipts(shell: &mut Shell, entries: Vec<ReceiptKey>) {
    let mut request = shell.receipt_reads.pop().expect("host receipt read");
    let body = serde_json::to_vec(&dogsled_contract::portal_owner::ReplyReceipts { entries })
        .expect("receipt list");
    shell.answer(&mut request, reply(200, &body));
}

#[test]
fn host_owner_and_pairing_metadata_project_through_the_shared_http_effect() {
    let mut shell = shown();
    let mut req = shell.owner_reads.pop().expect("host owner read");
    assert!(req.operation.url.ends_with("/api/owner-session"));
    shell.answer(&mut req, reply(200, br#"{"display_name":"Example Owner","entrance":"direct","paired_on":{"day":8,"month":12,"year":2026}}"#));
    let view = home(&shell);
    assert_eq!(view.owner.expect("owner").initials, "EO");
    assert_eq!(
        view.device.expect("device").label,
        "Paired 8 Dec · direct entrance"
    );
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
        inbox(&json!([item("peer", "w1", "ask", "q1", 0)]), &json!([])),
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
    assert_eq!(list.needs[0].items[0].kind, NeedKind::Ask);
    assert_eq!(list.needs_badge, NeedsBadge::Exact(1));
    assert_eq!(home(&shell).bar.need_count, Some(1));
}

fn resolution(shell: &Shell) -> LegacyResolution {
    home(shell)
        .legacy_lookup
        .expect("active bookmark")
        .resolution
}

#[test]
fn legacy_link_finds_an_unlisted_worker_and_detects_a_collision_with_a_visible_lead() {
    let mut shell = shown();
    let agents = json!([
        agent("peer", "p", &json!({"launch": "confirmed"})),
        agent("local", "p", &json!({})),
    ]);
    shell.text(
        1,
        snapshot(
            1,
            &json!([host("local", true, None), host("peer", true, None)]),
            &json!([]),
            &agents,
            &json!([]),
        ),
    );
    shell.text(
        1,
        inbox(
            &json!([
                item("peer", "p", "ask", "1", 0),
                item("local", "p", "blocked", "1", 0)
            ]),
            &json!([]),
        ),
    );
    let effects = shell.event(AppEvent::Home(Event::LookupLegacy(Some(
        LegacyLink::Question("1".into()),
    ))));
    assert!(
        effects
            .iter()
            .all(|effect| matches!(effect, Effect::Render(_)))
    );
    assert_eq!(resolution(&shell), LegacyResolution::Open(key("peer", "p")));
    assert_eq!(list(&shell).lead_count, Some(1));
    assert_eq!(list(&shell).needs[0].owner, key("local", "p"));

    shell.text(
        1,
        inbox(
            &json!([
                item("peer", "p", "ask", "1", 0),
                item("local", "p", "ask", "1", 0)
            ]),
            &json!([]),
        ),
    );
    assert_eq!(list(&shell).needs.len(), 1);
    assert_eq!(resolution(&shell), LegacyResolution::Ambiguous);
}

#[test]
fn legacy_link_resolves_an_ask_without_selecting_another_kind_with_the_same_id() {
    let mut shell = shown();
    shell.event(AppEvent::Home(Event::LookupLegacy(Some(LegacyLink::Ask(
        "1".into(),
    )))));
    shell.text(
        1,
        inbox(
            &json!([
                item("local", "p", "blocked", "1", 0),
                item("peer", "p2", "ask", "1", 0),
            ]),
            &json!([]),
        ),
    );
    assert_eq!(
        resolution(&shell),
        LegacyResolution::Open(key("peer", "p2"))
    );
}

#[test]
fn legacy_link_only_confirms_absence_from_a_complete_live_inbox() {
    let mut shell = shown();
    shell.event(AppEvent::Home(Event::LookupLegacy(Some(
        LegacyLink::Review("r1".into()),
    ))));
    shell.text(1, test_shell::portal("serve", 1));
    assert_eq!(resolution(&shell), LegacyResolution::Wait);
    let gap = json!([{"host": "peer", "error": "timeout"}]);
    shell.text(1, inbox(&json!([]), &gap));
    assert_eq!(resolution(&shell), LegacyResolution::Wait);
    shell.text(1, inbox(&json!([item("local", "p", "ask", "r1", 0)]), &gap));
    assert_eq!(
        resolution(&shell),
        LegacyResolution::Open(key("local", "p"))
    );
    shell.text(1, test_shell::inbox());
    assert_eq!(resolution(&shell), LegacyResolution::Missing);
    shell.text(
        1,
        test_shell::text(&ServerFrame::Portal {
            event: PortalEvent::Status(PortalStatus {
                observation: PortalAvailability::Unavailable,
                error: "paused".into(),
            }),
        }),
    );
    assert_eq!(resolution(&shell), LegacyResolution::Wait);

    shell.event(AppEvent::Home(Event::LookupLegacy(None)));
    shell.text(
        1,
        inbox(&json!([item("peer", "p", "ask", "r1", 0)]), &json!([])),
    );
    assert!(home(&shell).legacy_lookup.is_none());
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
                plan("local", "lead", "r1", 90_000),
                item("local", "worker", "ask", "q1", 1_000),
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
    assert_eq!(
        titles,
        ["ask q1", "ask r1"],
        "the asks' own titles, increasing age"
    );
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
                item("local", "worker", "ask", "q1", 1_000),
                plan("local", "lead", "r1", 90_000)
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
    let items = json!([item("local", "w1", "ask", "q1", 0)]);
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
        view.hosts[1]
            .reading
            .as_ref()
            .map(|reading| (reading.value.as_str(), reading.percent)),
        Some(("6/8", 75.0))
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
        "no dot before the host responds"
    );
    let receipt = |host: &str, session: &str, id: &str| ReceiptKey {
        host: host.into(),
        pane: "w1".into(),
        session: session.into(),
        id: id.into(),
    };
    let exact = receipt("local", "s1", "r1");
    host_receipts(
        &mut shell,
        vec![receipt("local", "s0", "r1"), receipt("local", "s1", "r0")],
    );
    assert_eq!(unread(&shell), [Unread::Unread, Unread::Unread]);
    let visible = |shell: &mut Shell, id: &str| {
        let identity = home(shell).identity;
        shell.event(AppEvent::Home(Event::VisibleReply {
            identity,
            target: key("local", "w1"),
            session: "s1".into(),
            id: id.into(),
        }))
    };
    assert_eq!(
        test_shell::http_requests(&visible(&mut shell, "r1")),
        0,
        "no history is shown yet"
    );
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
    assert_eq!(
        test_shell::http_requests(&visible(&mut shell, "r0")),
        0,
        "another reply"
    );
    let mut write = http(visible(&mut shell, "r1"));
    assert_eq!(write.operation.method, "POST");
    assert!(write.operation.url.ends_with("/api/reply-receipts"));
    let body = serde_json::to_vec(&exact).expect("posted receipt");
    assert_eq!(write.operation.body, body);
    assert_eq!(
        unread(&shell),
        [Unread::Unread, Unread::Unread],
        "wait for durable acknowledgment"
    );
    shell.answer(&mut write, reply(200, &body));
    assert_eq!(home(&shell).accepted_reply, Some(exact));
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
    let local = http(shell.event(AppEvent::Home(Event::CheckHost { id: "local".into() })));
    assert!(local.operation.url.ends_with("/api/hosts/local/retry"));
    assert_eq!(
        home(&shell).hosts[0].check.as_ref().map(|c| &c.state),
        Some(&CheckState::Requesting)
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
    // A board without the peer forgets its check; the peer comes back with none.
    let local = json!([host("local", true, None)]);
    shell.text(1, snapshot(2, &local, &json!([]), &json!([]), &json!([])));
    shell.text(1, snapshot(3, &hosts, &json!([]), &json!([]), &json!([])));
    assert_eq!(
        check(&shell).map(|check| check.state),
        Some(CheckState::Idle)
    );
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
    host_receipts(&mut shell, Vec::new());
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
                item("local", "w0", "ask", "q1", 0),
                plan("peer-a", "w1", "r1", 0),
                item("peer-b", "w2", "blocked", "b1", 0)
            ]),
            &json!([]),
        ),
    );
    let (with_cards, cards_home) = size(&shell);
    println!("with 3 Needs you cards: root view {with_cards} B, Home {cards_home} B");
    let decisions: Vec<Value> = (0..3)
        .map(|index| {
            json!({"repository": format!("github.com/oisin-ee/repo-{index}"), "branches": [
                {"host": "local", "name": format!("feat/branch-{index}-a"), "ahead": 1,
                 "pull_request": [100 + index, "open"]},
                {"host": "peer-a", "name": format!("fix/branch-{index}-b"), "ahead": 12,
                 "pull_request": null}]})
        })
        .collect();
    let mut decided: PortalSnapshot = test_shell::snapshot("serve", 2);
    decided.board = Some(
        serde_json::from_value(json!({"hosts": hosts, "repos": [], "generated_ms": 1}))
            .expect("a board"),
    );
    decided.agents = Some(serde_json::from_value(json!(agents)).expect("agents"));
    decided.lead_teams = Some(Vec::new());
    decided.repository_decisions =
        Some(serde_json::from_value(json!(decisions)).expect("decisions"));
    shell.text(1, test_shell::portal_snapshot(decided));
    assert_eq!(home(&shell).bar.leftovers.expect("leftovers").rows.len(), 6);
    let (with_leftovers, leftovers_home) = size(&shell);
    println!("with 3 cards and 6 leftovers: root view {with_leftovers} B, Home {leftovers_home} B");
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
    let held = shell
        .core
        .view()
        .conversation
        .and_then(|conversation| conversation.history)
        .map(|history| history.turns);
    assert_eq!(held, Some(700), "the selected history holds every turn");
    let (grown, grown_home) = size(&shell);
    println!("after a 1.4 MB conversation: root view {grown} B");
    assert_eq!(home(&shell), before, "a conversation does not change Home");
    assert_eq!(grown_home, size_of_home(&before));
    assert!(
        with_leftovers < 8_192,
        "Home stays a small projection: {with_leftovers} B"
    );
}

#[test]
fn a_manual_refresh_applies_one_stamped_board_and_inventory() {
    let mut shell = shown();
    let mut read = http(shell.event(AppEvent::Home(Event::Refresh)));
    assert!(read.operation.url.ends_with("/api/board/refresh"));
    assert_eq!(home(&shell).refresh, crate::region::Refresh::Refreshing);
    assert_eq!(
        test_shell::http_requests(&shell.event(AppEvent::Home(Event::Refresh))),
        0
    );
    let mut b = test_shell::board();
    b.generated_ms = 31;
    let data = json!({"board": b, "agents": [agent("local", "w1", &json!({"branch":"topic", "state":"working"}))]});
    use dogsled_contract::endpoints::*;
    let response = crux_http::protocol::HttpResponse::status(200)
        .header(
            OBSERVATION_VERSION,
            dogsled_contract::PORTAL_VERSION.to_string(),
        )
        .header(OBSERVATION_EPOCH, "serve")
        .header(OBSERVATION_REVISION, "3")
        .body(serde_json::to_vec(&data).expect("body"))
        .build();
    shell.answer(&mut read, crux_http::protocol::HttpResult::Ok(response));
    assert_eq!(home(&shell).refresh, crate::region::Refresh::Idle);
    assert!(
        matches!(shell.core.view().board, crate::app::BoardRegion::Ready { data, .. } if data.generated_ms == 31)
    );
    assert_eq!(
        list(&shell).repos[0].rows[0].branch.as_deref(),
        Some("topic")
    );
    shell.event(AppEvent::Home(Event::SetGrouping(LeadGrouping::State)));
    let groups = list(&shell).leads.sections.expect("state grouping");
    assert_eq!(groups[0].label, "Working");
}

#[test]
fn an_ask_card_and_host_meters_come_from_published_facts() {
    let mut shell = shown();
    let mut h = host("local", true, Some(2.0));
    h["memory_used_percent"] = json!(61);
    h["disk_free_percent"] = json!(19.9);
    shell.text(
        1,
        snapshot(
            1,
            &json!([h]),
            &json!([]),
            &json!([agent("local", "w1", &json!({}))]),
            &json!([]),
        ),
    );
    shell.text(
        1,
        inbox(&json!([plan("local", "w1", "plan-1", 0)]), &json!([])),
    );
    let view = home(&shell);
    assert_eq!(
        view.bar.capacity.expect("capacity").label,
        "2 of 8 cores busy"
    );
    assert_eq!(
        view.hosts[0]
            .facts
            .as_ref()
            .and_then(|f| f.resources_label.as_deref()),
        Some("Memory 61% · Disk 19.9% free")
    );
    let item = &view.list.as_ref().expect("list").needs[0].items[0];
    let preview = item.preview.as_ref().expect("preview");
    assert_eq!(preview.kind, NeedPreviewKind::PlanReview);
    assert_eq!(preview.primary_action, "Review plan");
    assert!(preview.inline_on_phone);
}

fn size_of_home(home: &HomeView) -> usize {
    bincode::serialize(&Some(home)).expect("a Home view").len()
}

/// A board row of an agent pane, owned by `lead`.
fn agent_row(host: &str, pane: &str, lead: &str) -> Value {
    json!({"group": "running", "kind": "agent", "id": format!("row-{pane}"), "lead_id": lead,
           "name": pane, "what": "work", "host": host, "pane": pane, "state": "working",
           "activity": "editing", "age_ms": 1_000})
}

fn team(lead: &str, pane: &str, members: &[&str]) -> Value {
    let members: Vec<Value> = members
        .iter()
        .map(|member| {
            json!({"item_id": format!("i-{member}"), "kind": "agent",
                   "address": {"host": "local", "pane": member}, "name": member,
                   "state": "working", "branch": null, "closed_ms": null})
        })
        .collect();
    json!({"lead_id": lead, "host": "local", "address": {"host": "local", "pane": pane},
           "members": members, "receipts": []})
}

#[test]
fn the_first_team_in_order_owns_a_worker_by_its_board_row_or_its_membership() {
    let mut shell = shown();
    let agents = json!([
        agent("local", "lead-a", &json!({"name": "lead A"})),
        agent("local", "lead-b", &json!({"name": "lead B"})),
        agent("local", "w", &json!({"name": "u-1", "launch": "confirmed"})),
    ]);
    let repos = json!([{"repository": null, "todos": [], "rows": [agent_row("local", "w", "A")]}]);
    let teams = json!([team("A", "lead-a", &[]), team("B", "lead-b", &["w"])]);
    let hosts = json!([host("local", true, None)]);
    shell.text(1, snapshot(1, &hosts, &repos, &agents, &teams));
    shell.text(
        1,
        inbox(&json!([item("local", "w", "ask", "q1", 0)]), &json!([])),
    );
    let list = list(&shell);
    assert_eq!(list.needs.len(), 1);
    assert_eq!(
        list.needs[0].owner,
        key("local", "lead-a"),
        "team A comes first and its board row names the worker"
    );
    assert!(list.needs[0].worker);
}

#[test]
fn a_fleet_of_workers_alone_is_not_empty() {
    let mut shell = shown();
    let agents = json!([agent("local", "w", &json!({"launch": "confirmed"}))]);
    let hosts = json!([host("local", true, None)]);
    shell.text(1, snapshot(1, &hosts, &json!([]), &agents, &json!([])));
    let list = list(&shell);
    assert_eq!(list.lead_count, Some(0), "a worker is not a lead");
    assert_eq!(
        list.state,
        ListState::Populated,
        "but the fleet is not empty"
    );
}

#[test]
fn leftover_branches_show_only_an_observed_list_or_its_gap() {
    let mut shell = shown();
    let hosts = json!([host("local", true, None)]);
    let decided = |shell: &mut Shell, revision, decisions: Option<Value>, gaps: Value| {
        let mut snapshot: PortalSnapshot = test_shell::snapshot("serve", revision);
        snapshot.board = Some(
            serde_json::from_value(json!({"hosts": hosts, "repos": [], "generated_ms": 1}))
                .expect("a board"),
        );
        snapshot.repository_decisions =
            decisions.map(|decisions| serde_json::from_value(decisions).expect("decisions"));
        snapshot.gaps = serde_json::from_value(gaps).expect("gaps");
        shell.text(1, test_shell::portal_snapshot(snapshot));
        home(shell).bar.leftovers
    };
    let gap = json!([{"domain": "repository_decisions", "availability": "failed",
                      "detail": "GitHub is unreachable"}]);
    let unavailable = decided(&mut shell, 1, None, gap).expect("the gap");
    assert!(unavailable.rows.is_empty());
    assert_eq!(unavailable.label, "Leftover branches unavailable");
    assert_eq!(
        unavailable.unavailable.as_deref(),
        Some("Leftover branches unavailable: GitHub is unreachable")
    );
    assert_eq!(decided(&mut shell, 2, Some(json!([])), json!([])), None);
    let decisions = json!([{"repository": "github.com/oisin-ee/dogsled", "branches": [
        {"host": "local", "name": "feat/a", "ahead": 1, "pull_request": [12, "draft"]},
        {"host": "local", "name": "fix/b", "ahead": 3, "pull_request": null}]}]);
    let shown = decided(&mut shell, 3, Some(decisions), json!([])).expect("the list");
    assert_eq!(shown.label, "2 leftover branches");
    let rows: Vec<(&str, &str, &str, bool)> = shown
        .rows
        .iter()
        .map(|row| {
            (
                row.label.as_str(),
                row.branch.as_str(),
                row.detail.as_str(),
                row.can_drop,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "dogsled",
                "feat/a",
                "local · 1 commit · PR #12 Draft",
                false
            ),
            (
                "dogsled",
                "fix/b",
                "local · 3 commits · PR not observed",
                false
            )
        ]
    );
}

#[test]
fn a_meter_rounds_its_text_and_keeps_its_fill() {
    let mut shell = shown();
    let hosts = json!([host("local", true, Some(2.5))]);
    shell.text(1, snapshot(1, &hosts, &json!([]), &json!([]), &json!([])));
    let reading = home(&shell).hosts[0].reading.clone().expect("a reading");
    assert_eq!(
        (reading.value.as_str(), reading.percent),
        ("2/8", 31.25),
        "the text as the legacy meter, the fill unrounded"
    );
}

#[test]
fn a_late_older_board_read_does_not_change_home() {
    let mut shell = shown();
    let hosts = json!([host("local", true, Some(1.0)), host("peer", true, None)]);
    shell.text(1, snapshot(6, &hosts, &json!([]), &json!([]), &json!([])));
    let before = home(&shell);
    let mut read = http(
        shell.event(AppEvent::Recover(crate::region::Recovery::Retry(
            crate::region::Region::Board,
        ))),
    );
    shell.answer(
        &mut read,
        test_shell::board_reply(&test_shell::board(), "serve", 5),
    );
    assert_eq!(home(&shell), before, "the older read is not accepted");
}

#[test]
fn an_old_identitys_receipts_are_ignored() {
    let mut shell = shown();
    let old = home(&shell).identity;
    let mut receipt_read = shell.receipt_reads.pop().expect("old host receipt read");
    let stamp = json!({"reply": {"session": "s1", "id": "r1"}});
    let snapshot_text = snapshot(
        1,
        &json!([host("local", true, None)]),
        &json!([]),
        &json!([agent("local", "w1", &stamp)]),
        &json!([]),
    );
    shell.text(1, snapshot_text.clone());
    let mut read = shell.session(None);
    shell.answer(
        &mut read,
        test_shell::board_reply(&test_shell::board(), "serve", 1),
    );
    assert_ne!(home(&shell).identity, old, "a new identity");
    shell.opened(2);
    shell.text(2, snapshot_text);
    shell.answer(
        &mut receipt_read,
        reply(
            200,
            br#"{"entries":[{"host":"local","pane":"w1","session":"s1","id":"r1"}]}"#,
        ),
    );
    let unread = list(&shell).repos[0].rows[0]
        .reply
        .as_ref()
        .map(|reply| reply.unread);
    assert_eq!(
        unread,
        Some(Unread::Unknown),
        "the old identity's receipts mark nothing"
    );
}

#[test]
fn a_delayed_peers_visible_reply_is_not_accepted() {
    let mut shell = Shell::new();
    shell.admit(None);
    shell.event(AppEvent::Select(Some(key("peer", "w1"))));
    shell.opened(1);
    let stamp = json!({"reply": {"session": "s1", "id": "r1"}});
    let hosts = json!([host("local", true, None), host("peer", false, None)]);
    let effects = shell.text(
        1,
        snapshot(
            1,
            &hosts,
            &json!([]),
            &json!([agent("peer", "w1", &stamp)]),
            &json!([]),
        ),
    );
    let open = writes(&effects)[0].1[0]["id"]
        .as_u64()
        .expect("a selection ID");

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
    shell.event(AppEvent::Home(Event::VisibleReply {
        identity: home(&shell).identity,
        target: key("peer", "w1"),
        session: "s1".into(),
        id: "r1".into(),
    }));
    assert_eq!(
        home(&shell).accepted_reply,
        None,
        "a delayed peer's reply stays unread"
    );
}
