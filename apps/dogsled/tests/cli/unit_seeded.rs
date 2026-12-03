use super::unit_requests::*;
use super::*;

pub(super) fn launched(name: &str) -> (Rig, Value, Value) {
    let rig = rig(name, false);
    let execution = prepare(&rig);
    let input = commit_input(&execution, 0);
    let observer = super::place::placement_observer(&rig);
    assert_eq!(operation(&rig, "commit", &input).0, 0);
    drop(observer);
    (rig, execution, input)
}

pub(super) fn transcript(rig: &Rig, execution: &Value, entries: &[Value]) -> PathBuf {
    let id = execution["requestId"].as_str().unwrap();
    let path = rig
        .dir
        .join(format!("state/launches/{id}.sessions/test_{id}.jsonl"));
    let progress = rig.launch_progress(id);
    let mut lines = vec![
        json!({"type":"session","version":3,"id":id,"cwd":progress["request"]["cwd"]}).to_string(),
    ];
    lines.extend(entries.iter().map(Value::to_string));
    fs::write(&path, format!("{}\n", lines.join("\n"))).unwrap();
    rig.put(
        "agents.json",
        &json!({"result":{"agents":[{
            "pane_id":"w2:p1","terminal_id":"term_child","agent":"pi","name":expected_name(execution, &exported(0)["contract"]["ref"]),
            "agent_status":"idle","completion_seq":7,
            "agent_session":{"agent":"pi","kind":"path","value":path}
        }]}}),
    );
    path
}

pub(super) fn entries() -> Vec<Value> {
    vec![
        json!({"type":"message","id":"old","parentId":null,"message":{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":"OLD"}]}}),
        json!({"type":"custom","id":"seal","parentId":"old","customType":"opaque-provider-state"}),
        json!({"type":"message","id":"reply","parentId":"seal","message":{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":"EXACT FINAL"}]}}),
        json!({"type":"custom","id":"leaf","parentId":"reply","customType":"boundary-metadata"}),
        // Chronologically newest is not the acknowledged branch.
        json!({"type":"message","id":"other","parentId":"old","message":{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":"OTHER BRANCH"}]}}),
    ]
}

pub(super) fn acknowledgement(execution: &Value, input: &Value) -> Value {
    json!({"execution":execution,"unitRef":input["binding"]["contract"],"digest":input["exported"]["digest"],"sealEntryId":"seal","sessionLeafId":"leaf"})
}

pub(super) fn ack(rig: &Rig, input: &Value) -> (i32, Value) {
    let out = rig
        .cmd(&["unit", "terminal-ack", "--input", &input.to_string()])
        .env("HERDR_PANE_ID", "w2:p1")
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        serde_json::from_slice(&out.stdout).unwrap(),
    )
}

/// Native-refusal fixtures must reach agent.start even on macOS's long tempdir paths.
/// `shortened` moves the rig and restarts its Herdr socket in the new directory.
fn refusal_rig(name: &str) -> Rig {
    rig(name, false).shortened()
}

/// Serve's lanes settle refusals too. This observer finishes its startup lane pass before the
/// commit and runs no other within the test, so only the test decides when settlement reads
/// the evidence it prepared.
fn quiet_observer(rig: &Rig) -> Background {
    // Count only this observer's lane results.
    rig.database()
        .execute("DELETE FROM service_lanes", [])
        .unwrap();
    let observer = super::place::placement_observer_every(rig, "3600");
    let deadline = Instant::now() + PROCESS_DEADLINE;
    // The action lanes only: the observation and producer socket lanes record at startup.
    let lanes = || -> i64 {
        rig.database()
            .query_row(
                "SELECT count(*) FROM service_lanes WHERE lane NOT IN ('observation', 'producer')",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };
    while lanes() < 8 {
        assert!(
            Instant::now() < deadline,
            "startup lane pass did not finish"
        );
        std::thread::yield_now();
    }
    observer
}

fn refused_unit(name: &str) -> (Rig, Value, Value) {
    let rig = refusal_rig(name);
    rig.script("herdr", &fs::read_to_string(rig.dir.join("bin/herdr")).unwrap().replace(
        "  'agent start'*|",
        "  'agent start'*) echo '{\"error\":{\"code\":\"invalid_agent_name\",\"message\":\"native refusal\"}}' >&2; exit 1 ;;\n  ",
    ));
    let execution = prepare(&rig);
    let input = commit_input(&execution, 0);
    let observer = quiet_observer(&rig);
    drop(observer);
    rig.placement_capacity();
    // Retain the completed quiet startup pass, but freeze explicit capacity for commit.
    let observer = super::observation::seeded(&rig);
    let (code, error) = operation(&rig, "commit", &input);
    drop(observer);
    assert!(admission(&rig, &execution)["unit"]["abandoned"].is_null());
    assert_eq!(code, 2, "{error}");
    assert!(error.to_string().contains("native refusal"), "{error}");
    (rig, execution, input)
}

pub(super) fn release_fixture(name: &str) -> (Rig, Value, Value) {
    let (rig, execution, input) = launched(name);
    transcript(&rig, &execution, &entries());
    let (code, receipt) = ack(&rig, &acknowledgement(&execution, &input));
    assert_eq!(code, 0, "{receipt}");
    let (code, settlements) = rig.json(&["unit", "settlements"]);
    assert_eq!(code, 0, "{settlements}");
    let attempt = admission(&rig, &execution);
    let certificate = json!({
        "version":1, "origin_host":attempt["launch"]["owner_host"],
        "execution":execution, "binding":input["binding"],
        "launch":attempt["launch"], "terminal_evidence":receipt,
        "custody_revision":0,
        "released_references":["execution","recovery","task_binding","custody"]
    });
    (rig, execution, certificate)
}

pub(super) fn host_release(rig: &Rig, certificate: &Value) -> (i32, Value) {
    rig.json(&[
        "host",
        "release-references",
        "--input",
        &certificate.to_string(),
    ])
}

#[test]
fn r1c_remote_release_requires_exact_execution_and_terminal_identity() {
    let (rig, execution, certificate) = release_fixture("r1c-exact");
    let id = execution["requestId"].as_str().unwrap();
    let progress = rig.launch_progress(id);
    let event = admission(&rig, &execution)["unit"]["returned"]["eventId"].clone();
    assert_eq!(
        operation(
            &rig,
            "ack-settlement",
            &json!({"execution":execution,"eventId":event})
        )
        .0,
        0
    );
    assert!(rig.launch_progress(id)["origin_release"].is_null());
    let (_, status) = rig.json(&[
        "host",
        "reference-release-status",
        "--input",
        &execution_input(&execution).to_string(),
    ]);
    assert_eq!(status["reason"], "awaiting origin reference release");
    assert_eq!(status["retryable"], true);
    for field in [
        "version",
        "origin",
        "execution",
        "launch",
        "terminal",
        "binding",
        "references",
    ] {
        let mut changed = certificate.clone();
        match field {
            "version" => changed["version"] = json!(2),
            "origin" => changed["origin_host"] = json!("another-origin"),
            "execution" => changed["execution"]["ownerId"] = json!("another-owner"),
            "launch" => changed["launch"]["cwd"] = json!("/another-checkout"),
            "terminal" => {
                changed["terminal_evidence"]["ack"]["sessionLeafId"] = json!("another-leaf");
            }
            "binding" => changed["binding"]["exportDigest"] = json!("another-digest"),
            "references" => changed["released_references"] = json!(["execution"]),
            _ => unreachable!(),
        }
        let before = rig.launch_progress(id);
        assert_eq!(host_release(&rig, &changed).0, 2, "{field}");
        assert_eq!(rig.launch_progress(id), before);
    }
    let (code, accepted) = host_release(&rig, &certificate);
    assert_eq!(code, 0, "{accepted}");
    assert_eq!(accepted["certificate"], certificate);
    assert_eq!(host_release(&rig, &certificate).1, accepted);
    let mut changed = certificate.clone();
    changed["custody_revision"] = json!(1);
    assert_eq!(host_release(&rig, &changed).0, 2);
    let after = rig.launch_progress(id);
    assert_eq!(after["request"], progress["request"]);
    assert_eq!(after["terminal_receipt"], progress["terminal_receipt"]);
}

fn release_peer_with_one_lost_ack(rig: &Rig, execution: &Value) {
    let id = execution["requestId"].as_str().unwrap();
    rig.peer();
    rig.config(&format!(
        "remote_command = ['{}']\n",
        env!("CARGO_BIN_EXE_dogsled")
    ));
    let mut attempt = admission(rig, execution);
    attempt["host"] = json!({"id":"peer","label":"netcup","target":"dev@peer"});
    rig.put_admission(id, &attempt);
    for record in ["progress", "seed", "receipt"] {
        rig.put_peer_launch_record(id, record, &rig.launch_record(id, record));
    }
    rig.script(
        "ssh",
        &format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "$RIG/ssh.log"
for remote do :; done
remote=${{remote#* host }}
DOGSLED_STATE="$RIG/peer-state" sh -c "'{}' host $remote" > "$RIG/release-response"
code=$?
if test "$code" = 0 && ! test -f "$RIG/lost-release-ack"; then
  touch "$RIG/lost-release-ack"
  exit 255
fi
cat "$RIG/release-response"
exit "$code"
"#,
            env!("CARGO_BIN_EXE_dogsled")
        ),
    );
}

#[test]
fn r1c_lost_release_ack_replays_without_reopening_references() {
    let (rig, execution, certificate) = release_fixture("r1c-lost-ack");
    let id = execution["requestId"].as_str().unwrap();
    release_peer_with_one_lost_ack(&rig, &execution);
    let (code, pending) = operation(&rig, "release-references", &certificate);
    assert_eq!(code, 0, "{pending}");
    assert_eq!(pending["reason"], "awaiting origin reference release");
    let saved = admission(&rig, &execution);
    assert_eq!(
        saved["unit"]["reference_release"]["certificate"],
        certificate
    );
    assert!(saved["unit"]["reference_release"]["acknowledgement"].is_null());
    let host = rig.peer_launch_record(id, "progress");
    assert_eq!(host["origin_release"]["certificate"], certificate);
    let (code, retries) = rig.json(&["unit", "retry-reference-releases"]);
    assert_eq!(code, 0, "{retries}");
    assert_eq!(retries[0]["acknowledgement"], host["origin_release"]);
    let (code, replay) = operation(&rig, "release-references", &certificate);
    assert_eq!(code, 0, "{replay}");
    assert_eq!(replay["acknowledgement"], host["origin_release"]);
    assert_eq!(rig.peer_launch_record(id, "progress"), host);
    assert_eq!(
        admission(&rig, &execution)["unit"]["reference_release"]["certificate"],
        certificate
    );
    assert_eq!(rig.log("herdr.log").matches("agent start ").count(), 1);
    assert_eq!(
        rig.log("ssh.log")
            .matches("host release-references ")
            .count(),
        2
    );
}

#[test]
fn provider_release_retries_the_same_certificate_until_peer_acknowledges_then_releases_holds() {
    let (rig, execution, certificate) = release_fixture("provider-release");
    let id = execution["requestId"].as_str().unwrap();
    release_peer_with_one_lost_ack(&rig, &execution);
    let marker = json!({"version":1,"execution":execution,"binding":certificate["binding"],"disposition":"returned"});
    assert_eq!(
        operation(&rig, "release", &marker),
        (
            0,
            json!({"state":"pending","reason":"awaiting host release acknowledgement"})
        )
    );
    let saved = &admission(&rig, &execution)["unit"]["reference_release"];
    assert_eq!(saved["certificate"], certificate);
    assert!(saved["acknowledgement"].is_null());
    let host = rig.peer_launch_record(id, "progress");
    assert_eq!(host["origin_release"]["certificate"], certificate);

    let acknowledged = (0, json!({"state":"acknowledged"}));
    assert_eq!(operation(&rig, "release", &marker), acknowledged);
    let saved = &admission(&rig, &execution)["unit"]["reference_release"];
    assert_eq!(saved["acknowledgement"], host["origin_release"]);
    assert_eq!(operation(&rig, "release", &marker), acknowledged);
    assert_eq!(
        admission(&rig, &execution)["unit"]["reference_release"],
        *saved
    );
    assert_eq!(
        rig.log("ssh.log")
            .matches("host release-references ")
            .count(),
        2
    );

    rig.put("agents.json", &json!({"result":{"agents":[]}}));
    rig.put("panes.json", &json!({"result":{"panes":[]}}));
    let now = rig.now_ms() + 30 * 24 * 60 * 60 * 1000 + 1;
    fs::write(rig.dir.join("clock"), now.to_string()).unwrap();
    let out = rig
        .cmd(&["serve", "--once"])
        .env("DOGSLED_STATE", rig.dir.join("peer-state"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(rig.peer_launch_record(id, "progress").is_null(), "{out:?}");
    assert!(rig.peer_launch_record(id, "seed").is_null());
    assert!(rig.peer_launch_record(id, "receipt").is_null());
}

/// A provider that cleared a binding before release markers existed asks which of its
/// bindings still await release. The list ends once a release is saved.
#[test]
fn awaiting_release_lists_committed_bindings_until_a_release_is_saved() {
    let (rig, execution, certificate) = release_fixture("awaiting-release");
    release_peer_with_one_lost_ack(&rig, &execution);
    assert_eq!(
        rig.json(&["unit", "awaiting-release"]),
        (0, json!([certificate["binding"]]))
    );
    let marker = json!({"version":1,"execution":execution,"binding":certificate["binding"],"disposition":"returned"});
    assert_eq!(operation(&rig, "release", &marker).0, 0);
    assert_eq!(rig.json(&["unit", "awaiting-release"]), (0, json!([])));
}

#[test]
fn provider_release_requires_the_origin_binding_and_terminal_evidence() {
    let (rig, execution, input) = launched("provider-release-pending");
    let id = execution["requestId"].as_str().unwrap();
    let marker =
        json!({"version":1,"execution":execution,"binding":input["binding"],"disposition":"done"});
    let before = admission(&rig, &execution);
    assert_eq!(
        operation(&rig, "release", &marker),
        (
            0,
            json!({"state":"pending","reason":"no terminal evidence yet"})
        )
    );
    assert_eq!(admission(&rig, &execution), before);

    let mut changed = marker.clone();
    changed["binding"]["exportDigest"] = json!("changed");
    let (code, error) = operation(&rig, "release", &changed);
    assert_eq!(code, 2, "{error}");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("committed binding")
    );
    assert_eq!(admission(&rig, &execution), before);

    let mut foreign = before;
    foreign["launch"]["owner_host"] = json!("another-origin");
    rig.put_admission(id, &foreign);
    let (code, error) = operation(&rig, "release", &marker);
    assert_eq!(code, 2, "{error}");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("origin host")
    );
    assert_eq!(admission(&rig, &execution), foreign);
}

#[test]
fn done_handoff_waits_for_host_terminal_evidence_not_owner_acknowledgement() {
    let (rig, execution, input) = launched("seeded-done-handoff");
    transcript(&rig, &execution, &entries());
    rig.done("term_child", "w2:p1", 7);
    assert!(rig.run(&["serve", "--once"]).status.success());
    assert!(!rig.log("herdr.log").contains("pane close"));
    assert_eq!(ack(&rig, &acknowledgement(&execution, &input)).0, 0);
    let out = rig.run(&["serve", "--once"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(rig.log("herdr.log").contains("pane close w2:p1"));
    let marks = rig.state(&["done"]);
    let mark = marks.as_object().unwrap().values().next().unwrap();
    assert!(mark["closed_ms"].is_u64());
    assert_eq!(mark["reply"]["text"], "EXACT FINAL");
}

#[test]
fn committed_native_refusal_settles_once_without_start_or_acceptance() {
    let (rig, execution, _) = refused_unit("refused-unit-settlement");
    let id = execution["requestId"].as_str().unwrap();
    let path = id.to_owned();
    let mut progress = rig.launch_progress(&path);
    // Existing old-style committed names are evidence, never recomputed or migrated.
    progress["request"]["action"]["name"] =
        json!("unit-u-6ce8048d-2317-4b7e-988e-cf6591d1b7a0-1-r1");
    rig.put_launch_progress(&path, &progress);
    let mut attempt = admission(&rig, &execution);
    attempt["launch"]["action"]["name"] = progress["request"]["action"]["name"].clone();
    rig.put_admission(id, &attempt);
    let (code, events) = rig.json(&["unit", "settlements"]);
    assert_eq!(code, 0, "{events}");
    assert_eq!(events.as_array().unwrap().len(), 1, "{events}");
    assert_eq!(events[0]["result"]["kind"], "not_started");
    assert_eq!(events[0]["execution"], execution);
    assert_eq!(events[0]["origin"], attempt["unit"]["origin"]);
    assert_eq!(rig.json(&["unit", "settlements"]).1, events);
    let ack = json!({"execution":execution,"eventId":events[0]["eventId"]});
    assert_eq!(operation(&rig, "ack-settlement", &ack).0, 0);
    assert_eq!(operation(&rig, "ack-settlement", &ack).0, 0);
    assert_eq!(rig.json(&["unit", "settlements"]).1, json!([]));
    let (_, observed) = operation(&rig, "observe", &execution_input(&execution));
    assert_eq!(observed["phase"], "not_started");
    assert_eq!(rig.log("herdr.log").matches("agent start ").count(), 1);
    assert_eq!(rig.items(), json!([]));
}

#[test]
fn refusal_without_progress_reports_why_settlement_is_skipped() {
    let (rig, execution, _) = refused_unit("refusal-no-progress");
    let id = execution["requestId"].as_str().unwrap();
    rig.delete_launch_record(id, "progress");
    let before = admission(&rig, &execution);
    let out = rig.run(&["unit", "settlements"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        json!([])
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("host refusal has no launch provenance"),
        "{out:?}"
    );
    assert_eq!(admission(&rig, &execution), before);
}

#[test]
fn refusal_requires_final_consistent_host_provenance() {
    for case in [
        "lost",
        "unattempted",
        "confirmed",
        "terminal",
        "seed",
        "execution",
        "error",
        "host",
        "commit",
        "returned",
    ] {
        let (rig, execution, _) = refused_unit(&format!("refused-invalid-{case}"));
        let id = execution["requestId"].as_str().unwrap();
        let file = id.to_owned();
        let mut progress = rig.launch_progress(&file);
        let mut attempt = admission(&rig, &execution);
        match case {
            "lost" => rig.delete_launch_record(id, "receipt"),
            "unattempted" => progress["attempted"] = json!(false),
            "confirmed" => progress["confirmed"] = json!(true),
            "terminal" => {
                progress["terminal_receipt"] = json!({"ack":acknowledgement(&execution, &commit_input(&execution, 0)),"sessionId":id,"replyEntryId":"reply","text":"contradiction"});
            }
            "seed" => {
                let mut seed = rig.launch_seed(id);
                seed["exported"]["brief"] = json!("changed");
                rig.put_launch_seed(id, &seed);
            }
            "execution" => progress["request"]["unit"]["execution"]["ownerId"] = json!("another"),
            "error" => progress["error"] = json!("transport failed"),
            "host" => attempt["host"]["id"] = json!("other-host"),
            "commit" => attempt["unit"]["committed"]["exported"]["brief"] = json!("changed"),
            "returned" => {
                attempt["unit"]["returned"] = json!({"version":1,"eventId":"returned","binding":commit_input(&execution,0)["binding"],"result":{"kind":"returned","evidence":{"execution":execution,"resultId":"reply","summary":"done"}}});
            }
            _ => unreachable!(),
        }
        rig.put_launch_progress(&file, &progress);
        rig.put_admission(id, &attempt);
        let _ = rig.json(&["unit", "settlements"]);
        assert!(
            admission(&rig, &execution)["unit"]["abandoned"].is_null(),
            "{case}"
        );
        assert_eq!(rig.log("herdr.log").matches("agent start ").count(), 1);
    }
}

fn prepare_refusal_workspace(rig: &Rig) {
    let repo = rig.dir.join("home");
    close::git(&repo, &["init", "-q", "-b", "main"]);
    close::git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/repo.git",
        ],
    );
    close::git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    let tree = repo.join(".worktrees/proof");
    rig.put("herdr-worktrees", &json!({"result":{"worktrees":[{"path":repo,"open_workspace_id":"w1","is_linked_worktree":false}]}}));
    rig.put("prepared-workspace.json", &json!({"result":{"workspace":{"workspace_id":"w2"},"root_pane":{"pane_id":"w2:p1","terminal_id":"term_child"},"worktree":{"path":tree}}}));
    let script = fs::read_to_string(rig.dir.join("bin/herdr")).unwrap();
    rig.script("herdr", &script.replace("case \"$*\" in", "case \"$*\" in\n  'worktree open'*) cat \"$RIG/prepared-workspace.json\" ;;").replace("  'agent start'*|", "  'agent start'*) echo '{\"error\":{\"code\":\"invalid_agent_name\",\"message\":\"native refusal\"}}' >&2; exit 1 ;;\n  "));
}

fn refused_prepared_unit(name: &str) -> (Rig, Value, Value) {
    let rig = refusal_rig(name);
    fs::write(rig.dir.join("clock"), rig.origin_ms.to_string()).unwrap();
    // Capture before requests exist; later service lanes must not release this claim.
    rig.config("free_core_fraction_min = 0\nmemory_reserve_bytes = 0\ndisk_free_min_percent = 0\n");
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    assert!(out.status.success(), "{out:?}");
    rig.service();
    prepare_refusal_workspace(&rig);
    let prepare_input =
        json!({"origin":exported(0)["contract"]["ref"],"placement":{"branch":"proof"}});
    let (code, execution) = rig.json(&[
        "unit",
        "prepare",
        "--input",
        &prepare_input.to_string(),
        "--tool-call-id",
        "call-1",
    ]);
    assert_eq!(code, 0, "{execution}");
    let input = commit_input(&execution, 0);
    // Keep recovery lanes stopped until this fixture's explicit settlement call.
    let observer = super::observation::seeded(&rig);
    let (code, error) = operation(&rig, "commit", &input);
    drop(observer);
    assert_eq!(code, 2, "{error}");
    assert!(error.to_string().contains("native refusal"), "{error}");
    assert_eq!(
        rig.preparation_record("state", "claims", "")
            .read()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    (rig, execution, input)
}

#[test]
fn over_budget_prepared_unit_releases_only_its_claim_and_settles_idempotently() {
    for point in [
        "preflight-refusal-persisted",
        "preparation-fenced",
        "preparation-claim-released",
        "refusal-hold-released",
        "refusal-settlement-persisted",
    ] {
        let original = refusal_rig(&format!("budget-{point}"));
        let alias = original.dir.join("long".repeat(60));
        std::os::unix::fs::symlink(&original.dir, &alias).unwrap();
        let rig = Rig {
            dir: alias,
            herdr: None,
            service: std::sync::Mutex::new(None),
            origin_ms: original.origin_ms,
        };
        prepare_refusal_workspace(&rig);
        let prepare_input =
            json!({"origin":exported(0)["contract"]["ref"],"placement":{"branch":"proof"}});
        let (code, execution) = rig.json(&[
            "unit",
            "prepare",
            "--input",
            &prepare_input.to_string(),
            "--tool-call-id",
            "call-1",
        ]);
        assert_eq!(code, 0, "{execution}");
        let input = commit_input(&execution, 0);
        drop(original.service.lock().unwrap().take());
        // Finish startup before commit; its refusal writes no sweep or quota request,
        // so no recovery lane releases the claim before the explicit settlements below.
        let observer = quiet_observer(&rig);
        let mut cmd = rig.cmd(&["unit", "commit", "--input", &input.to_string()]);
        if point == "preflight-refusal-persisted" {
            cmd.env("DOGSLED_TEST_UNIT_CRASH", point);
        }
        let out = cmd.output().unwrap();
        drop(observer);
        assert_eq!(
            out.status.code(),
            Some(if point == "preflight-refusal-persisted" {
                86
            } else {
                2
            }),
            "{point}: {out:?}"
        );
        if point != "preflight-refusal-persisted" {
            assert!(
                String::from_utf8_lossy(&out.stdout).contains("960-byte budget"),
                "{out:?}"
            );
        }
        let id = execution["requestId"].as_str().unwrap();
        let own = rig.preparations()[0].clone();
        let mut other = own.clone();
        other["request_id"] = json!("other-request");
        rig.preparation_record("state", "claims", "")
            .put(&json!([own, other]));
        let progress = rig.launch_progress(id);
        assert_eq!(progress["attempted"], false);
        assert_eq!(progress["preflight_refusal"]["kind"], "line_budget");
        if point == "preflight-refusal-persisted" {
            let mut corrupt = progress.clone();
            corrupt["attempted"] = json!(true);
            rig.put_launch_progress(id, &corrupt);
            let before = rig.preparations();
            let out = rig.run(&["unit", "settlements"]);
            assert!(out.status.success(), "{out:?}");
            assert_eq!(
                serde_json::from_slice::<Value>(&out.stdout).unwrap(),
                json!([])
            );
            assert!(
                String::from_utf8_lossy(&out.stderr)
                    .contains("inconsistent preflight refusal provenance"),
                "{out:?}"
            );
            assert_eq!(rig.preparations(), before);
            rig.put_launch_progress(id, &progress);
        }
        let mut cmd = rig.cmd(&["unit", "settlements"]);
        if point != "preflight-refusal-persisted" {
            cmd.env("DOGSLED_TEST_UNIT_CRASH", point);
            let out = cmd.output().unwrap();
            assert_eq!(out.status.code(), Some(86), "{point}: {out:?}");
        }
        let (code, events) = rig.json(&["unit", "settlements"]);
        assert_eq!(code, 0, "{point}: {events}");
        assert_eq!(events.as_array().unwrap().len(), 1, "{point}: {events}");
        assert_eq!(events[0]["result"]["kind"], "not_started");
        assert_eq!(rig.preparations(), json!([other]));
        assert_eq!(rig.json(&["unit", "settlements"]), (0, events));
        assert_eq!(rig.preparations(), json!([other]));
        assert!(!rig.log("herdr.log").contains("agent start "));
        assert_eq!(
            rig.preparation_record("state", "disposition", id).read()["progress"],
            "released"
        );
    }
}

#[test]
fn refusal_release_and_settlement_recover_after_each_durable_boundary() {
    for point in [
        "preparation-fenced",
        "preparation-claim-released",
        "refusal-hold-released",
        "refusal-settlement-persisted",
    ] {
        let (rig, execution, _) = refused_prepared_unit(point);
        let id = execution["requestId"].as_str().unwrap();
        let own = rig.preparations()[0].clone();
        let mut other = own.clone();
        other["request_id"] = json!("later-request");
        rig.preparation_record("state", "claims", "")
            .put(&json!([own, other]));
        let result = rig
            .cmd(&["unit", "settlements"])
            .env("DOGSLED_TEST_UNIT_CRASH", point)
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(86),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        if point == "preparation-fenced" {
            assert_eq!(rig.preparations(), json!([own, other]));
        } else {
            assert_eq!(rig.preparations(), json!([other]));
        }
        let (code, events) = rig.json(&["unit", "settlements"]);
        assert_eq!(code, 0, "{events}");
        assert_eq!(events.as_array().unwrap().len(), 1);
        assert_eq!(events[0]["result"]["kind"], "not_started");
        let disposition = rig.preparation_record("state", "disposition", id).read();
        assert_eq!(disposition["request"]["binding"]["request_id"], id);
        assert_eq!(disposition["progress"], "released");
        assert_eq!(rig.preparations(), json!([other]));
        assert_eq!(rig.log("herdr.log").matches("agent start ").count(), 1);
    }
}

#[test]
fn refusal_release_recovers_each_boundary_through_symlinked_home() {
    for point in [
        "preparation-fenced",
        "preparation-claim-released",
        "refusal-hold-released",
        "refusal-settlement-persisted",
    ] {
        let original = refusal_rig(&format!("refused-alias-{point}"));
        // Model /var -> /private/var as well as the separate HOME alias.
        let root = original.dir.join("r");
        std::os::unix::fs::symlink(&original.dir, &root).unwrap();
        let rig = Rig {
            dir: root,
            herdr: None,
            service: std::sync::Mutex::new(None),
            origin_ms: original.origin_ms,
        };
        let repo = rig.dir.join("home");
        let actual = rig.dir.join("actual-home");
        fs::rename(&repo, &actual).unwrap();
        std::os::unix::fs::symlink(&actual, &repo).unwrap();
        close::git(&repo, &["init", "-q", "-b", "main"]);
        close::git(
            &repo,
            &[
                "remote",
                "add",
                "origin",
                "https://example.invalid/repo.git",
            ],
        );
        close::git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
        let tree = repo.join(".worktrees/proof");
        rig.put("herdr-worktrees", &json!({"result":{"worktrees":[{"path":repo,"open_workspace_id":"w1","is_linked_worktree":false}]}}));
        rig.put("prepared-workspace.json", &json!({"result":{"workspace":{"workspace_id":"w2"},"root_pane":{"pane_id":"w2:p1","terminal_id":"term_child"},"worktree":{"path":tree}}}));
        let script = fs::read_to_string(rig.dir.join("bin/herdr")).unwrap();
        rig.script("herdr", &script.replace("case \"$*\" in", "case \"$*\" in\n  'worktree open'*) cat \"$RIG/prepared-workspace.json\" ;;").replace("  'agent start'*|", "  'agent start'*) echo '{\"error\":{\"code\":\"invalid_agent_name\",\"message\":\"native refusal\"}}' >&2; exit 1 ;;\n  "));
        let prepare_input =
            json!({"origin":exported(0)["contract"]["ref"],"placement":{"branch":"proof"}});
        let (code, execution) = rig.json(&[
            "unit",
            "prepare",
            "--input",
            &prepare_input.to_string(),
            "--tool-call-id",
            "call-1",
        ]);
        assert_eq!(code, 0, "{execution}");
        let observer = super::observation::seeded(&rig);
        let (code, error) = operation(&rig, "commit", &commit_input(&execution, 0));
        drop(observer);
        assert_eq!(code, 2, "{error}");
        assert!(
            error.to_string().contains("native refusal"),
            "{point}: {error}; typed: {}",
            rig.log("typed.log")
        );
        let id = execution["requestId"].as_str().unwrap();
        let claims = rig.preparations();
        assert_eq!(claims.as_array().unwrap().len(), 1);
        let result = rig
            .cmd(&["unit", "settlements"])
            .env("DOGSLED_TEST_UNIT_CRASH", point)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(86), "{point}: {result:?}");
        let (code, events) = rig.json(&["unit", "settlements"]);
        assert_eq!(code, 0, "{point}: {events}");
        assert_eq!(events.as_array().unwrap().len(), 1, "{point}: {events}");
        assert_eq!(events[0]["result"]["kind"], "not_started");
        let disposition = rig.preparation_record("state", "disposition", id).read();
        assert_eq!(disposition["progress"], "released");
        assert_eq!(rig.preparations(), json!([]));
        assert_eq!(rig.log("herdr.log").matches("agent start ").count(), 1);
    }
}

#[test]
fn remote_refusal_correlates_full_launch_and_rejects_contradictions() {
    let (rig, execution, input) = refused_unit("refused-remote-correlation");
    let id = execution["requestId"].as_str().unwrap();
    let mut attempt = admission(&rig, &execution);
    attempt["host"] = json!({"id":"8103","label":"remote","target":"remote-host"});
    attempt["launch"]["host"] = json!("8103");
    rig.put_admission(id, &attempt);
    let receipt = json!({"kind":"refused","launch":attempt["launch"],"failed":"native refusal"});
    rig.script(
        "ssh",
        &fs::read_to_string(rig.dir.join("bin/ssh"))
            .unwrap()
            .replace(
                "case \"$*\" in",
                "case \"$*\" in\n  *'host unit-receipts'*) cat \"$RIG/remote-receipt.json\" ;;",
            ),
    );
    for changed in ["host", "seed", "execution"] {
        let mut wrong = receipt.clone();
        match changed {
            "host" => wrong["launch"]["host"] = json!("other"),
            "seed" => wrong["launch"]["unit"]["exported"]["brief"] = json!("different"),
            _ => wrong["launch"]["unit"]["execution"]["requestId"] = json!("different"),
        }
        remote_reply(&rig, id, &wrong);
        let before = admission(&rig, &execution);
        let events = rejected_refresh(
            &rig,
            &["unit", "settlements"],
            id,
            "host refusal does not match selected launch",
        );
        assert_eq!(events, json!([]), "{changed}");
        assert_eq!(admission(&rig, &execution), before);
    }
    remote_reply(&rig, id, &receipt);
    let (code, events) = rig.json(&["unit", "settlements"]);
    assert_eq!(code, 0, "{events}");
    assert_eq!(events[0]["result"]["kind"], "not_started");
    let mut changed = receipt;
    changed["failed"] = json!("contradictory refusal");
    remote_reply(&rig, id, &changed);
    let saved = admission(&rig, &execution);
    assert_eq!(
        rejected_refresh(
            &rig,
            &["unit", "settlements"],
            id,
            "contradictory refusal evidence"
        ),
        events
    );
    assert_eq!(admission(&rig, &execution), saved);
    remote_reply(
        &rig,
        id,
        &json!({"ack":acknowledgement(&execution,&input),"sessionId":id,"replyEntryId":"reply","text":"impossible return"}),
    );
    assert_eq!(
        rejected_refresh(
            &rig,
            &["unit", "settlements"],
            id,
            "host terminal evidence does not match commitment"
        ),
        events
    );
    assert_eq!(admission(&rig, &execution), saved);
}

/// The ssh stub's `host unit-receipts` reply: one entry carrying `evidence`.
fn remote_reply(rig: &Rig, id: &str, evidence: &Value) {
    rig.put(
        "remote-receipt.json",
        &json!([{"requestId":id,"evidence":evidence,"invalid":null,"failed":null}]),
    );
}

fn rejected_refresh(rig: &Rig, args: &[&str], id: &str, reason: &str) -> Value {
    let out = rig.run(args);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "{} {stderr}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        stderr.contains(&format!("dogsled unit evidence {id}:")) && stderr.contains(reason),
        "{stderr}"
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn merge_admissions(target: &Rig, source: &Rig) {
    for id in source.admission_ids() {
        target.put_admission(&id, &source.admission(&id));
    }
}

fn merge_launches(target: &Rig, source: &Rig) {
    for id in source.launch_ids() {
        for record in ["receipt", "progress", "seed"] {
            let value = source.launch_record(&id, record);
            if !value.is_null() {
                target.put_launch_record(&id, record, &value);
            }
        }
    }
}

#[test]
fn invalid_evidence_is_request_scoped_and_other_owners_can_receive_and_ack() {
    let (rig, local, _) = refused_unit("isolation-local");
    let (remote_rig, remote, _) = refused_unit("isolation-remote");
    let (healthy_rig, healthy, _) = refused_unit("isolation-healthy");
    let local_id = local["requestId"].as_str().unwrap();
    let remote_id = remote["requestId"].as_str().unwrap();
    let healthy_id = healthy["requestId"].as_str().unwrap();
    assert!(local_id < healthy_id && remote_id < healthy_id);
    merge_admissions(&rig, &remote_rig);
    merge_admissions(&rig, &healthy_rig);
    merge_launches(&rig, &healthy_rig);
    let progress_file = local_id.to_owned();
    let mut progress = rig.launch_progress(&progress_file);
    progress["confirmed"] = json!(true);
    rig.put_launch_progress(&progress_file, &progress);
    let mut attempt = admission(&rig, &remote);
    attempt["host"] = json!({"id":"8103","label":"remote","target":"remote-host"});
    attempt["launch"]["host"] = json!("8103");
    rig.put_admission(remote_id, &attempt);
    let mut wrong = json!({"kind":"refused","launch":attempt["launch"],"failed":"native refusal"});
    wrong["launch"]["host"] = json!("wrong-host");
    remote_reply(&rig, remote_id, &wrong);
    rig.script("ssh", "#!/bin/sh\ncat \"$RIG/remote-receipt.json\"\n");
    let prepared = rig
        .cmd(&[
            "unit",
            "prepare",
            "--input",
            &json!({"origin":exported(0)["contract"]["ref"],"placement":{}}).to_string(),
            "--tool-call-id",
            "other-call",
        ])
        .env("HERDR_PANE_ID", "other-owner")
        .output()
        .unwrap();
    assert!(prepared.status.success());
    let other: Value = serde_json::from_slice(&prepared.stdout).unwrap();
    let abandoned = rig
        .cmd(&[
            "unit",
            "abandon-prepared",
            "--input",
            &execution_input(&other).to_string(),
        ])
        .env("HERDR_PANE_ID", "other-owner")
        .output()
        .unwrap();
    assert!(abandoned.status.success());
    let other_event: Value = serde_json::from_slice(&abandoned.stdout).unwrap();
    let before_local = admission(&rig, &local);
    let before_remote = admission(&rig, &remote);
    for (owner, expected) in [("w1:p1", healthy.clone()), ("other-owner", other.clone())] {
        let run = |args: &[&str]| rig.cmd(args).env("HERDR_PANE_ID", owner).output().unwrap();
        let out = run(&["unit", "settlements"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        if owner == "w1:p1" {
            assert!(
                stderr.contains(local_id)
                    && stderr.contains("host refusal lacks consistent launch provenance"),
                "{stderr}"
            );
            assert!(
                stderr.contains(remote_id)
                    && stderr.contains("host refusal does not match selected launch"),
                "{stderr}"
            );
        } else {
            // Another owner's units are outside this owner's refresh scope.
            assert!(!stderr.contains(local_id), "{stderr}");
            assert!(!stderr.contains(remote_id), "{stderr}");
        }
        let events: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(events.as_array().unwrap().len(), 1, "{events}");
        assert_eq!(events[0]["execution"], expected);
        assert_eq!(events[0]["result"]["kind"], "not_started");
        if owner == "other-owner" {
            assert_eq!(events[0], other_event);
        }
        let ack = json!({"execution":expected,"eventId":events[0]["eventId"]});
        let out = run(&["unit", "ack-settlement", "--input", &ack.to_string()]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = run(&["unit", "settlements"]);
        assert!(out.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
            json!([])
        );
    }
    assert_eq!(admission(&rig, &local), before_local);
    assert_eq!(admission(&rig, &remote), before_remote);
    for execution in [&local, &remote] {
        let (code, observed) = operation(&rig, "observe", &execution_input(execution));
        assert_eq!(code, 0, "{observed}");
        assert_eq!(observed["phase"], "unresolved");
        assert!(observed["settlement"].is_null());
    }
}

#[test]
fn invalid_host_evidence_never_falls_back_to_cached_return_projection() {
    let (rig, execution, input) = launched("isolation-no-fallback");
    transcript(&rig, &execution, &entries());
    assert_eq!(ack(&rig, &acknowledgement(&execution, &input)).0, 0);
    assert_eq!(rig.json(&["unit", "settlements"]).0, 0);
    let id = execution["requestId"].as_str().unwrap();
    let saved = admission(&rig, &execution);
    let mut items = rig.items();
    items[0].as_object_mut().unwrap().remove("reply");
    rig.put_items(&items);
    let progress_file = id.to_owned();
    let mut progress = rig.launch_progress(&progress_file);
    progress["request"]["unit"]["execution"]["ownerId"] = json!("wrong-owner");
    rig.put_launch_progress(&progress_file, &progress);
    let events = rejected_refresh(&rig, &["unit", "settlements"], id, "REQUEST_CONFLICT");
    assert_eq!(events, json!([saved["unit"]["returned"]]));
    assert_eq!(rig.items(), items);
    assert_eq!(admission(&rig, &execution), saved);
    let mut remote = saved;
    remote["host"] = json!({"id":"8103","label":"remote","target":"remote-host"});
    rig.put_admission(id, &remote);
    rig.script("ssh", "#!/bin/sh\nprintf 'malformed evidence'\n");
    rejected_refresh(&rig, &["unit", "settlements"], id, "unexpected output");
    assert_eq!(rig.items(), items);
    assert_eq!(admission(&rig, &execution), remote);
}

#[test]
fn refresh_storage_read_and_write_failures_are_not_request_rejections() {
    for failure in ["host-read", "preparation-read", "admission-write"] {
        let (rig, execution, _) = refused_unit(&format!("isolation-storage-{failure}"));
        let id = execution["requestId"].as_str().unwrap();
        let saved = admission(&rig, &execution);
        match failure {
            "host-read" => {
                rig.refuse_launch_record(id, "progress", &json!({}));
                continue;
            }
            "preparation-read" => {
                rig.state(&["fault", "preparations"]);
            }
            "admission-write" => {
                let remote =
                    json!({"kind":"refused","launch":saved["launch"],"failed":"native refusal"});
                let mut attempt = saved.clone();
                attempt["host"]["target"] = json!("remote-host");
                // Host identity stays correlated; the non-local target selects SSH.
                attempt["host"]["id"] = json!("8103");
                attempt["launch"]["host"] = json!("8103");
                let mut remote = remote;
                remote["launch"] = attempt["launch"].clone();
                rig.put_admission(id, &attempt);
                remote_reply(&rig, id, &remote);
                rig.script("ssh", "#!/bin/sh\ncat \"$RIG/remote-receipt.json\"\n");
                rig.refuse_admission_writes();
                fs::write(rig.dir.join("clock"), "1").unwrap();
            }
            _ => unreachable!(),
        }
        let out = rig.run(&["unit", "settlements"]);
        assert!(
            !out.status.success(),
            "{failure}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(!String::from_utf8_lossy(&out.stderr).contains("dogsled unit evidence"));
        if failure == "preparation-read" {
            rig.state(&["fault", "clear-preparations"]);
        }
        assert!(
            admission(&rig, &execution)["unit"]["abandoned"].is_null(),
            "{failure}"
        );
    }
}

#[test]
fn refused_host_cannot_acknowledge_return_and_cleanup_query_never_closes_panes() {
    let (rig, execution, input) = refused_unit("refused-host-ack");
    let before = rig.log("herdr.log").matches("pane close").count();
    let (code, receipt) = rig.json(&[
        "host",
        "unit-receipt",
        "--input",
        &execution_input(&execution).to_string(),
    ]);
    assert_eq!(code, 0, "{receipt}");
    assert_eq!(receipt["kind"], "refused");
    assert_eq!(rig.log("herdr.log").matches("pane close").count(), before);
    assert_eq!(ack(&rig, &acknowledgement(&execution, &input)).0, 2);
}

#[test]
fn preparation_owners_coexist_and_release_only_their_records() {
    let (rig, repo) = place::place_rig("preparation-owners");
    for owner in ["first", "first", "later"] {
        let (code, result) = rig.json(&[
            "host",
            "prepare",
            "--repo",
            repo.to_str().unwrap(),
            "--branch",
            "owned",
            "--request-id",
            owner,
        ]);
        assert_eq!(code, 0, "{result}");
    }
    let path = repo.join(".worktrees/owned");
    let holds = rig.preparations();
    assert_eq!(holds.as_array().unwrap().len(), 2);
    assert_eq!(
        rig.json(&[
            "host",
            "prepared",
            "--input",
            &rig.disposition_request("first")
        ])
        .0,
        0
    );
    let remaining = rig.preparations();
    assert_eq!(remaining.as_array().unwrap().len(), 1);
    assert_eq!(remaining[0]["request_id"], "later");
    assert_eq!(
        rig.run(&["host", "prepared", "--path", path.to_str().unwrap()])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(rig.preparations(), remaining);
    let before = rig.log("herdr.log");
    assert_eq!(
        rig.json(&[
            "host",
            "prepare",
            "--repo",
            repo.to_str().unwrap(),
            "--branch",
            "invalid",
            "--request-id",
            "../escape"
        ])
        .0,
        2
    );
    assert_eq!(rig.log("herdr.log"), before);
    assert_eq!(rig.preparations(), remaining);
}

#[test]
fn successful_agent_place_and_failed_preparation_release_only_owned_preparation() {
    for action in ["agent", "place", "setup-failure", "already-open"] {
        let (rig, repo) = place::place_rig(&format!("preparation-release-{action}"));
        let path = repo.join(".worktrees/owned");
        // Claims at the same path retain their original caller provenance.
        for id in ["stale-request", "other-request"] {
            rig.put_validity(id, &rig.job_validity());
            rig.put_request_owner(id, "w1:p1", "local");
        }
        let stale = json!({"repo":repo,"path":path,"branch":"owned","head":"","request_id":"stale-request"});
        let mut other = stale.clone();
        other["request_id"] = json!("other-request");
        rig.preparation_record("state", "claims", "")
            .put(&json!([stale, other]));
        if action == "setup-failure" {
            fs::write(rig.dir.join("setup-fails"), "").unwrap();
        }
        // Herdr refusing the workspace ends this preparation: no launch can follow it.
        if action == "already-open" {
            fs::write(rig.dir.join("already-open"), "").unwrap();
        }
        let args = if action == "agent" {
            vec![
                "agent",
                "--cwd",
                repo.to_str().unwrap(),
                "--branch",
                "owned",
                "--base",
                "main",
                "--name",
                "worker",
                "--message",
                "go",
            ]
        } else {
            vec![
                "place",
                "--repo",
                repo.to_str().unwrap(),
                "--branch",
                "owned",
                "--base",
                "main",
            ]
        };
        let observer = super::place::placement_observer(&rig);
        let (code, result) = rig.json(&args);
        drop(observer);
        assert_eq!(
            code,
            if matches!(action, "setup-failure" | "already-open") {
                2
            } else {
                0
            },
            "{action}: {result}"
        );
        assert_eq!(rig.preparations(), json!([stale, other]), "{action}");
    }
}

#[test]
fn remote_preparation_and_placement_release_route_the_same_request_id() {
    let rig = rig("remote-preparation-owner", false);
    let repo = rig.dir.join("home/repo");
    repository(&repo);
    rig.peer();
    rig.snapshot("remote.json", now(), 0.0, 8);
    rig.ingest_peers();
    let observer = super::observation::seeded(&rig);
    let (code, result) = rig.json(&[
        "place",
        "--host",
        "netcup",
        "--repo",
        repo.to_str().unwrap(),
        "--branch",
        "owned",
        "--base",
        "main",
    ]);
    drop(observer);
    assert_eq!(code, 0, "{result}");
    let log = rig.log("ssh.log");
    let prepare = log
        .lines()
        .find(|line| line.contains("host prepare "))
        .unwrap();
    let released = log
        .lines()
        .find(|line| line.contains("host prepared "))
        .unwrap();
    let request_arg = prepare
        .split("--request-id")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    assert!(
        released.contains(&format!("\"request_id\":\"{request_arg}\"")),
        "{log}"
    );
}

#[test]
fn seed_artifact_and_fresh_session_flags_are_exact_and_idempotent() {
    let (rig, execution, input) = launched("seed-artifact");
    let id = execution["requestId"].as_str().unwrap();
    let mut seed = input.clone();
    seed["version"] = json!(1);
    let path = format!("state/launches/{id}.unit.json");
    assert_eq!(rig.read(&path), seed);
    assert_eq!(admission(&rig, &execution)["launch"]["unit"], seed);
    let log = rig.log("herdr.log");
    for flag in [
        "--todo-unit-file",
        "--session-dir",
        "--session-id",
        "--model alias/sol --thinking medium",
        "--append-system-prompt",
    ] {
        assert!(log.contains(flag), "{log}");
    }
    let before = fs::read(rig.dir.join(&path)).unwrap();
    assert_eq!(operation(&rig, "commit", &input).0, 0);
    assert_eq!(fs::read(rig.dir.join(path)).unwrap(), before);
    assert_eq!(rig.log("herdr.log").matches("agent start ").count(), 1);
}

#[test]
fn profile_session_flags_are_refused_without_mutation_or_worker_start() {
    for (i, flag) in [
        "--continue",
        "-c",
        "--resume",
        "-r",
        "--session=old",
        "--session-id",
        "--session-dir",
        "--fork",
        "--no-session",
        "--todo-unit-file",
        "--",
    ]
    .iter()
    .enumerate()
    {
        let rig = rig(&format!("seed-profile-{i}"), false);
        let execution = prepare(&rig);
        let file = rig.dir.join("profiles/worker/profile.json");
        let profile = json!({"pi_args":[flag],"model":"alias/sol"}).to_string();
        fs::write(&file, &profile).unwrap();
        let (code, error) = operation(&rig, "commit", &commit_input(&execution, 0));
        assert_eq!(code, 2, "{flag}: {error}");
        assert!(!rig.log("herdr.log").contains("agent start"));
        assert_eq!(fs::read_to_string(file).unwrap(), profile);
        assert!(operation(&rig, "observe", &execution_input(&execution)).1["settlement"].is_null());
    }
}

#[test]
fn terminal_receipt_pairs_seal_and_exact_reply_and_delivery_replays_until_ack() {
    let (rig, execution, input) = launched("seed-terminal");
    transcript(&rig, &execution, &entries());
    let acknowledgement = acknowledgement(&execution, &input);
    assert_eq!(operation(&rig, "terminal-ack", &acknowledgement).0, 2); // owner is not worker
    let (code, receipt) = ack(&rig, &acknowledgement);
    assert_eq!(code, 0, "{receipt}");
    assert_eq!(receipt["text"], "EXACT FINAL");
    assert_eq!(receipt["replyEntryId"], "reply");
    assert_eq!(ack(&rig, &acknowledgement), (code, receipt.clone()));
    // Lost response replay needs no transcript reread once the exact receipt is durable.
    let id = execution["requestId"].as_str().unwrap();
    fs::remove_file(
        rig.dir
            .join(format!("state/launches/{id}.sessions/test_{id}.jsonl")),
    )
    .unwrap();
    assert_eq!(ack(&rig, &acknowledgement), (code, receipt.clone()));
    let mut changed = acknowledgement.clone();
    changed["sessionLeafId"] = json!("other");
    assert_eq!(ack(&rig, &changed).0, 2);
    let (_, observed) = operation(&rig, "observe", &execution_input(&execution));
    assert_eq!(observed["phase"], "returned");
    let event = &observed["settlement"];
    assert_eq!(event["binding"], input["binding"]);
    assert_eq!(event["result"]["evidence"]["summary"], "EXACT FINAL");
    assert_eq!(rig.items()[0]["reply"]["text"], "EXACT FINAL");
    assert_eq!(rig.json(&["unit", "settlements"]).1, json!([event]));
    // Transcript delivery and elapsed time cannot consume task delivery.
    let mut items = rig.items();
    items[0]["reply"]["reported_ms"] = json!(now());
    items[0]["closed_ms"] = json!(now());
    rig.put_items(&items);
    fs::write(rig.dir.join("clock"), (now() + 90 * 86_400_000).to_string()).unwrap();
    rig.put("agents.json", &json!({"result":{"agents":[]}}));
    assert_eq!(rig.json(&["unit", "settlements"]).1, json!([event]));
    let ack_input = json!({"execution":execution,"eventId":event["eventId"]});
    let mut bad = ack_input.clone();
    bad["eventId"] = json!("stale");
    assert_eq!(operation(&rig, "ack-settlement", &bad).0, 2);
    assert_eq!(
        operation(&rig, "ack-settlement", &ack_input).1,
        json!({"applied":true})
    );
    assert_eq!(
        operation(&rig, "ack-settlement", &ack_input).1,
        json!({"applied":false})
    );
    assert_eq!(rig.json(&["unit", "settlements"]).1, json!([]));
    assert_eq!(
        operation(&rig, "observe", &execution_input(&execution)).1["settlement"],
        *event
    );
}

fn tell_once(rig: &Rig) -> Value {
    let mut agents = rig.read("agents.json");
    agents["result"]["agents"].as_array_mut().unwrap().push(json!({
        "pane_id":"w1:p1","terminal_id":"term_owner","agent":"pi","agent_status":"idle","name":"lead"
    }));
    rig.put("agents.json", &agents);
    assert_eq!(rig.json(&["inbox", "claim", "--harness", "pi"]).0, 0);
    rig.config("free_core_fraction_min = 0\nreservation_load = 0\nmemory_reserve_bytes = 0\ndisk_free_min_percent = 0\n");
    let mut items = rig.items();
    items[0]["closed_ms"] = json!(now());
    rig.put_items(&items);
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let records = rig.inbox("term_owner");
    let replies: Vec<_> = records
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["kind"] == "reply")
        .collect();
    assert_eq!(replies.len(), 1, "{records}");
    assert!(replies[0]["text"].as_str().unwrap().contains("EXACT FINAL"));
    let saved = rig.items()[0]["reply"].clone();
    assert!(saved["reported_ms"].is_number());
    saved
}

fn replay_keeps_notification(rig: &Rig, execution: &Value, event: &Value, reply: &Value) {
    for _ in 0..2 {
        let (code, state) = operation(rig, "observe", &execution_input(execution));
        assert_eq!(code, 0, "{state}");
        assert_eq!(state["settlement"], *event);
        let out = rig.run(&["serve", "--once", "--interval", "1"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(rig.items()[0]["reply"], *reply);
        assert_eq!(
            rig.inbox("term_owner")
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["kind"] == "reply")
                .count(),
            1
        );
    }
}

#[test]
fn receipt_before_item_registration_restores_exact_reply_after_finish_replays() {
    let (rig, execution, input) = launched("seed-before-item");
    transcript(&rig, &execution, &entries());
    assert_eq!(ack(&rig, &acknowledgement(&execution, &input)).0, 0);
    let id = execution["requestId"].as_str().unwrap();
    // Reproduce host completion before owner finish() registers its item/result.
    rig.put_items(&json!([]));
    let mut attempt = admission(&rig, &execution);
    attempt["result"] = Value::Null;
    rig.put_admission(id, &attempt);
    let (code, state) = operation(&rig, "observe", &execution_input(&execution));
    assert_eq!(code, 0, "{state}");
    let event = state["settlement"].clone();
    assert_eq!(event["result"]["kind"], "returned");
    assert_eq!(rig.items(), json!([]));
    assert_eq!(operation(&rig, "commit", &input).0, 0);
    // Projection repair must not depend on the host still serving its receipt.
    let path = id.to_owned();
    let mut progress = rig.launch_progress(&path);
    progress["terminal_receipt"] = Value::Null;
    rig.put_launch_progress(&path, &progress);
    assert_eq!(
        operation(&rig, "observe", &execution_input(&execution)).0,
        0
    );
    let reply = rig.items()[0]["reply"].clone();
    assert_eq!(reply["text"], "EXACT FINAL");
    assert_eq!(reply["result_id"], event["result"]["evidence"]["resultId"]);
    let notified = tell_once(&rig);
    replay_keeps_notification(&rig, &execution, &event, &notified);
    assert_eq!(rig.log("herdr.log").matches("agent start ").count(), 1);
}

#[test]
fn terminal_projection_recovers_each_persistence_boundary_and_legacy_write_order() {
    for point in ["settlement-persisted", "reply-persisted"] {
        let (rig, execution, input) = launched(&format!("seed-projection-{point}"));
        transcript(&rig, &execution, &entries());
        assert_eq!(ack(&rig, &acknowledgement(&execution, &input)).0, 0);
        let out = rig
            .cmd(&[
                "unit",
                "observe",
                "--input",
                &execution_input(&execution).to_string(),
            ])
            .env("DOGSLED_TEST_UNIT_CRASH", point)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(86));
        let event = admission(&rig, &execution)["unit"]["returned"].clone();
        let has_reply = !rig.items()[0]["reply"].is_null();
        assert_eq!(has_reply, point == "reply-persisted");
        assert_eq!(
            operation(&rig, "observe", &execution_input(&execution)).0,
            0
        );
        let notified = tell_once(&rig);
        // The prior implementation wrote the item first; replay that interrupted order.
        let mut attempt = admission(&rig, &execution);
        attempt["unit"]["returned"] = Value::Null;
        attempt["unit"]["terminal_receipt"] = Value::Null;
        rig.put_admission(execution["requestId"].as_str().unwrap(), &attempt);
        replay_keeps_notification(&rig, &execution, &event, &notified);
    }
}

#[test]
fn terminal_replay_rejects_changed_full_receipt_and_changed_correlated_item() {
    let (rig, execution, input) = launched("seed-replay-conflict");
    let mut entries = entries();
    entries[2]["message"]["content"][0]["text"] =
        json!(format!("{}original tail", "x".repeat(2048)));
    transcript(&rig, &execution, &entries);
    assert_eq!(ack(&rig, &acknowledgement(&execution, &input)).0, 0);
    assert_eq!(
        operation(&rig, "observe", &execution_input(&execution)).0,
        0
    );
    let saved = admission(&rig, &execution);
    let id = execution["requestId"].as_str().unwrap();
    let path = id.to_owned();
    let original = rig.launch_progress(&path);
    let mut changed = original.clone();
    changed["terminal_receipt"]["text"] = json!(format!("{}changed tail", "x".repeat(2048)));
    rig.put_launch_progress(&path, &changed);
    let args = [
        "unit",
        "observe",
        "--input",
        &execution_input(&execution).to_string(),
    ];
    let observed = rejected_refresh(&rig, &args, id, "contradictory terminal evidence");
    assert_eq!(observed["settlement"], saved["unit"]["returned"]);
    assert_eq!(admission(&rig, &execution), saved);
    rig.put_launch_progress(&path, &original);
    let mut items = rig.items();
    items[0]["reply"]["text"] = json!("contradictory item");
    rig.put_items(&items);
    let observed = rejected_refresh(&rig, &args, id, "REQUEST_CONFLICT");
    assert_eq!(observed["settlement"], saved["unit"]["returned"]);
    assert_eq!(rig.items(), items);
    assert_eq!(admission(&rig, &execution), saved);
}

#[test]
fn old_reply_wrong_branch_malformed_and_partial_transcripts_never_release() {
    let (rig, execution, input) = launched("seed-bad-evidence");
    let acknowledgement = acknowledgement(&execution, &input);
    let base = entries();
    for variant in 0..10 {
        let mut entries = base.clone();
        match variant {
            0 => entries[3]["parentId"] = json!("seal"), // only old prose precedes seal
            1 => entries[2]["parentId"] = json!("old"),  // seal on another branch
            2 => entries[2]["parentId"] = json!("reply"), // cycle
            3 => entries[2]["parentId"] = json!("missing"),
            4 => entries.push(entries[2].clone()),
            5 => entries[2]["message"]["stopReason"] = json!("toolUse"),
            9 => entries[3]["type"] = json!("custom_message"),
            _ => (),
        }
        let path = transcript(&rig, &execution, &entries);
        if variant == 6 {
            fs::write(&path, "{broken}\n").unwrap();
        }
        if variant == 7 {
            let bytes = fs::read(&path).unwrap();
            fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        }
        if variant == 8 {
            let text = fs::read_to_string(&path)
                .unwrap()
                .replace(execution["requestId"].as_str().unwrap(), "other-session");
            fs::write(&path, text).unwrap();
        }
        assert_eq!(ack(&rig, &acknowledgement).0, 2, "variant {variant}");
        assert!(operation(&rig, "observe", &execution_input(&execution)).1["settlement"].is_null());
    }
    transcript(&rig, &execution, &base);
    for field in ["digest", "sealEntryId", "sessionLeafId"] {
        let mut changed = acknowledgement.clone();
        changed[field] = json!("wrong");
        assert_eq!(ack(&rig, &changed).0, 2);
    }
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[{"pane_id":"w2:p1","terminal_id":"replacement"}]}}),
    );
    assert_eq!(ack(&rig, &acknowledgement).0, 2);
}

#[test]
fn transcript_path_and_session_header_cannot_escape_launch_ownership() {
    let (rig, execution, input) = launched("seed-path-ownership");
    let acknowledgement = acknowledgement(&execution, &input);
    let path = transcript(&rig, &execution, &entries());
    let outside = rig.dir.join("outside.jsonl");
    fs::copy(&path, &outside).unwrap();
    let mut agents = rig.read("agents.json");
    agents["result"]["agents"][0]["agent_session"]["value"] = json!(outside);
    rig.put("agents.json", &agents);
    assert_eq!(ack(&rig, &acknowledgement).0, 2);
    transcript(&rig, &execution, &entries());
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&outside, &path).unwrap();
    assert_eq!(ack(&rig, &acknowledgement).0, 2);
    fs::remove_file(&path).unwrap();
    transcript(&rig, &execution, &entries());
    let text = fs::read_to_string(&path).unwrap();
    let mut lines: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    lines[0]["cwd"] = json!("/");
    fs::write(
        &path,
        format!(
            "{}\n",
            lines
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        ),
    )
    .unwrap();
    assert_eq!(ack(&rig, &acknowledgement).0, 2);
    assert!(operation(&rig, "observe", &execution_input(&execution)).1["settlement"].is_null());
}

#[test]
fn selected_remote_host_receives_exact_seed_and_durable_receipt_refresh() {
    let rig = rig("seed-remote", false);
    rig.put(
        "machines.json",
        &json!([{"id":"8103","label":"remote","target":"remote-host","enabled":true}]),
    );
    rig.snapshot("remote.json", now(), 0.0, 2);
    rig.put("reserve.json", &json!({"reserved":true,"headroom":null}));
    rig.ingest_peers();
    let (_, execution) = rig.json(&[
        "unit",
        "prepare",
        "--input",
        &json!({"origin":exported(0)["contract"]["ref"],"placement":{"host":"remote"}}).to_string(),
        "--tool-call-id",
        "remote-call",
    ]);
    assert!(execution["requestId"].is_string(), "{execution}");
    let input = commit_input(&execution, 0);
    let observer = super::observation::seeded(&rig);
    let (code, result) = operation(&rig, "commit", &input);
    drop(observer);
    assert_eq!(code, 0, "{result}");
    assert_eq!(result["disposition"], "launched");
    let mut seed = input.clone();
    seed["version"] = json!(1);
    assert_eq!(admission(&rig, &execution)["launch"]["unit"], seed);
    let log = rig.log("ssh.log");
    assert!(
        log.contains("--request") && log.contains("exportDigest") && log.contains("prerequisites"),
        "{log}"
    );
    // The host endpoint is the production caller: execute the same transported launch on
    // a separate private host fixture, then let owner refresh fetch its immutable receipt.
    let host = super::unit_requests::rig("seed-remote-host", false);
    let mut launch = admission(&rig, &execution)["launch"].clone();
    launch["cwd"] = json!(host.dir.join("home"));
    let (code, response) = host.json(&["host", "launch", "--request", &launch.to_string()]);
    assert_eq!(code, 0, "{response}");
    let id = execution["requestId"].as_str().unwrap();
    assert_eq!(host.launch_seed(id), seed);
    transcript(&host, &execution, &entries());
    assert_eq!(ack(&host, &acknowledgement(&execution, &input)).0, 0);
    let (_, receipt) = host.json(&[
        "host",
        "unit-receipt",
        "--input",
        &execution_input(&execution).to_string(),
    ]);
    remote_reply(&rig, id, &receipt);
    rig.script(
        "ssh",
        &fs::read_to_string(rig.dir.join("bin/ssh"))
            .unwrap()
            .replace(
                "case \"$*\" in",
                "case \"$*\" in\n  *'host unit-receipts'*) cat \"$RIG/remote-receipt.json\" ;;",
            ),
    );
    assert_eq!(
        operation(&rig, "observe", &execution_input(&execution)).1["phase"],
        "returned"
    );
    assert_eq!(rig.items()[0]["reply"]["text"], "EXACT FINAL");
}

#[test]
fn existing_service_refresh_imports_receipt_and_does_not_close_unsealed_unit() {
    let (rig, execution, input) = launched("seed-service");
    rig.config("free_core_fraction_min = 0\nreservation_load = 0\nmemory_reserve_bytes = 0\ndisk_free_min_percent = 0\n");
    transcript(&rig, &execution, &entries());
    let run = || {
        let out = rig.run(&["serve", "--once", "--interval", "1"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run();
    assert!(!rig.log("herdr.log").contains("pane close"));
    assert!(admission(&rig, &execution)["unit"]["returned"].is_null());
    let (code, receipt) = ack(&rig, &acknowledgement(&execution, &input));
    assert_eq!(code, 0, "{receipt}");
    run();
    assert_eq!(
        admission(&rig, &execution)["unit"]["returned"]["result"]["kind"],
        "returned"
    );
}

/// Prepare and commit one unit in `rig` as `owner`; returns the commit exit code and execution.
fn commit_as(rig: &Rig, owner: &str, call: &str) -> (i32, Value) {
    let run = |args: &[&str]| rig.cmd(args).env("HERDR_PANE_ID", owner).output().unwrap();
    let input = json!({"origin":exported(0)["contract"]["ref"],"placement":{}});
    let out = run(&[
        "unit",
        "prepare",
        "--input",
        &input.to_string(),
        "--tool-call-id",
        call,
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let execution: Value = serde_json::from_slice(&out.stdout).unwrap();
    let commit = commit_input(&execution, 0).to_string();
    rig.placement_capacity();
    let observer = super::observation::seeded(rig);
    let out = run(&["unit", "commit", "--input", &commit]);
    drop(observer);
    (out.status.code().unwrap(), execution)
}

/// Point a committed unit's admission at the remote host, as a remote placement records it.
fn place_remote(rig: &Rig, execution: &Value) -> Value {
    let mut attempt = admission(rig, execution);
    attempt["host"] = json!({"id":"8103","label":"remote","target":"remote-host"});
    attempt["launch"]["host"] = json!("8103");
    let id = execution["requestId"].as_str().unwrap();
    rig.put_admission(id, &attempt);
    attempt
}

#[test]
fn settlements_reads_only_the_callers_unacknowledged_remote_units() {
    let (rig, own, _) = refused_unit("scope-own");
    let (other_rig, _, _) = refused_unit("scope-other");
    let (code, other) = commit_as(&other_rig, "other-owner", "other-call");
    assert_eq!(code, 2, "{other}");
    let (acked_rig, acked, _) = refused_unit("scope-acked");
    merge_admissions(&rig, &other_rig);
    merge_admissions(&rig, &acked_rig);
    let own_attempt = place_remote(&rig, &own);
    place_remote(&rig, &other);
    let mut acked_attempt = place_remote(&rig, &acked);
    acked_attempt["unit"]["settlement_ack"] = json!("already-acknowledged");
    let acked_id = acked["requestId"].as_str().unwrap();
    rig.put_admission(acked_id, &acked_attempt);
    remote_reply(
        &rig,
        own["requestId"].as_str().unwrap(),
        &json!({"kind":"refused","launch":own_attempt["launch"],"failed":"native refusal"}),
    );
    batch_ssh(&rig);
    let out = rig
        .cmd(&["unit", "settlements"])
        .env("HERDR_PANE_ID", "w1:p1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let log = rig.log("ssh.log");
    assert!(log.contains(own["requestId"].as_str().unwrap()), "{log}");
    assert!(!log.contains(other["requestId"].as_str().unwrap()), "{log}");
    assert!(!log.contains(acked_id), "{log}");
    let events: Value = serde_json::from_slice(&out.stdout).unwrap();
    let events = events.as_array().unwrap();
    assert!(
        events
            .iter()
            .any(|event| event["execution"] == own && event["result"]["kind"] == "not_started"),
        "{events:?}"
    );
}

#[test]
fn observe_reads_only_its_own_execution() {
    let (rig, first, _) = refused_unit("observe-first");
    let (second_rig, second, _) = refused_unit("observe-second");
    merge_admissions(&rig, &second_rig);
    let attempt = place_remote(&rig, &first);
    place_remote(&rig, &second);
    remote_reply(
        &rig,
        first["requestId"].as_str().unwrap(),
        &json!({"kind":"refused","launch":attempt["launch"],"failed":"native refusal"}),
    );
    batch_ssh(&rig);
    let (code, observed) = operation(&rig, "observe", &execution_input(&first));
    assert_eq!(code, 0, "{observed}");
    let log = rig.log("ssh.log");
    assert!(log.contains(first["requestId"].as_str().unwrap()), "{log}");
    assert!(
        !log.contains(second["requestId"].as_str().unwrap()),
        "{log}"
    );
}

#[test]
fn service_refresh_still_reads_every_owners_units() {
    let rig = rig("scope-service", false);
    rig.config("free_core_fraction_min = 0\nreservation_load = 0\nmemory_reserve_bytes = 0\ndisk_free_min_percent = 0\n");
    let (code, execution) = commit_as(&rig, "other-owner", "other-call");
    assert_eq!(code, 0, "{execution}");
    assert_eq!(execution["ownerId"], "other-owner");
    let input = commit_input(&execution, 0);
    transcript(&rig, &execution, &entries());
    let (code, receipt) = ack(&rig, &acknowledgement(&execution, &input));
    assert_eq!(code, 0, "{receipt}");
    assert!(admission(&rig, &execution)["unit"]["returned"].is_null());
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        admission(&rig, &execution)["unit"]["returned"]["result"]["kind"],
        "returned"
    );
}

#[test]
fn fresh_launch_refuses_existing_session_and_changed_artifact() {
    for changed_artifact in [false, true] {
        let rig = rig(
            if changed_artifact {
                "seed-changed"
            } else {
                "seed-existing"
            },
            false,
        );
        let execution = prepare(&rig);
        let input = commit_input(&execution, 0);
        let id = execution["requestId"].as_str().unwrap();
        if changed_artifact {
            rig.put_launch_seed(id, &json!({"version":2,"execution":execution,"binding":input["binding"],"exported":input["exported"]}));
        } else {
            fs::create_dir_all(rig.dir.join(format!("state/launches/{id}.sessions"))).unwrap();
        }
        assert_eq!(operation(&rig, "commit", &input).0, 2);
        assert!(!rig.log("herdr.log").contains("agent start"));
        assert!(operation(&rig, "observe", &execution_input(&execution)).1["settlement"].is_null());
    }
}

#[test]
fn not_started_settlement_delivery_has_origin_without_digest() {
    let rig = rig("seed-abandon-delivery", true);
    let execution = prepare(&rig);
    let (_, event) = operation(&rig, "abandon-prepared", &execution_input(&execution));
    assert!(event.get("binding").is_none());
    assert!(event.get("digest").is_none());
    assert_eq!(event["execution"], execution);
    assert_eq!(rig.json(&["unit", "settlements"]).1, json!([event]));
    assert_eq!(
        operation(
            &rig,
            "ack-settlement",
            &json!({"execution":execution,"eventId":event["eventId"]})
        )
        .0,
        0
    );
    assert_eq!(rig.json(&["unit", "settlements"]).1, json!([]));
}

/// The seeded worker in `state`, published so `send` can resolve it, with a Pi inbox reader.
pub(super) fn worker_state(rig: &Rig, state: &str) {
    let mut agents = rig.read("agents.json");
    agents["result"]["agents"][0]["agent_status"] = json!(state);
    rig.put("agents.json", &agents);
    let agent = &agents["result"]["agents"][0];
    rig.snapshot("state", now(), 0.0, 2);
    let mut host = rig.host();
    host["probe"]["agent_panes"] = json!([{"pane":"w2:p1","agent":"pi","state":state,"name":agent["name"],"terminal_id":"term_child"}]);
    rig.put_host(&host);
    rig.put_inbox_reader(
        "term_child",
        &json!({"pane":"w2:p1","harness":"pi","registered_ms":1}),
    );
}

/// A seeded worker that called `done` during its turn and then went idle, with no terminal
/// acknowledgement: its unit has not returned.
pub(super) fn done_unreturned(name: &str) -> (Rig, Value, Value) {
    let (rig, execution, input) = launched(name);
    transcript(&rig, &execution, &entries());
    worker_state(&rig, "working");
    let out = rig
        .cmd(&["done"])
        .env("HERDR_PANE_ID", "w2:p1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    worker_state(&rig, "idle");
    (rig, execution, input)
}

pub(super) fn send_from(rig: &Rig, pane: &str, text: &str) -> (i32, Value) {
    let out = rig
        .cmd(&["send", "w2:p1", "--message", text, "--json"])
        .env("HERDR_PANE_ID", pane)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null),
    )
}

pub(super) fn worker_claim(rig: &Rig) -> Output {
    rig.cmd(&["inbox", "claim", "--harness", "pi", "--json"])
        .env("HERDR_PANE_ID", "w2:p1")
        .output()
        .unwrap()
}

pub(super) fn inbox(rig: &Rig) -> Value {
    rig.inbox("term_child")
}

pub(super) fn serve_once(rig: &Rig) {
    rig.config("free_core_fraction_min = 0\nreservation_load = 0\nmemory_reserve_bytes = 0\ndisk_free_min_percent = 0\n");
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

pub(super) fn published_done(rig: &Rig) -> bool {
    rig.host()["probe"]["agent_panes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["pane"] == "w2:p1" && a["done"] == true)
}

pub(super) fn assert_refused(rig: &Rig, pane: &str, expected: &str) {
    let marks = rig.state(&["done"]);
    let messages = inbox(rig);
    let (code, refused) = send_from(rig, pane, "continue");
    assert_eq!(code, 2, "{refused}");
    let error = refused["error"].as_str().unwrap_or_default();
    assert!(error.contains(expected), "{error}");
    assert_eq!(rig.state(&["done"]), marks);
    assert_eq!(inbox(rig), messages);
}

#[test]
fn done_without_terminal_evidence_stays_open_until_its_owner_continues_it() {
    let (rig, _, _) = done_unreturned("seed-continue");
    serve_once(&rig);
    assert!(!rig.log("herdr.log").contains("pane close"));
    assert!(!published_done(&rig));
    let marks = rig.state(&["done"]);
    let mark = marks.as_object().unwrap().values().next().unwrap();
    assert!(mark["sealed"].is_null(), "{mark}");
    worker_state(&rig, "idle");
    // Negative controls: neither another agent nor the worker itself can reopen it.
    assert_refused(&rig, "w3:p1", "only its owner w1:p1 can continue it");
    let before = rig.state(&["done"]);
    assert!(!worker_claim(&rig).status.success());
    assert_eq!(rig.state(&["done"]), before);
    // An owner record that is not stored cannot cancel the mark.
    rig.delete_inbox_reader("term_child");
    assert_ne!(send_from(&rig, "w1:p1", "lost").0, 0);
    assert_eq!(rig.state(&["done"]), before);
    worker_state(&rig, "idle");
    // The owner continues the same execution: the same pane, session, and checkout.
    let (code, sent) = send_from(&rig, "w1:p1", "fix the build configuration");
    assert_eq!(code, 0, "{sent}");
    assert_eq!(rig.state(&["done"]), json!({}));
    let out = worker_claim(&rig);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let claimed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(claimed[0]["text"], "fix the build configuration");
    // Continuation is not a retry: the execution started once and its pane never closed.
    assert_eq!(rig.log("herdr.log").matches("agent start").count(), 1);
    assert!(!rig.log("herdr.log").contains("pane close"));
}

/// A record sent from `pane` on `host`, put through the host command a peer runs over SSH.
fn put_from(rig: &Rig, pane: &str, host: &str, text: &str) -> Output {
    let record = json!({
        "id":"rec-1","terminal":"term_child","pane":"w2:p1",
        "from":{"pane":pane,"host":host},"kind":"message","text":text,
        "created_ms":1,"state":"pending"
    });
    rig.cmd(&["host", "inbox-put", "--record", &record.to_string()])
        .output()
        .unwrap()
}

fn assert_put_refused(rig: &Rig, pane: &str, host: &str) {
    let marks = rig.state(&["done"]);
    let messages = inbox(rig);
    let out = put_from(rig, pane, host, "continue");
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("only its owner"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(rig.state(&["done"]), marks);
    assert_eq!(inbox(rig), messages);
}

pub(super) fn owner_progress(rig: &Rig, execution: &Value) -> (String, Value) {
    let id = execution["requestId"].as_str().unwrap();
    let file = id.to_owned();
    let progress = rig.launch_progress(&file);
    (file, progress)
}

#[test]
fn the_owner_pane_id_on_another_host_cannot_continue_the_worker() {
    let (rig, execution, _) = done_unreturned("seed-foreign-host");
    let (_, progress) = owner_progress(&rig, &execution);
    let host = progress["request"]["owner_host"]
        .as_str()
        .unwrap()
        .to_owned();
    worker_state(&rig, "idle");
    // Same pane ID as the owner, but another machine: a different agent.
    assert_put_refused(&rig, "w1:p1", "another-machine");
    // The real owner, on the recorded host, still continues it.
    let out = put_from(&rig, "w1:p1", &host, "continue");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(rig.state(&["done"]), json!({}));
}

#[test]
fn a_launch_record_without_an_owner_host_refuses_every_sender() {
    let (rig, execution, _) = done_unreturned("seed-legacy-owner");
    let (file, mut progress) = owner_progress(&rig, &execution);
    let host = progress["request"]["owner_host"]
        .as_str()
        .unwrap()
        .to_owned();
    progress["request"]
        .as_object_mut()
        .unwrap()
        .remove("owner_host");
    rig.put_launch_progress(&file, &progress);
    worker_state(&rig, "idle");
    assert_put_refused(&rig, "w1:p1", &host);
    assert_refused(&rig, "w1:p1", "only its owner w1:p1 can continue it");
}

#[test]
fn an_owner_on_a_remote_host_continues_the_worker_and_a_local_namesake_cannot() {
    let (rig, execution, _) = done_unreturned("seed-remote-owner");
    let (file, mut progress) = owner_progress(&rig, &execution);
    progress["request"]["owner_host"] = json!("owner-machine");
    rig.put_launch_progress(&file, &progress);
    worker_state(&rig, "idle");
    // A local sender with the owner's pane ID is not the owner.
    assert_refused(&rig, "w1:p1", "only its owner w1:p1 can continue it");
    let out = put_from(&rig, "w1:p1", "owner-machine", "remote continue");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(rig.state(&["done"]), json!({}));
    let claimed: Value = serde_json::from_slice(&worker_claim(&rig).stdout).unwrap();
    assert_eq!(claimed[0]["text"], "remote continue");
}

#[test]
fn legacy_sealed_done_without_terminal_evidence_is_continued_only_by_its_owner() {
    let (rig, execution, _) = launched("seed-legacy");
    transcript(&rig, &execution, &entries());
    // The shape an earlier release wrote: sealed at the first idle, with no receipt.
    rig.done("term_child", "w2:p1", 7);
    worker_state(&rig, "idle");
    serve_once(&rig);
    assert!(!rig.log("herdr.log").contains("pane close"));
    assert!(!published_done(&rig));
    let marks = rig.state(&["done"]);
    assert_eq!(
        marks.as_object().unwrap().values().next().unwrap()["sealed"],
        7
    );
    worker_state(&rig, "idle");
    assert_refused(&rig, "w3:p1", "only its owner w1:p1 can continue it");
    let (code, sent) = send_from(&rig, "w1:p1", "continue");
    assert_eq!(code, 0, "{sent}");
    assert_eq!(rig.state(&["done"]), json!({}));
    assert!(worker_claim(&rig).status.success());
}

#[test]
fn returned_unit_refuses_its_owner_and_closes_with_the_exact_reply() {
    let (rig, execution, input) = done_unreturned("seed-returned");
    worker_state(&rig, "working");
    assert_eq!(ack(&rig, &acknowledgement(&execution, &input)).0, 0);
    assert_refused(&rig, "w1:p1", "returned its unit");
    worker_state(&rig, "idle");
    // The first idle input observation seals a returned unit; the message is still refused.
    let messages = inbox(&rig);
    let (code, refused) = send_from(&rig, "w1:p1", "continue");
    assert_eq!(code, 2, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("finished; start a new child")
    );
    assert_eq!(inbox(&rig), messages);
    let marks = rig.state(&["done"]);
    assert_eq!(
        marks.as_object().unwrap().values().next().unwrap()["sealed"],
        7
    );
    assert_refused(&rig, "w1:p1", "finished; start a new child for more work");
    serve_once(&rig);
    assert!(rig.log("herdr.log").contains("pane close w2:p1"));
    let marks = rig.state(&["done"]);
    assert_eq!(
        marks.as_object().unwrap().values().next().unwrap()["reply"]["text"],
        "EXACT FINAL"
    );
}

#[test]
fn unavailable_or_mismatched_unit_evidence_refuses_continuation_and_close() {
    for case in ["progress", "seed", "terminal", "malformed"] {
        let (rig, execution, _) = done_unreturned(&format!("seed-evidence-{case}"));
        let id = execution["requestId"].as_str().unwrap();
        match case {
            "progress" => rig.delete_launch_record(id, "progress"),
            "seed" => rig.delete_launch_record(id, "seed"),
            "malformed" => {
                rig.refuse_launch_record(id, "progress", &json!({}));
                continue;
            }
            _ => {
                let mut agents = rig.read("agents.json");
                agents["result"]["agents"][0]["terminal_id"] = json!("term_other");
                rig.put("agents.json", &agents);
            }
        }
        assert_refused(&rig, "w1:p1", "unit evidence");
        assert!(!worker_claim(&rig).status.success(), "{case}");
        // The service may report the bad evidence; it must never close the worker.
        rig.run(&["serve", "--once", "--interval", "1"]);
        assert!(!rig.log("herdr.log").contains("pane close"), "{case}");
    }
}

/// Point a refused unit's admission at a remote host; return the refusal that host holds.
fn remote_refused(rig: &Rig, execution: &Value, id: &str, target: &str) -> Value {
    let mut attempt = admission(rig, execution);
    attempt["host"] = json!({"id":id,"label":target,"target":target});
    attempt["launch"]["host"] = json!(id);
    rig.put_admission(execution["requestId"].as_str().unwrap(), &attempt);
    json!({"kind":"refused","launch":attempt["launch"],"failed":"native refusal"})
}

fn entry(execution: &Value, evidence: &Value) -> Value {
    json!({"requestId":execution["requestId"],"evidence":evidence,"invalid":null,"failed":null})
}

/// The ssh stub logs each call. Host `host-a` resets the connection; others answer
/// `host unit-receipts` from `remote-receipt.json`.
fn batch_ssh(rig: &Rig) {
    rig.script(
        "ssh",
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$RIG/ssh.log"
case "$*" in
  *'-- host-a '*) echo 'kex_exchange_identification: Connection reset by peer' >&2; exit 255 ;;
  *'host unit-receipts'*) cat "$RIG/remote-receipt.json" ;;
  *) echo unexpected >&2; exit 2 ;;
esac
"#,
    );
}

fn receipt_calls(rig: &Rig) -> usize {
    let log = rig.log("ssh.log");
    assert!(!log.contains("unit-receipt --input"), "{log}");
    log.matches("host unit-receipts --input").count()
}

#[test]
fn refresh_reads_every_unit_on_one_remote_host_with_one_ssh() {
    let (rig, first, _) = refused_unit("batch-one-host");
    let (other, second, _) = refused_unit("batch-one-host-second");
    merge_admissions(&rig, &other);
    let receipts: Vec<_> = [&first, &second]
        .into_iter()
        .map(|execution| {
            entry(
                execution,
                &remote_refused(&rig, execution, "8103", "host-b"),
            )
        })
        .collect();
    rig.put("remote-receipt.json", &json!(receipts));
    batch_ssh(&rig);
    let before = [admission(&rig, &first), admission(&rig, &second)];
    let out = rig.run(&["unit", "settlements"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(receipt_calls(&rig), 1);
    assert_ne!(admission(&rig, &first), before[0]);
    assert_ne!(admission(&rig, &second), before[1]);
    assert_eq!(rig.json(&["unit", "settlements"]).0, 0);
    assert_eq!(receipt_calls(&rig), 2);
}

#[test]
fn refresh_makes_one_ssh_per_host_and_a_failed_host_skips_only_its_units() {
    let (rig, failing, _) = refused_unit("batch-two-hosts");
    let (other, healthy, _) = refused_unit("batch-two-hosts-healthy");
    merge_admissions(&rig, &other);
    remote_refused(&rig, &failing, "8103", "host-a");
    let refusal = remote_refused(&rig, &healthy, "8104", "host-b");
    rig.put("remote-receipt.json", &json!([entry(&healthy, &refusal)]));
    batch_ssh(&rig);
    let skipped = admission(&rig, &failing);
    let imported = admission(&rig, &healthy);
    let out = rig.run(&["unit", "settlements"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(receipt_calls(&rig), 2);
    let log = rig.log("ssh.log");
    assert_eq!(log.matches("-- host-a ").count(), 1, "{log}");
    assert_eq!(log.matches("-- host-b ").count(), 1, "{log}");
    let failing_id = failing["requestId"].as_str().unwrap();
    assert!(
        stderr.contains(&format!("dogsled unit evidence {failing_id}: ssh host-a")),
        "{stderr}"
    );
    assert_eq!(
        stderr.matches("dogsled unit evidence").count(),
        1,
        "{stderr}"
    );
    assert_eq!(admission(&rig, &failing), skipped);
    assert_ne!(admission(&rig, &healthy), imported);
}

#[test]
fn host_unit_receipts_answers_each_execution_and_isolates_invalid_ones() {
    let (rig, execution, _) = refused_unit("batch-host-receipts");
    let mut wrong_owner = execution.clone();
    wrong_owner["ownerId"] = json!("wrong-owner");
    let mut bad_id = execution.clone();
    bad_id["requestId"] = json!("../escape");
    let (code, entries) = rig.json(&[
        "host",
        "unit-receipts",
        "--input",
        &json!({"executions":[wrong_owner, execution, bad_id]}).to_string(),
    ]);
    assert_eq!(code, 0, "{entries}");
    let entries = entries.as_array().unwrap();
    assert_eq!(entries.len(), 3, "{entries:?}");
    assert_eq!(entries[0]["requestId"], execution["requestId"]);
    assert!(
        entries[0]["invalid"]
            .as_str()
            .unwrap()
            .contains("REQUEST_CONFLICT"),
        "{entries:?}"
    );
    assert!(entries[0]["evidence"].is_null());
    assert_eq!(entries[1]["requestId"], execution["requestId"]);
    assert_eq!(entries[1]["evidence"]["kind"], "refused");
    assert!(entries[1]["invalid"].is_null() && entries[1]["failed"].is_null());
    assert_eq!(entries[2]["requestId"], "../escape");
    assert_eq!(entries[2]["invalid"], "invalid job id");
}

#[test]
fn old_peer_without_unit_receipts_is_logged_and_leaves_the_ledger_unchanged() {
    let (rig, execution, _) = refused_unit("batch-old-peer");
    remote_refused(&rig, &execution, "8103", "host-b");
    rig.script(
        "ssh",
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$RIG/ssh.log"
echo "error: unrecognized subcommand 'unit-receipts'" >&2
exit 2
"#,
    );
    let before = admission(&rig, &execution);
    let id = execution["requestId"].as_str().unwrap();
    let events = rejected_refresh(&rig, &["unit", "settlements"], id, "ssh host-b");
    assert_eq!(events, json!([]));
    assert_eq!(receipt_calls(&rig), 1);
    assert_eq!(admission(&rig, &execution), before);
}

/// Herdr's pane list without the worker pane `w2:p1`, or with `terminal` in it.
fn worker_pane(rig: &Rig, terminal: Option<&str>) {
    let mut panes = vec![json!({"pane_id":"w1:p1","terminal_id":"term_owner"})];
    if let Some(terminal) = terminal {
        panes.push(json!({"pane_id":"w2:p1","terminal_id":terminal}));
    }
    rig.put("panes.json", &json!({"result":{"panes":panes}}));
}

fn host_progress(rig: &Rig, execution: &Value) -> Value {
    rig.launch_progress(execution["requestId"].as_str().unwrap())
}

fn assert_stopped(events: &Value, execution: &Value, input: &Value) {
    let id = execution["requestId"].as_str().unwrap();
    assert_eq!(
        events,
        &json!([{
            "version":1,
            "eventId":format!("{id}-stopped"),
            "binding":input["binding"],
            "result":{"kind":"stopped","reason":"worker pane closed without a final reply"}
        }])
    );
}

#[test]
fn committed_unit_whose_pane_is_gone_settles_stopped_once() {
    let (rig, execution, input) = launched("stopped-pane-gone");
    worker_pane(&rig, None);
    let (code, events) = rig.json(&["unit", "settlements"]);
    assert_eq!(code, 0, "{events}");
    assert_stopped(&events, &execution, &input);
    let saved = host_progress(&rig, &execution);
    assert_eq!(saved["stopped"]["kind"], "stopped");
    let lists = rig.log("herdr.log").matches("pane list").count();
    // A saved stop is final: no second host read, and the same single event.
    assert_eq!(rig.json(&["unit", "settlements"]).1, events);
    assert_eq!(rig.log("herdr.log").matches("pane list").count(), lists);
    let (_, observed) = operation(&rig, "observe", &execution_input(&execution));
    assert_eq!(observed["phase"], "stopped");
    assert_eq!(observed["settlement"], events[0]);
    let ack = json!({"execution":execution,"eventId":events[0]["eventId"]});
    assert_eq!(
        operation(&rig, "ack-settlement", &ack).1,
        json!({"applied":true})
    );
    assert_eq!(rig.json(&["unit", "settlements"]).1, json!([]));
    assert_eq!(host_progress(&rig, &execution), saved);
}

#[test]
fn host_receipt_returns_a_saved_stop_without_another_probe() {
    let (rig, execution, _) = launched("stopped-host-idempotent");
    worker_pane(&rig, None);
    let read = || {
        rig.json(&[
            "host",
            "unit-receipt",
            "--input",
            &execution_input(&execution).to_string(),
        ])
    };
    let (code, first) = read();
    assert_eq!(code, 0, "{first}");
    assert_eq!(first["kind"], "stopped");
    // Even a pane that came back cannot undo the saved proof, and is not read again.
    worker_pane(&rig, Some("term_child"));
    let lists = rig.log("herdr.log").matches("pane list").count();
    assert_eq!(read().1, first);
    assert_eq!(rig.log("herdr.log").matches("pane list").count(), lists);
}

#[test]
fn pane_replaced_by_another_terminal_settles_stopped() {
    let (rig, execution, input) = launched("stopped-pane-replaced");
    worker_pane(&rig, Some("term_other"));
    let (code, events) = rig.json(&["unit", "settlements"]);
    assert_eq!(code, 0, "{events}");
    assert_stopped(&events, &execution, &input);
}

#[test]
fn live_pane_or_failed_pane_list_settles_nothing() {
    for case in ["live", "failed", "unparsable"] {
        let (rig, execution, _) = launched(&format!("stopped-none-{case}"));
        match case {
            "live" => worker_pane(&rig, Some("term_child")),
            "failed" => rig.script(
                "herdr",
                &fs::read_to_string(rig.dir.join("bin/herdr"))
                    .unwrap()
                    .replace(
                        "'pane list') cat \"$RIG/panes.json\" ;;",
                        "'pane list') echo herdr-down >&2; exit 1 ;;",
                    ),
            ),
            _ => fs::write(rig.dir.join("panes.json"), "not json").unwrap(),
        }
        let before = admission(&rig, &execution);
        let out = rig.run(&["unit", "settlements"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{case}: {stderr}");
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
            json!([]),
            "{case}"
        );
        let id = execution["requestId"].as_str().unwrap();
        assert_eq!(
            stderr.contains(&format!(
                "dogsled unit evidence {id}: host could not read evidence"
            )),
            case != "live",
            "{case}: {stderr}"
        );
        assert_eq!(admission(&rig, &execution), before, "{case}");
        assert!(host_progress(&rig, &execution).get("stopped").is_none());
        let (_, observed) = operation(&rig, "observe", &execution_input(&execution));
        assert_ne!(observed["phase"], "stopped", "{case}");
        assert!(observed["settlement"].is_null(), "{case}");
    }
}

#[test]
fn sealed_reply_then_closed_pane_settles_returned_not_stopped() {
    let (rig, execution, input) = launched("stopped-after-receipt");
    transcript(&rig, &execution, &entries());
    assert_eq!(ack(&rig, &acknowledgement(&execution, &input)).0, 0);
    worker_pane(&rig, None);
    let (code, events) = rig.json(&["unit", "settlements"]);
    assert_eq!(code, 0, "{events}");
    assert_eq!(events.as_array().unwrap().len(), 1, "{events}");
    assert_eq!(events[0]["result"]["kind"], "returned");
    assert!(host_progress(&rig, &execution).get("stopped").is_none());
}

#[test]
fn unconfirmed_or_unidentified_launch_never_settles_stopped() {
    for case in ["unconfirmed", "no-terminal"] {
        let (rig, execution, _) = launched(&format!("stopped-unproven-{case}"));
        let id = execution["requestId"].as_str().unwrap();
        let path = id.to_owned();
        let mut progress = rig.launch_progress(&path);
        match case {
            "unconfirmed" => progress["confirmed"] = json!(false),
            _ => progress["terminal"] = Value::Null,
        }
        rig.put_launch_progress(&path, &progress);
        worker_pane(&rig, None);
        let (code, events) = rig.json(&["unit", "settlements"]);
        assert_eq!(code, 0, "{case}: {events}");
        assert_eq!(events, json!([]), "{case}");
        assert!(host_progress(&rig, &execution).get("stopped").is_none());
    }
}

#[test]
fn terminal_ack_after_stop_is_refused() {
    let (rig, execution, input) = launched("stopped-then-ack");
    transcript(&rig, &execution, &entries());
    worker_pane(&rig, None);
    let (_, events) = rig.json(&["unit", "settlements"]);
    assert_eq!(events[0]["result"]["kind"], "stopped", "{events}");
    let saved = host_progress(&rig, &execution);
    let (code, refused) = ack(&rig, &acknowledgement(&execution, &input));
    assert_ne!(code, 0, "{refused}");
    assert_eq!(refused["error"]["code"], "REQUEST_CONFLICT", "{refused}");
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("stopped launch"),
        "{refused}"
    );
    assert_eq!(host_progress(&rig, &execution), saved);
}

#[test]
fn returned_evidence_after_stop_leaves_the_record_unchanged() {
    let (rig, execution, input) = launched("stopped-then-returned");
    transcript(&rig, &execution, &entries());
    worker_pane(&rig, None);
    let (_, stopped) = rig.json(&["unit", "settlements"]);
    assert_stopped(&stopped, &execution, &input);
    // A contradicting host now reports a sealed reply for the stopped execution.
    let id = execution["requestId"].as_str().unwrap();
    let path = id.to_owned();
    worker_pane(&rig, Some("term_child"));
    let mut progress = rig.launch_progress(&path);
    progress.as_object_mut().unwrap().remove("stopped");
    rig.put_launch_progress(&path, &progress);
    assert_eq!(ack(&rig, &acknowledgement(&execution, &input)).0, 0);
    let before = admission(&rig, &execution);
    let (code, events) = rig.json(&["unit", "settlements"]);
    assert_eq!(code, 0, "{events}");
    assert_eq!(events, stopped);
    assert_eq!(admission(&rig, &execution), before);
    assert!(!rig.items().to_string().contains("EXACT FINAL"));
}

#[test]
fn remote_stop_imports_once_and_an_unreachable_host_settles_nothing() {
    let (rig, execution, input) = launched("stopped-remote");
    remote_refused(&rig, &execution, "8103", "host-a");
    batch_ssh(&rig);
    let before = admission(&rig, &execution);
    let id = execution["requestId"].as_str().unwrap();
    let events = rejected_refresh(&rig, &["unit", "settlements"], id, "ssh host-a");
    assert_eq!(events, json!([]));
    assert_eq!(admission(&rig, &execution), before);
    let attempt = remote_refused(&rig, &execution, "8103", "host-b");
    let stop = json!({"kind":"stopped","launch":attempt["launch"],"reason":"worker pane closed without a final reply"});
    rig.put("remote-receipt.json", &json!([entry(&execution, &stop)]));
    let (code, events) = rig.json(&["unit", "settlements"]);
    assert_eq!(code, 0, "{events}");
    assert_stopped(&events, &execution, &input);
    assert_eq!(receipt_calls(&rig), 2);
    // Final: the next refresh does not ask the host again.
    assert_eq!(rig.json(&["unit", "settlements"]).1, events);
    assert_eq!(receipt_calls(&rig), 2);
}
