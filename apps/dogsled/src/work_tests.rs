//! Admission and reconciliation with injected timestamps and a scripted OS seam.
use crate::config::Policy;
use crate::hosts::{Fleet, Host};
use crate::items::{self, Item};
use crate::ledger::{Ledger, new_id};
use crate::node::Snapshot;
use crate::probe::{Agent, AgentCounts, Memory, Pane, Probe};
use crate::shell::Fake;
use crate::work::{self, Action, Request};
use serde_json::json;

mod reconcile;

fn settlement_request(id: &str) -> Request {
    serde_json::from_value(json!({
        "id": id, "action": {"type": "agent", "kind": "pi", "name": id, "message": "task"},
        "cwd": "/", "owner": "owner", "owner_host": "origin",
        "validity": {"version": 1, "created_ms": 100}
    }))
    .unwrap()
}

fn settlement_admission(ledger: &Ledger, id: &str, certified: bool, finished: bool) {
    let request = settlement_request(id);
    let launch = json!({
        "id": id, "action": request.action, "host": "local", "cwd": "/",
        "owner": request.owner, "owner_host": request.owner_host, "validity": request.validity
    });
    let certificate = json!({
        "version": 2, "origin_host": "origin",
        "execution": {"executor": "dogsled", "ownerId": "owner", "requestId": id},
        "launch": launch, "binding": {"kind": "none"},
        "terminal_evidence": {"kind": "agent", "pane": id, "terminal": "terminal", "closed_ms": 1000},
        "custody_revision": 0, "released_references": ["execution", "recovery", "custody"]
    });
    let release = certified.then(|| {
        json!({
            "certificate": certificate,
            "acknowledgement": {"certificate": certificate, "accepted_ms": 1000}, "result": "closed"
        })
    });
    crate::admissions::put_value(
        ledger,
        id,
        &json!({
            "request": request, "host": Host::local(), "launch": launch,
            "finished_ms": finished.then_some(1000), "ordinary_release": release, "error": null
        }),
    )
    .unwrap();
}

fn settlement_ticket(id: &str, state: &str) -> work::Ticket {
    work::Ticket {
        id: format!("ticket-{id}"),
        request: settlement_request(id),
        finished_ms: (!matches!(state, "pending" | "admitting")).then_some(1000),
        created_ms: 100,
        state: state.into(),
        waiting: false,
        waiting_until_ms: None,
        wait_reason: None,
        notified: true,
        result: None,
        error: None,
        diagnostic: None,
        retry: crate::backoff::Backoff::default(),
    }
}

#[test]
fn settlement_ticket_states_only_block_the_matching_request() {
    let ledger = Ledger::temporary();
    assert!(work::references_released(&ledger, "missing").unwrap());
    for state in ["pending", "admitting", "admitted", "failed", "cancelled"] {
        crate::store::put_tickets(
            &ledger,
            &[
                settlement_ticket("target", state),
                settlement_ticket("unrelated", "pending"),
            ],
        )
        .unwrap();
        assert_eq!(
            work::references_released(&ledger, "target").unwrap(),
            !matches!(state, "pending" | "admitting"),
            "{state}"
        );
        assert!(work::references_released(&ledger, "missing").unwrap());
    }
    crate::store::write(&ledger, |tx| {
        tx.execute_batch("DROP TABLE tickets")?;
        Ok(())
    })
    .unwrap();
    assert!(work::references_released(&ledger, "target").is_err());
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn settlement_legacy_completion_requires_exact_item_provenance() {
    let ledger = Ledger::temporary();
    assert_eq!(
        work::admission_completion(&ledger, "missing").unwrap(),
        None
    );
    settlement_admission(&ledger, "unfinished", false, false);
    assert_eq!(
        work::admission_completion(&ledger, "unfinished").unwrap(),
        None
    );
    settlement_admission(&ledger, "target", false, true);
    let matching = Item {
        id: "target".into(),
        host: "local".into(),
        closed_ms: Some(1000),
        ..Item::default()
    };
    let unrelated = Item {
        id: "unrelated".into(),
        ..matching.clone()
    };
    for (host, closed_ms, resource_closed_ms, valid) in [
        ("local", Some(1000), None, true),
        ("peer", Some(1000), None, false),
        ("local", Some(1001), None, false),
        ("local", None, None, false),
        ("local", Some(1000), Some(1000), false),
    ] {
        let item = Item {
            host: host.into(),
            closed_ms,
            resource_closed_ms,
            ..matching.clone()
        };
        crate::store::put_items(&ledger, &vec![unrelated.clone(), item]).unwrap();
        let completion = work::admission_completion(&ledger, "target");
        if valid {
            assert_eq!(completion.unwrap(), Some(1000));
        } else {
            assert!(completion.is_err());
        }
        // Local close evidence alone never proves ordinary reference release.
        assert!(!work::settled(&ledger, "target", 2000).unwrap_or(false));
    }
    crate::store::put_items(&ledger, &vec![unrelated]).unwrap();
    assert!(work::admission_completion(&ledger, "target").is_err());
    crate::store::write(&ledger, |tx| {
        tx.execute_batch("DROP TABLE items")?;
        Ok(())
    })
    .unwrap();
    // Preserve the old is_ok_and behavior: a failed item read is not terminal proof.
    assert!(
        work::admission_completion(&ledger, "target")
            .unwrap_err()
            .to_string()
            .contains("completion timestamp contradicts terminal provenance")
    );
    settlement_admission(&ledger, "certified", true, true);
    assert_eq!(
        work::admission_completion(&ledger, "certified").unwrap(),
        Some(1000)
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn settlement_reads_only_matching_ticket_and_item_rows() {
    let ledger = Ledger::temporary();
    settlement_admission(&ledger, "target", false, true);
    crate::store::put_tickets(
        &ledger,
        &[
            settlement_ticket("target", "admitted"),
            settlement_ticket("unrelated", "pending"),
        ],
    )
    .unwrap();
    crate::store::put_items(
        &ledger,
        &vec![
            Item {
                id: "target".into(),
                host: "local".into(),
                closed_ms: Some(1000),
                ..Item::default()
            },
            Item {
                id: "unrelated".into(),
                ..Item::default()
            },
        ],
    )
    .unwrap();
    crate::store::write(&ledger, |tx| {
        tx.execute(
            "UPDATE tickets SET retry_attempts = -1 WHERE request_id = ?1",
            ["unrelated"],
        )?;
        tx.execute(
            "UPDATE items SET closed_ms = -1 WHERE id = ?1",
            ["unrelated"],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        work::admission_completion(&ledger, "target").unwrap(),
        Some(1000)
    );
    assert!(!work::references_released(&ledger, "target").unwrap());
    assert!(!work::settled(&ledger, "target", 2000).unwrap());
    crate::store::write(&ledger, |tx| {
        tx.execute(
            "UPDATE tickets SET retry_attempts = -1 WHERE request_id = ?1",
            ["target"],
        )?;
        tx.execute("UPDATE items SET closed_ms = -1 WHERE id = ?1", ["target"])?;
        Ok(())
    })
    .unwrap();
    assert!(work::references_released(&ledger, "target").is_err());
    assert!(work::admission_completion(&ledger, "target").is_err());
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

struct SeededReleaseFixture {
    admission: serde_json::Value,
    progress: serde_json::Value,
    certificate: crate::launch::ReferenceRelease,
}

fn seeded_release_fixture(request: &Request, now: u64) -> SeededReleaseFixture {
    let id = &request.id;
    let fixtures: serde_json::Value = serde_json::from_str(include_str!(
        "../../../crates/todo-core/tests/fixtures/unit-exports.json"
    ))
    .unwrap();
    let mut exported: serde_json::Value =
        serde_json::from_str(fixtures[0]["canonical"].as_str().unwrap()).unwrap();
    exported["digest"] = fixtures[0]["digest"].clone();
    let reference = &exported["contract"]["ref"];
    let execution = json!({"executor":"dogsled","ownerId":request.owner,"requestId":id});
    let binding =
        json!({"contract":reference,"execution":execution,"exportDigest":exported["digest"]});
    let committed = json!({"execution":execution,"binding":binding,"exported":exported});
    let launch = json!({
        "id":id,"action":request.action,"host":"worker","cwd":"/",
        "owner":request.owner,"owner_host":request.owner_host,"validity":request.validity,
        "unit":{"version":1,"execution":execution,"binding":binding,"exported":exported}
    });
    let receipt = json!({
        "ack":{"execution":execution,"unitRef":reference,"digest":exported["digest"],
            "sealEntryId":"seal","sessionLeafId":"leaf"},
        "sessionId":id,"replyEntryId":"reply","text":"final"
    });
    let admission = json!({
        "request":request,"launch":launch,"result":{"pane":"w2:p1"},"finished_ms":now,
        "host":{"id":"worker","label":"worker","target":"worker"},
        "unit":{"origin":reference,"execution":execution,"placement":{},"tool_call_id":"call",
            "committed":committed,"terminal_receipt":receipt,"settlement_ack":"returned",
            "returned":{"version":1,"eventId":"returned","binding":binding,"result":{
                "kind":"returned","evidence":{"execution":execution,"resultId":"reply","summary":"final"}}}}
    });
    let progress = json!({
        "request":launch,"pane":"w2:p1","terminal":"term","result":{},
        "attempted":true,"confirmed":true,"finished_ms":now,"terminal_receipt":receipt
    });
    let certificate = serde_json::from_value(json!({
        "version":1,"origin_host":"origin","execution":execution,"binding":binding,
        "launch":launch,"terminal_evidence":receipt,"custody_revision":0,
        "released_references":["execution","recovery","task_binding","custody"]
    }))
    .unwrap();
    SeededReleaseFixture {
        admission,
        progress,
        certificate,
    }
}

pub(super) fn assert_seeded_release_requires_matching_terminal_proof_and_an_ack_on_each_host() {
    use crate::work::Settlement::{Pending, Settled};

    let origin = Ledger::temporary();
    let host = Ledger::temporary();
    let id = "seeded-release";
    let now = crate::ledger::now_ms();
    let request = settlement_request(id);
    let SeededReleaseFixture {
        mut admission,
        mut progress,
        certificate,
    } = seeded_release_fixture(&request, now);
    crate::admissions::put_value(&origin, id, &admission).unwrap();
    crate::launch_store::put_progress_value(&host, id, &progress).unwrap();
    crate::store::put_items(
        &origin,
        &vec![Item {
            id: id.into(),
            kind: "agent".into(),
            host: "worker".into(),
            pane: "w2:p1".into(),
            owner_pane: request.owner.clone(),
            created_ms: 100,
            closed_ms: Some(now),
            ..Item::default()
        }],
    )
    .unwrap();
    for ledger in [&origin, &host] {
        crate::jobs::record_request_validity(ledger, id, request.validity).unwrap();
        crate::job_store::remember_owner(ledger, id, &request.owner, request.owner_host.as_deref())
            .unwrap();
        assert_eq!(
            work::settlement(ledger, id, now).unwrap(),
            Pending(work::PROVIDER_RELEASE_MISSING)
        );
    }
    let reports = |ledger, hostname| crate::holds::local(ledger, hostname, now, 90_000).unwrap();
    assert!(reports(&host, "worker").iter().any(|hold| {
        hold.code == "launch_reference"
            && hold.reason.contains("missing provider release certificate")
    }));
    assert!(reports(&origin, "origin").iter().any(|hold| {
        hold.code == "validity" && hold.reason.contains("missing provider release certificate")
    }));

    let shell = crate::shell::System::default();
    let ack = crate::launch::release_references(&host, &shell, &certificate).unwrap();
    let now = now.max(ack.accepted_ms);
    admission["unit"]["reference_release"] = json!({"certificate":certificate});
    crate::admissions::put_value(&origin, id, &admission).unwrap();
    assert_eq!(work::settlement(&host, id, now).unwrap(), Settled);
    assert_eq!(
        work::settlement(&origin, id, now).unwrap(),
        Pending("awaiting execution host release acknowledgement")
    );

    admission["unit"]["reference_release"]["acknowledgement"] = json!(ack);
    crate::admissions::put_value(&origin, id, &admission).unwrap();
    for (ledger, hostname) in [(&origin, "origin"), (&host, "worker")] {
        crate::jobs::expire(ledger, now).unwrap();
        assert!(work::settled(ledger, id, now).unwrap());
        let holds = crate::holds::local(ledger, hostname, now, 90_000).unwrap();
        assert!(
            !holds.iter().any(|hold| matches!(
                hold.code.as_str(),
                "validity" | "launch_reference" | "completion_missing" | "release_certificate"
            )),
            "{holds:?}"
        );
    }

    progress["origin_release"] = json!(ack);
    progress["terminal_receipt"] = serde_json::Value::Null;
    crate::launch_store::put_progress_value(&host, id, &progress).unwrap();
    assert_eq!(
        work::settlement(&host, id, now).unwrap(),
        Pending("missing or contradictory seeded terminal evidence")
    );
    for ledger in [origin, host] {
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}

/// A host that fenced a unit it never started accepts the origin's reference release with
/// that fence and keeps no launch progress. The fence settles the request's validity there.
pub(super) fn assert_an_unstarted_reference_release_settles_the_hosts_validity() {
    use crate::work::Settlement::{Pending, Settled};

    let host = Ledger::temporary();
    let id = "unstarted-release";
    let now = crate::ledger::now_ms();
    let mut request = settlement_request(id);
    let validity = crate::jobs::Validity::new(now);
    request.validity = Some(validity);
    let fence = crate::jobs::UnstartedRelease {
        id: id.into(),
        validity,
        owner: request.owner.clone(),
        owner_host: request.owner_host.clone().unwrap(),
    };
    crate::jobs::release_unstarted(&host, &fence).unwrap();
    let mut certificate =
        serde_json::to_value(seeded_release_fixture(&request, now).certificate).unwrap();
    certificate["terminal_evidence"] = json!({
        "kind":"refused","launch":certificate["launch"],"failed":"the host confirmed no start"
    });
    let certificate = serde_json::from_value(certificate).unwrap();

    let shell = crate::shell::System::default();
    let ack = crate::launch::release_references(&host, &shell, &certificate).unwrap();
    assert!(crate::launch_store::progress(&host, id).unwrap().is_none());
    let now = now.max(ack.accepted_ms);
    assert_eq!(work::settlement(&host, id, now).unwrap(), Settled);
    let holds = crate::holds::local(&host, "worker", now, 90_000).unwrap();
    assert!(
        !holds.iter().any(|hold| hold.code == "validity"),
        "{holds:?}"
    );

    // Without the fence, the release proves nothing.
    crate::store::write(&host, |tx| {
        tx.execute(
            "UPDATE job_validity SET unstarted_finished_ms = NULL WHERE id = ?1",
            [id],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(matches!(
        work::settlement(&host, id, now).unwrap(),
        Pending(_)
    ));
    std::fs::remove_dir_all(host.dir).unwrap();
}

/// Intake saved each request's validity, then failed before it saved a ticket or an admission.
/// Its origin fences an abandoned intake, but never one that may still be running.
pub(super) fn assert_an_origin_settles_the_validity_of_an_abandoned_intake() {
    let ledger = Ledger::temporary();
    let hostname = crate::inbox::hostname();
    let now = crate::ledger::now_ms();
    let hour = 60 * 60 * 1000;
    for (id, created) in [("abandoned", now - 2 * hour), ("intake", now)] {
        crate::store::write(&ledger, |tx| {
            crate::job_store::put_ingress(tx, id)?;
            crate::job_store::put_validity(tx, id, crate::jobs::Validity::new(created))?;
            crate::job_store::remember_owner_in(tx, id, "owner", Some(&hostname))
        })
        .unwrap();
    }
    let validity_holds = || {
        crate::holds::local(&ledger, &hostname, now, 90_000)
            .unwrap()
            .into_iter()
            .filter(|hold| hold.code == "validity")
            .filter_map(|hold| hold.request_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(validity_holds(), ["abandoned", "intake"]);

    work::settle_failed_dispatches(&ledger).unwrap();
    assert_eq!(validity_holds(), ["intake"]);
    assert!(work::settled(&ledger, "abandoned", now).unwrap());
    assert!(crate::jobs::reject_unstarted(&ledger, "abandoned").is_err());
    assert!(crate::jobs::reject_unstarted(&ledger, "intake").is_ok());
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// Before #793, a peer that refused a request saved its validity. The origin cancelled this
/// request before it saved a host, so the request never ran on that peer, or on any host.
pub(super) fn assert_a_request_cancelled_before_it_started_never_ran_on_a_peer() {
    let ledger = Ledger::temporary();
    let request = place_request(&ledger, "cancelled");
    let ticket = work::enqueue(&ledger, request.clone(), false, 100).unwrap();
    assert!(
        work::never_ran_on(&ledger, "cancelled", "peer")
            .unwrap()
            .is_none()
    );
    work::cancel(&ledger, &ticket).unwrap();
    let never_ran = work::never_ran_on(&ledger, "cancelled", "peer").unwrap();
    assert_eq!(
        serde_json::to_value(never_ran).unwrap(),
        serde_json::to_value(Some(request)).unwrap()
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

fn ordinary_host_settlement(ledger: &Ledger, id: &str, backfill: bool) {
    let request = settlement_request(id);
    let launch = json!({
        "id": id, "action": request.action, "host": "local", "cwd": "/",
        "owner": request.owner, "owner_host": request.owner_host, "validity": request.validity
    });
    crate::launch_store::put_release(ledger, id, &serde_json::from_value(json!({
        "accepted_ms": 1000,
        "certificate": {
            "version": 2, "origin_host": "origin",
            "execution": {"executor":"dogsled", "ownerId":"owner", "requestId":id},
            "launch": launch, "binding": {"kind":"none"},
            "terminal_evidence":{"kind":"agent","pane":id,"terminal":"terminal","closed_ms":1000},
            "custody_revision": 0, "released_references": ["execution", "recovery", "custody"]
        }
    })).unwrap()).unwrap();
    if backfill {
        crate::launch_store::put_progress_value(ledger, id, &json!({
            "request":launch, "pane":id, "terminal":"terminal", "attempted":true, "confirmed":true, "result":{}
        })).unwrap();
        crate::host_store::put_marks(ledger, &std::collections::BTreeMap::from([(id.into(), serde_json::from_value(json!({
            "pane":id, "item":id, "closed_ms":1000, "sealed":1, "native_done":true, "marked_ms":1000,
            "reply":{"seq":1, "text":"done", "captured_ms":1000, "done":true}
        })).unwrap())])).unwrap();
    }
}

pub(super) fn assert_settlement_decisions_preserve_reasons_and_recheck_references() {
    use work::Settlement::{Pending, Settled};

    let ledger = Ledger::temporary();
    let now = 2000;
    settlement_admission(&ledger, "certified", true, true);
    settlement_admission(&ledger, "ticket", true, true);
    settlement_admission(&ledger, "unfinished", false, false);
    settlement_admission(&ledger, "legacy", false, true);
    settlement_admission(&ledger, "invalid", false, true);
    settlement_admission(&ledger, "preparation", true, true);
    settlement_admission(&ledger, "preservation", true, true);
    settlement_admission(&ledger, "custody", true, true);
    shared_and_owner_settlement_evidence(&ledger);
    ordinary_host_settlement(&ledger, "ordinary", false);
    unstarted_settlement_evidence(&ledger);
    crate::store::put_tickets(&ledger, &[settlement_ticket("ticket", "admitting")]).unwrap();
    crate::store::put_items(
        &ledger,
        &vec![Item {
            id: "legacy".into(),
            host: "local".into(),
            closed_ms: Some(1000),
            ..Item::default()
        }],
    )
    .unwrap();
    let seeded = seeded_release_fixture(&settlement_request("unacknowledged"), 1000);
    let mut admission = seeded.admission;
    crate::admissions::put_value(&ledger, "unacknowledged", &admission).unwrap();
    assert_eq!(
        work::settlement(&ledger, "unacknowledged", now).unwrap(),
        Pending(work::PROVIDER_RELEASE_MISSING)
    );
    admission["unit"]["reference_release"] = json!({"certificate": seeded.certificate});
    crate::admissions::put_value(&ledger, "unacknowledged", &admission).unwrap();
    seeded_host_settlement_evidence(&ledger);
    let expected = [
        ("certified", Settled),
        ("seeded-missing", Pending(work::PROVIDER_RELEASE_MISSING)),
        ("seeded-settled", Settled),
        ("preparation", Pending("preparation claim is still held")),
        (
            "preservation",
            Pending("preservation operation is still active"),
        ),
        (
            "custody",
            Pending("missing ordinary release acknowledgement for current custody"),
        ),
        ("ordinary", Settled),
        ("unstarted", Settled),
        ("cancelled", Settled),
        (
            "cancel-pending",
            Pending("missing no-launch completion or preparation release proof"),
        ),
        ("ticket", Pending("admission ticket is still active")),
        ("unfinished", Pending("missing origin completion proof")),
        ("legacy", Pending("missing ordinary release certificate")),
        (
            "missing",
            Pending("missing completion or ordinary release proof"),
        ),
        (
            "unacknowledged",
            Pending("awaiting execution host release acknowledgement"),
        ),
    ];
    let mut decisions = work::settlements(
        &ledger,
        expected.iter().map(|(id, _)| *id).chain(["invalid"]),
        now,
    )
    .unwrap();
    for (id, expected) in expected {
        assert_eq!(
            decisions.decisions.remove(id).unwrap().unwrap(),
            expected,
            "{id}"
        );
    }
    assert_eq!(
        decisions
            .decisions
            .remove("invalid")
            .unwrap()
            .unwrap_err()
            .to_string(),
        "completion timestamp contradicts terminal provenance; retention refused"
    );
    crate::store::put_tickets(&ledger, &[settlement_ticket("certified", "pending")]).unwrap();
    assert_eq!(
        work::settlement(&ledger, "certified", now).unwrap(),
        Pending("admission ticket is still active")
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn only_a_request_younger_than_its_record_window_proves_no_start() {
    let ledger = Ledger::temporary();
    // Retention may already have removed a launch that ended just after this request began.
    let limit =
        crate::ledger::now_ms() - crate::jobs::RECORD_KEEP_MS + crate::jobs::VALIDITY_SKEW_MS;
    for (id, created_ms, proves) in [
        ("old", limit - 60_000, false),
        ("young", limit + 60_000, true),
    ] {
        let proof = crate::jobs::UnstartedRelease {
            id: id.into(),
            validity: crate::jobs::Validity::new(created_ms),
            owner: "owner".into(),
            owner_host: "origin".into(),
        };
        let confirmed = crate::jobs::confirm_unstarted(&ledger, &proof);
        assert_eq!(confirmed.is_ok(), proves, "{id}: {confirmed:?}");
        assert_eq!(
            crate::job_store::unstarted_finished(&ledger, id)
                .unwrap()
                .is_some(),
            proves
        );
    }
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn only_a_claim_that_ended_before_any_wrapper_started_it_proves_no_start() {
    let ledger = Ledger::temporary();
    let validity = crate::jobs::Validity::new(crate::ledger::now_ms());
    // A stopped claim, a pending claim, a job that ran, and another owner's stopped claim.
    for (id, state, started, ended, owner, proves) in [
        ("stopped", "blocked", None, Some(90), "owner", true),
        ("pending", "pending", None, None, "owner", false),
        ("ran", "idle", Some(80), Some(90), "owner", false),
        ("foreign", "blocked", None, Some(90), "other", false),
    ] {
        let claim: crate::jobs::Job = serde_json::from_value(serde_json::json!({
            "id":id,"cmd":["true"],"cwd":"/","host":"local","owner":owner,"pane":"pane",
            "state":state,"started_ms":started,"ended_ms":ended,"validity":validity
        }))
        .unwrap();
        crate::job_store::put(&ledger, &claim).unwrap();
        let proof = crate::jobs::UnstartedRelease {
            id: id.into(),
            validity,
            owner: "owner".into(),
            owner_host: "origin".into(),
        };
        let confirmed = crate::jobs::confirm_unstarted(&ledger, &proof);
        assert_eq!(confirmed.is_ok(), proves, "{id}: {confirmed:?}");
        assert_eq!(
            crate::job_store::unstarted_finished(&ledger, id)
                .unwrap()
                .is_some(),
            proves,
            "{id}"
        );
    }
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn a_retired_ownerless_validity_acknowledges_its_origins_release() {
    let ledger = Ledger::temporary();
    let validity = crate::jobs::Validity::new(crate::ledger::now_ms());
    // A host saved these before it bound owners; a retirement settled only the first.
    for id in ["retired", "unsettled"] {
        crate::jobs::record_request_validity(&ledger, id, Some(validity)).unwrap();
    }
    crate::jobs::settle_retired_validity(&ledger, "retired", 1000).unwrap();
    let release = |id: &str, validity| {
        crate::jobs::release_unstarted(
            &ledger,
            &crate::jobs::UnstartedRelease {
                id: id.into(),
                validity,
                owner: "owner".into(),
                owner_host: "origin".into(),
            },
        )
    };
    assert_eq!(release("retired", validity).unwrap().finished_ms, 1000);
    assert_eq!(
        crate::job_store::owners(&ledger).unwrap().len(),
        0,
        "the host binds no owner it cannot check"
    );
    let other = crate::jobs::Validity::new(validity.created_ms + 1);
    assert!(release("retired", other).is_err());
    assert!(release("unsettled", validity).is_err());
    assert_eq!(
        crate::job_store::unstarted_finished(&ledger, "unsettled").unwrap(),
        None
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

fn unstarted_settlement_evidence(ledger: &Ledger) {
    let request = settlement_request("unstarted");
    crate::jobs::record_request_validity(ledger, &request.id, request.validity).unwrap();
    crate::job_store::finish_unstarted(ledger, &request.id, 1000).unwrap();
    for (id, release) in [("cancelled", "not_needed"), ("cancel-pending", "pending")] {
        let cancellation = work::Cancellation {
            version: 1,
            completion_version: Some(1),
            finished_ms: Some(1000),
            operation_id: format!("operation-{id}"),
            ticket: settlement_ticket(id, "cancelled"),
            admission: None,
            preparation: None,
            placement: None,
            outcome: crate::prepare::disposition::Outcome::NotStarted,
            release: release.into(),
            intent: None,
            acknowledgement: None,
            error: None,
            held: None,
        };
        crate::job_store::put_cancellation(ledger, &cancellation).unwrap();
    }
}

fn seeded_host_settlement_evidence(ledger: &Ledger) {
    for (id, acknowledged) in [("seeded-missing", false), ("seeded-settled", true)] {
        let seeded = seeded_release_fixture(&settlement_request(id), 1000);
        let mut progress = seeded.progress;
        if acknowledged {
            let ack = crate::launch::ReferenceReleaseAck {
                certificate: seeded.certificate,
                accepted_ms: 1000,
            };
            progress["origin_release"] = serde_json::to_value(&ack).unwrap();
            crate::launch_store::put_reference_release(ledger, id, &ack).unwrap();
        }
        crate::launch_store::put_progress_value(ledger, id, &progress).unwrap();
    }
}

fn shared_and_owner_settlement_evidence(ledger: &Ledger) {
    let tree = json!({"path":"/tmp/checkout", "repo":"/tmp/repo", "branch":"feature"});
    crate::preparation_store::put_pending(ledger, &[serde_json::from_value(json!({
        "request_id":"preparation", "path":"/tmp/checkout", "repo":"/tmp/repo", "branch":"feature", "head":"abc"
    })).unwrap()]).unwrap();
    crate::host_store::put_operations(
        ledger,
        &std::collections::BTreeMap::from([("operation".into(), serde_json::from_value(json!({
            "id":"operation", "initial_id":"snapshot", "stage":"normalizing",
            "expectation":{"pane":"w2:p1","launch":"preservation","owners":[],"mode":{"kind":"owner"},"caller":{"pane":"w1:p1"},"tree":tree}
        })).unwrap())]),
    ).unwrap();
    crate::host_store::put_custodies(ledger, &[serde_json::from_value(json!({
        "item":"custody", "host":"local", "owner_pane":"owner", "custodian_pane":"owner", "revision":1
    })).unwrap()]).unwrap();
}

#[test]
fn host_backfills_only_exact_ordinary_closure_without_releasing() {
    let ledger = Ledger::temporary();
    let cases = [
        ("exact", "exact", "exact", Some(1000)),
        ("wrong-request", "another", "wrong-request", None),
        ("wrong-pane", "wrong-pane", "another-pane", None),
    ];
    let mut marks = std::collections::BTreeMap::new();
    for (id, mark_id, mark_pane, _) in cases {
        let request = settlement_request(id);
        crate::launch_store::put_progress_value(&ledger, id, &json!({
            "request":{"id":id,"action":request.action,"host":"local","cwd":"/","owner":"owner","owner_host":"origin","validity":request.validity},
            "pane":id,"terminal":"terminal","attempted":true,"confirmed":true,"result":{}
        })).unwrap();
        marks.insert(id.into(), serde_json::from_value(json!({
            "pane":mark_pane,"item":mark_id,"closed_ms":1000,"sealed":1,"native_done":true,"marked_ms":1000,
            "reply":{"seq":1,"text":"done","captured_ms":1000,"done":true},
            "branch":{"repo":"/repo","name":"feature","ahead":1,"landed":false}
        })).unwrap());
    }
    crate::host_store::put_marks(&ledger, &marks).unwrap();

    let check = work::settlements(&ledger, cases.map(|(id, ..)| id), 2000).unwrap();
    assert_eq!(check.backfilled.len(), 1);
    assert_eq!(check.backfilled["exact"], Some(1000));
    for (id, _, _, expected) in cases {
        let progress = crate::launch_store::progress(&ledger, id).unwrap().unwrap();
        assert_eq!(
            (progress.closed_ms, progress.finished_ms),
            (expected, expected)
        );
        assert!(matches!(
            check.decisions[id],
            Ok(work::Settlement::Pending(_))
        ));
        assert!(crate::launch_store::release(&ledger, id).unwrap().is_none());
        assert!(crate::launch::retained_execution(&ledger, id).unwrap());
    }
    let second = work::settlements(&ledger, cases.map(|(id, ..)| id), 2000).unwrap();
    assert!(second.backfilled.is_empty());
    assert_eq!(crate::done::list(&ledger).unwrap().len(), marks.len());
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

pub(super) fn assert_settlement_backfills_progress_only_once() {
    let single = Ledger::temporary();
    let batch = Ledger::temporary();
    let id = "backfill";
    ordinary_host_settlement(&single, id, true);
    ordinary_host_settlement(&batch, id, true);
    let expected = work::settlement(&single, id, 2000).unwrap();
    assert_eq!(expected, work::Settlement::Settled);
    let (_, writes) = crate::store::transaction_counts();
    let first = work::settlements(&batch, [id, "unrelated"], 2000).unwrap();
    assert_eq!(*first.decisions[id].as_ref().unwrap(), expected);
    assert_eq!(first.backfilled[id], Some(1000));
    assert_eq!(crate::store::transaction_counts().1, writes + 1);
    let saved = |ledger: &Ledger| {
        let p = crate::launch_store::progress(ledger, id).unwrap().unwrap();
        (p.closed_ms, p.finished_ms)
    };
    assert_eq!(saved(&batch), (Some(1000), Some(1000)));
    assert_eq!(saved(&batch), saved(&single));
    let (_, writes) = crate::store::transaction_counts();
    let second = work::settlements(&batch, [id, "unrelated"], 2000).unwrap();
    assert_eq!(*second.decisions[id].as_ref().unwrap(), expected);
    assert!(second.backfilled.is_empty());
    assert_eq!(crate::store::transaction_counts().1, writes);
}

pub(super) fn assert_local_holds_use_bounded_transactions() {
    let ledger = Ledger::temporary();
    let measure = || {
        // Steady state: backfilling ordinary progress is allowed one locked write per ID.
        let (reads, writes) = crate::store::transaction_counts();
        let start = std::time::Instant::now();
        let (holds, phases) = crate::holds::time_local(&ledger, "local", 2000, 90_000);
        let holds = holds.unwrap();
        eprintln!("hold phases: {phases:?}");
        let (after_reads, after_writes) = crate::store::transaction_counts();
        eprintln!(
            "holds={}, debug elapsed={:?}, transactions={}",
            holds.len(),
            start.elapsed(),
            after_reads - reads
        );
        assert_eq!(after_writes, writes);
        after_reads - reads
    };
    let seed = |start, end| {
        for n in start..end {
            let id = format!("retained-{n}");
            settlement_admission(&ledger, &id, n % 2 == 0, n % 2 == 0);
            let request = settlement_request(&id);
            crate::jobs::record_request_validity(&ledger, &id, request.validity).unwrap();
            crate::job_store::remember_owner(
                &ledger,
                &id,
                &request.owner,
                request.owner_host.as_deref(),
            )
            .unwrap();
            ordinary_host_settlement(&ledger, &id, false);
        }
    };
    seed(0, 10);
    let small = measure();
    seed(10, 1000);
    assert_eq!(measure(), small);
    assert!(small <= 30, "steady-state store reads: {small}");
}

fn seed_close_publication(ledger: &Ledger) -> Vec<String> {
    let ids: Vec<_> = (0..779).map(|n| format!("close-{n:03}")).collect();
    for (n, id) in ids.iter().enumerate() {
        settlement_admission(ledger, id, (156..757).contains(&n), n < 757);
    }
    let states = ["pending", "admitting", "admitted", "failed", "cancelled"];
    let tickets: Vec<_> = ids
        .iter()
        .take(506)
        .enumerate()
        .map(|(n, id)| settlement_ticket(id, states[n % states.len()]))
        .collect();
    crate::store::put_tickets(ledger, &tickets).unwrap();
    let items: Vec<_> = ids
        .iter()
        .take(665)
        .map(|id| Item {
            id: id.clone(),
            kind: "agent".into(),
            host: "local".into(),
            pane: id.clone(),
            owner_pane: "owner".into(),
            created_ms: 100,
            closed_ms: Some(1000),
            ..Item::default()
        })
        .collect();
    crate::store::put_items(ledger, &items).unwrap();
    ids
}

/// Run unchanged against the baseline and candidate. Setup is outside all timings;
/// fingerprints compare the complete production results, not duplicated SQL predicates.
#[test]
fn close_publication_workload_preserves_settlement_and_holds() {
    let ledger = Ledger::temporary();
    let ids = seed_close_publication(&ledger);
    let states = ["pending", "admitting", "admitted", "failed", "cancelled"];
    let mut previous = None;
    for sample in 0..3 {
        let start = std::time::Instant::now();
        // The publication decides every request from one batch read, as holds::local does.
        let mut batch = work::settlements(&ledger, ids.iter().map(String::as_str), 2000).unwrap();
        let results: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(n, id)| {
                let decision = batch.decisions.remove(id.as_str()).unwrap().unwrap();
                let result = matches!(decision, work::Settlement::Settled);
                let active = n < 506 && matches!(states[n % states.len()], "pending" | "admitting");
                assert_eq!(result, (156..757).contains(&n) && !active, "{id}");
                result
            })
            .collect();
        let settlement_elapsed = start.elapsed();
        let start = std::time::Instant::now();
        let holds = crate::holds::local(&ledger, "local", 2000, 90_000).unwrap();
        let holds_elapsed = start.elapsed();
        assert_eq!(results.iter().filter(|settled| **settled).count(), 461);
        assert_eq!(holds.len(), 480);
        let evidence = json!({"settled": results, "holds": holds});
        if let Some(previous) = &previous {
            assert_eq!(&evidence, previous);
        }
        eprintln!(
            "close publication sample={sample} admissions=779 finished=757 legacy=156 tickets=506 items=665 settled={} holds={} fingerprint={} settlement={settlement_elapsed:?} holds_time={holds_elapsed:?}",
            results.iter().filter(|settled| **settled).count(),
            holds.len(),
            crate::unit_transport::digest_hex(&serde_json::to_vec(&evidence).unwrap())
        );
        previous = Some(evidence);
    }
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

fn actions<'a>(fleet: &Fleet<'a>, now: u64) -> crate::hosts::ActionFleet<'a> {
    crate::observation::captured_actions(fleet, now).unwrap()
}

fn reports(fleet: &Fleet<'_>, now: u64) -> Vec<crate::hosts::HostReport> {
    actions(fleet, now).reports().unwrap()
}

fn cancellation_value(ledger: &Ledger, id: &str) -> serde_json::Value {
    serde_json::to_value(crate::job_store::cancellation(ledger, id).unwrap()).unwrap()
}
fn put_cancellation(ledger: &Ledger, value: &serde_json::Value) {
    crate::job_store::put_cancellation(ledger, &serde_json::from_value(value.clone()).unwrap())
        .unwrap();
}
fn put_job(ledger: &Ledger, value: &serde_json::Value) {
    crate::job_store::put(ledger, &serde_json::from_value(value.clone()).unwrap()).unwrap();
}

#[test]
fn cancellation_version_and_request_conflicts_refuse_replay_without_replacing_expectations() {
    let ledger = Ledger::temporary();
    let request = place_request(&ledger, "cancel-expectation");
    let ticket = work::enqueue(&ledger, request.clone(), false, 100).unwrap();
    let first = work::cancel(&ledger, &ticket).unwrap();
    assert_eq!(work::cancel(&ledger, &ticket).unwrap(), first);
    assert!(work::allow_admission(&ledger, &request).is_err());
    let mut saved = cancellation_value(&ledger, "cancel-expectation");
    saved["version"] = json!(99);
    put_cancellation(&ledger, &saved);
    assert!(work::cancel(&ledger, &ticket).is_err());
    assert!(work::allow_admission(&ledger, &request).is_err());
    assert_eq!(cancellation_value(&ledger, "cancel-expectation"), saved);
    assert_eq!(work::queue(&ledger).unwrap()[0].state, "cancelled");
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn request_sidecars_expire_with_terminal_tickets_but_not_pending_work() {
    let ledger = Ledger::temporary();
    let created = crate::ledger::now_ms();
    for id in ["terminal", "pending"] {
        let mut request = place_request(&ledger, id);
        request.action = Action::Job {
            cmd: vec!["true".into()],
            timeout_ms: None,
            idle_timeout_ms: None,
            validity: request.validity.take(),
        };
        let ticket = work::enqueue(&ledger, request, false, created).unwrap();
        if id == "terminal" {
            work::cancel(&ledger, &ticket).unwrap();
        }
    }
    // Cancellation alone proves no terminal job outcome. This local record does.
    put_job(
        &ledger,
        &json!({
            "id":"terminal", "cmd":["true"], "cwd":"/", "host":"local",
            "owner":"owner", "pane":"pane", "state":"idle", "exit":0,
            "signal":null, "reason":null, "started_ms":created, "ended_ms":created,
            "timeout_ms":null, "idle_timeout_ms":null,
            "validity":{"version":1,"created_ms":created}, "output_expired":false
        }),
    );
    let orphan = crate::jobs::Validity::new(created);
    crate::jobs::record_request_validity(&ledger, "orphan", Some(orphan)).unwrap();
    let completed = work::queue(&ledger)
        .unwrap()
        .into_iter()
        .find(|ticket| ticket.request.id == "terminal")
        .unwrap()
        .finished_ms
        .unwrap();
    work::expire_requests(&ledger, completed + crate::jobs::RECORD_KEEP_MS).unwrap();
    assert_eq!(work::queue(&ledger).unwrap().len(), 2);
    assert!(
        crate::jobs::request_validity(&ledger, "terminal")
            .unwrap()
            .is_some()
    );
    work::expire_requests(&ledger, completed + crate::jobs::RECORD_KEEP_MS + 1).unwrap();
    assert_eq!(work::queue(&ledger).unwrap().len(), 1);
    assert!(
        crate::job_store::cancellation(&ledger, "terminal")
            .unwrap()
            .is_none()
    );
    assert!(
        crate::jobs::request_validity(&ledger, "terminal")
            .unwrap()
            .is_none()
    );
    assert!(
        crate::jobs::request_validity(&ledger, "pending")
            .unwrap()
            .is_some()
    );
    assert!(
        crate::jobs::request_validity(&ledger, "orphan")
            .unwrap()
            .is_none()
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn request_expiry_keeps_failed_lost_replies_and_non_job_tickets() {
    let ledger = Ledger::temporary();
    let created = crate::ledger::now_ms();
    for id in ["lost-reply", "cancelled", "placed", "agent"] {
        let mut request = place_request(&ledger, id);
        if matches!(id, "lost-reply" | "cancelled") {
            request.action = Action::Job {
                cmd: vec!["true".into()],
                timeout_ms: None,
                idle_timeout_ms: None,
                validity: request.validity.take(),
            };
        } else if id == "agent" {
            request.action = Action::Agent {
                kind: "pi".into(),
                name: "agent".into(),
                message: "task".into(),
                profile: None,
            };
        }
        work::enqueue(&ledger, request, false, created).unwrap();
    }
    let mut tickets = work::queue(&ledger).unwrap();
    tickets[0].state = "failed".into();
    tickets[0].retry.attempts = 3;
    tickets[0].error = Some("remote launch reply lost".into());
    tickets[1].state = "cancelled".into();
    tickets[2].state = "admitted".into();
    tickets[3].state = "admitted".into();
    crate::store::put_tickets(&ledger, &tickets).unwrap();
    work::expire_requests(&ledger, created + crate::jobs::RECORD_KEEP_MS + 1).unwrap();
    assert_eq!(work::queue(&ledger).unwrap().len(), 4);
    for id in ["lost-reply", "cancelled"] {
        assert!(crate::jobs::record(&ledger, id).unwrap().is_none());
        assert!(
            crate::jobs::request_validity(&ledger, id)
                .unwrap()
                .is_some()
        );
    }
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn orphan_request_sidecars_expire_only_without_launch_receipts() {
    let ledger = Ledger::temporary();
    let created = crate::ledger::now_ms();
    for id in ["orphan", "receipt"] {
        crate::jobs::record_request_validity(
            &ledger,
            id,
            Some(crate::jobs::Validity::new(created)),
        )
        .unwrap();
    }
    crate::launch_store::put_receipt(&ledger, "receipt", &json!({"id":"receipt"})).unwrap();
    // Nothing is due yet: the pass reads no record, only the due admissions.
    let (reads, writes) = crate::store::transaction_counts();
    work::expire_requests(&ledger, created + crate::jobs::RECORD_KEEP_MS).unwrap();
    assert_eq!(crate::store::transaction_counts(), (reads + 1, writes + 1));
    assert!(
        crate::jobs::request_validity(&ledger, "orphan")
            .unwrap()
            .is_some()
    );
    work::expire_requests(&ledger, created + crate::jobs::RECORD_KEEP_MS + 1).unwrap();
    assert!(
        crate::jobs::request_validity(&ledger, "orphan")
            .unwrap()
            .is_none()
    );
    assert!(
        crate::jobs::request_validity(&ledger, "receipt")
            .unwrap()
            .is_some()
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn launch_ingress_never_restores_a_receipted_requests_missing_sidecar() {
    let ledger = Ledger::temporary();
    let now = crate::ledger::now_ms();
    let shell = Fake::new();
    let launch = work::Launch {
        validity: None,
        preparation_protocol: None,
        preparation: None,
        id: "receipted".into(),
        unit: None,
        action: Action::Job {
            cmd: vec!["true".into()],
            timeout_ms: None,
            idle_timeout_ms: None,
            validity: Some(crate::jobs::Validity::new(now)),
        },
        host: "local".into(),
        cwd: "/work".into(),
        pane: None,
        terminal: None,
        workspace: None,
        workspace_name: None,
        owner: "owner".into(),
        owner_host: None,
    };
    let saved = json!({
        "id":"receipted", "host":"local", "pane":"pane",
        "request":{"cmd":["true"], "cwd":"/work", "owner":"owner",
            "timeout_ms":null, "idle_timeout_ms":null,
            "validity":{"version":1,"created_ms":now}}
    });
    crate::launch_store::put_receipt(&ledger, "receipted", &saved).unwrap();
    let result = work::receive_launch(&ledger, &shell, &launch, now, Some(2));
    assert!(
        crate::jobs::request_validity(&ledger, "receipted")
            .unwrap()
            .is_none()
    );
    assert!(result.is_err(), "missing authority refuses: {result:?}");
    assert!(crate::jobs::record(&ledger, "receipted").unwrap().is_none());
    assert!(shell.calls.lock().unwrap().is_empty());
    assert_eq!(
        crate::launch_store::receipt(&ledger, "receipted").unwrap(),
        Some(saved)
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn missing_cancelled_tickets_do_not_block_unrelated_admission() {
    for (pending, expire) in [(false, false), (true, false), (false, true)] {
        let ledger = Ledger::temporary();
        let _service = service(&ledger);
        let created = crate::ledger::now_ms();
        let mut request = place_request(&ledger, "missing-cancel");
        if expire {
            request.action = Action::Job {
                cmd: vec!["true".into()],
                timeout_ms: None,
                idle_timeout_ms: None,
                validity: request.validity.take(),
            };
        }
        let ticket = work::enqueue(&ledger, request, false, created).unwrap();
        work::cancel(&ledger, &ticket).unwrap();
        if pending {
            let mut saved = cancellation_value(&ledger, "missing-cancel");
            saved["release"] = json!("pending");
            put_cancellation(&ledger, &saved);
        }
        if expire {
            put_job(
                &ledger,
                &json!({
                    "id":"missing-cancel","cmd":["true"],"cwd":"/","host":"local","owner":"owner","pane":"pane",
                    "state":"idle","exit":0,"started_ms":created,"ended_ms":created,"output_expired":false
                }),
            );
            let completed = work::queue(&ledger).unwrap()[0].finished_ms.unwrap();
            work::expire_requests(&ledger, completed + 1 + crate::jobs::RECORD_KEEP_MS).unwrap();
            assert!(work::queue(&ledger).unwrap().is_empty());
            assert!(
                crate::job_store::cancellation(&ledger, "missing-cancel")
                    .unwrap()
                    .is_none()
            );
        } else {
            crate::store::put_tickets(&ledger, &json!([])).unwrap();
        }
        work::enqueue(&ledger, place_request(&ledger, "unrelated"), false, 100).unwrap();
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
        assert_eq!(work::queue(&ledger).unwrap()[0].state, "admitted");
        if pending {
            let saved = cancellation_value(&ledger, "missing-cancel");
            assert!(saved["error"].as_str().unwrap().contains("ticket"));
            assert_eq!(saved["release"], "pending");
        }
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}

/// A job named a host that the fleet does not have, so its admission failed before it saved
/// a host. No host holds it: the origin settles its validity without asking one. Before, the
/// service asked for that host on every pass and logged that it was unknown.
#[test]
fn a_job_for_a_host_the_fleet_lacks_settles_at_the_origin() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let now = crate::ledger::now_ms();
    let mut request = place_request(&ledger, "unknown-host");
    request.host = Some("no-such-host".into());
    request.action = Action::Job {
        cmd: vec!["true".into()],
        timeout_ms: None,
        idle_timeout_ms: None,
        validity: request.validity.take(),
    };
    let ticket = work::enqueue(&ledger, request, false, now).unwrap();
    work::cancel(&ledger, &ticket).unwrap();
    crate::host_store::put_snapshot(&ledger, &snapshot(now)).unwrap();
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    work::release_unstarted_requests(&actions(&fleet, now)).unwrap();
    assert!(
        crate::job_store::unstarted_finished(&ledger, "unknown-host")
            .unwrap()
            .is_some()
    );
    assert!(work::settled(&ledger, "unknown-host", now).unwrap());
    let holds = crate::holds::local(&ledger, "origin", now, 90_000).unwrap();
    assert!(
        !holds
            .iter()
            .any(|hold| hold.request_id.as_deref() == Some("unknown-host")),
        "{holds:?}"
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// Production had 211 releases that could never resolve. Each service pass retried all
/// of them before admission, so new work waited for hours.
#[test]
fn unreleasable_cancellations_are_held_and_never_starve_admission() {
    const HELD: usize = 40;
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let tickets: Vec<_> = (0..HELD)
        .map(|index| identityless_cancellation(&ledger, &format!("held-{index}")))
        .collect();
    crate::store::put_tickets(&ledger, &tickets).unwrap();
    work::enqueue(&ledger, place_request(&ledger, "unrelated"), false, 100).unwrap();
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    let shell = Fake::new();
    let policy = Policy {
        memory_reserve_bytes: 0,
        ..Policy::default()
    };
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    let held = || {
        (0..HELD)
            .filter(|index| {
                let saved = cancellation_value(&ledger, &format!("held-{index}"));
                assert_eq!(saved["release"], "pending", "a held release is never faked");
                saved["held"].is_object()
            })
            .count()
    };
    let written = || {
        (0..HELD)
            .map(|index| {
                crate::job_store::cancellation_revision(&ledger, &format!("held-{index}")).unwrap()
            })
            .collect::<Vec<_>>()
    };

    work::tick(
        &actions(&fleet, 100),
        &crate::launch::ReleaseRetries::default(),
        100,
    )
    .unwrap();
    let unrelated = work::queue(&ledger)
        .unwrap()
        .into_iter()
        .find(|t| t.request.id == "unrelated")
        .unwrap();
    assert_eq!(
        unrelated.state, "admitted",
        "admission runs in the same pass"
    );
    assert_eq!(
        held(),
        work::REPAIR_BATCH,
        "one pass attempts a bounded batch"
    );

    for _ in 0..HELD.div_ceil(work::REPAIR_BATCH) {
        work::tick(
            &actions(&fleet, 100),
            &crate::launch::ReleaseRetries::default(),
            100,
        )
        .unwrap();
    }
    assert_eq!(held(), HELD);
    let settled = written();
    work::tick(
        &actions(&fleet, 100),
        &crate::launch::ReleaseRetries::default(),
        100,
    )
    .unwrap();
    assert_eq!(written(), settled, "unchanged evidence is not retried");
    let holds = crate::holds::local(&ledger, "local", 100, 0).unwrap();
    let reported = holds
        .iter()
        .filter(|h| h.code == "cancellation_held")
        .count();
    assert_eq!(reported, HELD);

    let mut changed = crate::admissions::get(&ledger, "held-0").unwrap().unwrap();
    changed.error = Some("changed evidence".into());
    crate::admissions::put(&ledger, "held-0", &changed).unwrap();
    work::tick(
        &actions(&fleet, 100),
        &crate::launch::ReleaseRetries::default(),
        100,
    )
    .unwrap();
    let after = written();
    assert_ne!(after[0], settled[0], "changed evidence is retried");
    assert_eq!(after[1..], settled[1..]);
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// A failed branch request whose cancellation saved no preparation or placement
/// query, as the production records did. Returns its failed ticket.
fn identityless_cancellation(ledger: &Ledger, id: &str) -> serde_json::Value {
    let mut request = place_request(ledger, id);
    request.branch = Some("feat/held".into());
    work::enqueue(ledger, request.clone(), false, 100).unwrap();
    let mut ticket = serde_json::to_value(work::queue(ledger).unwrap().pop().unwrap()).unwrap();
    ticket["state"] = json!("failed");
    let admission = json!({
        "request": request, "host": Host::local(), "launch": null, "error": "refused",
    });
    crate::admissions::put_value(ledger, id, &admission).unwrap();
    let saved = json!({
        "version": 1, "completion_version": 1, "operation_id": new_id(),
        "ticket": ticket, "admission": admission, "preparation": null, "placement": null,
        "outcome": "not_started", "release": "pending", "intent": null,
        "acknowledgement": null, "error": "preparation release pending",
    });
    put_cancellation(ledger, &saved);
    ticket
}

/// A saved preparation query of `request` on this host, for the identityless fixture.
fn preparation_query(request: &serde_json::Value) -> serde_json::Value {
    json!({
        "version": crate::prepare::disposition::VERSION,
        "request": request, "host": Host::local(), "binding": null,
        "preparation": {
            "version": crate::prepare::ENVELOPE_VERSION, "request_id": request["id"],
            "repo": "/repo", "branch": "feat/held", "base": null,
        },
    })
}

/// A host that answers unresolved keeps the release pending without a hold, so every
/// pass attempts it again and learns the same answer.
#[test]
fn a_release_attempt_that_learns_nothing_wakes_no_observation() {
    use std::os::unix::net::UnixDatagram;
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let ticket = identityless_cancellation(&ledger, "stuck");
    let mut saved = cancellation_value(&ledger, "stuck");
    // A job preparation whose gate this host never created: the answer is unresolved.
    let mut request = saved["ticket"]["request"].clone();
    request["action"] =
        json!({"type": "job", "cmd": ["true"], "timeout_ms": null, "idle_timeout_ms": null});
    request["repository"] =
        json!({"path": "/repo", "origin": "origin", "relative": "repo", "working_root": "/"});
    saved["preparation"] = preparation_query(&request);
    put_cancellation(&ledger, &saved);
    crate::store::put_tickets(&ledger, &[ticket]).unwrap();
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    let tick = || {
        work::tick(
            &actions(&fleet, 100),
            &crate::launch::ReleaseRetries::default(),
            100,
        )
        .unwrap();
    };
    tick();
    let attempted = crate::job_store::cancellation_revision(&ledger, "stuck").unwrap();
    let wakes = UnixDatagram::bind(ledger.dir.join("observation-wake.sock")).unwrap();
    wakes.set_nonblocking(true).unwrap();
    tick();
    assert!(crate::job_store::cancellation_revision(&ledger, "stuck").unwrap() > attempted);
    assert_eq!(cancellation_value(&ledger, "stuck")["release"], "pending");
    assert_eq!(
        wakes.recv(&mut [0; 16]).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(wakes);
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// A host answer that cannot change by itself holds the release. The next pass asks
/// again only after the request's records change: here, an acknowledged retirement.
#[test]
fn a_release_the_host_cannot_progress_is_held_until_its_preparation_is_retired() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let ticket = identityless_cancellation(&ledger, "stuck");
    let mut saved = cancellation_value(&ledger, "stuck");
    // A placement request never prepares a checkout, so the host answers mismatch.
    saved["preparation"] = preparation_query(&saved["ticket"]["request"]);
    put_cancellation(&ledger, &saved);
    crate::store::put_tickets(&ledger, &std::slice::from_ref(&ticket)).unwrap();
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    let tick = || {
        work::tick(
            &actions(&fleet, 100),
            &crate::launch::ReleaseRetries::default(),
            100,
        )
        .unwrap();
    };
    tick();
    let attempted = cancellation_value(&ledger, "stuck");
    assert_eq!(attempted["release"], "pending");
    assert!(
        attempted["held"]["reason"]
            .as_str()
            .unwrap()
            .contains("do not match")
    );
    let revision = crate::job_store::cancellation_revision(&ledger, "stuck").unwrap();
    tick();
    assert_eq!(
        crate::job_store::cancellation_revision(&ledger, "stuck").unwrap(),
        revision,
        "an unchanged host answer is not asked for again"
    );
    let hold = crate::holds::local(&ledger, "local", 100, 0)
        .unwrap()
        .into_iter()
        .find(|h| h.code == "cancellation_held")
        .unwrap();
    assert_eq!(
        hold.command_argv[..4],
        ["dogsled", "retire-preparation", "stuck", "--cleanup"]
    );
    assert!(hold.reason.contains("do not match"));

    put_acknowledged_retirement(&ledger, "stuck", &ticket["request"]);
    tick();
    let settled = cancellation_value(&ledger, "stuck");
    assert_eq!(settled["release"], "retired");
    assert!(settled["held"].is_null());
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// Save a retirement of `id` that the host already acknowledged.
fn put_acknowledged_retirement(ledger: &Ledger, id: &str, request: &serde_json::Value) {
    use crate::prepare::disposition;
    let binding = json!({
        "request_id": id, "request": ["/repo", "feat/held", null], "prepared": null,
        "claim": {"request_id": id, "tree": {
            "repo": "/repo", "path": "/repo/.worktrees/feat-held", "branch": "feat/held", "head": "",
        }},
    });
    let audit = json!({
        "operation_id": new_id(), "request_id": id, "host": Host::local(),
        "actor": {"host": "origin", "user": "501", "pane": null, "session": null},
        "authority": {"kind": "cleanup"}, "reason": "retired", "recorded_ms": 100,
    });
    let retirement: disposition::Request = serde_json::from_value(json!({
        "version": disposition::VERSION, "binding": binding, "outcome": "unknown",
        "policy": {"kind": "prohibit", "basis": {"retired": {"audit": audit, "provenance": {
            "version": 1, "request": ["/repo", "feat/held", null], "prepared": null,
        }}}},
    }))
    .unwrap();
    crate::preparation_store::retirements::put(
        ledger,
        id,
        &crate::preparation_retirement::Intent {
            version: 1,
            request: Some(request.clone()),
            acknowledgement: Some(disposition::Acknowledgement {
                version: retirement.version,
                binding: retirement.binding.clone(),
                policy: retirement.policy.clone(),
                outcome: retirement.outcome.clone(),
                released: true,
            }),
            disposition: retirement,
            error: None,
            host: None,
        },
    )
    .unwrap();
}

#[test]
fn an_acknowledged_retirement_outlives_its_expired_admission() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let ticket = identityless_cancellation(&ledger, "old");
    put_acknowledged_retirement(&ledger, "old", &ticket["request"]);
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    let replay = || crate::preparation_retirement::replay(&fleet, "old");
    replay().unwrap();
    // Job records expire after 30 days; the retirement keeps fencing the request.
    crate::admissions::remove(&ledger, "old").unwrap();
    replay().unwrap();
    let mut other = ticket["request"].clone();
    other["branch"] = json!("feat/other");
    let admission = json!({"request": other, "host": Host::local(), "launch": null});
    crate::admissions::put_value(&ledger, "old", &admission).unwrap();
    let changed = replay().unwrap_err().to_string();
    assert!(changed.contains("originating request changed"), "{changed}");
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

fn service(ledger: &Ledger) -> std::fs::File {
    std::fs::create_dir_all(&ledger.dir).unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(ledger.dir.join("service.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    lock
}

fn snapshot(now: u64) -> Snapshot {
    Snapshot {
        sampled_ms: now,
        jobs: Vec::new(),
        probe: Probe {
            host: "local".into(),
            label: "local".into(),
            load1: 0.0,
            cores: 1,
            cpu_ticks: None,
            busy: Some(0.0),
            memory: Memory::default(),
            disk_free_percent: 99.0,
            agents: AgentCounts::default(),
            agent_panes: vec![Agent {
                pane: "owner".into(),
                agent: None,
                state: "working".into(),
                terminal_id: Some("term_owner".into()),
                name: None,
                transcript: None,
                transcript_modified: None,
                stalled_since_ms: None,
                state_since_ms: None,
                ..Agent::default()
            }],
            reservations: Vec::new(),
            panes: vec![Pane {
                pane_id: "child".into(),
                ..Pane::default()
            }],
        },
    }
}

#[test]
fn fifo_admission_rechecks_reservations_and_notifies_once_the_owner_reads_its_inbox() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let shell = Fake::new();
    let policy = Policy {
        memory_reserve_bytes: 0,
        ..Policy::default()
    };
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    for id in ["first", "second"] {
        work::enqueue(&ledger, place_request(&ledger, id), false, 100).unwrap();
    }
    work::tick(
        &actions(&fleet, 100),
        &crate::launch::ReleaseRetries::default(),
        100,
    )
    .unwrap();
    let tickets = work::queue(&ledger).unwrap();
    assert_eq!(tickets[0].state, "admitted");
    assert_eq!(tickets[1].state, "pending");
    // Without an inbox reader the owner is not told yet, and nothing is typed into it.
    assert!(!tickets[0].notified);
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
    // A working owner hears too: its reader delivers at the next step.
    shell.on("herdr agent list", r#"{"result":{"agents":[{"pane_id":"owner","agent":"claude","agent_status":"working","terminal_id":"term_owner"}]}}"#);
    work::tick(
        &actions(&fleet, 101),
        &crate::launch::ReleaseRetries::default(),
        101,
    )
    .unwrap();
    assert!(work::queue(&ledger).unwrap()[0].notified);
    let told = crate::inbox::received(&ledger, "term_owner").unwrap();
    assert_eq!(told.len(), 1);
    assert_eq!(
        told[0].text,
        format!("dogsled: ticket {} admitted on local", tickets[0].id)
    );
    work::tick(
        &actions(&fleet, 102),
        &crate::launch::ReleaseRetries::default(),
        102,
    )
    .unwrap();
    assert_eq!(
        crate::inbox::received(&ledger, "term_owner").unwrap().len(),
        1
    );
    assert_eq!(*shell.calls.lock().unwrap(), ["herdr agent list"]);
    // Exactly at TTL, a fresh sample admits the second ticket without a sleep.
    let mut refreshed = snapshot(90_100);
    refreshed.probe.agent_panes[0].state = "working".into();
    crate::host_store::put_snapshot(&ledger, &refreshed).unwrap();
    work::tick(
        &actions(&fleet, 90_100),
        &crate::launch::ReleaseRetries::default(),
        90_100,
    )
    .unwrap();
    assert_eq!(work::queue(&ledger).unwrap()[1].state, "admitted");
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn reconciliation_does_not_close_from_stale_or_pre_creation_snapshots() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    items::record(
        &ledger,
        Item {
            id: "child".into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "child".into(),
            owner_pane: "owner".into(),
            name: None,
            created_ms: 200,
            closed_ms: None,
            ..Item::default()
        },
    )
    .unwrap();
    let mut current = snapshot(100);
    current.probe.panes.clear();
    crate::host_store::put_snapshot(&ledger, &current).unwrap();
    items::reconcile(&ledger, &reports(&fleet, 200), 200).unwrap();
    assert!(items::list(&ledger).unwrap()[0].closed_ms.is_none());
    current.sampled_ms = 200;
    crate::host_store::put_snapshot(&ledger, &current).unwrap();
    items::reconcile(&ledger, &reports(&fleet, 30_201), 30_201).unwrap();
    assert!(items::list(&ledger).unwrap()[0].closed_ms.is_none());
    items::reconcile(&ledger, &reports(&fleet, 201), 201).unwrap();
    assert_eq!(items::list(&ledger).unwrap()[0].closed_ms, Some(201));
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn released_completion_time_is_kept_when_the_item_closes_later() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    let request = place_request(&ledger, "released");
    let launch = json!({
        "id": "released", "validity": request.validity, "action": request.action,
        "host": "local", "cwd": "/", "owner": "owner", "owner_host": "origin",
        "pane": null, "workspace": null, "workspace_name": null,
    });
    // The ordinary release saved the execution host's close time first.
    let admission = json!({
        "request": request, "host": Host::local(), "launch": launch, "error": null,
        "result": {"pane": "child"}, "finished_ms": 400,
    });
    crate::admissions::put_value(&ledger, "released", &admission).unwrap();
    items::record(
        &ledger,
        Item {
            id: "released".into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "child".into(),
            owner_pane: "owner".into(),
            created_ms: 100,
            closed_ms: Some(500),
            ..Item::default()
        },
    )
    .unwrap();
    work::tick(
        &actions(&fleet, 600),
        &crate::launch::ReleaseRetries::default(),
        600,
    )
    .unwrap();
    let attempt = crate::admissions::get(&ledger, "released")
        .unwrap()
        .unwrap();
    assert_eq!(attempt.finished_ms, Some(400));
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

fn place_request(ledger: &Ledger, id: &str) -> Request {
    let validity = crate::jobs::origin_validity(ledger).unwrap();
    crate::jobs::record_request_validity(ledger, id, Some(validity)).unwrap();
    Request {
        validity: Some(validity),
        id: id.into(),
        action: Action::Place,
        host: None,
        branch: None,
        base: None,
        cwd: "/".into(),
        repository: None,
        workspace: None,
        workspace_name: None,
        owner: "owner".into(),
        owner_host: Some("origin".into()),
    }
}

#[test]
fn placement_replay_preserves_the_complete_origin_expectation() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let shell = Fake::new();
    let policy = Policy {
        memory_reserve_bytes: 0,
        ..Policy::default()
    };
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    let selected = actions(&fleet, 100);
    let request = place_request(&ledger, "captured-placement");
    assert!(work::perform(&selected, &request, 100).unwrap().is_some());
    let before = crate::admissions::value(&ledger, "captured-placement").unwrap();
    let saved = before.clone().unwrap();
    assert_eq!(saved["request"], serde_json::to_value(&request).unwrap());
    assert_eq!(saved["placement"]["phase"], "completed");
    assert_eq!(
        saved["placement"]["saved"]["prepared"]["grant"]["envelope"]["request"],
        saved["request"]
    );
    let hold = crate::job_store::reservations(&ledger).unwrap();
    for field in ["cwd", "owner", "branch", "host"] {
        let mut changed = serde_json::to_value(&request).unwrap();
        changed[field] = json!("changed");
        let changed: Request = serde_json::from_value(changed).unwrap();
        assert!(
            work::perform(&actions(&fleet, 100), &changed, 101).is_err(),
            "{field}"
        );
        assert_eq!(
            crate::admissions::value(&ledger, "captured-placement").unwrap(),
            before
        );
        assert_eq!(crate::job_store::reservations(&ledger).unwrap(), hold);
    }
    let redirected = Fleet::cold(
        fleet.shell,
        fleet.ledger,
        fleet.policy,
        fleet.home,
        vec![Host {
            target: Some("different-target".into()),
            ..Host::local()
        }],
    );
    assert!(work::perform(&actions(&redirected, 101), &request, 101).is_err());
    assert_eq!(
        crate::admissions::value(&ledger, "captured-placement").unwrap(),
        before
    );
    assert_eq!(crate::job_store::reservations(&ledger).unwrap(), hold);
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn placement_resume_skips_its_own_ticket_but_unreserved_work_waits() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let shell = Fake::new();
    let policy = Policy {
        memory_reserve_bytes: 0,
        ..Policy::default()
    };
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    let request = place_request(&ledger, "resume-own-ticket");
    work::enqueue(&ledger, request.clone(), false, 100).unwrap();
    assert!(!work::waits_behind(&fleet, &request).unwrap());
    let result = work::submit(&actions(&fleet, 100), &request, 100)
        .unwrap()
        .unwrap();
    let other = place_request(&ledger, "other-pending");
    work::enqueue(&ledger, other.clone(), false, 101).unwrap();
    assert!(work::waits_behind(&fleet, &request).unwrap());
    assert_eq!(
        work::submit(&actions(&fleet, 100), &request, 101).unwrap(),
        Some(result)
    );
    let newcomer = place_request(&ledger, "unreserved-newcomer");
    let before = crate::job_store::reservations(&ledger).unwrap();
    assert!(
        work::submit(&actions(&fleet, 100), &newcomer, 101)
            .unwrap()
            .is_none()
    );
    assert_eq!(crate::job_store::reservations(&ledger).unwrap(), before);
    let resumed = work::resume_placement(&ledger, &newcomer.id).unwrap();
    assert_eq!(
        serde_json::to_value(resumed).unwrap(),
        serde_json::to_value(newcomer).unwrap()
    );
    assert_eq!(work::queue(&ledger).unwrap().len(), 2);
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn placement_admission_never_downgrades_missing_or_newer_progress() {
    let ledger = Ledger::temporary();
    let shell = Fake::new();
    let policy = Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    let request = place_request(&ledger, "no-downgrade");
    for progress in [
        json!(null),
        json!({"version":4,"phase":"recorded","declined":[]}),
    ] {
        let record =
            json!({"request":request,"host":null,"launch":null,"error":null,"placement":progress});
        crate::admissions::put_value(&ledger, "no-downgrade", &record).unwrap();
        let saved = crate::admissions::value(&ledger, "no-downgrade").unwrap();
        assert!(work::perform(&actions(&fleet, 100), &request, 100).is_err());
        assert_eq!(
            crate::admissions::value(&ledger, "no-downgrade").unwrap(),
            saved
        );
        assert_eq!(
            crate::job_store::reservations(&ledger).unwrap(),
            [] as [crate::ledger::Reservation; 0]
        );
        assert!(
            crate::preparation_store::grants::get(&ledger, "no-downgrade")
                .unwrap()
                .is_none()
        );
    }
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

fn pinned(ledger: &Ledger, id: &str, host: &str) -> Request {
    Request {
        host: Some(host.into()),
        ..place_request(ledger, id)
    }
}

#[test]
fn a_full_host_holds_back_only_the_tickets_that_need_it() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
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
    let fleet = Fleet::cold(
        &shell,
        &ledger,
        &policy,
        "/".into(),
        vec![Host::local(), peer.clone()],
    );
    // Local has room for every local ticket in this test.
    let mut roomy = snapshot(100);
    roomy.probe.cores = 8;
    crate::host_store::put_snapshot(&ledger, &roomy).unwrap();
    // The peer has no disk to spare, so nothing fits there.
    let mut full = snapshot(100);
    full.probe.host = "peer".into();
    full.probe.label = "peer".into();
    full.probe.disk_free_percent = 1.0;
    shell.on(
        &format!(
            "ssh {}",
            fleet.remote_argv(&peer, &["snapshot".into()]).join(" ")
        ),
        &serde_json::to_string(&full).unwrap(),
    );
    for request in [
        pinned(&ledger, "peer-first", "peer"),
        pinned(&ledger, "local-after", "local"),
        pinned(&ledger, "peer-after", "peer"),
    ] {
        work::enqueue(&ledger, request, false, 100).unwrap();
    }
    // A new request for local still waits behind the pending local ticket.
    assert!(
        work::submit(
            &actions(&fleet, 100),
            &pinned(&ledger, "local-new", "local"),
            100
        )
        .unwrap()
        .is_none(),
        "a pending ticket for the same host is still ahead of it"
    );
    work::tick(
        &actions(&fleet, 100),
        &crate::launch::ReleaseRetries::default(),
        100,
    )
    .unwrap();
    let states: Vec<_> = work::queue(&ledger)
        .unwrap()
        .into_iter()
        .map(|t| (t.request.id, t.state))
        .collect();
    assert_eq!(
        states,
        [
            ("peer-first".to_owned(), "pending".to_owned()),
            ("local-after".to_owned(), "admitted".to_owned()),
            ("peer-after".to_owned(), "pending".to_owned()),
        ]
    );
    // With nothing pending for local, a local request runs at once while the peer's queue waits.
    let placed = work::submit(
        &actions(&fleet, 100),
        &pinned(&ledger, "local-now", "local"),
        100,
    )
    .unwrap()
    .unwrap();
    assert_eq!(placed["host"]["id"], "local");
    // A request that may use any host still waits behind the peer's tickets.
    assert!(
        work::submit(
            &actions(&fleet, 100),
            &place_request(&ledger, "anywhere"),
            100
        )
        .unwrap()
        .is_none()
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn submit_waits_behind_pending_tickets_even_with_room() {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let shell = Fake::new();
    let policy = Policy {
        memory_reserve_bytes: 0,
        ..Policy::default()
    };
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    crate::host_store::put_snapshot(&ledger, &snapshot(100)).unwrap();
    let ahead = work::enqueue(&ledger, place_request(&ledger, "ahead"), false, 100).unwrap();
    // The host has room, but a ticket waits ahead: the new request must queue.
    assert!(
        work::submit(&actions(&fleet, 100), &place_request(&ledger, "late"), 100)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        ledger
            .reservations(100, policy.reservation_ttl_ms)
            .unwrap()
            .len(),
        0
    );
    work::cancel(&ledger, &ahead).unwrap();
    // With nothing ahead it is placed at once.
    let placed = work::submit(&actions(&fleet, 100), &place_request(&ledger, "next"), 100)
        .unwrap()
        .unwrap();
    assert_eq!(placed["host"]["id"], "local");
    assert_eq!(
        ledger
            .reservations(100, policy.reservation_ttl_ms)
            .unwrap()
            .len(),
        1
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// A job's durable record says who may run it. A missing record is nobody's, a pending record
/// is the wrapper's to run, and a record that started, ended, or stopped uncertainly is nobody's
/// to take over.
#[test]
fn a_job_record_says_who_may_run_the_job() {
    let ledger = Ledger::temporary();
    let job = crate::jobs::Job {
        id: "claimed".into(),
        cmd: vec!["true".into()],
        cwd: "/".into(),
        host: "local".into(),
        owner: "owner".into(),
        pane: "pane".into(),
        state: crate::jobs::PENDING.into(),
        exit: None,
        signal: None,
        reason: None,
        started_ms: None,
        ended_ms: None,
        timeout_ms: None,
        idle_timeout_ms: None,
        validity: None,
        startup: None,
        output_expired: false,
    };
    assert!(matches!(
        crate::jobs::ownership(&ledger, "claimed").unwrap(),
        crate::jobs::Ownership::Unclaimed
    ));
    // The intent is published before the pane side effect, and it is not executable.
    crate::jobs::publish_intent(&ledger, &job).unwrap();
    let held = crate::jobs::ownership(&ledger, "claimed").unwrap();
    assert!(matches!(
        held,
        crate::jobs::Ownership::Uncertain(ref held) if held.state == crate::jobs::CLAIMING
    ));
    // A second intent never takes the job over.
    assert!(crate::jobs::publish_intent(&ledger, &job).is_err());
    // The claim becomes executable once its pane is known.
    crate::jobs::publish_claim(&ledger, &job).unwrap();
    assert!(matches!(
        crate::jobs::ownership(&ledger, "claimed").unwrap(),
        crate::jobs::Ownership::Pending(_)
    ));
    // An uncertain claim authorizes nothing, and a claim is never overwritten.
    crate::jobs::uncertain(&ledger, &job, "dispatch outcome unknown".into()).unwrap();
    assert!(matches!(
        crate::jobs::ownership(&ledger, "claimed").unwrap(),
        crate::jobs::Ownership::Uncertain(ref held) if held.state == crate::jobs::UNCERTAIN
    ));
    assert!(crate::jobs::publish_claim(&ledger, &job).is_err());
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// A record stored under one name and holding another job's identity proves nothing. The
/// lookup refuses it, and the intent-to-claim publication refuses a changed request.
#[test]
fn a_record_that_embeds_another_job_is_never_its_own_claim() {
    let ledger = Ledger::temporary();
    let job = crate::jobs::Job {
        id: "claimed".into(),
        cmd: vec!["true".into()],
        cwd: "/".into(),
        host: "local".into(),
        owner: "owner".into(),
        pane: "pane".into(),
        state: crate::jobs::PENDING.into(),
        exit: None,
        signal: None,
        reason: None,
        started_ms: None,
        ended_ms: None,
        timeout_ms: None,
        idle_timeout_ms: None,
        validity: None,
        startup: None,
        output_expired: false,
    };
    // A snapshot cannot be published under another job's primary key.
    let mut other = job.clone();
    other.id = "other".into();
    let error = crate::job_store::put_named(&ledger, "claimed", &other).unwrap_err();
    assert!(error.to_string().contains("identity changed"), "{error}");
    assert!(crate::jobs::record(&ledger, "claimed").unwrap().is_none());
    // A real job's intent keeps its own request: only the pane may change.
    let ledger = Ledger::temporary();
    crate::jobs::publish_intent(&ledger, &job).unwrap();
    let mut changed = job.clone();
    changed.cwd = "/elsewhere".into();
    let error = crate::jobs::publish_claim(&ledger, &changed).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("changed after its intent was published"),
        "{error}"
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

pub(crate) fn assert_a_job_launched_by_a_local_lead_joins_its_team() -> crate::error::Result<()> {
    let ledger = Ledger::temporary();
    let _service = service(&ledger);
    let shell = Fake::new();
    let policy = Policy {
        memory_reserve_bytes: 0,
        ..Policy::default()
    };
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);
    let now = crate::ledger::now_ms();
    let mut snapshot = snapshot(now);
    snapshot.probe.agent_panes[0].agent_session = Some("lead-session".into());
    crate::host_store::put_snapshot(&ledger, &snapshot)?;
    crate::lead_store::insert(
        &ledger,
        &serde_json::from_value(json!({
            "id":"lead-one", "name":"lead-one", "pane":"owner", "terminal":"term_owner",
            "repository":{"path":"/repo","origin":"git@github.com:org/repo.git","relative":"repo","working_root":"/repo"},
            "prompt":"task", "validity":{"version":1,"created_ms":now},
            "phase":"ready", "created_ms":now, "updated_ms":now
        }))?,
    )?;
    let mut request = pinned(&ledger, "lead-job", "local");
    request.workspace = Some("w1".into());
    request.owner_host = Some(crate::inbox::hostname());
    request.action = Action::Job {
        cmd: vec!["true".into()],
        timeout_ms: None,
        idle_timeout_ms: None,
        validity: None,
    };
    for probe in [
        "--show-toplevel",
        "--path-format=absolute --git-common-dir --git-dir --show-toplevel",
        "--path-format=absolute --git-common-dir --git-dir --show-toplevel HEAD --abbrev-ref HEAD",
    ] {
        shell.on_output(
            &format!("git -C / rev-parse {probe}"),
            crate::shell::Output {
                status: 128,
                stdout: String::new(),
                stderr: "not a git repository".into(),
            },
        );
    }
    shell
        .on(
            "herdr tab create --workspace w1 --cwd / --no-focus",
            r#"{"result":{"root_pane":{"pane_id":"child","terminal_id":"term_job"}}}"#,
        )
        .on(
            "herdr agent list",
            r#"{"result":{"agents":[{"pane_id":"owner","terminal_id":"term_owner","agent_session":{"kind":"pi","value":"lead-session"}}]}}"#,
        )
        .on(
            &format!(
                "herdr pane run child DOGSLED_STATE={} {} exec --job-validity {} lead-job",
                crate::shell::quote(&ledger.dir.display().to_string()),
                crate::shell::quote(&std::env::current_exe()?.display().to_string()),
                crate::jobs::VALIDITY_PROTOCOL_VERSION,
            ),
            "{}",
        );

    assert_eq!(
        work::perform(&actions(&fleet, now), &request, now)?.unwrap()["pane"],
        "child"
    );
    let items = items::list(&ledger)?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, "job");
    assert_eq!(items[0].owner_session.as_deref(), Some("lead-session"));
    let team = crate::lead_history::team(&ledger, "lead-one")?;
    assert_eq!(team.len(), 1);
    assert_eq!(team[0].item_id, request.id);
    assert_eq!(team[0].kind, "job");
    assert_eq!(crate::lead_history::unattributed(&ledger)?, []);
    assert!(crate::custody::get(&ledger, &request.id)?.is_none());
    crate::preparation_retirement::assert_session_does_not_authorize_job_retirement(
        &ledger, &items[0],
    )?;
    std::fs::remove_dir_all(ledger.dir)?;
    Ok(())
}

/// A job launch receipt keeps the request it dispatched. The receipt alone carries a replay,
/// so the prune of the job record does not break it, and a receipt for another command or a
/// receipt without the evidence fails closed.
#[test]
fn a_job_launch_receipt_carries_its_own_request_evidence() {
    let ledger = Ledger::temporary();
    std::fs::create_dir_all(&ledger.dir).unwrap();
    let launch = crate::work::Launch {
        validity: None,
        preparation_protocol: None,
        preparation: None,
        id: "replayed".into(),
        unit: None,
        action: Action::Job {
            cmd: vec!["true".into()],
            timeout_ms: None,
            idle_timeout_ms: None,
            validity: None,
        },
        host: "local".into(),
        cwd: "/work".into(),
        pane: None,
        terminal: None,
        workspace: None,
        workspace_name: None,
        owner: "owner".into(),
        owner_host: None,
    };
    let cmd = vec!["true".to_owned()];
    let saved = json!({
        "id":"replayed","host":"local","pane":"w2:p1",
        "request":{"cmd":["true"],"cwd":"/work","owner":"owner",
            "timeout_ms":null,"idle_timeout_ms":null}
    });
    // The receipt correlates to the request it made.
    assert!(work::correlate(&ledger, &launch, &cmd, None, None, &saved).is_ok());
    // The prune removed the job record. The receipt still carries the replay: the record is
    // a second check, not a prerequisite.
    assert!(crate::jobs::record(&ledger, "replayed").unwrap().is_none());
    assert!(work::correlate(&ledger, &launch, &cmd, None, None, &saved).is_ok());
    // A receipt that names another command is refused.
    let mut other = saved.clone();
    other["request"]["cmd"] = json!(["false"]);
    let error = work::correlate(&ledger, &launch, &cmd, None, None, &other).unwrap_err();
    assert!(
        error.to_string().contains("another command or request"),
        "{error}"
    );
    // A recordless receipt without a complete pane is refused.
    for pane in [json!(null), json!(""), json!(7)] {
        let mut incomplete = saved.clone();
        incomplete["pane"] = pane;
        let error = work::correlate(&ledger, &launch, &cmd, None, None, &incomplete).unwrap_err();
        assert!(error.to_string().contains("without a pane"), "{error}");
    }
    let mut missing = saved.clone();
    missing.as_object_mut().unwrap().remove("pane");
    let error = work::correlate(&ledger, &launch, &cmd, None, None, &missing).unwrap_err();
    assert!(error.to_string().contains("without a pane"), "{error}");
    // A receipt that predates the evidence is refused.
    let legacy = json!({"id":"replayed","host":"local","pane":"w2:p1"});
    let error = work::correlate(&ledger, &launch, &cmd, None, None, &legacy).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("legacy launch receipt without request evidence"),
        "{error}"
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// A reservation for an expired request changes nothing. The capacity record is
/// byte-identical, with or without an existing hold, and the request is never reserved.
#[test]
fn a_reservation_for_an_expired_request_changes_nothing() {
    let ledger = Ledger::temporary();
    std::fs::create_dir_all(&ledger.dir).unwrap();
    let shell = crate::shell::Fake::new();
    let policy = Policy {
        memory_reserve_bytes: 0,
        ..Policy::default()
    };
    let node = crate::node::Node::new(&shell, &ledger, &policy, "/");
    let now = crate::jobs::VALIDITY_WINDOW_MS + 1_000_000_u64;
    crate::host_store::put_snapshot(
        &ledger,
        &crate::node::Snapshot {
            sampled_ms: now,
            jobs: Vec::new(),
            probe: Probe {
                host: "local".into(),
                label: "local".into(),
                load1: 0.0,
                cores: 8,
                cpu_ticks: None,
                busy: Some(0.0),
                memory: Memory::default(),
                disk_free_percent: 50.0,
                agents: AgentCounts::default(),
                agent_panes: Vec::new(),
                reservations: Vec::new(),
                panes: Vec::new(),
            },
        },
    )
    .unwrap();
    // The request is older than the validity window.
    let expired = crate::jobs::Validity::new(now - crate::jobs::VALIDITY_WINDOW_MS - 1);
    crate::store::write(&ledger, |tx| {
        crate::job_store::put_clock(
            tx,
            &crate::jobs::Clock {
                version: crate::jobs::Clock::VERSION,
                high_water_ms: now,
            },
        )
    })
    .unwrap();
    // Without an existing hold, the refusal changes no capacity record.
    let error = node
        .reserve("expired", now, Some(expired), "w1:p1", "origin")
        .expect_err("an expired request is refused");
    assert!(error.to_string().contains("older than 30 days"), "{error}");
    assert!(
        crate::job_store::reservations(&ledger).unwrap().is_empty(),
        "the refused reservation wrote no capacity record"
    );
    // A hold is written only after its request authority is published.
    crate::jobs::record_request_validity(&ledger, "expired", Some(expired)).unwrap();
    let holds = vec![crate::ledger::Reservation {
        id: "expired".into(),
        created_ms: now,
    }];
    crate::job_store::put_reservations(&ledger, &holds).unwrap();
    let before = crate::job_store::reservations(&ledger).unwrap();
    let error = node
        .reserve("expired", now, Some(expired), "w1:p1", "origin")
        .expect_err("an expired request is refused");
    assert!(error.to_string().contains("older than 30 days"), "{error}");
    let after = crate::job_store::reservations(&ledger).unwrap();
    assert_eq!(after, before, "the refused reservation changed the hold");
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// A missing clock with a local record that cannot be read refuses. The bootstrap cannot
/// account for a record it cannot read, so it never starts the clock behind it.
#[test]
fn a_missing_clock_with_an_unreadable_record_refuses() {
    let ledger = Ledger::temporary();
    std::fs::create_dir_all(&ledger.dir).unwrap();
    // A database that cannot be read cannot authorize clock initialization.
    let database = ledger.dir.join("state.db");
    std::fs::write(&database, "not sqlite").unwrap();
    let error = crate::jobs::clock(&ledger).expect_err("the bootstrap refuses");
    assert!(
        error.to_string().contains("clock is unavailable"),
        "{error}"
    );
    assert_eq!(std::fs::read(&database).unwrap(), b"not sqlite");
    // A missing record directory is empty, and the clock starts at the wall clock.
    let empty = Ledger::temporary();
    std::fs::create_dir_all(&empty.dir).unwrap();
    assert!(crate::jobs::clock(&empty).is_ok());
    std::fs::remove_dir_all(&ledger.dir).unwrap();
    std::fs::remove_dir_all(&empty.dir).unwrap();
}

/// The host's validity clock never moves back. A host clock that moves back cannot reopen
/// an expired request, and the refusal is recorded at the time it was refused.
#[test]
fn the_validity_clock_never_moves_back() {
    let ledger = Ledger::temporary();
    std::fs::create_dir_all(&ledger.dir).unwrap();
    let created = 1_000_000_u64;
    let validity = crate::jobs::Validity::new(created);
    // Typed writes inject the host time without consulting the wall clock.
    let write = |high_water_ms: u64| {
        crate::store::write(&ledger, |tx| {
            crate::job_store::put_clock(
                tx,
                &crate::jobs::Clock {
                    version: crate::jobs::Clock::VERSION,
                    high_water_ms,
                },
            )
        })
        .unwrap();
    };
    // A request 30 days old is still valid, and one millisecond more is not.
    let at = created + crate::jobs::VALIDITY_WINDOW_MS;
    write(at);
    assert!(crate::jobs::check_validity_at(&ledger, Some(&validity), at).is_ok());
    write(at + 1);
    let error = crate::jobs::check_validity_at(&ledger, Some(&validity), at + 1).unwrap_err();
    assert!(error.to_string().contains("older than 30 days"), "{error}");
    // The refusal advanced the clock, and the clock file holds the later time.
    let saved = crate::jobs::recorded_clock(&ledger).unwrap().unwrap();
    assert!(saved.high_water_ms > created + crate::jobs::VALIDITY_WINDOW_MS);
    // A request without evidence never starts new execution.
    let error = crate::jobs::check_validity_at(&ledger, None, at + 1).unwrap_err();
    assert!(
        error.to_string().contains("validity is unprovable"),
        "{error}"
    );
    // A request from the future is refused.
    let ahead = crate::jobs::Validity::new(u64::MAX / 2);
    let error = crate::jobs::check_validity_at(&ledger, Some(&ahead), at + 1).unwrap_err();
    assert!(
        error.to_string().contains("ahead of this host clock"),
        "{error}"
    );
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// A custody record that cannot be written after the child started is a diagnostic only.
/// The launch result is returned, and the child stays recorded.
#[test]
fn a_custody_failure_after_the_launch_keeps_the_launch_result() {
    let ledger = Ledger::temporary();
    let item = Item {
        id: "child".into(),
        kind: "agent".into(),
        host: "local".into(),
        pane: "child".into(),
        owner_pane: "owner".into(),
        owner_session: Some("owner-session".into()),
        created_ms: 100,
        ..Item::default()
    };
    // Unreadable custody storage cannot be written back.
    crate::host_store::fault(&ledger, "custody", false).unwrap();
    // The custody record cannot be read or written here.
    assert!(
        crate::custody::ensure(&ledger, &item).is_err(),
        "the custody store must fail here"
    );
    let result = work::record_child(&ledger, &item, json!({"pane":"child"}));
    let result = result.expect("a custody failure must not fail the launch");
    assert_eq!(result["pane"], json!("child"));
    // The child is recorded, so the launch is not lost.
    let recorded = items::list(&ledger).unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].id, "child");
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// A launch retires its own pane only when the terminal identity is proven: the launch
/// recorded one, the pane is listed, and the listed terminal equals it. Missing,
/// unlisted, or different identity is never proof, so the pane stays open.
#[test]
fn retire_pane_closes_only_on_proven_terminal_identity() {
    let script = |listed: &str| {
        let shell = Fake::new();
        shell.on("herdr pane list", listed);
        shell.on("herdr agent list", r#"{"result":{"agents":[]}}"#);
        shell.on(
            "herdr pane process-info --pane pane_new",
            r#"{"result":{"process_info":{"shell_pid":10,"foreground_processes":[{"pid":10,"name":"zsh","argv":["zsh"]}]}}}"#,
        );
        shell.on("herdr pane close pane_new", "{}");
        shell
    };
    let closed = |shell: &Fake| {
        shell
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call == "herdr pane close pane_new")
    };
    let listed = r#"{"result":{"panes":[{"pane_id":"pane_new","terminal_id":"term_a"}]}}"#;
    let unlisted = r#"{"result":{"panes":[{"pane_id":"other","terminal_id":"term_a"}]}}"#;

    // Positive control: recorded and live identity are equal.
    let shell = script(listed);
    work::retire_pane(&shell, "pane_new", Some("term_a")).expect("proven identity retires");
    assert!(closed(&shell), "a proven identity closes the pane");

    for (what, listed, terminal) in [
        ("no recorded identity", listed, None),
        ("an empty recorded identity", listed, Some("")),
        ("a different live identity", listed, Some("term_b")),
        ("a pane that is not listed", unlisted, Some("term_a")),
    ] {
        let shell = script(listed);
        assert!(
            work::retire_pane(&shell, "pane_new", terminal).is_err(),
            "{what} must refuse"
        );
        assert!(!closed(&shell), "{what} must not close the pane");
    }
}

#[test]
fn a_lead_started_on_another_host_settles_at_its_origin() {
    use crate::work::Settlement::{Pending, Settled};
    let ledger = Ledger::temporary();
    let record = |id: &str, host: &str, state: &str| {
        crate::store::write(&ledger, |tx| {
            crate::jobs::issue_unowned_validity_in(tx, id, 0)?;
            crate::job_store::put_selection_in(tx, id, Some(host))?;
            tx.execute(
                "INSERT INTO lead_requests (id, key, delivery, state, revision, host, pane, created_ms, updated_ms)
                 VALUES (?1, ?1, '{}', ?2, 1, ?3, 'w1:p1', 1, 1)",
                rusqlite::params![id, state, host],
            )?;
            Ok(())
        })
        .unwrap();
    };
    record("r-remote-ready", "netcup", "ready");
    record("r-remote-dispatching", "netcup", "dispatching");
    record("r-remote-uncertain", "netcup", "uncertain");
    record("r-local-ready", crate::hosts::LOCAL, "ready");
    let now = crate::ledger::now_ms();
    let ids = [
        "r-remote-ready",
        "r-remote-dispatching",
        "r-remote-uncertain",
        "r-local-ready",
    ];
    let mut batch = work::settlements(&ledger, ids, now).unwrap();
    let mut decision = |id| match batch.decisions.remove(id).unwrap().unwrap() {
        Settled => None,
        Pending(reason) => Some(reason),
    };
    // The receiving host owns the started lead and reports its validity there.
    assert_eq!(decision("r-remote-ready"), None);
    // Until the start is known, the origin's record is still the only evidence.
    let unproven = Some("missing completion or ordinary release proof");
    assert_eq!(decision("r-remote-dispatching"), unproven);
    assert_eq!(decision("r-remote-uncertain"), unproven);
    // A local lead's validity is the lead's own and stays with it.
    assert_eq!(decision("r-local-ready"), unproven);
    // The status report names no hold for the started remote lead.
    let held: Vec<_> = crate::holds::local(&ledger, crate::hosts::LOCAL, now, 60_000)
        .unwrap()
        .into_iter()
        .filter_map(|hold| {
            hold.resource
                .strip_prefix("job-validity/")
                .map(str::to_owned)
        })
        .collect();
    assert!(!held.iter().any(|id| id == "r-remote-ready"), "{held:?}");
    assert!(
        held.iter().any(|id| id == "r-remote-dispatching"),
        "{held:?}"
    );
}
