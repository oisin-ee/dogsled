use super::close::git;
use super::mcp::Client;
use super::*;

fn serve_once(rig: &Rig) {
    rig.config(
        "free_core_fraction_min = 0
reservation_load = 0
memory_reserve_bytes = 0
disk_free_min_percent = 0
",
    );
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    assert!(out.status.success(), "{out:?}");
}

fn spawn(client: &mut Client) -> Value {
    let (result, failed) =
        client.call("spawn", &json!({"name":"worker","task":"Review the diff."}));
    assert!(!failed, "{result}");
    assert_eq!(result["queued"], true, "{result}");
    result
}

fn id(result: &Value) -> &str {
    result["id"].as_str().unwrap()
}

fn ticket(result: &Value) -> &str {
    result["ticket"].as_str().unwrap()
}

#[test]
fn queued_run_and_spawn_keep_the_same_address_after_admission() {
    let rig = Rig::short("address-queue");
    rig.script(
        "herdr",
        &HERDR_SCRIPT.replace(
            "  'pane close '*",
            "  'pane read '*) printf 'worker output\n' ;;
  'pane close '*",
        ),
    );
    rig.snapshot("state", now(), 9999.0, 1);
    let publisher = observation::resolved(&rig);
    let mut client = Client::start(&rig);
    let child = spawn(&mut client);
    let (job, failed) = client.call("run", &json!({"cmd":["echo","job output"]}));
    assert!(!failed, "{job}");
    assert_eq!(job["queued"], true, "{job}");
    for result in [&child, &job] {
        let saved = rig
            .tickets()
            .as_array()
            .unwrap()
            .iter()
            .find(|saved| saved["id"] == result["ticket"])
            .unwrap()
            .clone();
        assert_eq!(result["id"], saved["request"]["id"]);
        let (code, queued) = rig.json(&["read", id(result)]);
        assert_eq!(code, 0, "{queued}");
        assert_eq!(queued["id"], result["id"]);
        assert_eq!(queued["ticket"], result["ticket"]);
        assert_eq!(queued["state"], "queued");
        assert_eq!(rig.json(&["read", ticket(result)]), (0, queued));
    }
    drop(publisher);
    serve_once(&rig);
    for (result, kind) in [(&child, "agent"), (&job, "job")] {
        let (code, read) = rig.json(&["read", id(result)]);
        assert_eq!(code, 0, "{read}");
        assert_eq!(read["kind"], kind, "{read}");
        assert_eq!(read["closed"], false, "{read}");
        assert_eq!(read["pane"], "w2:p1");
        assert_eq!(rig.json(&["read", ticket(result)]).1["pane"], read["pane"]);
    }
}

#[test]
fn cancel_uses_the_request_id_and_close_and_drop_use_the_ticket() {
    let rig = Rig::short("address-cancel-drop");
    let mut client = Client::start(&rig);
    let queued = spawn(&mut client);
    let (cancelled, failed) = client.call("cancel", &json!({"id":id(&queued)}));
    assert!(!failed, "{cancelled}");
    assert_eq!(cancelled["cancelled"], queued["ticket"]);
    assert_eq!(rig.tickets()[0]["state"], "cancelled");
    let (code, read) = rig.json(&["read", id(&queued)]);
    assert_eq!(code, 2, "{read}");
    assert_eq!(read["error"], "cancelled");

    let child = spawn(&mut client);
    let repo = rig.dir.join("home/repo");
    let origin = rig.dir.join("origin.git");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
    git(&repo, &["branch", "feat/x"]);
    git(
        &repo,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        &repo,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&repo, &["push", "-q", "origin", "main", "feat/x"]);
    git(&repo, &["remote", "set-head", "origin", "main"]);
    rig.put_items(&json!([{
        "id":child["id"],"kind":"agent","host":"local","pane":"w2:p1",
        "owner_pane":"w1:p1","name":"worker","created_ms":1,"closed_ms":2,
        "branch":{"repo":repo,"name":"feat/x","ahead":0,"landed":false}
    }]));
    let (code, closed) = rig.json(&["close", ticket(&child)]);
    assert_eq!(code, 0, "{closed}");
    let (code, dropped) = rig.json(&["drop", ticket(&child)]);
    assert_eq!(code, 0, "{dropped}");
    assert_eq!(dropped["branch"], "feat/x");
    assert_eq!(git(&repo, &["branch", "--list", "feat/x"]), "");
    assert_eq!(
        git(&repo, &["ls-remote", "origin", "refs/heads/feat/x"]),
        ""
    );
}

fn live_agents(rig: &Rig, state: &str, pane: &str, terminal: &str, name: &str) {
    rig.put(
        "agents.json",
        &json!({"result":{"agents":[
            {"pane_id":pane,"agent":"pi","agent_status":"idle","name":name,"terminal_id":terminal}
        ]}}),
    );
    rig.put_host_at(
        state,
        &json!({"sampled_ms":now(),"probe":{"host":"local","label":"local",
        "load1":0.0,"cores":8,"memory":{"used_bytes":0,"total_bytes":1},"disk_free_percent":50.0,
        "agents":{"total":1,"by_status":{}},"agent_panes":[{"pane":pane,"agent":"pi","state":"idle",
            "name":name,"terminal_id":terminal}],"reservations":[],"panes":[]}}),
    );
}

fn claim(rig: &Rig, pane: &str, state: &str) -> Value {
    let out = rig
        .cmd(&["inbox", "claim", "--harness", "pi", "--json"])
        .env("HERDR_PANE_ID", pane)
        .env("DOGSLED_STATE", rig.dir.join(state))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn send_by_id_refuses_a_replacement_terminal() {
    let rig = Rig::short("address-send");
    // Admission needs a CPU sample of the local host.
    rig.snapshot("state", now(), 0.0, 8);
    let mut client = Client::start(&rig);
    let child = spawn(&mut client);
    serve_once(&rig);
    let progress = rig.launch_progress(id(&child));
    assert_eq!(progress["confirmed"], true, "{progress}");
    assert_eq!(progress["terminal"], "term_child");
    live_agents(&rig, "state", "w2:p1", "term_child", "worker");
    assert_eq!(claim(&rig, "w2:p1", "state"), json!([]));
    let (code, sent) = rig.json(&["send", id(&child), "--message", "for the original"]);
    assert_eq!(code, 0, "{sent}");
    assert_eq!(claim(&rig, "w2:p1", "state")[0]["text"], "for the original");

    live_agents(&rig, "state", "w2:p1", "term_replacement", "worker");
    assert_eq!(claim(&rig, "w2:p1", "state"), json!([]));
    let (code, refused) = rig.json(&[
        "send",
        ticket(&child),
        "--message",
        "not for the replacement",
    ]);
    assert_eq!(code, 2, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("pane w2:p1 with --host local"),
        "{refused}"
    );
    assert_eq!(claim(&rig, "w2:p1", "state"), json!([]));
}

#[test]
fn send_by_lead_id_reaches_the_lead() {
    let rig = Rig::new("address-lead");
    live_agents(&rig, "state", "w2:p1", "term_lead", "readable-name");
    rig.database()
        .execute(
            "INSERT INTO leads (id, name, repository_path, repository_origin,
          repository_relative, repository_working_root, prompt, validity_version,
          validity_created_ms, created_ms, phase, pane, terminal, workspace, updated_ms)
         VALUES ('x', 'readable-name', ?1, 'https://example.org/repo.git', 'repo', ?1, 'first',
          1, 1, 1, 'ready', 'w2:p1', 'term_lead', 'w2', 1)",
            [rig.dir.display().to_string()],
        )
        .unwrap();
    assert_eq!(claim(&rig, "w2:p1", "state"), json!([]));
    let (code, sent) = rig.json(&["send", "lead-x", "--message", "for the lead"]);
    assert_eq!(code, 0, "{sent}");
    assert_eq!(claim(&rig, "w2:p1", "state")[0]["text"], "for the lead");
}

#[test]
fn peer_transfer_by_id_refuses_a_replacement_without_storing_files() {
    let rig = Rig::short("address-peer");
    // Admission needs a CPU sample of the local host.
    rig.snapshot("state", now(), 0.0, 8);
    let mut client = Client::start(&rig);
    let child = spawn(&mut client);
    serve_once(&rig);
    let mut progress = rig.launch_progress(id(&child));
    assert_eq!(progress["confirmed"], true, "{progress}");
    // The issuing host holds the item, but only the execution host holds launch proof.
    let mut items = rig.items();
    let item = items
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|item| item["id"] == child["id"])
        .unwrap();
    item["host"] = json!("8103");
    rig.put_items(&items);
    progress["request"]["host"] = json!("8103");
    rig.put_peer_launch_record(id(&child), "progress", &progress);
    live_agents(&rig, "peer-state", "w2:p1", "term_replacement", "worker");
    assert_eq!(claim(&rig, "w2:p1", "peer-state"), json!([]));

    let publisher = observation::resolved(&rig);
    let (_, mut frame) = rig.json(&["observation", "current"]);
    drop(publisher);
    let mut peer = frame["views"]["hosts"]["data"][0].clone();
    peer["id"] = json!("8103");
    peer["label"] = json!("netcup");
    peer["target"] = json!("peer-host");
    peer["headroom"]["host"] = json!("8103");
    peer["probe"]["agent_panes"] = json!([{"pane":"w2:p1","agent":"pi","state":"idle",
        "name":"worker","terminal_id":"term_replacement"}]);
    frame["views"]["hosts"]["data"]
        .as_array_mut()
        .unwrap()
        .push(peer);
    let _publisher = observation::Supplied::start(&rig, frame);
    let (code, snapshot) = rig.json(&["host", "snapshot"]);
    assert_eq!(code, 0, "{snapshot}");
    rig.put("peer-snapshot.json", &snapshot);
    rig.config(
        "remote_command = []
",
    );
    rig.script(
        "ssh",
        r#"#!/bin/sh
printf '%s
' "$*" >> "$RIG/ssh.log"
for remote do :; done
case "$remote" in
  *'host snapshot'*) cat "$RIG/peer-snapshot.json" ;;
  *'host transfer-put --input -'*)
    env -u HERDR_PANE_ID DOGSLED_STATE="$RIG/peer-state" sh -c '"$DOGSLED_BIN" '"$remote" ;;
  *) exit 97 ;;
esac
"#,
    );
    let file = rig.dir.join("note.txt");
    fs::write(
        &file,
        "A note for the original terminal.
",
    )
    .unwrap();
    let (code, refused) = rig.json(&[
        "transfer",
        "send",
        id(&child),
        "--files",
        file.to_str().unwrap(),
    ]);
    assert_eq!(code, 2, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("pane w2:p1 with --host netcup"),
        "{refused}"
    );
    assert!(rig.log("ssh.log").contains("--launch"));
    assert_eq!(
        fs::read_dir(rig.dir.join("peer-state/transfers")).map_or(0, Iterator::count),
        0
    );
    assert_eq!(claim(&rig, "w2:p1", "peer-state"), json!([]));
}
