use super::*;
use serde_json::json;

#[test]
fn tick_admits_pending_without_locking_finished_tickets() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let finished = [
        settlement_ticket("old-admitted", "admitted"),
        settlement_ticket("old-failed-agent", "failed"),
        settlement_ticket("old-cancelled", "cancelled"),
    ];
    crate::store::put_tickets(&ledger, &finished).unwrap();
    // The failed agent already settled: its admission finished.
    settlement_admission(&ledger, "old-failed-agent", false, true);
    let pending = work::enqueue(&ledger, place_request(&ledger, "new-place"), false, 100).unwrap();
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    let shell = Fake::new();
    let policy = Policy {
        memory_reserve_bytes: 0,
        ..Policy::default()
    };
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);

    work::tick(
        &actions(&fleet, 100),
        &crate::launch::ReleaseRetries::default(),
        100,
    )
    .unwrap();

    assert_eq!(
        work::queued(&ledger, &pending).unwrap().unwrap().state,
        "admitted"
    );
    let admissions = ledger.child("admissions");
    for ticket in finished {
        assert!(!admissions.lock_path(&ticket.request.id).exists());
    }
}

fn save_close_candidate(
    ledger: &Ledger,
    item: Item,
    admitted_ms: Option<u64>,
    admission_pane: &str,
) -> work::Launch {
    let id = &item.id;
    settlement_admission(ledger, id, false, false);
    let mut attempt = crate::admissions::get(ledger, id).unwrap().unwrap();
    attempt.finished_ms = admitted_ms;
    attempt.result = Some(json!({"pane": admission_pane}));
    crate::admissions::put(ledger, id, &attempt).unwrap();
    items::record(ledger, item).unwrap();
    attempt.launch.unwrap()
}

fn save_confirmed_progress(ledger: &Ledger, launch: &work::Launch, closed_ms: Option<u64>) {
    crate::launch_store::put_progress_value(
        ledger,
        &launch.id,
        &json!({
            "request": launch, "pane": "child", "attempted": true, "confirmed": true,
            "result": {}, "closed_ms": closed_ms, "finished_ms": closed_ms
        }),
    )
    .unwrap();
}

#[test]
fn finished_reconciliation_only_locks_candidates_and_stops_after_completion() {
    let ledger = Ledger::temporary();
    let closed = |id: &str| Item {
        id: id.into(),
        kind: "agent".into(),
        host: "local".into(),
        pane: "child".into(),
        owner_pane: "owner".into(),
        created_ms: 100,
        closed_ms: Some(500),
        ..Item::default()
    };
    let attempt_only = "attempt-only";
    save_close_candidate(&ledger, closed(attempt_only), None, "child");
    let launch_only = "launch-only";
    let launch = save_close_candidate(&ledger, closed(launch_only), Some(400), "child");
    save_confirmed_progress(&ledger, &launch, None);
    let settled = "settled";
    let launch = save_close_candidate(&ledger, closed(settled), Some(400), "child");
    save_confirmed_progress(&ledger, &launch, Some(500));
    items::record(&ledger, closed("no-admission")).unwrap();
    save_close_candidate(&ledger, closed("remote-finished"), Some(400), "child");
    save_close_candidate(&ledger, closed("wrong-pane"), None, "other-pane");
    save_close_candidate(
        &ledger,
        Item {
            resource_closed_ms: Some(500),
            ..closed("resource-close")
        },
        None,
        "child",
    );
    save_close_candidate(
        &ledger,
        Item {
            kind: "job".into(),
            ..closed("unproven-job")
        },
        None,
        "child",
    );

    work::reconcile_finished(&ledger).unwrap();

    let admissions = ledger.child("admissions");
    for (id, finished) in [(attempt_only, 500), (launch_only, 400)] {
        assert!(admissions.lock_path(id).exists(), "{id}");
        assert_eq!(
            crate::admissions::get(&ledger, id)
                .unwrap()
                .unwrap()
                .finished_ms,
            Some(finished),
            "{id}"
        );
        std::fs::remove_file(admissions.lock_path(id)).unwrap();
    }
    let progress = crate::launch_store::progress(&ledger, launch_only)
        .unwrap()
        .unwrap();
    assert_eq!(
        (progress.closed_ms, progress.finished_ms),
        (Some(500), Some(500))
    );
    assert!(!ledger.child("launches").lock_path(attempt_only).exists());

    let before = crate::store::transaction_counts();
    work::reconcile_finished(&ledger).unwrap();
    assert_eq!(crate::store::transaction_counts().1, before.1);
    for id in [
        attempt_only,
        launch_only,
        settled,
        "no-admission",
        "remote-finished",
        "wrong-pane",
        "resource-close",
        "unproven-job",
    ] {
        assert!(!admissions.lock_path(id).exists(), "{id}");
    }
}

#[test]
fn finished_reconciliation_refuses_conflicting_execution_close_time() {
    let ledger = Ledger::temporary();
    let id = "conflicting-close";
    let launch = save_close_candidate(
        &ledger,
        Item {
            id: id.into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "child".into(),
            owner_pane: "owner".into(),
            created_ms: 100,
            closed_ms: Some(500),
            ..Item::default()
        },
        Some(400),
        "child",
    );
    save_confirmed_progress(&ledger, &launch, Some(400));

    let error = work::reconcile_finished(&ledger).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("closed execution provenance changed")
    );
    let progress = crate::launch_store::progress(&ledger, id).unwrap().unwrap();
    assert_eq!(progress.closed_ms, Some(400));
}

fn save_finished_with_cancellation(ledger: &Ledger, notified: bool) -> work::Ticket {
    let mut ticket = settlement_ticket("finished", "admitted");
    ticket.notified = notified;
    crate::store::put_tickets(ledger, &[&ticket]).unwrap();
    let saved = work::Cancellation {
        version: 1,
        completion_version: Some(1),
        finished_ms: Some(1000),
        operation_id: new_id(),
        ticket: work::Ticket {
            state: "pending".into(),
            finished_ms: None,
            ..ticket.clone()
        },
        admission: None,
        preparation: None,
        placement: None,
        outcome: crate::prepare::disposition::Outcome::NotStarted,
        release: "not_needed".into(),
        intent: None,
        acknowledgement: None,
        error: None,
        held: None,
    };
    crate::job_store::put_cancellation(ledger, &saved).unwrap();
    ticket
}

#[test]
fn tick_projects_saved_cancellation_before_sending_an_admitted_notice() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let ticket = save_finished_with_cancellation(&ledger, false);
    // Prove the inbox can receive a notice in this pass for a ticket without cancellation.
    let mut control = settlement_ticket("other-finished", "admitted");
    control.notified = false;
    crate::store::write(&ledger, |tx| crate::tables::put_ticket(tx, &control)).unwrap();
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    crate::inbox::claim(
        &ledger,
        "term_owner",
        &crate::inbox::Reader {
            harness: "claude".into(),
            pane: "owner".into(),
            registered_ms: 100,
        },
        100,
    )
    .unwrap();
    let shell = Fake::new();
    shell.on("herdr agent list", r#"{"result":{"agents":[{"pane_id":"owner","agent":"claude","agent_status":"working","terminal_id":"term_owner"}]}}"#);
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);

    work::tick(
        &actions(&fleet, 101),
        &crate::launch::ReleaseRetries::default(),
        101,
    )
    .unwrap();

    assert_eq!(
        work::queued(&ledger, &ticket.id).unwrap().unwrap().state,
        "cancelled"
    );
    let received = crate::inbox::received(&ledger, "term_owner").unwrap();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].id, format!("ticket-{}", control.id));
}

#[test]
fn tick_repairs_saved_cancellation_for_an_already_notified_ticket() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let ticket = save_finished_with_cancellation(&ledger, true);
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);

    work::tick(
        &actions(&fleet, 100),
        &crate::launch::ReleaseRetries::default(),
        100,
    )
    .unwrap();

    assert_eq!(
        work::queued(&ledger, &ticket.id).unwrap().unwrap().state,
        "cancelled"
    );
}

fn capable_snapshot(current: &Snapshot) -> String {
    let mut value = serde_json::to_value(current).unwrap();
    value["request_validity"] = json!(1);
    value.to_string()
}

fn missing_pane_snapshot(peer: &Host) -> Snapshot {
    let mut current = snapshot(100);
    current.probe.host = peer.id.clone();
    current.probe.panes.clear();
    current.probe.disk_free_percent = 1.0;
    current
}

#[test]
fn late_remote_admission_uses_launch_host_clock_before_closing_a_missing_pane() {
    let retries = crate::launch::ReleaseRetries::default();
    // With skew, the owner's admission time is later than even the disappearance sample.
    for owner_skew in [0, 20_000] {
        let ledger = Ledger::temporary();
        let shell = Fake::new();
        let policy = Policy {
            memory_reserve_bytes: 0,
            ..Policy::default()
        };
        let peer = Host {
            id: "peer".into(),
            label: "peer".into(),
            target: Some("peer-ssh".into()),
        };
        let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![peer.clone()]);
        let remote = |args: &[String]| format!("ssh {}", fleet.remote_argv(&peer, args).join(" "));
        let mut current = missing_pane_snapshot(&peer);
        shell.on(&remote(&["snapshot".into()]), &capable_snapshot(&current));
        let request = Request {
            action: Action::Agent {
                kind: "pi".into(),
                name: "worker".into(),
                message: "go".into(),
                profile: None,
            },
            ..pinned(&ledger, "late-child", "peer")
        };
        let queued_at = 100 + owner_skew;
        let mut ingestion = crate::observation::peers::Ingestion::default();
        ingestion
            .refresh(&fleet, &peer, queued_at, Vec::new(), false)
            .unwrap();
        work::enqueue(&ledger, request.clone(), false, queued_at).unwrap();
        work::tick(&actions(&fleet, queued_at), &retries, queued_at).unwrap();
        assert_eq!(work::queue(&ledger).unwrap()[0].state, "pending");
        items::reconcile(&ledger, &reports(&fleet, queued_at), queued_at).unwrap();
        assert!(items::list(&ledger).unwrap().is_empty());

        // This snapshot permits admission but still predates the pane's creation.
        current.sampled_ms = 11_000;
        current.probe.disk_free_percent = 99.0;
        shell.on(&remote(&["snapshot".into()]), &capable_snapshot(&current));
        let launch: work::Launch = serde_json::from_value(json!({
            "id":request.id,"validity":request.validity,"action":request.action,"host":"peer","cwd":"/",
            "owner":"owner","owner_host":"origin","pane":null,"workspace":null,"workspace_name":null
        }))
        .unwrap();
        shell.on(
            &remote(&[
                "launch".into(),
                "--preparation-protocol".into(),
                crate::prepare::disposition::VERSION.to_string(),
                "--request".into(),
                serde_json::to_string(&launch).unwrap(),
                "--request-validity".into(),
                "1".into(),
            ]),
            &json!({"host":"peer","pane":"child","launch_confirmed_ms":22_000}).to_string(),
        );
        // Reservation IDs are generated at runtime; script just that transport operation.
        let reserving = ReservingShell(&shell);
        let fleet = Fleet::cold(
            &reserving,
            fleet.ledger,
            fleet.policy,
            fleet.home,
            fleet.hosts,
        );
        let admitted_at = 11_000 + owner_skew;
        ingestion
            .refresh(&fleet, &peer, admitted_at, Vec::new(), false)
            .unwrap();
        work::tick(&actions(&fleet, admitted_at), &retries, admitted_at).unwrap();
        assert_eq!(work::queue(&ledger).unwrap()[0].state, "admitted");
        let item = items::list(&ledger).unwrap().remove(0);
        assert_eq!(item.created_ms, admitted_at);
        assert_eq!(item.launch_confirmed_ms, Some(22_000));
        let mut reports = reports(&fleet, admitted_at);
        for sampled in [11_000, 22_000] {
            reports[0].sampled_ms = Some(sampled);
            items::reconcile(&ledger, &reports, admitted_at).unwrap();
            assert!(items::list(&ledger).unwrap()[0].closed_ms.is_none());
        }
        reports[0].sampled_ms = Some(22_001);
        reports[0].probe.as_mut().unwrap().panes.push(Pane {
            pane_id: "child".into(),
            ..Pane::default()
        });
        items::reconcile(&ledger, &reports, admitted_at).unwrap();
        assert!(items::list(&ledger).unwrap()[0].closed_ms.is_none());
        reports[0].probe.as_mut().unwrap().panes.clear();
        // Neither another host nor a stale report proves this child's disappearance.
        reports[0].host.id = "other".into();
        items::reconcile(&ledger, &reports, admitted_at).unwrap();
        reports[0].host.id = "peer".into();
        items::reconcile(&ledger, &reports, 60_000).unwrap();
        assert!(items::list(&ledger).unwrap()[0].closed_ms.is_none());
        items::reconcile(&ledger, &reports, admitted_at).unwrap();
        assert_eq!(
            items::list(&ledger).unwrap()[0].closed_ms,
            Some(admitted_at)
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}

#[derive(Debug)]
struct ReservingShell<'a>(&'a Fake);

impl crate::shell::Shell for ReservingShell<'_> {
    fn run(&self, program: &str, args: &[String]) -> crate::error::Result<crate::shell::Output> {
        if program == "ssh" && args.last().is_some_and(|arg| arg.contains("host reserve ")) {
            return Ok(crate::shell::Output {
                status: 0,
                stdout: json!({"reserved":true,"headroom":null}).to_string(),
                stderr: String::new(),
            });
        }
        self.0.run(program, args)
    }
}

#[test]
fn job_end_rule_does_not_use_agent_launch_evidence() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    let mut current = snapshot(200);
    current.jobs.push(
        serde_json::from_value(json!({
            "id":"job","cmd":["true"],"cwd":"/","host":"local","owner":"owner",
            "pane":"child","state":"idle","exit":0,"signal":null,"reason":null,
            "started_ms":100,"ended_ms":200,"timeout_ms":null,"idle_timeout_ms":null
        }))
        .unwrap(),
    );
    crate::host_store::put_snapshot(&ledger, &current).unwrap();
    items::record(
        &ledger,
        Item {
            id: "job".into(),
            kind: "job".into(),
            host: "local".into(),
            pane: "child".into(),
            owner_pane: "owner".into(),
            created_ms: 100,
            launch_confirmed_ms: Some(300),
            ..Item::default()
        },
    )
    .unwrap();
    items::reconcile(&ledger, &reports(&fleet, 200), 200).unwrap();
    assert_eq!(items::list(&ledger).unwrap()[0].closed_ms, Some(200));
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn a_missing_pane_does_not_close_a_running_job() {
    // A snapshot without the pane is not job completion, even after dispatch.
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    let mut current = snapshot(200);
    current.probe.panes.clear();
    current.jobs.push(
        serde_json::from_value(json!({
            "id":"job","cmd":["true"],"cwd":"/","host":"local","owner":"owner",
            "pane":"child","state":"working","exit":null,"signal":null,"reason":null,
            "started_ms":250,"ended_ms":null,"timeout_ms":null,"idle_timeout_ms":null
        }))
        .unwrap(),
    );
    crate::host_store::put_snapshot(&ledger, &current).unwrap();
    items::record(
        &ledger,
        Item {
            id: "job".into(),
            kind: "job".into(),
            host: "local".into(),
            pane: "child".into(),
            owner_pane: "owner".into(),
            created_ms: 100,
            launch_confirmed_ms: Some(300),
            ..Item::default()
        },
    )
    .unwrap();
    for sampled in [200, 300, 301] {
        let mut reports = reports(&fleet, sampled);
        reports[0].sampled_ms = Some(sampled);
        items::reconcile(&ledger, &reports, sampled).unwrap();
        assert_eq!(
            items::list(&ledger).unwrap()[0].closed_ms,
            None,
            "sample {sampled}"
        );
    }
    // A legacy row may already have the bad timestamp. Nonterminal evidence leaves
    // it unproven; only a terminal record for this exact job repairs it.
    let mut saved = items::list(&ledger).unwrap();
    saved[0].closed_ms = Some(301);
    crate::store::put_items(&ledger, &saved).unwrap();
    let mut observed = reports(&fleet, 301);
    observed[0].sampled_ms = Some(400);
    items::reconcile(&ledger, &observed, 400).unwrap();
    assert_eq!(items::list(&ledger).unwrap()[0].job_ended_ms, None);

    observed[0].jobs[0].state = "idle".into();
    observed[0].jobs[0].ended_ms = Some(350);
    observed[0].jobs[0].pane = "different-pane".into();
    items::reconcile(&ledger, &observed, 400).unwrap();
    assert_eq!(items::list(&ledger).unwrap()[0].job_ended_ms, None);
    observed[0].jobs[0].pane = "child".into();
    items::reconcile(&ledger, &observed, 400).unwrap();
    let repaired = &items::list(&ledger).unwrap()[0];
    assert_eq!(repaired.closed_ms, Some(350));
    assert_eq!(repaired.job_ended_ms, Some(350));
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// A request that failed before it saved an admission never prepared or launched anything.
/// The service cancels it as not started, so the release frees what its hosts hold.
#[test]
fn a_failed_ticket_without_an_admission_settles_as_not_started() {
    let ledger = Ledger::temporary();
    let ticket = settlement_ticket("unadmitted", "failed");
    crate::store::put_tickets(&ledger, &[&ticket]).unwrap();

    work::settle_failed_dispatches(&ledger).unwrap();

    let saved = crate::job_store::cancellation(&ledger, "unadmitted")
        .unwrap()
        .unwrap();
    assert_eq!(saved.ticket.id, ticket.id);
    assert_eq!(
        saved.outcome,
        crate::prepare::disposition::Outcome::NotStarted
    );
    assert!(
        crate::admissions::get(&ledger, "unadmitted")
            .unwrap()
            .is_none()
    );
    assert_eq!(
        work::queued(&ledger, &ticket.id).unwrap().unwrap().state,
        "failed"
    );
}

/// A dispatch whose process stopped after it saved its admission leaves no launch and no
/// ticket. While a dispatcher holds the admission lock the attempt is live; once the lock is
/// free, the service saves its failed ticket and settles it as not started.
#[test]
fn an_abandoned_dispatch_gets_a_failed_ticket_and_settles_as_not_started() {
    let ledger = Ledger::temporary();
    let request = settlement_request("abandoned");
    crate::admissions::put_value(
        &ledger,
        "abandoned",
        &json!({"request": request, "launch": null, "error": null}),
    )
    .unwrap();

    let live = ledger.child("admissions").try_lock("abandoned").unwrap();
    work::settle_failed_dispatches(&ledger).unwrap();
    assert!(
        work::ticket_for_request(&ledger, "abandoned")
            .unwrap()
            .is_none()
    );
    drop(live);

    work::settle_failed_dispatches(&ledger).unwrap();
    let ticket = work::ticket_for_request(&ledger, "abandoned")
        .unwrap()
        .unwrap();
    assert_eq!(ticket.state, "failed");
    assert_eq!(
        ticket.error.as_deref(),
        Some("the dispatch stopped before it launched anything")
    );
    let saved = crate::job_store::cancellation(&ledger, "abandoned")
        .unwrap()
        .unwrap();
    assert_eq!(saved.ticket.id, ticket.id);
    assert_eq!(
        saved.outcome,
        crate::prepare::disposition::Outcome::NotStarted
    );
}
