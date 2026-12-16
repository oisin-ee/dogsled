use super::close::git;
use super::*;
use std::io::Write as _;

pub(super) fn prepared(name: &str, id: &str) -> (Rig, PathBuf) {
    let (rig, repo) = place::place_rig(name);
    let (code, result) = rig.json(&[
        "host",
        "prepare",
        "--preparation-protocol",
        "1",
        "--repo",
        repo.to_str().unwrap(),
        "--branch",
        "retire",
        "--base",
        "main",
        "--request-id",
        id,
    ]);
    assert_eq!(code, 0, "{result}");
    (rig, repo)
}

fn retire(rig: &Rig, id: &str) -> (i32, Value) {
    rig.json(&[
        "retire-preparation",
        id,
        "--cleanup",
        "--reason",
        "operator reconciles historical ownership",
    ])
}

fn remote(rig: &Rig) {
    rig.peer();
    for kind in ["receipt", "disposition"] {
        for id in rig.state(&["preparation", kind]).as_array().unwrap() {
            let id = id.as_str().unwrap();
            rig.preparation_record("peer-state", kind, id)
                .put(&rig.preparation_record("state", kind, id).read());
        }
    }
    rig.preparation_record("peer-state", "claims", "")
        .put(&rig.preparations());
    rig.script(
        "ssh",
        &format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "$RIG/ssh.log"
for remote do :; done
remote=${{remote#* host }}
case "$remote" in
  'preparation-lookup '*|'prepared '*)
    case "$remote" in
      'prepared '*)
        if test -f "$RIG/unreachable-release"; then exit 255; fi ;;
    esac
    DOGSLED_STATE="$RIG/peer-state" sh -c '{} host '"$remote" > "$RIG/retirement-response"
    status=$?; test "$status" = 0 || exit "$status"
    case "$remote" in
      'prepared '*)
        if test -f "$RIG/lose-retirement-ack"; then rm "$RIG/lose-retirement-ack"; exit 255; fi ;;
    esac
    cat "$RIG/retirement-response" ;;
  *) exit 255 ;;
esac
"#,
            env!("CARGO_BIN_EXE_dogsled")
        ),
    );
}

fn remote_retire(rig: &Rig) -> (i32, Value) {
    rig.json(&[
        "retire-preparation",
        "a",
        "--host",
        "netcup",
        "--cleanup",
        "--reason",
        "audit",
    ])
}

fn service(rig: &Rig) {
    rig.config("free_core_fraction_min = 0\nreservation_load = 0\nmemory_reserve_bytes = 0\ndisk_free_min_percent = 0\n");
    rig.snapshot("state", now(), 0.0, 8);
    let output = rig.run(&["serve", "--once"]);
    assert!(output.status.success(), "{output:?}");
}

fn retired(result: &Value) {
    for (field, value) in [
        ("resource", "preparation"),
        ("status", "retired"),
        ("outcome", "unknown"),
        ("future_dispatch", "prohibited"),
        ("ownership", "released"),
        ("task", "unresolved"),
    ] {
        assert_eq!(result[field], value, "{result}");
    }
    assert!(result["receipt_id"].is_string(), "{result}");
}

#[test]
fn two_requests_on_one_path_retire_independently() {
    let (rig, repo) = prepared("retire-shared", "a");
    let (code, second) = rig.json(&[
        "host",
        "prepare",
        "--repo",
        repo.to_str().unwrap(),
        "--branch",
        "retire",
        "--request-id",
        "b",
    ]);
    assert_eq!(code, 0, "{second}");
    for id in ["a", "b"] {
        rig.put_request_owner(id, "w1:p1", "local");
    }
    let claims = rig.preparations();
    let b = claims[1].clone();
    let b_receipt = rig.preparation_record("state", "receipt", "b").read();
    let path = PathBuf::from(claims[0]["path"].as_str().unwrap());
    let before = rig.log("herdr.log");
    let original = rig.preparation_record("state", "receipt", "a").read();
    let (code, result) = retire(&rig, "a");
    assert_eq!(code, 0, "{result}");
    retired(&result);
    assert_eq!(rig.preparations(), json!([b]));
    assert_eq!(
        rig.preparation_record("state", "receipt", "b").read(),
        b_receipt
    );
    assert!(path.exists());
    for effect in ["worktree open", "pane close", "agent start", "pane run"] {
        assert_eq!(
            rig.log("herdr.log").matches(effect).count(),
            before.matches(effect).count()
        );
    }
    let mut completed = rig.preparation_record("state", "receipt", "a").read();
    assert_eq!(
        completed["finished_ms"],
        rig.preparation_record("state", "disposition", "a").read()["finished_ms"]
    );
    assert!(
        completed
            .as_object_mut()
            .unwrap()
            .remove("finished_ms")
            .unwrap()
            .is_u64()
    );
    assert_eq!(completed, original);
    let (code, doctor) = rig.json(&["doctor"]);
    assert_eq!(code, 0, "{doctor}");
    assert!(
        doctor.to_string().contains("pending preparation"),
        "{doctor}"
    );
    assert_eq!(retire(&rig, "a"), (0, result));
}

#[test]
fn retirement_completes_raw_provenance_and_recovers_only_the_saved_time() {
    for explicit_null in [false, true] {
        let (rig, _) = prepared(&format!("retire-completion-{explicit_null}"), "a");
        let file = rig.preparation_record("state", "receipt", "a");
        let mut original = file.read();
        let mut unknown = original.clone();
        unknown["historical_metadata"] = json!({"retained":true});
        assert!(
            !rig.put_preparation_refused("state", "receipt", "a", &unknown)
                .status
                .success()
        );
        assert_eq!(file.read(), original);
        original["prepared"]["workspace_id"] = json!("retained-workspace");
        original["binding"]["prepared"]["workspace_id"] = json!("retained-workspace");
        if explicit_null {
            original["finished_ms"] = Value::Null;
        }
        file.put(&original);
        let original = file.read();
        let (code, result) = retire(&rig, "a");
        assert_eq!(code, 0, "{result}");
        retired(&result);
        let completed = file.read();
        let fence = rig.preparation_record("state", "disposition", "a").read();
        assert_eq!(completed["finished_ms"], fence["finished_ms"]);
        let mut expected = original.clone();
        expected["finished_ms"] = fence["finished_ms"].clone();
        assert_eq!(completed, expected);
        // Simulate interruption after release but before the outcome timestamp was copied.
        file.put(&original);
        fs::write(rig.dir.join("clock"), (now() + 1000).to_string()).unwrap();
        let (code, replay) =
            rig.json(&["host", "prepared", "--input", &fence["request"].to_string()]);
        assert_eq!(code, 0, "{replay}");
        assert_eq!(file.read(), completed);
        assert_eq!(
            rig.preparation_record("state", "disposition", "a").read(),
            fence
        );
    }
}

#[test]
fn retirement_replay_rejects_changed_completion_or_provenance() {
    for field in ["finished_ms", "prepared"] {
        let (rig, _) = prepared(&format!("retire-mutated-{field}"), "a");
        let (code, result) = retire(&rig, "a");
        assert_eq!(code, 0, "{result}");
        let fence = rig.preparation_record("state", "disposition", "a").read();
        let mut receipt = rig.preparation_record("state", "receipt", "a").read();
        receipt[field] = if field == "finished_ms" {
            json!(receipt[field].as_u64().unwrap() + 1)
        } else {
            Value::Null
        };
        rig.preparation_record("state", "receipt", "a")
            .put(&receipt);
        let (code, result) =
            rig.json(&["host", "prepared", "--input", &fence["request"].to_string()]);
        assert_ne!(code, 0, "{result}");
        assert_eq!(
            rig.preparation_record("state", "receipt", "a").read(),
            receipt
        );
        assert_eq!(
            rig.preparation_record("state", "disposition", "a").read(),
            fence
        );
        assert_eq!(rig.preparations(), json!([]));
    }
}

#[test]
fn lost_ack_replays_the_same_retirement() {
    let (rig, _) = prepared("retire-lost-ack", "a");
    remote(&rig);
    let _publisher = rig.serve();
    wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|host| host["id"] == "8103" && host["target"] == "netcup-dev")
    });
    fs::write(rig.dir.join("lose-retirement-ack"), "").unwrap();
    let (code, pending) = remote_retire(&rig);
    assert_eq!(code, 1, "{pending}");
    assert_eq!(pending["status"], "pending");
    assert_eq!(pending["ownership"], "pending");
    assert_eq!(
        rig.preparation_record("peer-state", "claims", "").read(),
        json!([])
    );
    let receipt = rig
        .preparation_record("peer-state", "disposition", "a")
        .read();
    let (code, replay) = remote_retire(&rig);
    assert_eq!(code, 0, "{replay}");
    retired(&replay);
    assert_eq!(replay["audit"], pending["audit"]);
    assert_eq!(replay["receipt_id"], pending["receipt_id"]);
    assert_eq!(
        rig.preparation_record("peer-state", "disposition", "a")
            .read(),
        receipt
    );
    fs::write(rig.dir.join("unreachable-release"), "").unwrap();
    assert_eq!(remote_retire(&rig), (0, replay));
}

/// A retirement run on the host itself names its host `local`, and one run from a third host
/// names it as that host does. The origin adopts either with the same reason, and asks the
/// host that holds it, so the origin's placement or cancellation can settle. Before, the
/// origin sent the release of a `local` audit to itself, and refused any other name.
#[test]
fn an_origin_adopts_the_retirement_its_host_recorded() {
    for (name, audit_host) in [
        ("retire-on-host", None),
        (
            "retire-from-third",
            Some(json!({"id": "f2e4", "label": "netcup-old", "target": "netcup-dev"})),
        ),
    ] {
        adopts_the_hosts_retirement(name, audit_host);
    }
}

fn adopts_the_hosts_retirement(name: &str, audit_host: Option<Value>) {
    let (rig, _) = prepared(name, "a");
    remote(&rig);
    // Only the host prepared the request; the origin holds no preparation of its own.
    rig.preparation_record("state", "receipt", "a").delete();
    rig.preparation_record("state", "claims", "")
        .put(&json!([]));
    let out = rig
        .cmd(&[
            "retire-preparation",
            "a",
            "--host",
            "local",
            "--cleanup",
            "--reason",
            "audit",
            "--json",
        ])
        .env("DOGSLED_STATE", rig.dir.join("peer-state"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let disposition = rig.preparation_record("peer-state", "disposition", "a");
    if let Some(host) = audit_host {
        let mut renamed = disposition.read();
        renamed["request"]["policy"]["basis"]["retired"]["audit"]["host"] = host;
        disposition.put(&renamed);
    }
    let receipt = disposition.read();
    let _publisher = rig.serve();
    wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|host| host["id"] == "8103" && host["target"] == "netcup-dev")
    });
    let (code, adopted) = remote_retire(&rig);
    assert_eq!(code, 0, "{adopted}");
    retired(&adopted);
    assert_eq!(adopted["host"]["id"], "8103", "{adopted}");
    assert!(rig.log("ssh.log").contains("host prepared "));
    assert!(!rig.preparation_record("state", "disposition", "a").exists());
    assert_eq!(disposition.read(), receipt);
    assert_eq!(remote_retire(&rig), (0, adopted));
}

#[test]
fn unreachable_peer_reports_pending_not_released() {
    let (rig, _) = prepared("retire-unreachable", "a");
    remote(&rig);
    let claims = rig.preparation_record("peer-state", "claims", "").read();
    assert_eq!(claims.as_array().unwrap().len(), 1);
    fs::write(rig.dir.join("unreachable-release"), "").unwrap();
    let publisher = rig.serve();
    wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|host| host["id"] == "8103" && host["target"] == "netcup-dev")
    });
    // Capture and authorize once while transport to the host transaction is unavailable.
    let output = rig
        .cmd(&[
            "retire-preparation",
            "a",
            "--host",
            "netcup",
            "--cleanup",
            "--reason",
            "audit",
        ])
        .env("DOGSLED_TEST_UNIT_CRASH", "retirement-intent-saved")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(86), "{output:?}");
    let (code, pending) = remote_retire(&rig);
    assert_eq!(code, 1, "{pending}");
    assert_eq!(pending["ownership"], "pending");
    assert_eq!(
        rig.preparation_record("peer-state", "claims", "").read(),
        claims
    );
    drop(publisher);
    service(&rig);
    assert_eq!(
        rig.preparation_record("peer-state", "claims", "").read(),
        claims
    );
    fs::remove_file(rig.dir.join("unreachable-release")).unwrap();
    service(&rig);
    let _publisher = rig.serve();
    wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|host| host["id"] == "8103" && host["target"] == "netcup-dev")
    });
    let (code, result) = remote_retire(&rig);
    assert_eq!(code, 0, "{result}");
    retired(&result);
    assert_eq!(result["audit"], pending["audit"]);
    assert_eq!(
        rig.preparation_record("peer-state", "claims", "").read(),
        json!([])
    );
}

#[test]
fn replacement_checkout_is_never_touched() {
    let (rig, repo) = prepared("retire-replacement", "a");
    let claim = rig.preparations()[0].clone();
    let path = PathBuf::from(claim["path"].as_str().unwrap());
    let old = rig.dir.join("old-checkout");
    fs::rename(&path, &old).unwrap();
    fs::create_dir_all(&path).unwrap();
    git(&path, &["init", "-q", "-b", "main"]);
    fs::write(path.join("keep"), "replacement").unwrap();
    let replacement = git(&path, &["status", "--porcelain"]);
    let before = rig.log("setup.log");
    let (code, result) = retire(&rig, "a");
    assert_eq!(code, 0, "{result}");
    retired(&result);
    assert_eq!(
        fs::read_to_string(path.join("keep")).unwrap(),
        "replacement"
    );
    assert_eq!(git(&path, &["status", "--porcelain"]), replacement);
    assert!(!path.join(".git/dogsled-generation").exists());
    assert_eq!(rig.log("setup.log"), before);
    assert!(repo.exists());
    assert!(old.exists());
}

fn barrier(rig: &Rig, phase: &str, cleanup: bool) -> (Owned, Fifo) {
    let go = Fifo::new(&rig.dir, "retirement.go");
    let mut command = rig.cmd(&["retire-preparation", "a", "--reason", "audit"]);
    if cleanup {
        command.arg("--cleanup");
    }
    command
        .env(
            format!("DOGSLED_TEST_LAUNCH_{phase}"),
            rig.dir.join("retirement"),
        )
        .stdout(fs::File::create(rig.dir.join("retirement-out")).unwrap())
        .stderr(fs::File::create(rig.dir.join("retirement-err")).unwrap());
    let process = Owned::spawn(&mut command);
    read_command(&rig.dir.join("retirement.ready"), "retirement capture");
    (process, go)
}

#[test]
fn retirement_barrier_keeps_release_before_reader_opens() {
    let rig = Rig::new("retirement-early-release");
    let go = Fifo::new(&rig.dir, "retirement.go");
    // The ready file can reach the coordinator before the child opens its FIFO.
    // Closing the temporary writer must not discard the release in that interval.
    writeln!(go.hold(), "go").unwrap();
    assert_eq!(
        read_fifo_within(go.path(), "early retirement release", PROCESS_DEADLINE),
        Some("go\n".into())
    );
}

#[test]
fn changed_claim_or_custody_refuses_without_rebinding() {
    let (rig, _) = prepared("retire-changed-claim", "a");
    let (mut process, go) = barrier(&rig, "RETIREMENT_BEFORE_DISPOSE", true);
    let mut claims = rig.preparations();
    claims[0]["head"] = json!("replacement-provenance");
    rig.preparation_record("state", "claims", "").put(&claims);
    writeln!(go.hold(), "go").unwrap();
    assert!(!process.wait().success());
    assert_eq!(rig.preparations(), claims);
    assert!(!rig.preparation_record("state", "disposition", "a").exists());
    let saved = rig.preparation_record("state", "retirement", "a").read();
    assert_ne!(
        saved["disposition"]["binding"]["claim"]["tree"]["head"],
        claims[0]["head"]
    );

    let (rig, _) = prepared("retire-changed-custody", "a");
    rig.put("agents.json", &json!({"result":{"agents":[{"pane_id":"w1:p1","agent":"pi","agent_session":{"kind":"id","value":"owner-session"}}]}}));
    let host = String::from_utf8(Command::new("hostname").output().unwrap().stdout)
        .unwrap()
        .trim()
        .to_owned();
    let custody = json!([{"item":"a","host":host,"owner_pane":"w1:p1","owner_session":"owner-session","custodian_pane":"w1:p1","custodian_session":"owner-session","revision":0,"claims":[]}]);
    rig.put_state(&["state", "custody", "--put"], &custody);
    let claims = rig.preparations();
    let (mut process, go) = barrier(&rig, "RETIREMENT_CAPTURED", false);
    let mut moved = custody;
    moved[0]["revision"] = json!(1);
    rig.put_state(&["state", "custody", "--put"], &moved);
    writeln!(go.hold(), "go").unwrap();
    assert!(!process.wait().success());
    assert_eq!(rig.preparations(), claims);
    assert!(!rig.preparation_record("state", "retirement", "a").exists());
}

#[test]
fn job_ownership_survives_preparation_retirement() {
    for state in ["pending", "running"] {
        let (rig, _) = prepared(&format!("retire-job-{state}"), "a");
        rig.claim("a", &["true"]);
        let mut job = rig.job("a");
        job["state"] = json!(state);
        let mut tree = rig.preparations()[0].clone();
        tree.as_object_mut().unwrap().remove("request_id");
        job["cwd"] = tree["path"].clone();
        job["startup"] = json!({"version":1,"scope":"git","checkout":tree,"preparation":rig.preparation_record("state", "receipt", "a").read()["binding"]});
        if state == "running" {
            job["started_ms"] = json!(rig.origin_ms);
        }
        rig.put_job("a", &job);
        let before = rig.job("a");
        let (code, result) = retire(&rig, "a");
        assert_eq!(code, 0, "{result}");
        retired(&result);
        assert_eq!(rig.job("a"), before);
        let (code, doctor) = rig.json(&["doctor"]);
        assert_eq!(code, 0, "{doctor}");
        assert!(
            doctor.to_string().contains("job a owns this checkout"),
            "{doctor}"
        );
        let output = rig.run(&["exec", "a", "--job-validity", "2", "--", "true"]);
        assert!(!output.status.success(), "{output:?}");
        assert_eq!(rig.job("a"), before);
    }
}

#[test]
fn retired_resource_leaves_unit_unresolved() {
    let (rig, _) = prepared("retire-unit", "a");
    let request = json!({"id":"a","action":{"type":"agent","kind":"pi","name":"worker","message":"task"},"host":"local","branch":"retire","base":"main","cwd":rig.dir.join("home"),"repository":null,"workspace":"w1","workspace_name":"caller","owner":"w1:p1"});
    let execution = json!({"executor":"dogsled","ownerId":"w1:p1","requestId":"a"});
    let unit = json!({"origin":unit_requests::exported(0)["contract"]["ref"],"execution":execution,"placement":{},"tool_call_id":"call","abandoned":null,"committed":unit_requests::commit_input(&execution, 0)});
    rig.put_admission("a", &json!({"request":request,"host":{"id":"local","label":"local"},"launch":null,"error":null,"unit":unit}));
    rig.put_tickets(&json!([{"id":"ticket","request":request,"created_ms":rig.origin_ms,"state":"failed","waiting":false,"notified":false}]));
    let before = rig.admission("a");
    let (code, result) = retire(&rig, "a");
    assert_eq!(code, 0, "{result}");
    retired(&result);
    for host_only in [false, true] {
        if host_only {
            rig.preparation_record("state", "retirement", "a").delete();
        }
        service(&rig);
        assert_eq!(rig.admission("a"), before);
        assert_eq!(rig.admission("a")["unit"]["abandoned"], Value::Null);
        let (code, observed) =
            unit_requests::operation(&rig, "observe", &unit_requests::execution_input(&execution));
        assert_eq!(code, 0, "{observed}");
        assert!(observed["settlement"].is_null(), "{observed}");
        let (code, settlements) = rig.json(&["unit", "settlements"]);
        assert_eq!(code, 0, "{settlements}");
        assert_eq!(settlements, json!([]));
    }
}

/// A failed agent dispatch that saved no launch never started, whatever happened to its
/// preparation. Once its host acknowledged the retirement, the dispatch settles as a
/// not-started cancellation that the retirement released. Before, a retired request gave no
/// witness, so its admission stayed held.
#[test]
fn a_retired_dispatch_that_never_launched_settles() {
    let (rig, _) = prepared("retire-failed-dispatch", "a");
    let request = json!({"id":"a","action":{"type":"agent","kind":"pi","name":"worker","message":"task"},"host":"local","branch":"retire","base":"main","cwd":rig.dir.join("home"),"repository":null,"workspace":"w1","workspace_name":"caller","owner":"w1:p1"});
    rig.put_admission("a", &json!({"request":request,"host":{"id":"local","label":"local"},"launch":null,"error":"refused"}));
    rig.put_tickets(&json!([{"id":"ticket","request":request,"created_ms":rig.origin_ms,"state":"failed","waiting":false,"notified":true,"error":"refused"}]));
    let (code, result) = retire(&rig, "a");
    assert_eq!(code, 0, "{result}");
    retired(&result);
    service(&rig);
    service(&rig);
    let cancellation = rig.cancellation("a");
    assert_eq!(cancellation["outcome"], "not_started", "{cancellation}");
    assert_eq!(cancellation["release"], "retired", "{cancellation}");
    let admission = rig.admission("a");
    assert!(admission["finished_ms"].is_number(), "{admission}");
}

#[test]
fn retirement_and_dispatch_share_the_request_gate() {
    for retire_first in [true, false] {
        let (rig, _) = prepared(&format!("retire-dispatch-{retire_first}"), "a");
        // Caller provenance the reserve ingress publishes before a launch.
        rig.put_request_owner("a", "parent", "origin");
        let prepared = rig.preparation_record("state", "receipt", "a").read()["prepared"].clone();
        let binding = rig.preparation_record("state", "receipt", "a").read()["binding"].clone();
        let launch = json!({"id":"a","validity":rig.job_validity(),"action":{"type":"agent","kind":"pi","name":"worker","message":"go"},"host":"local","cwd":prepared["path"],"pane":prepared["pane_id"],"terminal":prepared["terminal_id"],"workspace":"w1","workspace_name":"caller","owner":"parent","owner_host":"origin","preparation":binding,"preparation_protocol":1});
        let (mut retirement, retire_go) = barrier(
            &rig,
            if retire_first {
                "RETIREMENT_ENTERED_GATE"
            } else {
                "RETIREMENT_BEFORE_DISPOSE"
            },
            true,
        );
        let ready = Fifo::new(&rig.dir, "dispatch.ready");
        let go = Fifo::new(&rig.dir, "dispatch.go");
        let _ready = ready.hold();
        let _go = go.hold();
        let mut command = rig.cmd(&["host", "launch", "--request", &launch.to_string()]);
        command
            .env(
                if retire_first {
                    "DOGSLED_TEST_LAUNCH_BEFORE_GATE"
                } else {
                    "DOGSLED_TEST_LAUNCH_ENTERED_GATE"
                },
                rig.dir.join("dispatch"),
            )
            .stdout(fs::File::create(rig.dir.join("dispatch-out")).unwrap())
            .stderr(fs::File::create(rig.dir.join("dispatch-err")).unwrap());
        let mut dispatch = Owned::spawn(&mut command);
        read_fifo(ready.path(), "dispatch gate");
        // The winning operation owns the same kernel preparation gate.
        let gate = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(rig.dir.join("state/preparation-receipts/a.lock"))
            .unwrap();
        assert!(matches!(gate.try_lock(), Err(fs::TryLockError::WouldBlock)));
        writeln!(retire_go.hold(), "go").unwrap();
        writeln!(go.hold(), "go").unwrap();
        let retired_status = retirement.wait();
        let dispatched_status = dispatch.wait();
        let fence = rig.preparation_record("state", "disposition", "a").read();
        if retire_first {
            assert!(retired_status.success(), "{}", rig.log("retirement-out"));
            assert!(!dispatched_status.success(), "{}", rig.log("dispatch-out"));
            assert_eq!(fence["request"]["outcome"], "unknown");
            assert!(!rig.log("herdr.log").contains("agent start"));
            assert!(rig.launch_record("a", "receipt").is_null());
        } else {
            assert!(
                dispatched_status.success(),
                "{} {}",
                rig.log("dispatch-out"),
                rig.log("dispatch-err")
            );
            assert!(!retired_status.success(), "{}", rig.log("retirement-out"));
            assert_eq!(fence["request"]["policy"]["kind"], "transfer");
            assert_eq!(fence["request"]["outcome"], "possibly_executed");
            let saved = rig.launch("a");
            assert_eq!(
                rig.json(&["host", "launch", "--request", &launch.to_string()]),
                (0, saved)
            );
            assert_eq!(
                rig.log("herdr.log").matches("agent start worker ").count(),
                1
            );
        }
        assert_eq!(rig.preparations(), json!([]));
        assert_ne!(fence["request"]["outcome"], "not_started");
    }
}

#[test]
fn identified_legacy_metadata_retires_without_discovering_identity() {
    let (rig, _) = prepared("retire-legacy", "a");
    let mut claims = rig.preparations();
    claims[0].as_object_mut().unwrap().remove("identity");
    rig.preparation_record("state", "claims", "").put(&claims);
    rig.preparation_record("state", "receipt", "a").delete();
    let (code, result) = retire(&rig, "a");
    assert_eq!(code, 0, "{result}");
    retired(&result);
    let fence = rig.preparation_record("state", "disposition", "a").read();
    assert!(fence["request"]["binding"]["claim"]["tree"]["identity"].is_null());
    assert_eq!(rig.preparations(), json!([]));
    assert_eq!(retire(&rig, "a"), (0, result));
    let repo = claims[0]["repo"].as_str().unwrap();
    let output = rig.run(&[
        "host",
        "prepare",
        "--repo",
        repo,
        "--branch",
        "retire",
        "--request-id",
        "a",
    ]);
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(rig.preparations(), json!([]));
    assert!(!rig.preparation_record("state", "receipt", "a").exists());
}

#[test]
fn a_preparation_interrupted_before_its_claim_retires() {
    let (rig, _) = prepared("retire-interrupted", "a");
    // The preparation saved its intent and stopped before it claimed a checkout.
    let file = rig.preparation_record("state", "receipt", "a");
    let mut intent = file.read();
    intent["prepared"] = Value::Null;
    intent.as_object_mut().unwrap().remove("binding");
    file.put(&intent);
    rig.preparation_record("state", "claims", "")
        .put(&json!([]));
    let intent = file.read();
    let (code, result) = retire(&rig, "a");
    assert_eq!(code, 0, "{result}");
    retired(&result);
    let fence = rig.preparation_record("state", "disposition", "a").read();
    assert!(fence["request"]["binding"]["claim"].is_null(), "{fence}");
    // The finished receipt can now expire with its fence.
    let mut expected = intent;
    expected["finished_ms"] = fence["finished_ms"].clone();
    assert_eq!(file.read(), expected);
    assert_eq!(retire(&rig, "a"), (0, result));
}

/// A placement whose preparation stopped after its claim settles once its retirement is
/// acknowledged. The resumed placement fails without dispatch and completes its grant.
#[test]
fn a_retired_placement_resumes_as_a_failure() {
    let config = "[worktree]\nsetup = ['kill -KILL $PPID']\n";
    let (rig, repo) = place::place_rig_with("retire-placement", config);
    let _observer = place::placement_observer(&rig);
    let out = rig.run(&[
        "place",
        "--host",
        "local",
        "--repo",
        repo.to_str().unwrap(),
        "--branch",
        "stopped",
        "--base",
        "main",
    ]);
    assert!(!out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    let id = stderr
        .lines()
        .find_map(|line| line.strip_prefix("placement request "))
        .unwrap()
        .to_owned();
    assert_eq!(
        rig.admission(&id)["placement"]["phase"],
        "preparation_pending"
    );
    let receipt = rig.preparation_record("state", "receipt", &id).read();
    assert!(receipt["failure"].is_null(), "{receipt}");
    let (code, result) = rig.json(&[
        "retire-preparation",
        &id,
        "--host",
        "local",
        "--cleanup",
        "--reason",
        "audit",
    ]);
    assert_eq!(code, 0, "{result}");
    retired(&result);
    let (code, failed) = rig.json(&["place", "--resume", &id]);
    assert_ne!(code, 0, "{failed}");
    assert_eq!(
        failed["diagnostic"]["cause"], "preparation_held",
        "{failed}"
    );
    let admission = rig.admission(&id);
    assert_eq!(admission["placement"]["phase"], "preparation_failed");
    assert_eq!(
        admission["placement"]["completion_ack"], true,
        "{admission}"
    );
    assert!(admission["finished_ms"].is_u64(), "{admission}");
    assert!(rig.preparation_record("state", "lifecycle", &id).exists());
    assert_eq!(rig.json(&["place", "--resume", &id]), (code, failed));
    assert!(!rig.log("herdr.log").contains("worktree open"));
}

/// A placement saved its result, but its release never reached the host. An operator then
/// retired its preparation, which released the claim. The resumed placement settles as a
/// failure. Before, every resume refused it as cancelled, and its journal held forever.
#[test]
fn a_retired_placement_with_a_saved_result_resumes_as_a_failure() {
    let (rig, _, id, _observer) = place::interrupted_placement("placement-result-saved");
    assert_eq!(rig.admission(&id)["placement"]["phase"], "result_saved");
    let (code, result) = rig.json(&[
        "retire-preparation",
        &id,
        "--host",
        "local",
        "--cleanup",
        "--reason",
        "audit",
    ]);
    assert_eq!(code, 0, "{result}");
    retired(&result);
    let (code, failed) = rig.json(&["place", "--resume", &id]);
    assert_ne!(code, 0, "{failed}");
    assert_eq!(
        failed["diagnostic"]["cause"], "preparation_held",
        "{failed}"
    );
    let admission = rig.admission(&id);
    assert_eq!(
        admission["placement"]["phase"], "preparation_failed",
        "{admission}"
    );
    assert_eq!(
        admission["placement"]["completion_ack"], true,
        "{admission}"
    );
    assert!(admission["finished_ms"].is_u64(), "{admission}");
    assert!(rig.preparation_record("state", "lifecycle", &id).exists());
    assert_eq!(rig.json(&["place", "--resume", &id]), (code, failed));
}

#[test]
fn a_request_its_host_never_prepared_retires_there() {
    let (rig, repo) = place::place_rig("retire-unsent");
    // The request failed at reservation, so the host has no record of it.
    let request = json!({"id":"a","action":{"type":"job","cmd":["true"],"timeout_ms":null,"idle_timeout_ms":null,"validity":rig.job_validity()},"host":"netcup","branch":"retire","base":null,"cwd":repo,"repository":{"path":repo,"origin":rig.dir.join("place-origin.git"),"relative":"repo space","working_root":repo},"workspace":"w1","workspace_name":"caller","owner":"w1:p1"});
    rig.put_admission(
        "a",
        &json!({"request":request,"launch":null,"error":"local-mac: Reserve: unavailable"}),
    );
    remote(&rig);
    let _publisher = rig.serve();
    wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|host| host["id"] == "8103" && host["target"] == "netcup-dev")
    });
    let (code, result) = remote_retire(&rig);
    assert_eq!(code, 0, "{result}");
    retired(&result);
    let fence = rig
        .preparation_record("peer-state", "disposition", "a")
        .read();
    let binding = &fence["request"]["binding"];
    assert!(binding["claim"].is_null(), "{fence}");
    assert_eq!(
        binding["request"],
        json!([repo.canonicalize().unwrap(), "retire", null])
    );
    // The fence refuses a preparation that arrives later.
    let output = rig
        .cmd(&[
            "host",
            "prepare",
            "--preparation-protocol",
            "1",
            "--repo",
            "repo space",
            "--branch",
            "retire",
            "--request-id",
            "a",
        ])
        .env("DOGSLED_STATE", rig.dir.join("peer-state"))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("preparation disposition remains held"),
        "{output:?}"
    );
    assert!(
        !rig.preparation_record("peer-state", "receipt", "a")
            .exists()
    );
    assert_eq!(remote_retire(&rig), (0, result));
}

/// A job that failed at reservation, or a placement cancelled after its reservation failed,
/// never started, so retiring it releases its ownership on the origin and on its host. The
/// retirement settles no task.
#[test]
fn a_retired_request_that_never_started_releases_its_ownership() {
    for job in [true, false] {
        retired_unstarted_request_releases_its_ownership(job);
    }
}

fn retired_unstarted_request_releases_its_ownership(job: bool) {
    let (rig, repo) = place::place_rig(if job {
        "retire-unstarted-job"
    } else {
        "retire-unstarted-place"
    });
    let mut request = json!({"id":"a","action":{"type":"place"},"validity":rig.job_validity(),"host":"netcup","branch":"retire","base":null,"cwd":repo,"repository":{"path":repo,"origin":rig.dir.join("place-origin.git"),"relative":"repo space","working_root":repo},"workspace":"w1","workspace_name":"caller","owner":"w1:p1","owner_host":"local"});
    if job {
        request["action"] = json!({"type":"job","cmd":["true"],"timeout_ms":null,"idle_timeout_ms":null,"validity":rig.job_validity()});
        request.as_object_mut().unwrap().remove("validity");
    }
    let error = "netcup: Reserve: unavailable";
    // A failed job settles itself; a pending placement is cancelled.
    let (state, finished) = if job {
        ("failed", json!(rig.origin_ms))
    } else {
        ("pending", Value::Null)
    };
    rig.put_tickets(&json!([{"id":"ticket-a","request":request,"created_ms":rig.origin_ms,"finished_ms":finished,
        "state":state,"waiting":false,"waiting_until_ms":null,"notified":job,"result":null,"error":error,"retry":{"attempts":0,"next_ms":0}}]));
    let request = rig.tickets()[0]["request"].clone();
    rig.put_validity("a", &rig.job_validity());
    rig.put_admission(
        "a",
        &json!({"request":request,"launch":null,"error":error,"host":{"id":"8103","label":"netcup","target":"netcup-dev"}}),
    );
    remote(&rig);
    let script = fs::read_to_string(rig.dir.join("bin/ssh")).unwrap();
    let peer = script.replace(
        "'prepared '*)\n    case",
        "'prepared '*|'release-unstarted '*)\n    case",
    );
    assert_ne!(peer, script);
    rig.script("ssh", &peer);
    if !job {
        let (code, cancelled) = rig.json(&["cancel", "ticket-a"]);
        assert_eq!(code, 0, "{cancelled}");
    }
    service(&rig);
    // With no preparation identity, the cancellation's release waits for an operator.
    assert_eq!(rig.cancellation("a")["outcome"], "not_started");
    assert!(rig.cancellation("a")["held"].is_object());
    let publisher = rig.serve();
    wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|host| host["id"] == "8103" && host["target"] == "netcup-dev")
    });
    let (code, result) = remote_retire(&rig);
    assert_eq!(code, 0, "{result}");
    retired(&result);
    drop(publisher);
    service(&rig);
    assert_eq!(rig.cancellation("a")["release"], "retired");
    let _observer = rig.serve();
    let frame = wait_publication(&rig, |frame| frame["local"]["host"]["holds"].is_array());
    let held: Vec<_> = frame["local"]["host"]["holds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hold| hold["request_id"] == "a")
        .collect();
    assert_eq!(held, Vec::<&Value>::new());
    let reserve = rig
        .cmd(&["host", "reserve", "--id", "a", "--job-validity", "2"])
        .args(["--job-created-ms", &rig.origin_ms.to_string()])
        .env("DOGSLED_STATE", rig.dir.join("peer-state"))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&reserve.stderr).contains("released without execution"),
        "{reserve:?}"
    );
}

/// A job that named its host can reach that host's ingress although its admission saved no
/// host, and then wait until it is cancelled. Its unstarted release goes to the named host, so
/// that host's validity of the request does not stay held for good.
#[test]
fn an_unstarted_release_reaches_the_host_its_request_named() {
    let (rig, repo) = place::place_rig("unstarted-named-host");
    let request = json!({"id":"a","action":{"type":"job","cmd":["true"],"timeout_ms":null,"idle_timeout_ms":null,"validity":rig.job_validity()},
        "host":"netcup","branch":null,"base":null,"cwd":repo,"repository":{"path":repo,"origin":rig.dir.join("place-origin.git"),"relative":"repo space","working_root":repo},
        "workspace":"w1","workspace_name":"caller","owner":"w1:p1","owner_host":"local"});
    let error = "netcup: Reserve: unavailable";
    rig.put_tickets(&json!([{"id":"ticket-a","request":request,"created_ms":rig.origin_ms,"finished_ms":rig.origin_ms,
        "state":"failed","waiting":false,"waiting_until_ms":null,"notified":true,"result":null,"error":error,"retry":{"attempts":0,"next_ms":0}}]));
    let request = rig.tickets()[0]["request"].clone();
    rig.put_validity("a", &rig.job_validity());
    rig.put_admission("a", &json!({"request":request,"launch":null,"error":error}));
    remote(&rig);
    let script = fs::read_to_string(rig.dir.join("bin/ssh")).unwrap();
    let peer = script.replace(
        "'preparation-lookup '*|'prepared '*)",
        "'preparation-lookup '*|'prepared '*|'release-unstarted '*)",
    );
    assert_ne!(peer, script);
    rig.script("ssh", &peer);
    service(&rig);
    assert_eq!(rig.cancellation("a")["outcome"], "not_started");
    let log = fs::read_to_string(rig.dir.join("ssh.log")).unwrap_or_default();
    assert!(log.contains("release-unstarted"), "{log}");
    let reserve = rig
        .cmd(&["host", "reserve", "--id", "a", "--job-validity", "2"])
        .args(["--job-created-ms", &rig.origin_ms.to_string()])
        .env("DOGSLED_STATE", rig.dir.join("peer-state"))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&reserve.stderr).contains("released without execution"),
        "{reserve:?}"
    );
}

#[test]
fn unknown_and_duplicate_claims_refuse() {
    let (rig, _) = prepared("retire-refusals", "a");
    let original = rig.preparations();
    for id in ["", "unknown", "../a"] {
        assert!(
            !rig.run(&["retire-preparation", id, "--cleanup", "--reason", "audit"])
                .status
                .success()
        );
        assert_eq!(rig.preparations(), original);
    }
    let mut duplicate = original.clone();
    duplicate.as_array_mut().unwrap().push(original[0].clone());
    rig.preparation_record("state", "claims", "")
        .put(&duplicate);
    assert_ne!(retire(&rig, "a").0, 0);
    assert_eq!(rig.preparations(), duplicate);
    assert!(!rig.preparation_record("state", "disposition", "a").exists());
}

#[test]
fn cleanup_authority_is_explicit_and_audited() {
    let (rig, _) = prepared("retire-authority", "a");
    let (code, _) = rig.json(&["retire-preparation", "a", "--reason", "owner absent"]);
    assert_ne!(code, 0);
    let (code, result) = retire(&rig, "a");
    assert_eq!(code, 0, "{result}");
    retired(&result);
    assert_eq!(result["audit"]["authority"]["kind"], "cleanup");
    assert!(result["audit"]["actor"]["user"].is_string());
    assert!(result["audit"]["actor"]["host"].is_string());
    assert_eq!(retire(&rig, "a"), (0, result));
}
