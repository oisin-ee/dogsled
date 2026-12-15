use super::close::{close_rig, git};
use super::*;
use std::os::unix::fs::FileTypeExt as _;
use std::process::Stdio;
use std::time::{Duration, Instant};

fn gate(rig: &Rig, pane: &str) -> String {
    let out = rig
        .cmd(&["hook", "gate"])
        .env("HERDR_ENV", "1")
        .env("HERDR_PANE_ID", pane)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// Project terminal observations and stored findings without consuming a sweep request.
fn findings_publication(rig: &Rig) -> super::observation::Supplied {
    let publisher = super::observation::seeded(rig);
    let (_, frame) = rig.json(&["observation", "current"]);
    assert!(
        frame["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|gap| !matches!(gap["domain"].as_str(), Some("agents" | "findings"))),
        "stored stop findings have gaps: {}",
        frame["gaps"]
    );
    assert!(
        frame["gaps"].as_array().unwrap().is_empty(),
        "unexpected projection gap: {}",
        frame["gaps"]
    );
    assert!(!frame["views"]["agents"]["data"].is_null());
    assert!(!frame["views"]["findings"]["data"].is_null());
    publisher
}

fn serve(rig: &Rig) -> String {
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stderr).unwrap()
}

/// Record that `owner` launched a child into `tree`: the ledger's proof that it created the work.
/// The child's pane is gone, so the record holds nothing.
fn launched_into(rig: &Rig, id: &str, owner: &str, tree: &Path) {
    fs::create_dir_all(tree).unwrap();
    rig.put_launch_progress(
        id,
        &json!({
            "request":{"id":id,"action":{"type":"agent","kind":"pi","name":id,"message":"go"},
                "host":"local","cwd":tree,"owner":owner},
            "pane":format!("gone:{id}"),"terminal":id,"attempted":true,"confirmed":true,
                "result":{},"error":null
        }),
    );
}

/// The latest pass failed on each worktree with its detail.
fn failed_pass(rig: &Rig, failed: &[(&Path, &str)]) {
    let entries: Vec<Value> = failed
        .iter()
        .map(|(tree, detail)| {
            json!({"entry":{"class":"worktrees","id":tree,"detail":detail,"removable":true,
                "tree":{"repo":rig.dir.join("home/repo"),"path":tree,"branch":"feat/x"}},
                "detail":detail})
        })
        .collect();
    let details: Vec<&str> = failed.iter().map(|(_, detail)| *detail).collect();
    rig.put_state(
        &["state", "sweep", "--put"],
        &json!({"started_ms":1,"finished_ms":2,"results":[],"failures":details,
            "failure_entries":entries,"repositories":[],"landed_dirty":[]}),
    );
}

#[test]
fn resource_holds_name_the_resource_reason_and_next_command_without_releasing() {
    let rig = Rig::new("holds");
    let malformed = json!([{ "repo":"/tmp/repo","path":"/tmp/damaged","branch":"feat/damaged" }]);
    let mut child = rig
        .cmd(&["state", "preparations", "--put"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(
        &mut child.stdin.take().unwrap(),
        malformed.to_string().as_bytes(),
    )
    .unwrap();
    assert!(!child.wait_with_output().unwrap().status.success());
    assert_eq!(rig.preparations(), json!([]));
    let claims = json!([{ "repo":"/tmp/repo","path":"/tmp/held","branch":"feat/x","head":"","request_id":"request-held" }]);
    rig.preparation_record("state", "claims", "").put(&claims);
    rig.put_validity("request-held", &rig.job_validity());
    rig.put_request_owner("request-held", "w1:p1", "local");
    let (code, status) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["status"])
    };
    assert_eq!(code, 0, "{status}");
    let holds = status["holds"].as_array().unwrap();
    let held = holds
        .iter()
        .find(|h| h["code"] == "preparation_claim")
        .unwrap();
    assert!(held["resource"].as_str().unwrap().contains("/tmp/held"));
    assert_eq!(held["owner"], "w1:p1");
    assert_eq!(held["owner_pane"], "w1:p1");
    assert!(
        held["reason"]
            .as_str()
            .unwrap()
            .contains("no owner item or custody records this request")
    );
    assert_eq!(
        held["next_command"],
        "dogsled retire-preparation request-held --host local --reason 'release reported historical preparation claim' --cleanup"
    );

    let human = String::from_utf8(
        {
            let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
            rig.run(&["status"])
        }
        .stdout,
    )
    .unwrap();
    assert!(human.contains("Resource holds:"), "{human}");
    assert!(
        human.contains(held["next_command"].as_str().unwrap()),
        "{human}"
    );
    let (code, board) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["board", "--all"])
    };
    assert_eq!(code, 0, "{board}");
    let rows = board["rows"].as_array().unwrap();
    assert!(
        rows.iter().any(|row| row["kind"] == "hold"
            && row["activity"]
                .as_str()
                .unwrap()
                .contains(held["next_command"].as_str().unwrap())),
        "{board}"
    );
    let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
    let mut mcp = super::mcp::Client::start(&rig);
    let (reply, error) = mcp.call("status", &json!({"all":true}));
    assert!(!error, "{reply}");
    assert_eq!(reply["rows"], board["rows"]);
    assert_eq!(rig.preparations(), claims);
    assert_eq!(rig.state(&["preparation", "receipt"]), json!([]));
}

#[test]
fn resource_holds_cover_replay_evidence_capacity_and_retained_branches() {
    let rig = Rig::new("hold-stores");
    let mut request = place_request("place-held");
    request["owner_host"] = json!("origin");
    rig.put_admission(
        "place-held",
        &json!({"request":request,"launch":null,"error":null,
            "placement":{"version":4,"phase":"recorded","declined":[]}}),
    );
    rig.preparation_record("state", "grant", "place-held").put(
        &json!({"version":3,"envelope":{"version":3,"request":request,"host":{"id":"local","label":"local"},"reservation":"place-held"},"reservation":{"id":"place-held","created_ms":1},"headroom":{"host":"local","headroom":2.0,"eligible":true,"live_agents":1},"materialized":true}),
    );
    rig.put_validity("place-held", &json!({"version":1,"created_ms":1}));
    rig.put_validity("live-capacity", &rig.job_validity());
    rig.put_request_owner("live-capacity", "w1:p1", "local");
    rig.put_reservations(&json!([
        {"id":"live-capacity","created_ms":now()},
        {"id":"expired-capacity","created_ms":0}
    ]));
    rig.put_admission(
        "release-held",
        &released_admission("release-held", "origin"),
    );
    rig.put_cancellation(
        "cancel-held",
        &json!({"version":1,"operation_id":"cancel-operation","release":"pending",
            "ticket":{"id":"ticket-held","request":place_request("cancel-held"),"created_ms":1,"state":"cancelled","waiting":false,"notified":false},
            "outcome":"not_started"}),
    );
    rig.put_items(&json!([{"id":"branch-held","kind":"agent","host":"local","pane":"gone","owner_pane":"w1:p1","created_ms":1,"closed_ms":2,"branch":{"repo":"/tmp/repo","name":"feat/kept","ahead":1,"landed":false}}]));
    let (code, status) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["status"])
    };
    assert_eq!(code, 0, "{status}");
    let holds = status["holds"].as_array().unwrap();
    for code in [
        "placement",
        "placement_grant",
        "validity",
        "capacity",
        "reference_release",
        "cancellation",
        "retained_branch",
    ] {
        assert!(
            holds.iter().any(|hold| hold["code"] == code),
            "missing {code}: {status}"
        );
    }
    assert!(
        !holds
            .iter()
            .any(|h| h["resource"].as_str().unwrap().contains("expired-capacity"))
    );
    let placement = holds.iter().find(|h| h["code"] == "placement").unwrap();
    assert_eq!(
        placement["next_command"],
        "dogsled place --resume place-held"
    );
    assert_eq!(placement["command_host"], "origin");
    assert_eq!(placement["owner"], "w1:p1");
    let release = holds
        .iter()
        .find(|h| h["code"] == "reference_release")
        .unwrap();
    assert_eq!(
        release["next_command"],
        "dogsled unit retry-reference-releases"
    );
    let branch = holds
        .iter()
        .find(|h| h["code"] == "retained_branch")
        .unwrap();
    assert_eq!(
        branch["next_command"],
        "dogsled drop branch-held --host local"
    );
    assert_eq!(
        rig.admission("place-held")["placement"]["phase"],
        "recorded"
    );
    let (_, board) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["board", "--owner", "w1:p1"])
    };
    assert!(
        board["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "hold"
                && r["activity"]
                    .as_str()
                    .unwrap()
                    .contains("place --resume place-held")),
        "{board}"
    );
}

#[test]
fn peer_holds_are_routed_to_their_host_and_cached_when_it_is_unreachable() {
    let rig = Rig::new("hold-peer");
    rig.peer();
    let mut remote = rig.read("remote.json");
    remote["holds"] = json!([{
        "host":"local","resource":"checkout /tmp/peer-held","owner":"request-held",
        "code":"preparation_claim","reason":"matching preparation disposition missing",
        "next_command":"dogsled doctor --host local","command_host":"local",
        "command_argv":["dogsled","doctor","--host","local"]
    }]);
    rig.put("remote.json", &remote);
    rig.ingest_peers();
    let (code, status) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["status"])
    };
    assert_eq!(code, 0, "{status}");
    let hold = status["holds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["resource"] == "checkout /tmp/peer-held")
        .unwrap();
    assert_eq!(hold["host"], "8103");
    assert_eq!(hold["next_command"], "dogsled doctor --host 8103");
    rig.expire_cache();
    rig.script("ssh", "#!/bin/sh\nexit 255\n");
    rig.ingest_peers();
    let (_, status) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["status"])
    };
    let hold = status["holds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["resource"] == "checkout /tmp/peer-held")
        .unwrap();
    assert!(
        hold["reason"]
            .as_str()
            .unwrap()
            .contains("release unproven")
    );
    assert_eq!(hold["next_command"], "dogsled doctor --host 8103");
}

#[test]
fn stop_requests_a_pass_and_the_interval_never_runs_doctor() {
    let (rig, tree) = close_rig("stop-request");
    rig.put_state(
        &["state", "repositories", "--put"],
        &json!([rig.dir.join("home/repo")]),
    );
    serve(&rig);
    serve(&rig);
    assert!(tree.exists());
    assert!(rig.state(&["sweep"]).is_null());
    assert!(!rig.log("herdr.log").contains("workspace list"));
    super::sweep_ownership::record_closed_checkout(&rig, &tree, "stop-child");
    assert_eq!(gate(&rig, "w1:p1"), "");
    assert!(!rig.state(&["sweep-request"]).is_null());
    assert!(rig.state(&["sweep"]).is_null());
    assert!(tree.exists(), "the hook must not remove anything");
    serve(&rig);
    assert!(!tree.exists());
    let report = rig.state(&["sweep"]);
    assert!(
        report["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r.as_str().unwrap().contains(tree.to_str().unwrap()))
    );
    assert!(report["finished_ms"].as_u64().unwrap() >= report["started_ms"].as_u64().unwrap());
    assert!(rig.state(&["sweep-request"]).is_null());
    serve(&rig);
    assert_eq!(rig.state(&["sweep"]), report);
    assert_eq!(rig.state(&["sweeps"]).as_array().unwrap().len(), 1);
    // Successful removals remain visible in status, but never continue an agent turn.
    assert_eq!(gate(&rig, "w1:p1"), "");
    let (_, status) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["status"])
    };
    assert_eq!(status["sweep"]["results"], report["results"]);
}

#[test]
fn failed_survey_is_recorded_in_status_context_and_gate() {
    let rig = Rig::new("stop-failed-survey");
    // Publication does not list workspaces. Only the requested doctor survey fails here.
    rig.script("herdr", r#"#!/bin/sh
case "$*" in
 'machine list --json') printf '[]\n' ;;
 'agent list') printf '{"result":{"agents":[]}}\n' ;;
 'pane list') cat "$RIG/panes.json" ;;
 'pane process-info'*) printf '{"result":{"process_info":{"shell_pid":10,"foreground_processes":[{"pid":10,"name":"zsh","argv":["zsh"]}]}}}\n' ;;
 'workspace list') echo survey-unavailable >&2; exit 1 ;;
 *) exit 2 ;;
esac
"#);
    gate(&rig, "w1:p1");
    assert!(serve(&rig).contains("dogsled sweep: failed:"));
    let (code, status) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["status"])
    };
    assert_eq!(code, 0);
    let failure = status["sweep"]["failures"][0].as_str().unwrap();
    assert!(failure.contains("survey-unavailable"), "{status}");
    assert!(status["sweep"]["finished_ms"].is_u64());
    let human = String::from_utf8(
        {
            let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
            rig.run(&["status"])
        }
        .stdout,
    )
    .unwrap();
    assert!(human.contains("Last cleanup:"));
    assert!(human.contains(failure));
    let brief = String::from_utf8(
        {
            let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
            rig.run(&["status", "--brief"])
        }
        .stdout,
    )
    .unwrap();
    assert!(
        brief.contains("1 failures, 0 repository warnings"),
        "{brief}"
    );
    // No agent created the host, so a host-level failure stays in status and reaches no agent.
    let context = rig
        .cmd(&["hook", "context", "--harness", "pi"])
        .env("HERDR_ENV", "1")
        .env("HERDR_PANE_ID", "w1:p1")
        .output()
        .unwrap();
    let context = String::from_utf8_lossy(&context.stdout);
    assert!(!context.contains("Cleanup at"), "{context}");
    assert_eq!(gate(&rig, "w1:p1"), "");
}

#[test]
fn git_pruned_worktree_whose_directory_remains_is_held_once_and_never_removed() {
    let (rig, tree) = close_rig("stop-pruned-worktree");
    let repo = rig.dir.join("home/repo").canonicalize().unwrap();
    let head = git(&tree, &["rev-parse", "HEAD"]).trim().to_owned();
    rig.put_state(&["state", "repositories", "--put"], &json!([repo]));
    let registration = json!([{"repo":repo,"path":tree,"branch":"feat/x","head":head}]);
    rig.put_state(&["state", "worktrees", "--put"], &registration);
    // The tova case: the `.git` file went missing, so Git marked the worktree prunable, and
    // `git worktree prune` dropped it. The directory and its generated output remain.
    fs::create_dir_all(tree.join("build")).unwrap();
    fs::write(tree.join("build/generated"), "output\n").unwrap();
    fs::remove_file(tree.join(".git")).unwrap();
    git(&repo, &["worktree", "unlock", tree.to_str().unwrap()]);
    git(&repo, &["worktree", "prune"]);
    assert!(!git(&repo, &["worktree", "list"]).contains(".worktrees/x"));

    let publisher = findings_publication(&rig);
    gate(&rig, "w1:p1");
    assert!(!rig.state(&["sweep-request"]).is_null());
    drop(publisher);
    let log = serve(&rig);
    let reason = format!(
        "worktree unregistered by git; directory remains: {}",
        tree.display()
    );
    assert!(log.contains("dogsled sweep: hold:"), "{log}");
    assert!(!log.contains("failed:"), "{log}");
    assert!(tree.join("build/generated").is_file());
    assert_eq!(rig.state(&["worktrees"]), registration);
    let (_, status) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["status"])
    };
    assert_eq!(status["sweep"]["failures"], json!([]), "{status}");
    let hold = &status["sweep"]["unlinked"][0];
    assert_eq!(hold["removable"], false);
    assert_eq!(hold["kind"], "unlinked");
    let detail = hold["detail"].as_str().unwrap();
    assert!(detail.contains(&reason), "{detail}");
    assert!(detail.contains("move or delete the directory yourself"));
    let human = String::from_utf8(
        {
            let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
            rig.run(&["status"])
        }
        .stdout,
    )
    .unwrap();
    assert!(
        human.contains(&format!("hold: {}", tree.display())),
        "{human}"
    );
    let publisher = findings_publication(&rig);
    // Only the agent that launched work into the worktree hears about it.
    assert_eq!(gate(&rig, "w1:p1"), "");
    drop(publisher);
    launched_into(&rig, "creator", "w1:p1", &tree);
    let publisher = findings_publication(&rig);
    assert_eq!(gate(&rig, "w2:p1"), "");
    let message = gate(&rig, "w1:p1");
    assert!(message.contains(&reason), "{message}");
    assert!(message.contains("do not delete it yourself"));
    // The same hold speaks once, and later passes neither fail nor touch the directory.
    assert_eq!(gate(&rig, "w1:p1"), "");
    assert!(!rig.state(&["sweep-request"]).is_null());
    drop(publisher);
    assert!(!serve(&rig).contains("failed:"));
    let publisher = findings_publication(&rig);
    assert_eq!(gate(&rig, "w1:p1"), "");
    assert!(tree.join("build/generated").is_file());

    // The owner checked the directory and deleted it: the next pass drops the registration.
    drop(publisher);
    fs::remove_dir_all(&tree).unwrap();
    let publisher = findings_publication(&rig);
    gate(&rig, "w1:p1");
    assert!(!rig.state(&["sweep-request"]).is_null());
    drop(publisher);
    let log = serve(&rig);
    assert!(!log.contains("failed:"), "{log}");
    assert_eq!(rig.state(&["worktrees"]), json!([]));
}

#[test]
fn missing_configured_repository_stays_in_status_and_does_not_stop_other_cleanup() {
    let (rig, tree) = close_rig("stop-missing-repo");
    let missing = rig.dir.join("gone-repo");
    let repo = rig.dir.join("home/repo");
    rig.put_state(&["state", "repositories", "--put"], &json!([missing, repo]));
    super::sweep_ownership::record_closed_checkout(&rig, &tree, "healthy-child");
    rig.config(&format!("[cleanup]\nrepositories = [{}]\n", json!(missing)));
    gate(&rig, "w1:p1");
    serve(&rig);
    assert!(
        !tree.exists(),
        "one missing repository must not stop cleanup"
    );
    assert_eq!(rig.state(&["repositories"]), json!([repo]));
    assert!(
        fs::read_to_string(rig.dir.join("config.toml"))
            .unwrap()
            .contains(missing.to_str().unwrap())
    );
    // No agent created a configured repository: the warning stays in status only.
    assert_eq!(gate(&rig, "w1:p1"), "");
    let (_, status) = {
        let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
        rig.json(&["status"])
    };
    assert_eq!(status["sweep"]["repositories"][0]["id"], json!(missing));
    let human = String::from_utf8(
        {
            let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
            rig.run(&["status"])
        }
        .stdout,
    )
    .unwrap();
    assert!(human.contains(missing.to_str().unwrap()));
}

#[test]
fn cleanup_failure_report_preserves_worktree_identity_for_notice_routing() {
    let (rig, tree) = close_rig("stop-failure-identity");
    rig.put_state(
        &["state", "repositories", "--put"],
        &json!([rig.dir.join("home/repo")]),
    );
    super::sweep_ownership::record_closed_checkout(&rig, &tree, "failed-child");
    fs::write(rig.dir.join("hook-fails"), "").unwrap();
    gate(&rig, "w1:p1");
    serve(&rig);
    assert!(tree.exists());
    let report = rig.state(&["sweep"]);
    let failed = report["failure_entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|failed| failed["entry"]["id"] == json!(tree))
        .unwrap();
    assert_eq!(failed["entry"]["class"], "worktrees");
    assert_eq!(failed["entry"]["tree"]["path"], json!(tree));
    assert!(
        report["failures"]
            .as_array()
            .unwrap()
            .contains(&failed["detail"])
    );
}

#[test]
fn cleanup_notice_reaches_only_the_agent_that_created_the_work() {
    let rig = Rig::new("cleanup-notice-routing");
    let checkout = rig.dir.join("home/child-checkout");
    let elsewhere = rig.dir.join("home/elsewhere");
    fs::create_dir_all(&checkout).unwrap();
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w1:p1","terminal_id":"operator"},
            {"pane_id":"w2:p1","terminal_id":"unrelated"},
            {"pane_id":"w3:p1","terminal_id":"owner"},
            {"pane_id":"w4:p1","terminal_id":"worker","cwd":checkout}
        ]}}),
    );
    // w3 launched the worker into the checkout. w1 launched w2 and w3 elsewhere, so it created
    // agents but not this work. Dogsled launched none of w1's own work.
    launched_into(&rig, "unrelated", "w1:p1", &elsewhere);
    launched_into(&rig, "owner", "w1:p1", &elsewhere);
    launched_into(&rig, "worker", "w3:p1", &checkout);
    rig.put_items(&json!([
        {"id":"worker","kind":"agent","host":"local","pane":"w4:p1","owner_pane":"w3:p1",
            "name":"worker","created_ms":1,"closed_ms":null}
    ]));
    let entry = json!({"class":"worktrees","id":checkout,"detail":"teardown refused","removable":true,
        "tree":{"repo":rig.dir.join("home/repo"),"path":checkout,"branch":"feat/child"}});
    rig.put_state(&["state", "sweep", "--put"],
        &json!({"started_ms":1,"finished_ms":2,"results":[],
        "failures":["child teardown refused","host survey failed"],
        "failure_entries":[{"entry":entry,"detail":"child teardown refused"}],
        "repositories":[{"class":"repositories","id":"/host/repository","detail":"cannot inspect",
            "removable":false,"tree":null}],"landed_dirty":[],
        "unlinked":[
            {"class":"worktrees","id":checkout,"detail":"held: child checkout unlinked","removable":false,
                "kind":"unlinked","tree":{"repo":rig.dir.join("home/repo"),"path":checkout,"branch":"feat/child"}},
            {"class":"worktrees","id":"/host/orphan","detail":"held: orphan unlinked","removable":false,
                "kind":"unlinked","tree":{"repo":"/host","path":"/host/orphan","branch":"feat/orphan"}}
        ]}),
    );
    let publisher = findings_publication(&rig);
    // Neither a pane Dogsled did not launch, an unrelated child, nor the child working in the
    // checkout created it. None of them hears, and none consumes the owner's history.
    assert_eq!(gate(&rig, "w1:p1"), "");
    assert_eq!(gate(&rig, "w2:p1"), "");
    assert_eq!(gate(&rig, "w4:p1"), "");
    let context = |pane: &str| {
        let out = rig
            .cmd(&["hook", "context", "--harness", "pi"])
            .env("HERDR_ENV", "1")
            .env("HERDR_PANE_ID", pane)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    drop(publisher);
    rig.snapshot("state", now(), 0.0, 8);
    let publisher = findings_publication(&rig);
    assert!(!context("w1:p1").contains("Cleanup:"));
    assert!(context("w3:p1").contains(
        "Cleanup: 1 failures and 1 held worktrees in your work. Run `dogsled status` for details."
    ));
    let owner = gate(&rig, "w3:p1");
    assert!(owner.contains("child teardown refused"), "{owner}");
    assert!(!owner.contains("host survey failed"), "{owner}");
    assert!(!owner.contains("/host/repository"), "{owner}");
    assert!(owner.contains("child checkout unlinked"), "{owner}");
    assert!(!owner.contains("orphan unlinked"), "{owner}");
    assert_eq!(gate(&rig, "w3:p1"), "");
    // After the worker's pane closes, the launch record still names the creator.
    let mut panes = rig.read("panes.json");
    panes["result"]["panes"]
        .as_array_mut()
        .unwrap()
        .retain(|pane| pane["pane_id"] != "w4:p1");
    drop(publisher);
    rig.put("panes.json", &panes);
    let publisher = findings_publication(&rig);
    assert_eq!(gate(&rig, "w1:p1"), "");
    assert_eq!(gate(&rig, "w3:p1"), "");
    drop(publisher);
    rig.state(&["gate", "--delete"]);
    let _publisher = findings_publication(&rig);
    assert!(gate(&rig, "w3:p1").contains("child teardown refused"));
    assert_eq!(gate(&rig, "w1:p1"), "");
}

#[test]
fn landed_dirty_reaches_only_the_agent_that_created_the_worktree() {
    let (rig, tree) = close_rig("stop-landed-dirty");
    let repo = rig.dir.join("home/repo");
    let alias = rig.dir.join("repo-link");
    std::os::unix::fs::symlink(&repo, &alias).unwrap();
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w1:p1","terminal_id":"creator","cwd":alias},
            {"pane_id":"w3:p1","terminal_id":"researcher","cwd":repo}
        ]}}),
    );
    rig.put_state(&["state", "repositories", "--put"], &json!([repo]));
    // The creator recorded the launch through a symlinked path; it still names the worktree.
    launched_into(&rig, "creator", "w1:p1", &alias.join(".worktrees/x"));
    fs::write(tree.join("notes.txt"), "keep this work").unwrap();
    let publisher = findings_publication(&rig);
    gate(&rig, "w1:p1");
    assert!(!rig.state(&["sweep-request"]).is_null());
    drop(publisher);
    serve(&rig);
    let publisher = findings_publication(&rig);
    assert!(tree.exists());
    // An agent in the same repository that created nothing there hears nothing.
    assert_eq!(gate(&rig, "w3:p1"), "");
    let message = gate(&rig, "w1:p1");
    for expected in [
        tree.to_str().unwrap(),
        "feat/x",
        "commits are already in the default branch",
        "notes.txt",
        "For abandoned work",
        "dogsled close <pane>",
        "save a verified recovery",
        "not merges or task completion",
        "Unsupported content remains",
        "Never use `git worktree remove --force`, `git clean`, or `rm -rf`",
    ] {
        assert!(message.contains(expected), "{expected}: {message}");
    }
    assert_eq!(gate(&rig, "w1:p1"), "");
    // A pane that later works inside the worktree did not create it either.
    let mut panes = rig.read("panes.json");
    panes["result"]["panes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"pane_id":"w4:p1","terminal_id":"linked","cwd":tree}));
    drop(publisher);
    rig.put("panes.json", &panes);
    let _publisher = findings_publication(&rig);
    assert_eq!(gate(&rig, "w4:p1"), "");
    let report = rig.state(&["sweep"]);
    assert_eq!(report["landed_dirty"][0]["kind"], "landed_dirty");
    assert_eq!(report["landed_dirty"][0]["removable"], false);
}

#[test]
fn claude_and_codex_stop_deliver_cleanup_and_request_the_next_pass() {
    let rig = Rig::new("stop-inbox-cleanup");
    rig.put(
        "agents.json",
        &json!({"result":{"agents":[
            {"pane_id":"w1:p1","agent":"claude","agent_status":"idle","terminal_id":"term_owner"},
            {"pane_id":"w2:p1","agent":"codex","agent_status":"idle","terminal_id":"term_child"}
        ]}}),
    );
    let owner = rig.dir.join("home/owner-tree");
    let child = rig.dir.join("home/child-tree");
    launched_into(&rig, "owner-work", "w1:p1", &owner);
    launched_into(&rig, "child-work", "w2:p1", &child);
    failed_pass(
        &rig,
        &[
            (&owner, "survey unavailable: w1:p1"),
            (&child, "survey unavailable: w2:p1"),
        ],
    );
    let _publisher = findings_publication(&rig);
    for (harness, pane) in [("claude", "w1:p1"), ("codex", "w2:p1")] {
        let run = || {
            rig.cmd(&["hook", "inbox", "--harness", harness, "--event", "Stop"])
                .env("HERDR_ENV", "1")
                .env("HERDR_PANE_ID", pane)
                .output()
                .unwrap()
        };
        let out = run();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(value["decision"], "block");
        let reason = value["reason"].as_str().unwrap();
        assert!(
            reason.contains(&format!("survey unavailable: {pane}")),
            "{reason}"
        );
        assert_eq!(reason.matches("survey unavailable").count(), 1, "{reason}");
        assert!(!rig.state(&["sweep-request"]).is_null());
        assert_eq!(run().stdout, [] as [u8; 0]);
    }
}

/// The service the test owns. The guard kills the service and the process group it leads,
/// and reaps the service, so no service outlives its test.
struct Service(#[allow(dead_code)] Owned);

/// Wait for the service with no time claim. A loaded host can take seconds to start it.
fn until(check: impl Fn() -> bool) {
    until_before(Instant::now() + PROCESS_DEADLINE, check);
}

fn until_before(deadline: Instant, check: impl Fn() -> bool) {
    while !check() {
        assert!(
            Instant::now() < deadline,
            "service did not respond before {deadline:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn stop_wakes_the_service_without_waiting_for_the_publication_interval() {
    let rig = Rig::new("stop-wakeup");
    // Keep the real private directory, but address the socket relative to it.
    // macOS temporary-directory prefixes can exceed sockaddr_un's path limit.
    let command = |args: &[&str]| {
        let mut cmd = rig.cmd(args);
        cmd.current_dir(&rig.dir).env("DOGSLED_STATE", "state");
        cmd
    };
    let request = || {
        let out = command(&["hook", "gate"])
            .env("HERDR_ENV", "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let interval = Duration::from_secs(3600);
    let mut service = command(&["serve", "--interval", &interval.as_secs().to_string()]);
    service.stdout(Stdio::null()).stderr(Stdio::null());
    // No interval pass can run before this, so a sweep before it came from the wake.
    let next_interval = Instant::now() + interval;
    let _service = Service(Owned::spawn(&mut service));
    let until = |check: &dyn Fn() -> bool| until_before(next_interval, check);
    until(&|| !rig.state(&["host"]).is_null());
    assert!(
        fs::metadata(rig.dir.join("state/sweep.sock"))
            .unwrap()
            .file_type()
            .is_socket()
    );
    assert!(rig.state(&["sweep"]).is_null());
    request();
    until(&|| !rig.state(&["sweep"]).is_null());
    until(&|| rig.state(&["sweep-request"]).is_null());
    let first = rig.state(&["sweep"]);
    request();
    until(&|| rig.state(&["sweep"]) != first);
}

#[test]
fn long_state_path_without_a_socket_still_consumes_stop_requests() {
    let rig = Rig::new("stop-long-path");
    let state = rig
        .dir
        .join("state")
        .join("long-state-directory-".repeat(8));
    fs::create_dir_all(&state).unwrap();
    let journal_path = rig.dir.join("service.log");
    let journal = fs::File::create(&journal_path).unwrap();
    let mut service = rig.cmd(&["serve", "--interval", "1"]);
    service
        .env("DOGSLED_STATE", &state)
        .stdout(Stdio::null())
        .stderr(journal);
    let _service = Service(Owned::spawn(&mut service));
    until(|| !rig.host_at(state.to_str().unwrap()).is_null());
    assert!(!state.join("sweep.sock").exists());
    assert!(rig.state_at(state.to_str().unwrap(), &["sweep"]).is_null());
    assert!(
        fs::read_to_string(&journal_path)
            .unwrap()
            .contains("cleanup wake socket unavailable")
    );
    // Requests arrive after startup, and again after a completed pass. Neither can rely
    // on the socket or on service restart to reach the worker.
    for count in 1..=2 {
        let out = rig
            .cmd(&["hook", "gate"])
            .env("HERDR_ENV", "1")
            .env("DOGSLED_STATE", &state)
            .output()
            .unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("cleanup request failed"));
        until(|| {
            !rig.state_at(state.to_str().unwrap(), &["sweep"]).is_null()
                && rig
                    .state_at(state.to_str().unwrap(), &["sweep-request"])
                    .is_null()
        });
        assert_eq!(
            rig.state_at(state.to_str().unwrap(), &["sweeps"])
                .as_array()
                .unwrap()
                .len(),
            count
        );
    }
}

#[test]
fn long_state_path_keeps_collecting_with_a_private_observation_endpoint() {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
    let rig = Rig::short("observation-long-path");
    let runtime = rig.dir.join("runtime");
    fs::create_dir(&runtime).unwrap();
    let state = rig
        .dir
        .join("state")
        .join("long-state-directory-".repeat(8));
    fs::create_dir_all(&state).unwrap();
    let journal_path = rig.dir.join("service.log");
    let journal = fs::File::create(&journal_path).unwrap();
    let mut service = rig.cmd(&["serve", "--interval", "1"]);
    service
        .env("DOGSLED_STATE", &state)
        .env("XDG_RUNTIME_DIR", &runtime)
        .stdout(Stdio::null())
        .stderr(journal);
    let _service = Service(Owned::spawn(&mut service));
    until(|| !rig.host_at(state.to_str().unwrap()).is_null());
    let sampled = rig.host_at(state.to_str().unwrap())["sampled_ms"]
        .as_u64()
        .unwrap();
    until(|| {
        rig.host_at(state.to_str().unwrap())["sampled_ms"]
            .as_u64()
            .is_some_and(|next| next > sampled)
    });
    let journal = fs::read_to_string(&journal_path).unwrap();
    assert_eq!(
        journal.matches("observation socket unavailable:").count(),
        0
    );
    assert!(state.join("observation.lock").is_file());
    assert!(!state.join("observation.sock").exists());
    let private = runtime.join("dogsled");
    let metadata = fs::symlink_metadata(&private).unwrap();
    assert!(metadata.is_dir());
    assert_eq!(metadata.uid(), nix::unistd::geteuid().as_raw());
    assert_eq!(metadata.permissions().mode() & 0o7777, 0o700);
    assert!(
        fs::read_dir(&private).unwrap().any(|entry| entry
            .unwrap()
            .file_type()
            .unwrap()
            .is_socket())
    );
    let out = rig
        .cmd(&["observation", "current"])
        .env("DOGSLED_STATE", &state)
        .env("XDG_RUNTIME_DIR", &runtime)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(serde_json::from_slice::<Value>(&out.stdout).unwrap()["revision"].is_u64());
}

#[test]
fn unsafe_observation_runtime_directory_is_refused_without_following_it() {
    for case in ["mode", "symlink"] {
        let rig = Rig::short(&format!("unsafe-runtime-{case}"));
        let state = rig
            .dir
            .join("state")
            .join("long-state-directory-".repeat(8));
        fs::create_dir_all(&state).unwrap();
        let runtime = rig.dir.join("runtime");
        fs::create_dir(&runtime).unwrap();
        let private = runtime.join("dogsled");
        let target = rig.dir.join("target");
        fs::create_dir(&target).unwrap();
        if case == "mode" {
            fs::create_dir(&private).unwrap();
            fs::set_permissions(&private, fs::Permissions::from_mode(0o755)).unwrap();
        } else {
            std::os::unix::fs::symlink(&target, &private).unwrap();
        }
        let out = rig
            .cmd(&["serve", "--once"])
            .env("DOGSLED_STATE", &state)
            .env("XDG_RUNTIME_DIR", &runtime)
            .output()
            .unwrap();
        assert!(!out.status.success(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("owned, non-symlink directory with mode 0700"),
            "{out:?}"
        );
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        if case == "mode" {
            assert_eq!(
                fs::symlink_metadata(&private).unwrap().permissions().mode() & 0o7777,
                0o755
            );
        } else {
            assert_eq!(fs::read_link(&private).unwrap(), target);
        }
    }
}

#[test]
fn request_write_failure_warns_without_losing_gate_or_inbox_delivery() {
    for harness in ["pi", "claude", "codex"] {
        let rig = Rig::new(&format!("stop-write-failure-{harness}"));
        rig.put(
            "agents.json",
            &json!({"result":{"agents":[
                {"pane_id":"w1:p1","agent":harness,"agent_status":"idle","terminal_id":"term_owner"}
            ]}}),
        );
        let tree = rig.dir.join("home/owned-tree");
        launched_into(&rig, "owned", "w1:p1", &tree);
        failed_pass(&rig, &[(&tree, "previous survey failed")]);
        if harness != "pi" {
            rig.snapshot("state", now(), 0.0, 8);
            let mut snapshot = rig.host();
            snapshot["probe"]["agent_panes"][0]["terminal_id"] = json!("term_owner");
            rig.put_host(&snapshot);
            let publisher = findings_publication(&rig);
            let registered = rig
                .cmd(&[
                    "hook",
                    "inbox",
                    "--harness",
                    harness,
                    "--event",
                    "UserPromptSubmit",
                ])
                .env("HERDR_ENV", "1")
                .output()
                .unwrap();
            assert!(registered.status.success());
            assert_eq!(
                rig.json(&["send", "w1:p1", "--message", "inbox delivery survives"])
                    .0,
                0
            );
            drop(publisher);
        }
        // A failed request insert leaves inbox, report, and gate tables writable.
        rig.fault_host_store("sweep-request", true);
        let _publisher = findings_publication(&rig);
        let args = if harness == "pi" {
            vec!["hook", "gate"]
        } else {
            vec!["hook", "inbox", "--harness", harness, "--event", "Stop"]
        };
        let out = rig.cmd(&args).env("HERDR_ENV", "1").output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("cleanup request failed"));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("previous survey failed"), "{harness}: {text}");
        if harness != "pi" {
            let output: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(output["decision"], "block");
            assert!(text.contains("inbox delivery survives"));
            assert_eq!(rig.inbox("term_owner")[0]["state"], "delivered");
        }
        let repeated = rig.cmd(&args).env("HERDR_ENV", "1").output().unwrap();
        assert_eq!(repeated.stdout, [] as [u8; 0]);
    }
}

#[test]
fn pass_history_keeps_only_seven_days_including_the_boundary() {
    let rig = Rig::new("stop-history-window");
    let week = 7 * 24 * 60 * 60 * 1000u64;
    for time in [1, 2, week + 1, week + 2] {
        fs::write(rig.dir.join("clock"), time.to_string()).unwrap();
        gate(&rig, "w1:p1");
        serve(&rig);
    }
    let reports = rig.state(&["sweeps"]);
    assert_eq!(
        reports
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["ts_ms"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [2, week + 1, week + 2]
    );
    let latest = rig.state(&["sweep"]);
    assert_eq!(latest["ts_ms"], latest["finished_ms"]);
    assert_eq!(latest["ts_ms"], week + 2);
}

/// The service's retention pass runs on its own. A Stop request needs no doctor run and
/// no cleanup pass: the timer expires the job records whose windows passed.
#[test]
fn the_service_retention_pass_expires_old_job_records_without_a_doctor_run() {
    let rig = Rig::new("stop-retention-pass");
    let ended = 1;
    fs::create_dir_all(rig.dir.join("state/jobs")).unwrap();
    let job = json!({"id":"old","cmd":["true"],"cwd":rig.dir.join("home"),"host":"local","owner":"w1:p1",
        "pane":"w2:p1","state":"idle","exit":0,"signal":null,"reason":null,
        "started_ms":ended,"ended_ms":ended,"timeout_ms":null,"idle_timeout_ms":null});
    rig.put_job("old", &job);
    fs::write(rig.dir.join("state/jobs/old.log"), "the output\n").unwrap();
    // 40 days later the pass removes the record and its log.
    fs::write(
        rig.dir.join("clock"),
        (ended + 40u64 * 86_400_000).to_string(),
    )
    .unwrap();
    serve(&rig);
    assert!(rig.job("old").is_null());
    assert!(!rig.dir.join("state/jobs/old.log").exists());
}
