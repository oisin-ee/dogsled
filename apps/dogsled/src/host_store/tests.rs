use super::{
    BTreeMap, BTreeSet, Gate, Ledger, consume_quota_request, consume_sweep_request, custodies,
    gate, landing, marks, operations, orphans, parents, peer, put_custodies, put_landing,
    put_marks, put_operations, put_orphans, put_parents, put_peer, put_quota, put_quota_refresh,
    put_quota_request, put_report, put_repositories, put_snapshot, put_sweep_request, put_trees,
    put_watchdog, quota, quota_refresh, quota_request, replace_gate, report, repositories,
    snapshot, sweep_request, trees, watchdog,
};
use super::{
    CUSTODY_OF_ITEM_SQL, LEGACY_MARK_ON_PANE_SQL, MARK_BY_ITEM_SQL, MARK_NAMES_ITEM_SQL,
    MARK_WITH_SESSION_ON_PANE_SQL, MARKS_OWNER, NATIVE_DONE_MARK_SQL, OPERATIONS_OWNER,
    PENDING_OWNER_CLOSE_SQL, mark_for_item, mark_names_item, mark_with_session_on_pane,
    native_done_mark, pending_owner_close,
};
use crate::done::Mark;
use crate::preservation::{CloseMode, Operation, Stage};
use crate::store;
use serde_json::{Value, json};

fn ledger() -> Ledger {
    Ledger::temporary()
}

fn handoff(pane: &str, item: Option<&str>, session: Option<&str>) -> Mark {
    serde_json::from_value(json!({
        "pane": pane, "item": item, "session": session, "marked_ms": 1,
    }))
    .unwrap()
}

fn save_handoffs(ledger: &Ledger, handoffs: impl IntoIterator<Item = Mark>) {
    let marks = handoffs
        .into_iter()
        .map(|mark| (crate::done::key(&mark), mark))
        .collect();
    put_marks(ledger, &marks).unwrap();
}

fn close_operation(id: &str, pane: &str, item: Option<&str>, launch: &str) -> Operation {
    let request = item.map(|item| {
        json!({
            "item": item, "created_ms": 1, "owner_pane": "owner", "host": "local",
        })
    });
    serde_json::from_value(json!({
        "id": id,
        "expectation": {
            "pane": pane,
            "request": request,
            "launch": launch,
            "owners": [],
            "tree": {"repo": "repo", "path": "/tmp/work", "branch": "work", "head": "head"},
            "mode": {"kind": "owner"},
            "caller": {},
        },
        "initial_id": "initial",
        "stage": "intent",
    }))
    .unwrap()
}

fn save_closes(ledger: &Ledger, operations: impl IntoIterator<Item = Operation>) {
    let entries = operations
        .into_iter()
        .map(|operation| (operation.id.clone(), operation))
        .collect();
    put_operations(ledger, &entries).unwrap();
}

#[test]
fn p2_a1_mark_with_session_requires_the_pane_and_a_session() {
    let ledger = ledger();
    save_handoffs(
        &ledger,
        [
            handoff("with-session", None, Some("session")),
            handoff("without-session", Some("item"), None),
        ],
    );
    store::history(&ledger, |tx| {
        assert!(mark_with_session_on_pane(tx, "with-session")?);
        assert!(!mark_with_session_on_pane(tx, "without-session")?);
        assert!(!mark_with_session_on_pane(tx, "another-pane")?);
        Ok(())
    })
    .unwrap();
}

#[test]
fn p2_a1_mark_for_item_prefers_id_even_on_another_pane() {
    let ledger = ledger();
    let exact = handoff("old-pane", Some("item"), None);
    save_handoffs(&ledger, [handoff("pane", None, None), exact.clone()]);
    let result = store::history(&ledger, |tx| mark_for_item(tx, "pane", "item")).unwrap();
    assert_eq!(result, Some(exact));
}

#[test]
fn p2_a1_mark_for_item_falls_back_to_null_only_on_the_same_pane() {
    let ledger = ledger();
    let legacy = handoff("pane", None, Some("legacy"));
    save_handoffs(
        &ledger,
        [
            legacy.clone(),
            handoff("pane", Some(""), Some("empty")),
            handoff("other", Some("unrelated"), None),
        ],
    );
    store::history(&ledger, |tx| {
        assert_eq!(mark_for_item(tx, "pane", "missing")?, Some(legacy));
        assert_eq!(mark_for_item(tx, "other", "missing")?, None);
        assert!(mark_for_item(tx, "pane", "").is_err());
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_mark_names_only_its_own_item() {
    let ledger = ledger();
    save_handoffs(
        &ledger,
        [
            handoff("pane", None, Some("legacy")),
            handoff("old-pane", Some("item"), None),
        ],
    );
    store::history(&ledger, |tx| {
        assert!(mark_names_item(tx, "item")?);
        assert!(!mark_names_item(tx, "other")?);
        assert!(!mark_names_item(tx, "")?);
        Ok(())
    })
    .unwrap();
}

#[test]
fn p2_a1_mark_for_item_counts_duplicate_matches_in_the_winning_read() {
    let ledger = ledger();
    save_handoffs(
        &ledger,
        [
            handoff("one", Some("item"), None),
            handoff("two", Some("item"), None),
            handoff("three", Some("item"), None),
            handoff("pane", None, Some("before")),
            handoff("pane", None, Some("after")),
        ],
    );
    for (item, count) in [("item", 3), ("missing", 2)] {
        let error = store::history(&ledger, |tx| mark_for_item(tx, "pane", item)).unwrap_err();
        assert!(error.to_string().contains(&format!("{count} matches")));
    }
}

#[test]
fn p2_a1_native_done_mark_requires_native_done_and_a_saved_reply() {
    let ledger = ledger();
    let mut sealed = handoff("sealed", Some("item"), None);
    sealed.sealed = Some(1);
    sealed.reply = Some(crate::items::Reply::default());
    let mut no_reply = handoff("no-reply", Some("item"), None);
    no_reply.native_done = true;
    save_handoffs(&ledger, [sealed, no_reply]);
    store::history(&ledger, |tx| {
        assert_eq!(native_done_mark(tx, "sealed", "item")?, None);
        assert_eq!(native_done_mark(tx, "no-reply", "item")?, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn p2_a1_native_done_mark_matches_the_pane_and_exact_or_null_item() {
    let ledger = ledger();
    let mut exact = handoff("pane", Some("item"), None);
    exact.native_done = true;
    exact.reply = Some(crate::items::Reply::default());
    let mut legacy = exact.clone();
    legacy.pane = "legacy".into();
    legacy.item = None;
    save_handoffs(&ledger, [exact.clone(), legacy.clone()]);
    store::history(&ledger, |tx| {
        assert_eq!(native_done_mark(tx, "pane", "item")?, Some(exact));
        assert_eq!(native_done_mark(tx, "legacy", "item")?, Some(legacy));
        assert_eq!(native_done_mark(tx, "pane", "other")?, None);
        assert_eq!(native_done_mark(tx, "other", "item")?, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn p2_a1_pending_owner_close_prefers_request_and_falls_back_to_launch() {
    let ledger = ledger();
    save_closes(
        &ledger,
        [
            close_operation("requested", "pane", Some("item"), "not-a-fallback"),
            close_operation("legacy", "pane", None, "launch"),
        ],
    );
    store::history(&ledger, |tx| {
        assert_eq!(
            pending_owner_close(tx, "pane", "item")?.as_deref(),
            Some("requested")
        );
        assert_eq!(
            pending_owner_close(tx, "pane", "launch")?.as_deref(),
            Some("legacy")
        );
        assert_eq!(pending_owner_close(tx, "pane", "not-a-fallback")?, None);
        assert_eq!(pending_owner_close(tx, "other", "item")?, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn p2_a1_pending_owner_close_ignores_finished_or_stopped_orphan_operations() {
    let ledger = ledger();
    let mut finished = close_operation("finished", "pane", Some("item"), "launch");
    finished.stage = Stage::Finished;
    let mut stopped = close_operation("stopped", "pane", Some("item"), "launch");
    stopped.expectation.mode = serde_json::from_value::<CloseMode>(json!({
        "kind": "stopped_orphan",
        "episode": {"pane": "pane", "agent_session": "session", "turn": {"state_change_seq": 1}},
    }))
    .unwrap();
    save_closes(
        &ledger,
        [
            finished,
            stopped,
            close_operation("unrelated", "pane", Some("other"), "launch"),
        ],
    );
    let pending = store::history(&ledger, |tx| pending_owner_close(tx, "pane", "item")).unwrap();
    assert_eq!(pending, None);
}

#[test]
fn p2_a1_pending_owner_close_returns_an_error_for_an_undecodable_row() {
    let ledger = ledger();
    save_closes(
        &ledger,
        [close_operation("broken", "pane", Some("item"), "launch")],
    );
    store::write(&ledger, |tx| {
        tx.execute("UPDATE host_operations_entries SET expectation_request_message = X'00' WHERE id = 'broken'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(store::history(&ledger, |tx| pending_owner_close(tx, "pane", "item")).is_err());
    let other = store::history(&ledger, |tx| {
        pending_owner_close(tx, "another-pane", "item")
    });
    assert_eq!(other.unwrap(), None);
}

#[test]
fn p2_a1_exact_checks_do_not_initialize_a_missing_store() {
    let ledger = ledger();
    let database = ledger.dir.join("state.db");
    assert!(!database.exists());
    assert!(store::history(&ledger, |tx| mark_with_session_on_pane(tx, "pane")).is_err());
    assert!(store::history(&ledger, |tx| mark_for_item(tx, "pane", "item")).is_err());
    assert!(store::history(&ledger, |tx| native_done_mark(tx, "pane", "item")).is_err());
    assert!(store::history(&ledger, |tx| pending_owner_close(tx, "pane", "item")).is_err());
    assert!(!database.exists());
}

#[test]
fn p2_a1_exact_checks_use_their_indexes() {
    let ledger = ledger();
    save_handoffs(&ledger, []);
    let marks = "host_marks_entries";
    let identity: &[&str] = &["host_marks_identity"];
    let pane_indexes: &[&str] = &["host_marks_identity", "host_marks_entries_owner"];
    let pane: &[&str] = &[MARKS_OWNER, "pane"];
    let queries = [
        (MARK_WITH_SESSION_ON_PANE_SQL, pane, marks, pane_indexes),
        (MARK_BY_ITEM_SQL, &[MARKS_OWNER, "item"], marks, identity),
        (MARK_NAMES_ITEM_SQL, &[MARKS_OWNER, "item"], marks, identity),
        (
            CUSTODY_OF_ITEM_SQL,
            &["local", "item"],
            "host_custodies_entries",
            &["host_custody_item"],
        ),
        (LEGACY_MARK_ON_PANE_SQL, pane, marks, pane_indexes),
        (
            NATIVE_DONE_MARK_SQL,
            &[MARKS_OWNER, "pane", "item"],
            marks,
            pane_indexes,
        ),
        (
            PENDING_OWNER_CLOSE_SQL,
            &[OPERATIONS_OWNER, "pane"],
            "host_operations_entries",
            &["host_operation_pane"],
        ),
    ];
    store::history(&ledger, |tx| {
        for (sql, params, table, indexes) in queries {
            let mut statement = tx.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
            let details = statement
                .query_map(rusqlite::params_from_iter(params), |row| {
                    row.get::<_, String>(3)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert!(!details.is_empty(), "no query plan for {sql}");
            // Sorting the rows an index found is not a table read.
            for detail in details
                .iter()
                .filter(|detail| *detail != "USE TEMP B-TREE FOR ORDER BY")
            {
                assert!(
                    !detail.starts_with(&format!("SCAN {table}")),
                    "{sql}: {detail}"
                );
                assert!(
                    indexes.iter().any(|&index| detail.contains(index)),
                    "{sql}: {detail}"
                );
            }
        }
        Ok(())
    })
    .unwrap();
}
fn clear_lists(value: &mut Value) {
    match value {
        Value::Array(values) => values.clear(),
        Value::Object(fields) => {
            for (name, value) in fields {
                if [
                    "sent",
                    "events",
                    "marks",
                    "notified",
                    "stopped",
                    "prompted_after",
                    "by_status",
                ]
                .contains(&name.as_str())
                {
                    *value = json!({});
                } else {
                    clear_lists(value);
                }
            }
        }
        _ => {}
    }
}
fn populate(ledger: &Ledger) {
    let snapshot_value: crate::node::Snapshot = serde_json::from_str(r#"{"sampled_ms":7,"probe":{"host":"value","label":"value","load1":0.25,"cores":7,"cpu_ticks":{"busy":7,"total":7},"busy":0.25,"memory":{"used_bytes":7,"total_bytes":7,"pressure_level":7},"disk_free_percent":0.25,"agents":{"total":7,"by_status":{"key":7}},"agent_panes":[{"pane":"value","agent":"value","state":"value","name":"value","transcript":"value","transcript_modified":7,"stalled_since_ms":7,"state_since_ms":7,"signal":"value","terminal_id":"value","agent_session":"value","completion_seq":7,"state_change_seq":7,"cwd":"value","session":{"model":"value","response_model":"value","thinking":"value","activity":"value"},"worktree":{"path":"value","branch":"value","ahead":7,"dirty":true,"landed":true,"head":"value","base":"value"},"repository":"value","done":true,"finishing":true,"handoff":"value","launch_progress":"value","owns_open":true,"lifecycle":"value","lifecycle_gap":"value"}],"reservations":[{"id":"value","created_ms":7}],"panes":[{"pane_id":"value","focused":true,"workspace_id":"value","name":"value","agent":"value","agent_status":"value","cwd":"value","foreground_cwd":"value","idle_shell":true,"idle_since_ms":7}]},"jobs":[{"id":"value","cmd":["value"],"cwd":"value","host":"value","owner":"value","pane":"value","state":"value","exit":7,"signal":7,"reason":"value","started_ms":7,"ended_ms":7,"timeout_ms":7,"idle_timeout_ms":7,"validity":{"version":7,"created_ms":7},"startup":{"version":1,"scope":"non_repository","cwd":"/tmp/value","preparation":null},"output_expired":true}]}"#).unwrap();
    put_snapshot(ledger, &snapshot_value).unwrap();
    assert_eq!(
        serde_json::to_value(snapshot(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(&snapshot_value).unwrap()
    );
    let watchdog_value: crate::watchdog::State = serde_json::from_str(r#"{"last_scan_ms":7,"sent":{"key":7},"events":{"key":{"signature":"value","last_ms":7,"urgent":true}},"marks":{"key":"value"},"notified":{"key":7},"stopped":{"key":{"pane":"value","agent_session":"value","turn":{"state_change_seq":7,"state_since_ms":7},"message_id":"value","attempts":7,"delivered":true,"prompted_after":7}},"prompted_after":{"key":{"prompted_after":7,"turn":{"state_change_seq":7,"state_since_ms":7},"working_turn":{"state_change_seq":7,"state_since_ms":7},"last_observed_working":true}}}"#).unwrap();
    put_watchdog(ledger, &watchdog_value).unwrap();
    assert_eq!(
        serde_json::to_value(watchdog(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(&watchdog_value).unwrap()
    );
    let peer_value: crate::hosts::Cached = serde_json::from_str(r#"{"fetched_ms":7,"source":["value"],"snapshot":{"sampled_ms":7,"probe":{"host":"value","label":"value","load1":0.25,"cores":7,"cpu_ticks":{"busy":7,"total":7},"busy":0.25,"memory":{"used_bytes":7,"total_bytes":7,"pressure_level":7},"disk_free_percent":0.25,"agents":{"total":7,"by_status":{"key":7}},"agent_panes":[{"pane":"value","agent":"value","state":"value","name":"value","transcript":"value","transcript_modified":7,"stalled_since_ms":7,"state_since_ms":7,"signal":"value","terminal_id":"value","agent_session":"value","completion_seq":7,"state_change_seq":7,"cwd":"value","session":{"model":"value","response_model":"value","thinking":"value","activity":"value"},"worktree":{"path":"value","branch":"value","ahead":7,"dirty":true,"landed":true,"head":"value","base":"value"},"repository":"value","done":true,"finishing":true,"handoff":"value","launch_progress":"value","owns_open":true,"lifecycle":"value","lifecycle_gap":"value"}],"reservations":[{"id":"value","created_ms":7}],"panes":[{"pane_id":"value","focused":true,"workspace_id":"value","name":"value","agent":"value","agent_status":"value","cwd":"value","foreground_cwd":"value","idle_shell":true,"idle_since_ms":7}]},"jobs":[{"id":"value","cmd":["value"],"cwd":"value","host":"value","owner":"value","pane":"value","state":"value","exit":7,"signal":7,"reason":"value","started_ms":7,"ended_ms":7,"timeout_ms":7,"idle_timeout_ms":7,"validity":{"version":7,"created_ms":7},"startup":{"version":1,"scope":"non_repository","cwd":"/tmp/value","preparation":null},"output_expired":true}]},"reachable":true,"available":true,"running":true,"handoffs":[{"pane":"value","item":"value","session":"value","name":"value","after":7,"sealed":7,"marked_ms":7,"done_turn":{"state_change_seq":7,"state_since_ms":7},"signal":{"kind":"ask","text":"value","event_id":"value","turn":{"state_change_seq":7,"state_since_ms":7},"session":"value","recorded_ms":7,"cleared_ms":7},"branch":{"repo":"value","name":"value","ahead":7,"landed":true},"detached":true,"reply":{"seq":7,"result_id":"value","text":"value","captured_ms":7,"reported_ms":7,"done":true},"native_done":true,"closed_ms":7,"dropped_ms":7}],"holds":[{"host":"host","resource":"resource","owner":"owner","owner_pane":"pane","code":"code","reason":"reason","next_command":"dogsled status","command_host":"host","command_argv":["dogsled","status"],"request_id":"request"}],"error":"value","failure":"timeout","retry":{"attempts":7,"next_ms":7},"job_validity":7,"service_lanes":[{"lane":"admission","error":"value","since_ms":7,"last_ms":7,"repeats":7}]}"#).unwrap();
    put_peer(ledger, "peer", &peer_value).unwrap();
    assert_eq!(
        serde_json::to_value(peer(ledger, "peer").unwrap().unwrap()).unwrap(),
        serde_json::to_value(&peer_value).unwrap()
    );
    let quota_value: crate::quota::Snapshot = serde_json::from_str(r#"{"version":1,"fetched_ms":7,"source":"value","pools":[{"pool":"value","account":"value","window":"value","used_pct":0.25,"resets_ms":7,"error":"value"}]}"#).unwrap();
    put_quota(ledger, &quota_value).unwrap();
    assert_eq!(
        serde_json::to_value(quota(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(&quota_value).unwrap()
    );
    let quota_refresh_value: crate::quota::Refresh = serde_json::from_str(r#"{"attempted_ms":7,"attempts":7,"retry":{"attempts":7,"next_ms":7},"pending_push":true,"push_retry":{"attempts":7,"next_ms":7}}"#).unwrap();
    put_quota_refresh(ledger, &quota_refresh_value).unwrap();
    assert_eq!(
        serde_json::to_value(quota_refresh(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(&quota_refresh_value).unwrap()
    );
    let report_value: crate::sweep::Report = serde_json::from_str(r#"{"ts_ms":7,"started_ms":7,"finished_ms":7,"results":["value"],"failures":["value"],"skipped":["value"],"failure_entries":[{"entry":{"class":"value","id":"value","detail":"value","removable":true,"tree":{"repo":"value","path":"value","branch":"value","head":"value","identity":{"common":"/tmp/value","gitdir":"/tmp/value","generation":"value"}},"kind":"value","dirty_paths":["value"],"dirty_count":7},"detail":"value"}],"repositories":[{"class":"value","id":"value","detail":"value","removable":true,"tree":{"repo":"value","path":"value","branch":"value","head":"value","identity":{"common":"/tmp/value","gitdir":"/tmp/value","generation":"value"}},"kind":"value","dirty_paths":["value"],"dirty_count":7}],"landed_dirty":[{"class":"value","id":"value","detail":"value","removable":true,"tree":{"repo":"value","path":"value","branch":"value","head":"value","identity":{"common":"/tmp/value","gitdir":"/tmp/value","generation":"value"}},"kind":"value","dirty_paths":["value"],"dirty_count":7}],"unlinked":[{"class":"value","id":"value","detail":"value","removable":true,"tree":{"repo":"value","path":"value","branch":"value","head":"value","identity":{"common":"/tmp/value","gitdir":"/tmp/value","generation":"value"}},"kind":"value","dirty_paths":["value"],"dirty_count":7}]}"#).unwrap();
    put_report(ledger, &report_value).unwrap();
    assert_eq!(
        serde_json::to_value(report(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(&report_value).unwrap()
    );
    populate_collections(ledger);
}
fn populate_collections(ledger: &Ledger) {
    let marks_value: BTreeMap<String,crate::done::Mark> = serde_json::from_str(r#"{"ignored":{"pane":"value","item":"value","session":"value","name":"value","after":7,"sealed":7,"marked_ms":7,"done_turn":{"state_change_seq":7,"state_since_ms":7},"signal":{"kind":"ask","text":"value","event_id":"value","turn":{"state_change_seq":7,"state_since_ms":7},"session":"value","recorded_ms":7,"cleared_ms":7},"branch":{"repo":"value","name":"value","ahead":7,"landed":true},"detached":true,"reply":{"seq":7,"result_id":"value","text":"value","captured_ms":7,"reported_ms":7,"done":true},"native_done":true,"closed_ms":7,"dropped_ms":7}}"#).unwrap();
    let marks_value = marks_value
        .into_values()
        .map(|mark| (crate::done::key(&mark), mark))
        .collect();
    put_marks(ledger, &marks_value).unwrap();
    assert_eq!(
        serde_json::to_value(marks(ledger).unwrap()).unwrap(),
        serde_json::to_value(&marks_value).unwrap()
    );
    let trees_value: Vec<crate::cleanup::Tree> = serde_json::from_str(r#"[{"repo":"value","path":"value","branch":"value","head":"value","identity":{"common":"/tmp/value","gitdir":"/tmp/value","generation":"value"}}]"#).unwrap();
    put_trees(ledger, &trees_value).unwrap();
    assert_eq!(
        serde_json::to_value(trees(ledger).unwrap()).unwrap(),
        serde_json::to_value(&trees_value).unwrap()
    );
    let repositories_value: BTreeSet<String> = serde_json::from_str(r#"["/tmp/repo"]"#).unwrap();
    put_repositories(ledger, &repositories_value).unwrap();
    assert_eq!(
        serde_json::to_value(repositories(ledger).unwrap()).unwrap(),
        serde_json::to_value(&repositories_value).unwrap()
    );
    let custodies_value: Vec<crate::custody::Custody> = serde_json::from_str(r#"[{"item":"value","host":"value","owner_pane":"value","owner_session":"value","custodian_pane":"value","custodian_session":"value","revision":7,"claims":[{"id":"value","claimant_pane":"value","claimant_session":"value","claimed_ms":7,"previous_custodian":"value","revision":7}]}]"#).unwrap();
    put_custodies(ledger, &custodies_value).unwrap();
    assert_eq!(
        serde_json::to_value(custodies(ledger).unwrap()).unwrap(),
        serde_json::to_value(&custodies_value).unwrap()
    );
    let parents_value: BTreeMap<String, crate::watchdog::Parent> =
        serde_json::from_str(r#"{"pane":{"transcript":"value"}}"#).unwrap();
    put_parents(ledger, &parents_value).unwrap();
    assert_eq!(
        serde_json::to_value(parents(ledger).unwrap()).unwrap(),
        serde_json::to_value(&parents_value).unwrap()
    );
    let landing_value: BTreeMap<String, String> =
        serde_json::from_str(r#"{"item":"reason"}"#).unwrap();
    put_landing(ledger, &landing_value).unwrap();
    assert_eq!(
        serde_json::to_value(landing(ledger).unwrap()).unwrap(),
        serde_json::to_value(&landing_value).unwrap()
    );
    let orphans_value: Vec<crate::sweep::Orphan> = serde_json::from_str(r#"[{"item":"value","host":"value","pane":"value","owner_pane":"value","name":"value","reason":"value","since_ms":7,"status":"orphaned","claimed":true,"custodian_pane":"value"}]"#).unwrap();
    put_orphans(ledger, &orphans_value).unwrap();
    assert_eq!(
        serde_json::to_value(orphans(ledger).unwrap()).unwrap(),
        serde_json::to_value(&orphans_value).unwrap()
    );
    let operations_value: BTreeMap<String,crate::preservation::Operation> = serde_json::from_str(r#"{"operation":{"id":"value","expectation":{"pane":"value","terminal":"value","request":{"item":"item","created_ms":7,"owner_pane":"owner","owner_session":"session","host":"host"},"launch":"value","owners":[{"item":"item","created_ms":7,"owner_pane":"owner","owner_session":"session","host":"host"}],"tree":{"repo":"value","path":"value","branch":"value","head":"value","identity":{"common":"/tmp/value","gitdir":"/tmp/value","generation":"value"}},"mode":{"kind":"stopped_orphan","episode":{"pane":"pane","agent_session":"session","turn":{"state_change_seq":7,"state_since_ms":7}}},"caller":{"pane":"value","workspace":"value","cwd":"value"}},"initial_id":"value","successor_id":"value","initial":{"id":"snapshot","ref_name":"refs/dogsled/recovery/snapshot","commit":"commit","head":{"kind":"branch","name":"feature","commit":"head"},"index_tree":"index","worktree_tree":"working","raw_worktree_bytes":true,"created_ms":7,"ignored_files_captured":false,"context":null},"latest":{"id":"snapshot","ref_name":"refs/dogsled/recovery/snapshot","commit":"commit","head":{"kind":"branch","name":"feature","commit":"head"},"index_tree":"index","worktree_tree":"working","raw_worktree_bytes":true,"created_ms":7,"ignored_files_captured":false,"context":null},"stage":"intent","blocker":"value","result":{"pane":"pane","worktree":{"path":"/tmp/work","branch":"feature","workspace":"workspace","branch_deleted":true,"anchor_closed":"anchor"},"pane_closed":true,"retained_branch":{"repo":"value","name":"value","ahead":7,"landed":true},"recovery":{"host":"host","repository":"repo","id":"saved","pinned_oid":"oid","predecessors":["previous"],"operation":"operation","item":"item"}}}}"#).unwrap();
    put_operations(ledger, &operations_value).unwrap();
    assert_eq!(
        serde_json::to_value(operations(ledger).unwrap()).unwrap(),
        serde_json::to_value(&operations_value).unwrap()
    );
}
fn clear(ledger: &Ledger) {
    let snapshot_value = snapshot(ledger).unwrap().unwrap();
    let watchdog_value = watchdog(ledger).unwrap().unwrap();
    let peer_value = peer(ledger, "peer").unwrap().unwrap();
    let quota_value = quota(ledger).unwrap().unwrap();
    let quota_refresh_value = quota_refresh(ledger).unwrap().unwrap();
    let report_value = report(ledger).unwrap().unwrap();
    let mut next = serde_json::to_value(snapshot_value).unwrap();
    clear_lists(&mut next);
    let mut next: crate::node::Snapshot = serde_json::from_value(next).unwrap();
    next.probe.cpu_ticks = None;
    next.probe.busy = None;
    next.probe.memory.pressure_level = None;
    put_snapshot(ledger, &next).unwrap();
    assert_eq!(
        serde_json::to_value(snapshot(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(next).unwrap()
    );
    let mut next = serde_json::to_value(watchdog_value).unwrap();
    clear_lists(&mut next);
    let mut next: crate::watchdog::State = serde_json::from_value(next).unwrap();
    next.last_scan_ms = None;
    put_watchdog(ledger, &next).unwrap();
    assert_eq!(
        serde_json::to_value(watchdog(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(next).unwrap()
    );
    let mut next = serde_json::to_value(peer_value).unwrap();
    clear_lists(&mut next);
    let mut next: crate::hosts::Cached = serde_json::from_value(next).unwrap();
    next.snapshot = None;
    next.running = None;
    next.error = None;
    next.failure = None;
    next.job_validity = None;
    put_peer(ledger, "peer", &next).unwrap();
    assert_eq!(
        serde_json::to_value(peer(ledger, "peer").unwrap().unwrap()).unwrap(),
        serde_json::to_value(next).unwrap()
    );
    let mut next = serde_json::to_value(quota_value).unwrap();
    clear_lists(&mut next);
    let next: crate::quota::Snapshot = serde_json::from_value(next).unwrap();
    put_quota(ledger, &next).unwrap();
    assert_eq!(
        serde_json::to_value(quota(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(next).unwrap()
    );
    let mut next = serde_json::to_value(quota_refresh_value).unwrap();
    clear_lists(&mut next);
    let next: crate::quota::Refresh = serde_json::from_value(next).unwrap();
    put_quota_refresh(ledger, &next).unwrap();
    assert_eq!(
        serde_json::to_value(quota_refresh(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(next).unwrap()
    );
    let mut next = serde_json::to_value(report_value).unwrap();
    clear_lists(&mut next);
    let next: crate::sweep::Report = serde_json::from_value(next).unwrap();
    put_report(ledger, &next).unwrap();
    assert_eq!(
        serde_json::to_value(report(ledger).unwrap().unwrap()).unwrap(),
        serde_json::to_value(next).unwrap()
    );
    put_marks(ledger, &BTreeMap::new()).unwrap();
    put_trees(ledger, &Vec::new()).unwrap();
    put_repositories(ledger, &BTreeSet::new()).unwrap();
    put_custodies(ledger, &Vec::new()).unwrap();
    put_parents(ledger, &BTreeMap::new()).unwrap();
    put_landing(ledger, &BTreeMap::new()).unwrap();
    put_orphans(ledger, &Vec::new()).unwrap();
    put_operations(ledger, &BTreeMap::new()).unwrap();
    crate::store::write(ledger, |tx| replace_gate(tx, &Gate::new())).unwrap();
    consume_sweep_request(ledger, "token").unwrap();
    consume_quota_request(ledger, "token").unwrap();
}
/// Storing a value equal to the stored one changes no row, so it neither grows the WAL
/// nor wakes observation.
fn rewrite_unchanged(ledger: &Ledger, signatures: &Gate) {
    let watchdog = watchdog(ledger).unwrap();
    let (quota, refresh) = (quota(ledger).unwrap(), quota_refresh(ledger).unwrap());
    let (marks, trees, repositories) = (
        marks(ledger).unwrap(),
        trees(ledger).unwrap(),
        repositories(ledger).unwrap(),
    );
    let (custodies, parents, landing) = (
        custodies(ledger).unwrap(),
        parents(ledger).unwrap(),
        landing(ledger).unwrap(),
    );
    let (orphans, operations) = (orphans(ledger).unwrap(), operations(ledger).unwrap());
    let changes = crate::store::write(ledger, |tx| {
        let before = tx.total_changes();
        super::replace_watchdog(tx, watchdog.as_ref().unwrap())?;
        super::replace_quota(tx, quota.as_ref().unwrap())?;
        super::replace_quota_refresh(tx, refresh.as_ref().unwrap())?;
        super::replace_marks(tx, &marks)?;
        super::replace_trees(tx, &trees)?;
        super::replace_repositories(tx, &repositories)?;
        super::replace_custodies(tx, &custodies)?;
        super::replace_parents(tx, &parents)?;
        super::replace_landing(tx, &landing)?;
        super::replace_orphans(tx, &orphans)?;
        super::replace_operations(tx, &operations)?;
        replace_gate(tx, signatures)?;
        Ok(tx.total_changes() - before)
    })
    .unwrap();
    assert_eq!(changes, 0);
}
#[test]
fn every_host_table_round_trips_and_replacement_clears_its_children() {
    let ledger = ledger();
    populate(&ledger);
    put_sweep_request(&ledger, "token").unwrap();
    assert_eq!(sweep_request(&ledger).unwrap().as_deref(), Some("token"));
    put_quota_request(&ledger, "token").unwrap();
    assert_eq!(quota_request(&ledger).unwrap().as_deref(), Some("token"));
    // Only the latest token is consumed: an older pass cannot drop a newer request.
    consume_quota_request(&ledger, "older").unwrap();
    assert_eq!(quota_request(&ledger).unwrap().as_deref(), Some("token"));
    let signatures = Gate::from([(
        "owner".into(),
        BTreeSet::from([BTreeSet::from([("item".into(), Some(7), true)])]),
    )]);
    crate::store::write(&ledger, |tx| replace_gate(tx, &signatures)).unwrap();
    assert_eq!(crate::store::read(&ledger, gate).unwrap(), signatures);
    rewrite_unchanged(&ledger, &signatures);
    let tables: Vec<String> = crate::store::read(&ledger,|tx|Ok(tx.prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name LIKE 'host_%' ORDER BY name")?.query_map([],|row|row.get(0))?.collect::<rusqlite::Result<_>>()?)).unwrap();
    for table in &tables {
        let count: i64 = crate::store::read(&ledger, |tx| {
            Ok(
                tx.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })?,
            )
        })
        .unwrap();
        assert!(count > 0, "{table} must have a complete fixture");
        assert!(
            crate::store::write(&ledger, |tx| {
                let first_column: String = tx.query_row(
                    &format!("SELECT name FROM pragma_table_info('{table}') ORDER BY cid LIMIT 1"),
                    [],
                    |row| row.get(0),
                )?;
                tx.execute(
                    &format!("INSERT INTO {table} ({first_column}) VALUES ('')"),
                    [],
                )?;
                Ok(())
            })
            .is_err(),
            "{table} refuses malformed input"
        );
        assert_eq!(
            crate::store::read(&ledger, |tx| Ok(tx.query_row(
                &format!("SELECT count(*) FROM {table}"),
                [],
                |row| row.get::<_, i64>(0)
            )?))
            .unwrap(),
            count,
            "{table} stores nothing on failure"
        );
    }
    clear(&ledger);
    for table in tables {
        let children: i64 = crate::store::read(&ledger, |tx| {
            Ok(tx.query_row(
                &format!("SELECT count(*) FROM pragma_foreign_key_list('{table}')"),
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
        if children > 0 {
            assert_eq!(
                crate::store::read(&ledger, |tx| Ok(tx.query_row(
                    &format!("SELECT count(*) FROM {table}"),
                    [],
                    |row| row.get::<_, i64>(0)
                )?))
                .unwrap(),
                0,
                "{table} clears child rows on update"
            );
        }
    }
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn malformed_local_facts_roll_back_every_child() {
    let ledger = ledger();
    let mut value: crate::node::Snapshot = serde_json::from_str(r#"{"sampled_ms":7,"probe":{"host":"value","label":"value","load1":0.25,"cores":7,"cpu_ticks":{"busy":7,"total":7},"busy":0.25,"memory":{"used_bytes":7,"total_bytes":7,"pressure_level":7},"disk_free_percent":0.25,"agents":{"total":7,"by_status":{"key":7}},"agent_panes":[{"pane":"value","agent":"value","state":"value","name":"value","transcript":"value","transcript_modified":7,"stalled_since_ms":7,"state_since_ms":7,"signal":"value","terminal_id":"value","agent_session":"value","completion_seq":7,"state_change_seq":7,"cwd":"value","session":{"model":"value","response_model":"value","thinking":"value","activity":"value"},"worktree":{"path":"value","branch":"value","ahead":7,"dirty":true,"landed":true,"head":"value","base":"value"},"repository":"value","done":true,"finishing":true,"handoff":"value","launch_progress":"value","owns_open":true,"lifecycle":"value","lifecycle_gap":"value"}],"reservations":[{"id":"value","created_ms":7}],"panes":[{"pane_id":"value","focused":true,"workspace_id":"value","name":"value","agent":"value","agent_status":"value","cwd":"value","foreground_cwd":"value","idle_shell":true,"idle_since_ms":7}]},"jobs":[{"id":"value","cmd":["value"],"cwd":"value","host":"value","owner":"value","pane":"value","state":"value","exit":7,"signal":7,"reason":"value","started_ms":7,"ended_ms":7,"timeout_ms":7,"idle_timeout_ms":7,"validity":{"version":7,"created_ms":7},"startup":{"version":1,"scope":"non_repository","cwd":"/tmp/value","preparation":null},"output_expired":true}]}"#).unwrap();
    value.sampled_ms = u64::MAX;
    assert!(put_snapshot(&ledger, &value).is_err());
    assert!(snapshot(&ledger).unwrap().is_none());
    std::fs::remove_dir_all(ledger.dir).unwrap();
}
