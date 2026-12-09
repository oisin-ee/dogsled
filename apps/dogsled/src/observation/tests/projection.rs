use super::super::{Availability, Domains, Gap, Publication, Publisher, Sources, project};
use crate::commands::Status;
use crate::config::Policy;
use crate::hosts::{Fleet, Host, HostReport};
use crate::items::Item;
use crate::ledger::Ledger;
use crate::probe::Agent;
use crate::shell::Fake;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) const NOW: u64 = 10_000;

pub(super) fn host(id: &str, state: &str) -> HostReport {
    let local = id == "local";
    let mut report: HostReport = serde_json::from_value(json!({
        "id":id,"label":id,"target":if local {None} else {Some("peer-ssh")},
        "service":"up","reachable":true,"sampled_ms":NOW,
        "probe":{
            "host":id,"label":id,"load1":0.0,"cores":8,"busy":0.2,
            "memory":{"total_bytes":32_000_000_000u64,"used_bytes":8_000_000_000u64},
            "disk_free_percent":50.0,"agents":{"total":1,"by_status":{state:1}},
            "agent_panes":[],"reservations":[],"panes":[]
        },
        "headroom":null,"error":null,"jobs":[]
    }))
    .unwrap();
    report.probe.as_mut().unwrap().agent_panes.push(Agent {
        pane: format!("{id}-worker"),
        agent: Some("pi".into()),
        state: state.into(),
        agent_session: Some(format!("{id}-session")),
        handoff: Some("none".into()),
        name: Some(format!("{id} worker")),
        repository: Some("github.com/owner/repository".into()),
        ..Agent::default()
    });
    report.headroom = report
        .probe
        .as_ref()
        .map(|probe| crate::plan::evaluate(probe, &(&Policy::default()).into()));
    report
}

fn item(id: &str, host: &str, kind: &str) -> Item {
    Item {
        id: id.into(),
        kind: kind.into(),
        host: host.into(),
        pane: if kind == "job" {
            format!("{host}-job")
        } else {
            format!("{host}-worker")
        },
        owner_pane: "owner".into(),
        created_ms: 1_000,
        ..Item::default()
    }
}

pub(super) struct Fixture {
    pub(super) ledger: Ledger,
    pub(super) shell: Fake,
    pub(super) policy: Policy,
    pub(super) local: HostReport,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let ledger = Ledger::temporary();
        let local = host("local", "idle");
        crate::items::record(&ledger, item("local-child", "local", "agent")).unwrap();
        crate::items::record(&ledger, item("peer-child", "peer", "agent")).unwrap();
        crate::items::record(&ledger, item("job", "local", "job")).unwrap();
        let episode = crate::watchdog::StoppedEpisode {
            pane: "peer-worker".into(),
            agent_session: "peer-session".into(),
            turn: crate::done::Turn {
                state_change_seq: Some(1),
                state_since_ms: Some(1),
            },
            message_id: Some("prompt".into()),
            attempts: 1,
            delivered: false,
            prompted_after: None,
        };
        let state = crate::watchdog::State {
            stopped: BTreeMap::from([("peer-child".into(), episode)]),
            ..crate::watchdog::State::default()
        };
        crate::host_store::put_watchdog(&ledger, &state).unwrap();
        Self {
            ledger,
            shell: Fake::new(),
            policy: Policy::default(),
            local,
        }
    }

    pub(super) fn fleet(&self) -> Fleet<'_> {
        Fleet::cold(
            &self.shell,
            &self.ledger,
            &self.policy,
            "/home".into(),
            vec![Host::local()],
        )
    }

    pub(super) fn input(&self) -> Publication {
        let probe = self.local.probe.as_ref().unwrap();
        let agents: Vec<_> = probe.agent_panes.iter().map(|agent| json!({
            "pane_id":agent.pane,"agent":agent.agent,"agent_status":agent.state,"name":agent.name,
            "agent_session":agent.agent_session.as_ref().map(|session| json!({"kind":"path","value":session})),
            "terminal_id":agent.terminal_id,"cwd":agent.cwd,
            "completion_seq":agent.completion_seq,"state_change_seq":agent.state_change_seq,"state_since_ms":agent.state_since_ms
        })).collect();
        self.shell.on(
            "herdr agent list",
            &json!({"result":{"agents":agents}}).to_string(),
        );
        self.shell.on(
            "herdr pane list",
            &json!({"result":{"panes":probe.panes}}).to_string(),
        );
        let terminals = crate::probe::terminals(&self.shell).unwrap();
        let status =
            crate::observation::collect::status(&self.ledger, vec![self.local.clone()], NOW)
                .unwrap();
        let todo = json!({"session":"local-session","branch":null,"revision":1,
            "current":"Captured title","pane":"local-worker","sections":[]});
        Publication {
            published_ms: NOW,
            sources: Sources {
                local: BTreeMap::from([
                    ("status".into(), NOW),
                    ("todos".into(), NOW),
                    ("terminals".into(), NOW),
                ]),
                ..Sources::default()
            },
            local: Domains::from([
                ("terminals".into(), serde_json::to_value(terminals).unwrap()),
                ("status".into(), serde_json::to_value(status).unwrap()),
                ("todos".into(), json!([todo])),
                (
                    "sidebar_preferences".into(),
                    serde_json::to_value(super::super::sidebar::preferences(&self.ledger).unwrap())
                        .unwrap(),
                ),
            ]),
            views: super::super::Views::default(),
            gaps: vec![],
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.ledger.dir).unwrap();
    }
}

#[test]
fn models_projection_distinguishes_missing_malformed_and_retained_error() {
    let fixture = Fixture::new();
    let mut projector = project::Projector::default();
    let models = json!([{
        "model": {"provider": "openai", "id": "gpt-5"},
        "name": "GPT-5", "thinking": ["off", "high"]
    }]);
    for (value, expected, malformed) in [
        (None, None, false),
        (Some(json!({"models":"broken"})), None, true),
        (
            Some(json!({"models": [], "error": null})),
            Some(json!({"models": [], "error": null})),
            false,
        ),
        (
            Some(json!({"models": models, "error": null})),
            Some(json!({"models": models, "error": null})),
            false,
        ),
        (
            Some(json!({"models": models, "error": "Pi model catalogue: failed"})),
            Some(json!({"models": models, "error": "Pi model catalogue: failed"})),
            false,
        ),
    ] {
        let mut input = fixture.input();
        if let Some(value) = value {
            input.local.insert("models".into(), value);
        }
        let local = projector.inputs(&fixture.fleet(), &input);
        let calls = fixture.shell.calls.lock().unwrap().len();
        project::derive(
            &local,
            vec![fixture.local.clone()],
            &(&fixture.policy).into(),
            &mut input,
        )
        .unwrap();
        assert_eq!(
            input.views["models"]["data"],
            expected.unwrap_or(Value::Null)
        );
        assert_eq!(
            input.gaps.iter().any(|gap| gap.domain == "models"),
            malformed
        );
        assert_eq!(
            input.views["models"]["gaps"].as_array().unwrap().len(),
            usize::from(malformed)
        );
        assert_eq!(fixture.shell.calls.lock().unwrap().len(), calls);
    }
}

#[test]
fn catalogue_projection_distinguishes_missing_malformed_empty_and_refresh_failure() {
    let fixture = Fixture::new();
    let mut projector = project::Projector::default();
    for (value, expected, malformed) in [
        (None, None, false),
        (Some(json!({"repos":"broken"})), None, true),
        (
            Some(json!({"repos":[],"error":null})),
            Some(json!({"repos":[],"error":null})),
            false,
        ),
        (
            Some(json!({"repos":[],"error":"GitHub catalogue: failed"})),
            Some(json!({"repos":[],"error":"GitHub catalogue: failed"})),
            false,
        ),
    ] {
        let mut input = fixture.input();
        if let Some(value) = value {
            input.local.insert("repos".into(), value);
        }
        let local = projector.inputs(&fixture.fleet(), &input);
        let calls = fixture.shell.calls.lock().unwrap().len();
        project::derive(
            &local,
            vec![fixture.local.clone()],
            &(&fixture.policy).into(),
            &mut input,
        )
        .unwrap();
        let expected = expected.unwrap_or(Value::Null);
        assert_eq!(input.views["repos"]["data"], expected);
        assert_eq!(input.views["portal"]["data"]["repos"], expected);
        assert_eq!(
            input.gaps.iter().any(|gap| gap.domain == "repos"),
            malformed
        );
        assert_eq!(
            input.views["repos"]["gaps"].as_array().unwrap().len(),
            usize::from(malformed)
        );
        assert!(input.views["portal"]["data"]["board"].is_object());
        assert!(input.views["portal"]["data"]["agents"].is_array());
        assert!(input.views["portal"]["data"]["inbox"].is_object());
        project::derive(
            &local,
            vec![fixture.local.clone(), host("peer", "working")],
            &(&fixture.policy).into(),
            &mut input,
        )
        .unwrap();
        assert_eq!(input.views["portal"]["data"]["repos"], expected);
        assert_eq!(
            fixture.shell.calls.lock().unwrap().len(),
            calls,
            "peer composition performed observation"
        );
    }
}

#[test]
fn catalogue_only_error_changes_publish_without_changing_ipc_version() {
    let fixture = Fixture::new();
    let mut projector = project::Projector::default();
    let mut publisher = Publisher::new().unwrap();
    let mut previous = 0;
    for error in [None, Some("GitHub catalogue: failed"), None] {
        let mut input = fixture.input();
        input
            .local
            .insert("repos".into(), json!({"repos":[],"error":error}));
        let local = projector.inputs(&fixture.fleet(), &input);
        project::derive(
            &local,
            vec![fixture.local.clone()],
            &(&fixture.policy).into(),
            &mut input,
        )
        .unwrap();
        let frame = publisher.replace(input.clone()).unwrap();
        assert_eq!(frame.version, 2, "portal evolution must not bump fleet IPC");
        assert_eq!(frame.revision, previous + 1);
        assert_eq!(
            frame.views["portal"]["data"]["version"],
            dogsled_contract::PORTAL_VERSION
        );
        assert_eq!(
            frame.views["portal"]["data"]["repos"],
            frame.views["repos"]["data"]
        );
        assert_eq!(
            frame.views["portal"]["data"]["repos"]["error"],
            json!(error)
        );
        assert!(Arc::ptr_eq(&frame, &publisher.replace(input).unwrap()));
        previous = frame.revision;
    }
}

#[test]
fn status_display_derives_lifecycle_without_trusting_a_published_label() {
    let fixture = Fixture::new();
    for (terminal, expected) in [
        ("idle", "stopped"),
        ("done", "stopped"),
        ("blocked", "blocked"),
    ] {
        let mut report = host("local", terminal);
        report.probe.as_mut().unwrap().agent_panes[0].lifecycle = Some("done".into());
        let status = super::super::collect::status(&fixture.ledger, vec![report], NOW).unwrap();
        let display = super::super::display::Display::capture(&status);
        let text = display.render(NOW, &status.holds, None);
        assert!(
            text.contains(&format!("local-worker {expected} ")),
            "{text}"
        );
        assert!(text.contains(&format!("({expected} 1)")), "{text}");
    }
}

#[test]
fn a_ticket_inside_an_admission_pass_stays_queued() {
    let ticket = |id: &str, state: &str| -> crate::work::Ticket {
        serde_json::from_value(json!({
            "id": id, "created_ms": 1, "state": state, "waiting": false, "notified": false,
            "request": {"id": format!("request-{id}"), "action": {"type": "place"},
                "owner": "owner", "cwd": "/checkout"},
        }))
        .unwrap()
    };
    let status = Status {
        hosts: Vec::new(),
        items: Vec::new(),
        queue: vec![
            ticket("tried", "admitting"),
            ticket("next", "pending"),
            ticket("done", "admitted"),
            ticket("gone", "cancelled"),
        ],
        orphans: Vec::new(),
        sweep: None,
        stopped_activity: BTreeMap::new(),
        holds: Vec::new(),
    };
    let display = super::super::display::Display::capture(&status);
    assert!(display.brief(NOW).contains(" · 2 queued · "));
    let text = display.render(NOW, &status.holds, None);
    assert!(text.contains("queued tried owner owner"), "{text}");
    assert!(text.contains("queued next owner owner"), "{text}");
}

#[test]
fn closed_branch_has_no_cli_pane_but_keeps_portal_identity() {
    let mut fixture = Fixture::new();
    fixture.local.probe.as_mut().unwrap().agent_panes.clear();
    let mut closed = item("local-child", "local", "agent");
    closed.closed_ms = Some(NOW - 1);
    closed.branch = Some(crate::done::Branch {
        repo: "/execution-only/repo".into(),
        name: "feat/retained".into(),
        ahead: 2,
        landed: false,
        gone: None,
    });
    let mut items = crate::items::list(&fixture.ledger).unwrap();
    let previous = items.iter_mut().find(|item| item.id == closed.id).unwrap();
    *previous = closed;
    crate::store::put_items(&fixture.ledger, &items).unwrap();
    let mut input = fixture.input();
    let captured = project::Projector::default().inputs(&fixture.fleet(), &input);
    project::derive(
        &captured,
        vec![fixture.local.clone()],
        &(&fixture.policy).into(),
        &mut input,
    )
    .unwrap();
    let rows = input.views["board"]["data"]["rows"].as_array().unwrap();
    let row = rows.iter().find(|row| row["id"] == "local-child").unwrap();
    assert!(row["pane"].is_null());
    assert_eq!(row["title"], "Captured title");
    let portal = &input.views["portal_board"]["data"];
    let row = portal["repos"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|repo| repo["rows"].as_array().unwrap())
        .find(|row| row["id"] == "local-child")
        .unwrap();
    assert_eq!(row["pane"], "local-worker");
    assert_eq!(row["title"], "Captured title");
    let mut previous: crate::board::Board =
        serde_json::from_value(input.views["board"]["data"].clone()).unwrap();
    previous
        .rows
        .iter_mut()
        .find(|row| row.id == "local-child")
        .unwrap()
        .pane = Some("local-worker".into());
    previous
        .rows
        .iter_mut()
        .find(|row| row.id == "local-child")
        .unwrap()
        .title = Some("Captured title".into());
    let todos =
        serde_json::from_value::<Vec<crate::board::TodoSections>>(input.local["todos"].clone())
            .unwrap();
    let mut expected = crate::web::board::view(&previous, &[], &todos, NOW);
    assert_eq!(expected.hosts.len(), 1);
    expected.hosts[0].host_id = Some(fixture.local.host.id.clone());
    expected.hosts[0].sampled_ms = fixture.local.sampled_ms;
    assert_eq!(*portal, serde_json::to_value(expected).unwrap());
}

/// Job history is keyed by owner and host-qualified job identity, never by host or id alone.
fn assert_owner_scoped_job_history(views: &crate::observation::Views) {
    let history = &views["job_history"]["data"]["owner"];
    assert_eq!(
        history["jobs"].as_array().unwrap().len(),
        1,
        "host-qualified job identity"
    );
    assert_eq!(history["jobs"][0]["host"], "local");
    let other = &views["job_history"]["data"]["other"]["jobs"];
    assert_eq!(other.as_array().unwrap().len(), 1, "{other}");
    assert_eq!(other[0]["id"], "foreign");
    assert_eq!(history["hosts"].as_array().unwrap().len(), 2);
    let empty = &views["empty_job_history"]["data"];
    assert_eq!(empty["jobs"], json!([]));
    assert_eq!(empty["hosts"], history["hosts"]);
}

fn queued_placement(id: &str, owner: &str) -> Value {
    json!({
        "id": id, "request": {
            "id": id, "action": {"type": "place"}, "owner": owner, "cwd": "/work",
            "host": null, "branch": null, "base": null, "repository": null,
            "workspace": null, "workspace_name": null
        },
        "created_ms": 1, "state": "pending", "waiting": false, "waiting_until_ms": null,
        "notified": false, "result": null, "error": null,
        "retry": {"attempts": 0, "next_ms": 0}
    })
}

#[test]
fn scoped_inventory_and_job_history_keep_source_order() {
    let ledger = Ledger::temporary();
    let shell = crate::shell::System::default();
    let policy = Policy::default();
    let fleet = Fleet::cold(
        &shell,
        &ledger,
        &policy,
        "/home".into(),
        vec![Host::local()],
    );
    let item_record = |id: &str, host: &str, owner: &str, kind: &str| {
        json!({
            "id": id, "kind": kind, "host": host, "pane": "child",
            "owner_pane": owner, "created_ms": 1, "name": null, "closed_ms": null
        })
    };
    let job = |id: &str, host: &str| {
        json!({
            "id": id, "host": host, "cmd": ["true"], "cwd": "/work", "owner": "execution-owner",
            "pane": "job-pane", "state": "exited", "exit": 0, "signal": null, "reason": null,
            "started_ms": 1, "ended_ms": 2, "timeout_ms": null, "idle_timeout_ms": null
        })
    };
    let a_first = item_record("z", "local", "a", "job");
    let b_first = item_record("same", "peer", "b", "job");
    let c_first = item_record("ignored", "peer", "c", "agent");
    let a_second = item_record("same", "local", "a", "job");
    let b_second = item_record("b-child", "peer", "b", "agent");
    let c_second = item_record("c-child", "local", "c", "agent");
    let a_late = queued_placement("6", "a");
    let b_late = queued_placement("5", "b");
    let c_late = queued_placement("4", "c");
    let a_early = queued_placement("3", "a");
    let b_early = queued_placement("2", "b");
    let c_early = queued_placement("1", "c");
    let mut input = Publication {
        published_ms: NOW,
        sources: Sources::default(),
        local: Domains::from([
            (
                "status".into(),
                json!({
                    "hosts": [], "orphans": [], "sweep": null,
                    "items": [a_first, b_first, c_first, a_second, b_second, c_second],
                    "queue": [a_late, b_late, c_late, a_early, b_early, c_early]
                }),
            ),
            ("terminals".into(), json!({"agents": [], "panes": []})),
            ("todos".into(), json!([])),
            ("sidebar_preferences".into(), json!({})),
        ]),
        views: super::super::Views::default(),
        gaps: vec![],
    };

    let local_same = job("same", "local");
    let local_z = job("z", "local");
    let peer_same = job("same", "peer");
    let mut local_report = host("local", "idle");
    local_report.probe.as_mut().unwrap().agent_panes.clear();
    local_report.jobs = serde_json::from_value(json!([local_same, local_z])).unwrap();
    let mut peer_report = host("peer", "working");
    peer_report.jobs = serde_json::from_value(json!([peer_same, job("ignored", "peer")])).unwrap();
    let local = project::Projector::default().inputs(&fleet, &input);
    project::derive(
        &local,
        vec![local_report, peer_report],
        &(&policy).into(),
        &mut input,
    )
    .unwrap();

    let hosts = json!([
        {"id": "local", "label": "local"},
        {"id": "peer", "label": "peer", "target": "peer-ssh"}
    ]);
    assert_eq!(
        input.views["inventories"],
        json!({"gaps": [], "data": {
            "a": {"items": [a_first, a_second], "queue": [a_late, a_early]},
            "b": {"items": [b_first, b_second], "queue": [b_late, b_early]},
            "c": {"items": [c_first, c_second], "queue": [c_late, c_early]}
        }})
    );
    assert_eq!(
        input.views["job_history"],
        json!({"gaps": [], "data": {
            "a": {"jobs": [local_same, local_z], "hosts": hosts},
            "b": {"jobs": [peer_same], "hosts": hosts},
            "c": {"jobs": [], "hosts": hosts}
        }})
    );
}

#[test]
fn all_views_share_one_capture_and_published_revision() {
    let fixture = Fixture::new();
    // Another owner's job: history is scoped by owner, not by host or id alone.
    let mut foreign = item("foreign", "peer", "job");
    foreign.owner_pane = "other".into();
    crate::items::record(&fixture.ledger, foreign).unwrap();
    let mut input = fixture.input();
    let mut projector = project::Projector::default();
    let local = projector.inputs(&fixture.fleet(), &input);
    // Later ledger writes cannot leak into any projection of this capture.
    let mut late = item("late-child", "local", "agent");
    late.pane = "late-pane".into();
    crate::items::record(&fixture.ledger, late).unwrap();
    assert!(
        crate::items::list(&fixture.ledger)
            .unwrap()
            .iter()
            .any(|item| item.id == "late-child")
    );
    let mut reports = vec![fixture.local.clone(), host("peer", "working")];
    for report in &mut reports {
        report.jobs.push(
            serde_json::from_value(json!({
                "id":"job","cmd":["true"],"cwd":"/host-owned/job","host":report.host.id,
                "owner":"owner","pane":"job-pane","state":"exited","exit":0,
                "started_ms":1,"ended_ms":2
            }))
            .unwrap(),
        );
    }
    reports[1].jobs.push(
        serde_json::from_value(json!({
            "id":"foreign","cmd":["true"],"cwd":"/host-owned/foreign","host":"peer",
            "owner":"other","pane":"peer-job","state":"exited","exit":0,
            "started_ms":1,"ended_ms":2
        }))
        .unwrap(),
    );
    project::derive(&local, reports, &(&fixture.policy).into(), &mut input).unwrap();
    assert!(input.gaps.is_empty(), "{:?}", input.gaps);
    for key in [
        "hosts",
        "status",
        "todos",
        "board",
        "sidebar_hosts",
        "jobs",
        "boards",
        "findings",
        "job_history",
        "empty_job_history",
        "agents",
        "portal_board",
        "inbox",
        "portal",
    ] {
        assert!(
            input.views[key]["data"].is_object() || input.views[key]["data"].is_array(),
            "{key}"
        );
        assert_eq!(input.views[key]["gaps"], json!([]));
        assert!(
            !input.views[key].to_string().contains("late-child"),
            "{key}"
        );
    }
    let owner = &input.views["boards"]["data"]["owner"];
    assert!(
        owner["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["title"] == "Captured title")
    );
    assert_owner_scoped_job_history(&input.views);
    let mut producer = Publisher::new().unwrap();
    let published = producer.replace(input).unwrap();
    let portal: dogsled_contract::PortalSnapshot =
        serde_json::from_value(published.views["portal"]["data"].clone()).unwrap();
    assert_eq!(portal.epoch, published.epoch);
    assert_eq!(portal.revision, published.revision);
    assert_eq!(portal.published_ms, published.published_ms);
    assert_eq!(
        serde_json::to_value(portal.board.unwrap()).unwrap(),
        published.views["portal_board"]["data"]
    );
    assert_eq!(
        serde_json::to_value(portal.agents.unwrap()).unwrap(),
        published.views["agents"]["data"]
    );
    assert_eq!(
        serde_json::to_value(portal.inbox.unwrap()).unwrap(),
        published.views["inbox"]["data"]
    );
}

#[test]
fn closed_owner_requests_leave_publication_but_keep_durable_history() {
    let mut fixture = Fixture::new();
    let question: crate::web::store::Entry = serde_json::from_value(json!({
        "pending": {
            "id":"question-one","pane":"local-worker","session":"local-session",
            "cwd":"/repo","created_ms":1,
            "questions":{"questions":[{"id":"q","type":"text","question":"Which?"}]}
        }
    }))
    .unwrap();
    let review: crate::web::reviews::Record = serde_json::from_value(json!({
        "review": {
            "id":"review-one","pane":"local-worker","session":"local-session",
            "cwd":"/repo","path":"plans/change.md",
            "revisions":[{"n":1,"content":"# Plan","submitted_ms":1}],
            "annotations":[],"general":"","decision":null
        },
        "delivered":false
    }))
    .unwrap();
    crate::store::write(&fixture.ledger, |tx| {
        crate::web_store::questions::put(tx, &question)?;
        crate::web_store::reviews::put(tx, &review)
    })
    .unwrap();
    let mut projector = project::Projector::default();
    let mut publisher = Publisher::new().unwrap();
    let mut input = fixture.input();
    let local = projector.inputs(&fixture.fleet(), &input);
    project::derive(
        &local,
        vec![fixture.local.clone()],
        &(&fixture.policy).into(),
        &mut input,
    )
    .unwrap();
    let first = publisher.replace(input).unwrap();
    assert_eq!(first.views["inbox"]["data"]["count"], 2);
    let requests = &first.views["inbox"]["data"]["items"];
    assert_eq!(requests[0]["id"], review.review.id);
    assert_eq!(requests[1]["id"], question.pending.id);

    let mut items = crate::items::list(&fixture.ledger).unwrap();
    let closed = items
        .iter_mut()
        .find(|item| item.id == "local-child")
        .unwrap();
    closed.closed_ms = Some(NOW - 1);
    closed.branch = Some(crate::done::Branch {
        repo: "/execution-only/repo".into(),
        name: "feat/retained".into(),
        ahead: 2,
        landed: false,
        gone: None,
    });
    crate::store::put_items(&fixture.ledger, &items).unwrap();
    fixture.local.probe.as_mut().unwrap().agent_panes.clear();
    let mut peer = host("peer", "idle");
    peer.probe.as_mut().unwrap().agent_panes[0].pane = "local-worker".into();
    let mut input = fixture.input();
    let local = projector.inputs(&fixture.fleet(), &input);
    project::derive(
        &local,
        vec![fixture.local.clone(), peer],
        &(&fixture.policy).into(),
        &mut input,
    )
    .unwrap();
    let changed = publisher.replace(input).unwrap();
    assert_eq!(changed.epoch, first.epoch);
    assert!(changed.revision > first.revision);
    let portal = &changed.views["portal"]["data"];
    assert_eq!(portal["inbox"], json!({"count":0,"items":[]}));
    assert_eq!(portal["inbox"], changed.views["inbox"]["data"]);
    let agents = portal["agents"].as_array().unwrap();
    assert!(agents.iter().all(|agent| agent["host"] != "local"));
    assert!(
        agents
            .iter()
            .any(|agent| agent["host"] == "peer" && agent["pane"] == "local-worker")
    );
    let row = portal["board"]["repos"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|repo| repo["rows"].as_array().unwrap())
        .find(|row| row["id"] == "local-child")
        .unwrap();
    assert_eq!(row["pane"], "local-worker");
    assert_eq!(row["state"], "closed");
    assert_eq!(
        serde_json::to_value(crate::items::list(&fixture.ledger).unwrap()).unwrap(),
        serde_json::to_value(items).unwrap(),
    );
    let retained = crate::store::read(&fixture.ledger, |tx| {
        Ok((
            crate::web_store::questions::get(tx, "question-one")?,
            crate::web_store::reviews::get(tx, "review-one")?,
        ))
    })
    .unwrap();
    assert_eq!(json!(retained), json!((question, review)));
}

#[test]
fn autonomy_projection_attributes_a_remote_workers_decision_to_its_lead() {
    let fixture = Fixture::new();
    let mut input = fixture.input();
    input.local.insert("host".into(), json!({
        "owned_work": {"version":1,"status":"ready","hostname":"machine-a","owned":[],"executions":[]},
        "autonomy":{"version":1,"fleet":false,"agents":["local-worker"],"decisions":[]},
    }));
    let mut worker = host("peer-id", "working");
    worker.host.label = "peer-label".into();
    let decision = json!({"id":"d1","host":"machine-b","pane":"peer-id-worker",
        "owner_host":"machine-a","owner_pane":"local-worker","created_ms":7,"source":"agent",
        "title":"Export CSV","decision":"Use CSV","why":"The reader accepts CSV"});
    let mut peer = super::super::peers::Ownership::default();
    peer.replace(Some(&json!({
        "owned_work":{"version":1,"status":"ready","hostname":"machine-b","owned":[],"executions":[{
            "kind":"agent","request_id":"r1","owner_hostname":"machine-a","owner_pane":"local-worker",
            "pane":"peer-id-worker","title":"worker","job_label":null
        }]},
        "autonomy":{"version":1,"fleet":false,"agents":[],"decisions":[decision.clone()]}
    })), true);
    let mut older = super::super::peers::Ownership::default();
    older.replace(Some(&json!({})), true);
    let mut projector = project::Projector::default();
    let local = projector.inputs(&fixture.fleet(), &input);
    project::derive_with_ownership(
        &local,
        vec![fixture.local.clone(), worker, host("older", "idle")],
        &(&fixture.policy).into(),
        &mut input,
        BTreeMap::from([("peer-id".into(), peer), ("older".into(), older)]),
    )
    .unwrap();
    let snapshot = &input.views["portal"]["data"];
    assert_eq!(
        snapshot["autonomy"],
        json!({"fleet":[],"unsupported":["older"]})
    );
    let agents = &snapshot["agents"];
    assert_eq!(agents[0]["autonomous"], "agent");
    assert_eq!(agents[0]["decisions"], json!({"count":1,"newest_ms":7}));
    assert_eq!(agents[1]["autonomous"], "owner");
    assert_eq!(agents[1]["decisions"], agents[0]["decisions"]);
    assert_eq!(
        input.views["autonomy"]["data"]["panes"],
        json!({"local-worker":"agent"})
    );
    let mut expected = decision;
    expected["host"] = "peer-label".into();
    assert_eq!(
        input.views["autonomy"]["data"]["decisions"],
        json!([expected])
    );
}

#[test]
fn fleet_agent_projection_keeps_same_pane_on_distinct_hosts() {
    let mut fixture = Fixture::new();
    fixture.local.probe.as_mut().unwrap().agent_panes[0]
        .session
        .model = Some("local-model".into());
    let mut input = fixture.input();
    let mut projector = project::Projector::default();
    let local = projector.inputs(&fixture.fleet(), &input);
    let mut peer = host("peer", "working");
    peer.host.label = "netcup".into();
    peer.probe.as_mut().unwrap().agent_panes[0].session.model = Some("peer-model".into());
    peer.probe.as_mut().unwrap().agent_panes[0].pane = "local-worker".into();
    let reports = vec![fixture.local.clone(), peer];
    project::derive(
        &local,
        reports.clone(),
        &(&fixture.policy).into(),
        &mut input,
    )
    .unwrap();
    let agents = &input.views["portal"]["data"]["agents"];
    assert_eq!(agents.as_array().unwrap().len(), 2);
    assert_eq!(agents[0]["host"], "local");
    assert_eq!(agents[1]["host"], "netcup");
    assert_eq!(agents[0]["pane"], agents[1]["pane"]);
    assert_eq!(agents[0]["model"], "local-model");
    assert_eq!(agents[1]["model"], "peer-model");
    assert_eq!(*agents, input.views["agents"]["data"]);
    assert_eq!(agents[1]["repository"], "github.com/owner/repository");
    // A peer-only composition must use the current time, not the last local capture time.
    input.published_ms += crate::node::STALE_MS + 1;
    project::derive(&local, reports, &(&fixture.policy).into(), &mut input).unwrap();
    assert_eq!(input.views["agents"]["data"][1]["state"], "unknown");
    assert!(input.views["agents"]["data"][1].get("model").is_none());
}

#[test]
fn published_owner_board_preserves_captured_enrichment() {
    let mut fixture = Fixture::new();
    let agent = &mut fixture.local.probe.as_mut().unwrap().agent_panes[0];
    agent.done = true;
    agent.handoff = Some("recorded".into());
    agent.worktree = Some(crate::facts::Worktree {
        path: "/host-owned/tree".into(),
        branch: "work".into(),
        ahead: 2,
        dirty: true,
        ..crate::facts::Worktree::default()
    });
    let message = serde_json::from_value(json!({
        "id":"unread","terminal":"owner-terminal","pane":"owner",
        "from":{"host":"local","pane":"local-worker"},"kind":"message","text":"result",
        "created_ms":2,"state":"pending","attempts":0,"next_ms":0
    }))
    .unwrap();
    crate::store::write(&fixture.ledger, |tx| {
        crate::web_store::inbox::put_records(tx, "owner-terminal", &[message])
    })
    .unwrap();
    let mut input = fixture.input();
    let status: Status = serde_json::from_value(input.local["status"].clone()).unwrap();
    let todos: Vec<crate::board::TodoSections> =
        serde_json::from_value(input.local["todos"].clone()).unwrap();
    let mut expected = crate::board::build(&status, Some("owner"), NOW);
    let messages =
        crate::store::read(&fixture.ledger, crate::web_store::inbox::all_records).unwrap();
    let captured = crate::board::capture_enrichment(&expected, &status, messages, &fixture.shell);
    crate::board::enrich_captured(&mut expected, &status, &todos, &captured);
    let local = project::Projector::default().inputs(&fixture.fleet(), &input);
    project::derive(
        &local,
        vec![fixture.local.clone()],
        &(&fixture.policy).into(),
        &mut input,
    )
    .unwrap();
    assert_eq!(
        input.views["boards"]["data"]["owner"],
        serde_json::to_value(expected).unwrap()
    );
    let row = input.views["boards"]["data"]["owner"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "local-child")
        .unwrap();
    assert_eq!(row["unseen"], true);
    assert_eq!(row["cleanup"]["action"], "commit");
    assert_eq!(row["title"], "Captured title");
}

fn local_parts(value: &Value) -> Value {
    match value {
        Value::Array(values) => Value::Array(
            values
                .iter()
                .filter(|value| {
                    !["host", "id", "label"]
                        .iter()
                        .any(|key| value.get(key).and_then(Value::as_str) == Some("peer"))
                        && value.get("id").and_then(Value::as_str) != Some("peer-child")
                })
                .map(local_parts)
                .collect(),
        ),
        Value::Object(values) => Value::Object(
            values
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "peer-child" | "published_ms"))
                .map(|(key, value)| (key.clone(), local_parts(value)))
                .collect(),
        ),
        value => value.clone(),
    }
}

#[test]
fn peer_only_compose_reuses_local_inputs_without_ledger_or_shell_reads() {
    let fixture = Fixture::new();
    let input = fixture.input();
    let mut projector = project::Projector::default();
    let local = projector.inputs(&fixture.fleet(), &input);
    let mut observers = super::super::peers_runtime::Observers::default();
    let mut before = input.clone();
    observers
        .compose(
            &fixture.fleet(),
            &mut before,
            NOW,
            vec![fixture.local.clone(), host("peer", "working")],
        )
        .unwrap();
    let calls = fixture.shell.calls.lock().unwrap().len();
    // A directory blocker makes any attempted ledger connection fail, instead of relying
    // on an in-memory counter that could miss an alternative database access path.
    let saved = fixture.ledger.dir.with_extension("saved");
    std::fs::rename(&fixture.ledger.dir, &saved).unwrap();
    std::fs::write(&fixture.ledger.dir, b"ledger access forbidden").unwrap();
    let reused = projector.inputs(&fixture.fleet(), &input);
    assert!(Arc::ptr_eq(&local, &reused));
    let mut after = input;
    after.published_ms += 100;
    observers
        .compose(
            &fixture.fleet(),
            &mut after,
            NOW + 100,
            vec![fixture.local.clone(), host("peer", "idle")],
        )
        .unwrap();
    assert!(
        before.views["status"]["data"]["stopped_activity"]
            .get("peer-child")
            .is_none()
    );
    assert_eq!(
        after.views["status"]["data"]["stopped_activity"]["peer-child"],
        "stopped; prompt undelivered"
    );
    for key in ["hosts", "sidebar_hosts"] {
        assert_eq!(
            before.views[key]["data"][0], after.views[key]["data"][0],
            "{key} local bytes"
        );
    }
    for key in ["board", "boards"] {
        let a = if key == "board" {
            &before.views[key]["data"]
        } else {
            &before.views[key]["data"]["owner"]
        };
        let b = if key == "board" {
            &after.views[key]["data"]
        } else {
            &after.views[key]["data"]["owner"]
        };
        let local_rows = |board: &Value| {
            board["rows"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["host"] == "local")
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            serde_json::to_vec(&local_rows(a)).unwrap(),
            serde_json::to_vec(&local_rows(b)).unwrap()
        );
    }
    assert_eq!(
        local_parts(&before.views["agents"]),
        local_parts(&after.views["agents"])
    );
    assert_eq!(before.views["agents"]["data"][1]["state"], "working");
    assert_eq!(after.views["agents"]["data"][1]["state"], "idle");
    for key in ["todos", "jobs", "findings", "job_history", "inbox"] {
        assert_eq!(
            serde_json::to_vec(&before.views[key]).unwrap(),
            serde_json::to_vec(&after.views[key]).unwrap(),
            "{key}"
        );
    }
    for (key, view) in before.views.iter() {
        assert_eq!(
            serde_json::to_vec(&local_parts(view)).unwrap(),
            serde_json::to_vec(&local_parts(&after.views[key])).unwrap(),
            "{key} local-derived bytes"
        );
    }
    assert_ne!(before.views["status"], after.views["status"]);
    assert_eq!(calls, fixture.shell.calls.lock().unwrap().len());
    assert_eq!(before.gaps, []);
    assert_eq!(after.gaps, []);
    std::fs::remove_file(&fixture.ledger.dir).unwrap();
    std::fs::rename(saved, &fixture.ledger.dir).unwrap();
}

#[test]
fn collection_gaps_reach_every_view_and_missing_inputs_are_not_empty_success() {
    let fixture = Fixture::new();
    let mut input = fixture.input();
    let mut projector = project::Projector::default();
    let previous = projector.inputs(&fixture.fleet(), &input);
    input.local.remove("status");
    input.gaps.push(Gap {
        domain: "status".into(),
        availability: Availability::Failed,
        detail: "inventory capture failed".into(),
    });
    let local = projector.inputs(&fixture.fleet(), &input);
    assert!(
        !Arc::ptr_eq(&previous, &local),
        "failed captures cannot reuse stale success"
    );
    project::derive(
        &local,
        vec![fixture.local.clone()],
        &(&fixture.policy).into(),
        &mut input,
    )
    .unwrap();
    for (key, view) in input.views.iter() {
        // Agents and catalogues do not derive from the failed capture;
        // catalogues report their own read failure in `data.error`.
        if matches!(key.as_str(), "agents" | "repos" | "models" | "lead_starts") {
            assert_eq!(view["gaps"], json!([]));
            continue;
        }
        assert!(
            view["gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["detail"] == "inventory capture failed"),
            "{key}"
        );
    }
    for key in [
        "status",
        "board",
        "boards",
        "job_history",
        "portal_board",
        "inbox",
    ] {
        assert!(input.views[key]["data"].is_null(), "{key}");
    }
    assert!(input.views["agents"]["data"].is_array());
    assert_ne!(
        input.views["portal"]["data"]["gaps"]
            .as_array()
            .unwrap()
            .as_slice(),
        [] as [Value; 0]
    );
}

#[test]
fn failed_terminal_capture_gaps_agents_and_owner_findings() {
    let fixture = Fixture::new();
    let _ = fixture.input();
    fixture
        .shell
        .on("herdr agent list", "unavailable terminal source");
    let mut collector = super::super::collect::Collector::with_scripted_shell();
    let collected = collector.collect(&fixture.fleet().node(), NOW);
    assert!(collected.sample.is_err());
    let mut input = collected.input;
    let captured = project::Projector::default().inputs(&fixture.fleet(), &input);
    project::derive(
        &captured,
        collector.reports(),
        &(&fixture.policy).into(),
        &mut input,
    )
    .unwrap();
    assert!(input.views["inbox"]["data"].is_null());
    assert!(input.views["portal"]["data"]["inbox"].is_null());
    for key in ["agents", "findings", "inbox"] {
        assert!(input.views[key]["data"].is_null(), "{key}");
        assert!(
            input.views[key]["gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["domain"] == "terminals" && gap["availability"] == "failed"),
            "{key}"
        );
    }
}

#[test]
fn headroom_wire_round_trip_preserves_no_sample_unbounded_and_ordering() {
    let values: Vec<_> = [f64::NEG_INFINITY, -2.0, 0.0, 8.5, f64::INFINITY]
        .into_iter()
        .map(|headroom| crate::plan::Headroom {
            host: format!("host-{headroom}"),
            headroom,
            eligible: headroom != f64::NEG_INFINITY,
            reason: None,
            live_agents: 0,
        })
        .collect();
    let wire = serde_json::to_value(&values).unwrap();
    assert_eq!(wire[0]["headroom"], "no_sample");
    assert_eq!(wire[4]["headroom"], "unbounded");
    let old = r#"{"host":"old","headroom":null,"eligible":false,"live_agents":0}"#;
    let old: crate::plan::Headroom = serde_json::from_str(old).unwrap();
    assert_eq!(old.headroom, f64::NEG_INFINITY);
    let finite = r#"{"host":"finite","headroom":8.5,"eligible":true,"live_agents":2}"#;
    let finite_value: crate::plan::Headroom = serde_json::from_str(finite).unwrap();
    assert_eq!(serde_json::to_string(&finite_value).unwrap(), finite);
    let decoded: Vec<crate::plan::Headroom> = serde_json::from_value(wire).unwrap();
    assert_eq!(decoded, values);
    assert_eq!(crate::plan::choose(&decoded), crate::plan::choose(&values));
    let mut no_sample = host("local", "idle");
    no_sample.probe.as_mut().unwrap().busy = None;
    no_sample.headroom = Some(crate::plan::evaluate(
        no_sample.probe.as_ref().unwrap(),
        &(&Policy::default()).into(),
    ));
    let decoded: HostReport =
        serde_json::from_value(serde_json::to_value(&no_sample).unwrap()).unwrap();
    assert_eq!(decoded.headroom.unwrap().headroom, f64::NEG_INFINITY);
}
