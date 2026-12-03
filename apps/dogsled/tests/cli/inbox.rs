use super::*;

/// Herdr's agent list and this host's snapshot, both with terminal ids.
fn agents(rig: &Rig, state: &str, panes: &[(&str, &str, &str)]) {
    let listed: Vec<Value> = panes
        .iter()
        .map(|(pane, terminal, name)| {
            json!({"pane_id":pane,"agent":"pi","agent_status":"idle","name":name,"terminal_id":terminal})
        })
        .collect();
    let published: Vec<Value> = panes
        .iter()
        .map(|(pane, terminal, name)| {
            json!({"pane":pane,"agent":"pi","state":"idle","name":name,"transcript":null,
                "transcript_modified":null,"terminal_id":terminal})
        })
        .collect();
    rig.put("agents.json", &json!({"result":{"agents":listed}}));
    fs::create_dir_all(rig.dir.join(state)).unwrap();
    rig.put_host_at(
        state,
        &json!({"sampled_ms":now(),"probe":{"host":"local","label":"local","load1":0.0,"cores":8,
            "memory":{"used_bytes":0,"total_bytes":1},"disk_free_percent":50.0,
            "agents":{"total":panes.len(),"by_status":{}},"agent_panes":published,
            "reservations":[],"panes":[]}}),
    );
}

fn as_pane(rig: &Rig, pane: &str, args: &[&str]) -> (i32, Value) {
    let out = rig
        .cmd(args)
        .arg("--json")
        .env("HERDR_PANE_ID", pane)
        .output()
        .unwrap();
    let value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.code().unwrap(), value)
}

/// The custody record of `item`, held by `pane` in `session`.
fn custody(item: &str, pane: &str, session: Option<&str>) -> Value {
    json!({
        "item": item,
        "host": "local",
        "owner_pane": "w1:p2",
        "owner_session": "origin-session",
        "custodian_pane": pane,
        "custodian_session": session,
        "revision": 1,
        "claims": [],
    })
}

/// One `serve --once` pass. It must succeed; its stderr is the journal.
fn serve(rig: &Rig) -> String {
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    let journal = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{journal}");
    assert!(!journal.contains("dogsled service lane "), "{journal}");
    journal
}

#[test]
fn send_reaches_only_a_registered_reader_and_ack_ends_redelivery() {
    let rig = Rig::new("inbox-local");
    agents(
        &rig,
        "state",
        &[
            ("w1:p1", "term_lead", "lead"),
            ("w1:p2", "term_work", "worker"),
        ],
    );
    let _publisher = super::observation::resolved(&rig);
    // No reader yet: nothing is stored, and the sender hears why.
    let (code, refused) = rig.json(&["send", "worker", "--message", "hi"]);
    assert_eq!(code, 2);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("no dogsled inbox reader"),
        "{refused}"
    );
    let (code, claimed) = as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    assert_eq!((code, claimed), (0, json!([])));
    let (code, sent) = rig.json(&["send", "worker", "--message", "please review"]);
    assert_eq!(code, 0, "{sent}");
    assert_eq!(sent["pane"], "w1:p2");
    assert_eq!(sent["from"]["pane"], "w1:p1");
    assert_eq!(sent["from"]["name"], "lead");
    assert_eq!(sent["from"]["terminal"], "term_lead");
    let (_, claimed) = as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    assert_eq!(claimed.as_array().unwrap().len(), 1);
    assert_eq!(claimed[0]["text"], "please review");
    assert_eq!(claimed[0]["state"], "claimed");
    // The reader shows `message`; the sender and kind come from dogsled, not the harness.
    assert_eq!(
        claimed[0]["message"],
        "dogsled message from lead (w1:p1 on ".to_owned()
            + sent["from"]["host"].as_str().unwrap()
            + "):\nplease review"
    );
    assert!(
        claimed[0]["sender"]
            .as_str()
            .unwrap()
            .starts_with("lead (w1:p1 on ")
    );
    let (_, path) = as_pane(&rig, "w1:p2", &["inbox", "path"]);
    assert_eq!(path["file"], "inbox.signal");
    // The send rewrote the signal after its commit.
    assert!(
        std::path::Path::new(path["dir"].as_str().unwrap())
            .join("inbox.signal")
            .is_file()
    );
    // The lease holds the record while the reader shows it.
    let (_, again) = as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    assert_eq!(again, json!([]));
    let id = claimed[0]["id"].as_str().unwrap();
    let (code, acked) = as_pane(&rig, "w1:p2", &["inbox", "ack", id]);
    assert_eq!((code, acked), (0, json!({"acked":1})));
    let (_, listing) = as_pane(&rig, "w1:p2", &["inbox", "list"]);
    assert_eq!(listing["received"][0]["state"], "delivered");
    // The panel shows these lines as they are; dogsled owns the state wording.
    assert_eq!(listing["lines"][0]["direction"], "received");
    assert_eq!(listing["lines"][0]["state"], "delivered");
    assert_eq!(listing["lines"][0]["summary"], "please review");
    assert_eq!(listing["lines"][0]["open"], false);
    let (_, listing) = rig.json(&["inbox", "list"]);
    assert_eq!(listing["sent"][0]["id"], id);
    // Nothing typed into any pane.
    assert!(!rig.log("herdr.log").contains("agent prompt"));
}

#[test]
fn an_empty_claim_does_not_wait_for_the_done_lock() {
    let rig = Rig::new("inbox-quiet-claim");
    agents(&rig, "state", &[("w1:p2", "term_work", "worker")]);
    // The first claim registers the reader, so it takes the guarded path.
    let (code, claimed) = as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    assert_eq!((code, claimed), (0, json!([])));
    let done = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(rig.dir.join("state/done.lock"))
        .unwrap();
    done.try_lock().unwrap();
    let claim = || {
        rig.cmd(&[
            "inbox",
            "claim",
            "--harness",
            "pi",
            "--json",
            "--budget-ms",
            "300",
        ])
        .env("HERDR_PANE_ID", "w1:p2")
        .output()
        .unwrap()
    };
    let out = claim();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        json!([])
    );
    // A claim that takes a record still holds the lock that serializes it with done.
    let record = json!([{"id":"r1","terminal":"term_work","pane":"w1:p2","from":{"host":"local"},
        "kind":"message","text":"hi","created_ms":1,"state":"pending","attempts":0,"next_ms":0}]);
    let mut put = rig.cmd(&["state", "inbox", "term_work", "--put"]);
    put.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null());
    let mut child = put.spawn().unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), &record).unwrap();
    assert!(child.wait().unwrap().success());
    let out = claim();
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("done.lock"),
        "{out:?}"
    );
    done.unlock().unwrap();
    let (_, claimed) = as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    assert_eq!(claimed[0]["id"], "r1");
}

#[test]
fn inbox_signal_wakes_a_reader_for_a_new_record_but_not_for_other_writes() {
    let rig = Rig::new("inbox-db-watch");
    agents(&rig, "state", &[("w1:p2", "term_work", "worker")]);
    as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    let (code, path) = as_pane(&rig, "w1:p2", &["inbox", "path"]);
    assert_eq!(code, 0, "{path}");
    let script = r"
const assert = require('node:assert/strict');
const { watch } = require('node:fs');
const { execFile } = require('node:child_process');
const [directory, file, binary] = process.argv.slice(1);
function command(args, input) {
    return new Promise((resolve, reject) => {
        const child = execFile(binary, args, { env: { ...process.env, DOGSLED_STATE: directory } },
            (error, stdout, stderr) => error ? reject(new Error(stderr || error.message)) : resolve(stdout));
        child.stdin.on('error', reject);
        child.stdin.end(input);
    });
}
(async () => {
    const events = [];
    let wake;
    const awakened = new Promise(resolve => { wake = resolve; });
    const watcher = watch(directory, (event, name) => {
        if (name === file) { events.push(event); wake(); }
    });
    try {
        await command(['state', 'inbox', 'term_work']);
        await command(['state', 'inbox-reader', 'term_work', '--put'],
            JSON.stringify({ harness: 'pi', pane: 'w1:p2', registered_ms: 2 }));
        await new Promise(resolve => setImmediate(resolve));
        assert.deepEqual(events, [], 'a read or another write must not trigger another inbox claim');
        const record = { id: 'wake', terminal: 'term_work', pane: 'w1:p2',
            from: { host: 'local' }, kind: 'message', text: 'wake the reader',
            created_ms: 1, state: 'pending', attempts: 0, next_ms: 0 };
        await Promise.all([awakened, command(['state', 'inbox', 'term_work', '--put'], JSON.stringify([record]))]);
        assert.ok(events.length > 0, 'a new pending record must wake the reader');
        const received = JSON.parse(await command(['state', 'inbox', 'term_work']));
        assert.equal(received[0].id, 'wake');
    } finally { watcher.close(); }
})().catch(error => { console.error(error); process.exitCode = 1; });
";
    let mut command = Command::new("node");
    command
        .arg("-e")
        .arg(script)
        .arg(path["dir"].as_str().unwrap())
        .arg(path["file"].as_str().unwrap())
        .arg(env!("CARGO_BIN_EXE_dogsled"));
    assert!(Owned::spawn(&mut command).wait().success());
}

#[test]
fn remote_put_goes_through_ssh_and_a_remote_failure_returns_to_the_sender() {
    let rig = Rig::new("inbox-remote");
    rig.peer();
    rig.config(&format!(
        "remote_command = ['{}']\n",
        env!("CARGO_BIN_EXE_dogsled")
    ));
    // The peer runs the real binary against its own state directory.
    rig.script(
        "ssh",
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$RIG/ssh.log"
# The remote command is the last argument, after any connection options.
for remote do :; done
case "$remote" in
  *'host snapshot'*) cat "$RIG/remote.json" ;;
  *) DOGSLED_STATE="$RIG/remote-state" RIG_AGENTS="$RIG/remote-agents.json" sh -c "$remote" ;;
esac
"#,
    );
    agents(&rig, "remote-state", &[("w9:p1", "term_far", "far")]);
    rig.put("remote-agents.json", &rig.read("agents.json"));
    let remote = rig.host_at("remote-state");
    rig.put("remote.json", &remote);
    agents(&rig, "state", &[("w1:p1", "term_lead", "lead")]);
    rig.ingest_peers();
    let publisher = super::observation::resolved(&rig);

    let (code, refused) = rig.json(&["send", "far", "--message", "hi"]);
    assert_eq!(code, 2);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("no dogsled inbox reader"),
        "{refused}"
    );
    drop(publisher);
    rig.put_remote_state(
        &["state", "inbox-reader", "term_far", "--put"],
        &json!({"harness":"pi","pane":"w9:p1","registered_ms":1}),
    );
    let publisher = super::observation::resolved(&rig);
    let (code, sent) = rig.json(&["send", "far", "--host", "netcup", "--message", "it's done"]);
    assert_eq!(code, 0, "{sent}");
    assert_eq!(sent["host_label"], "netcup");
    let stored = rig.remote_inbox("term_far");
    assert_eq!(stored[0]["text"], "it's done");
    assert_eq!(stored[0]["from"]["pane"], "w1:p1");
    assert!(rig.log("ssh.log").contains("host inbox-put --record"));

    // The sender reads its own inbox, so it can hear of the failure.
    as_pane(&rig, "w1:p1", &["inbox", "claim", "--harness", "pi"]);
    // The far terminal ends; its host fails the record on its next pass.
    let mut records = stored;
    records[0]["state"] = json!("failed");
    records[0]["reason"] = json!("its terminal is gone");
    records[0]["done_ms"] = json!(now());
    drop(publisher);
    rig.put_remote_state(&["state", "inbox", "term_far", "--put"], &records);
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(rig.log("ssh.log").contains("host inbox-state term_far"));
    let (_, claimed) = as_pane(&rig, "w1:p1", &["inbox", "claim", "--harness", "pi"]);
    assert_eq!(claimed[0]["kind"], "failed", "{claimed}");
    assert!(
        claimed[0]["text"]
            .as_str()
            .unwrap()
            .contains("to far (w9:p1 on netcup) was not delivered: its terminal is gone")
    );
    let (_, listing) = rig.json(&["inbox", "list"]);
    assert_eq!(listing["sent"][0]["state"], "failed");
}

#[test]
fn a_peer_failure_carrying_a_token_reaches_no_output_or_state_file() {
    const TOKEN: &str = "ghp_SECRETTOKEN123";
    let rig = Rig::new("inbox-remote-token");
    rig.peer();
    rig.config(&format!(
        "remote_command = ['{}']\n",
        env!("CARGO_BIN_EXE_dogsled")
    ));
    rig.script(
        "ssh",
        &format!(
            r#"#!/bin/sh
case "$*" in
  *'host snapshot'*) cat "$RIG/remote.json" ;;
  *) echo 'fatal: {TOKEN}' >&2; printf '%s\n' '{{"error":"{TOKEN}","code":"{TOKEN}"}}'; exit 2 ;;
esac
"#
        ),
    );
    agents(&rig, "remote-state", &[("w9:p1", "term_far", "far")]);
    let remote = rig.host_at("remote-state");
    rig.put("remote.json", &remote);
    agents(&rig, "state", &[("w1:p1", "term_lead", "lead")]);
    rig.ingest_peers();
    let publisher = super::observation::resolved(&rig);

    let mut seen = Vec::new();
    for args in [
        &["send", "far", "--host", "netcup", "--message", "hi"][..],
        &["status"][..],
        &["inbox", "list"][..],
    ] {
        let out = rig.run(args);
        seen.push(String::from_utf8_lossy(&out.stdout).into_owned());
        seen.push(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    drop(publisher);
    let (_, claimed) = as_pane(&rig, "w1:p1", &["inbox", "claim", "--harness", "pi"]);
    seen.push(claimed.to_string());
    // The peer really failed: the send failed with a fixed message, not silently skipped.
    assert!(seen[1].contains("remote command failed"), "{}", seen[1]);
    for text in &seen {
        assert!(!text.contains(TOKEN), "{text}");
    }
    // Nothing persisted by dogsled (tickets, inbox, logs, cache) holds it either.
    let mut stack = vec![rig.dir.join("state")];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(text) = fs::read_to_string(&path) {
                assert!(!text.contains(TOKEN), "{}", path.display());
            }
        }
    }
}

/// Run `dogsled hook inbox` as the hook would: with Herdr, as pane `w1:p2`.
fn hook(rig: &Rig, harness: &str, event: &str) -> String {
    let out = rig
        .cmd(&["hook", "inbox", "--harness", harness, "--event", event])
        .env("HERDR_ENV", "1")
        .env("HERDR_PANE_ID", "w1:p2")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn stop_hook_combines_child_reminder_with_inbox_and_deduplicates_both() {
    for harness in ["claude", "codex"] {
        let rig = Rig::new(&format!("stop-inbox-{harness}"));
        agents(
            &rig,
            "state",
            &[
                ("w1:p1", "lead", "lead"),
                ("w1:p2", "owner", "owner"),
                ("w1:p3", "child", "child"),
            ],
        );
        assert_eq!(hook(&rig, harness, "UserPromptSubmit"), "");
        let mut host = rig.host();
        host["probe"]["agent_panes"][2]["worktree"] = json!({"path":"/t","branch":"feat/x","ahead":0,"dirty":true,"landed":false,"head":"h","base":"b"});
        host["probe"]["agent_panes"][2]["done"] = json!(true);
        rig.put_host(&host);
        rig.put_items(&json!([{"id":"child","kind":"agent","host":"local","pane":"w1:p3","owner_pane":"w1:p2","name":"child","created_ms":1,"closed_ms":null}]));
        let publisher = super::observation::resolved(&rig);
        assert_eq!(
            rig.json(&["send", "owner", "--message", "please review"]).0,
            0
        );
        let value: Value = serde_json::from_str(&hook(&rig, harness, "Stop")).unwrap();
        assert_eq!(value["decision"], "block");
        let reason = value["reason"].as_str().unwrap();
        assert!(
            reason.contains(
                "your finished children have branches ready to merge: child (uncommitted)."
            ),
            "{reason}"
        );
        assert!(reason.contains("please review"), "{reason}");
        assert_eq!(hook(&rig, harness, "Stop"), "");
        // New inbox messages are not suppressed by an already delivered gate reminder.
        assert_eq!(
            rig.json(&["send", "owner", "--message", "new message"]).0,
            0
        );
        let value: Value = serde_json::from_str(&hook(&rig, harness, "Stop")).unwrap();
        assert!(value["reason"].as_str().unwrap().contains("new message"));
        assert!(
            !value["reason"]
                .as_str()
                .unwrap()
                .contains("Before you stop")
        );
        // A different child state produces a reminder even with an empty inbox.
        drop(publisher);
        host["probe"]["agent_panes"][2]["worktree"]["ahead"] = json!(1);
        rig.put_host(&host);
        let _publisher = super::observation::resolved(&rig);
        let value: Value = serde_json::from_str(&hook(&rig, harness, "Stop")).unwrap();
        assert!(
            value["reason"]
                .as_str()
                .unwrap()
                .contains("child (+1, uncommitted)")
        );
    }
}

#[test]
fn claude_and_codex_hooks_hand_over_the_inbox_without_typing() {
    let rig = Rig::new("inbox-hooks");
    agents(
        &rig,
        "state",
        &[
            ("w1:p1", "term_lead", "lead"),
            ("w1:p2", "term_work", "worker"),
        ],
    );
    // The worker is a Claude Code agent.
    let mut listed: Value =
        serde_json::from_slice(&fs::read(rig.dir.join("agents.json")).unwrap()).unwrap();
    listed["result"]["agents"][1]["agent"] = json!("claude");
    rig.put("agents.json", &listed);
    let mut host: Value = rig.host();
    host["probe"]["agent_panes"][1]["agent"] = json!("claude");
    rig.put_host(&host);
    let _publisher = super::observation::resolved(&rig);
    // The first hook registers the reader; an empty inbox prints nothing, so a `Stop` with
    // `stop_hook_active` ends the turn as it would.
    assert_eq!(hook(&rig, "claude", "Stop"), "");
    assert_eq!(
        rig.json(&["send", "worker", "--message", "please review"])
            .0,
        0
    );
    // Until the worker's next prompt or stop, the sender sees why the record waits.
    let (_, mine) = as_pane(&rig, "w1:p1", &["inbox", "list"]);
    assert_eq!(mine["lines"][0]["state"], "waiting for worker's next turn");
    // `Stop` continues the turn with the record as the next prompt, and acknowledges it.
    let stop: Value = serde_json::from_str(&hook(&rig, "claude", "Stop")).unwrap();
    assert_eq!(stop["decision"], "block");
    let reason = stop["reason"].as_str().unwrap();
    assert!(
        reason.starts_with("dogsled message from lead (w1:p1"),
        "{reason}"
    );
    assert!(reason.ends_with(":\nplease review"), "{reason}");
    assert_eq!(hook(&rig, "claude", "Stop"), "");
    let (_, listing) = as_pane(&rig, "w1:p2", &["inbox", "list"]);
    assert_eq!(listing["received"][0]["state"], "delivered");
    // `UserPromptSubmit` adds records beside the user's text and never replaces it.
    assert_eq!(rig.json(&["send", "worker", "--message", "one more"]).0, 0);
    let prompt: Value = serde_json::from_str(&hook(&rig, "codex", "UserPromptSubmit")).unwrap();
    assert_eq!(
        prompt["hookSpecificOutput"]["hookEventName"],
        "UserPromptSubmit"
    );
    assert!(
        prompt["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .ends_with(":\none more")
    );
    assert!(prompt.get("decision").is_none());
    assert!(!rig.log("herdr.log").contains("agent prompt"));
    // Without Herdr the hook does nothing at all.
    let out = rig
        .cmd(&["hook", "inbox", "--harness", "claude", "--event", "Stop"])
        .env_remove("HERDR_ENV")
        .output()
        .unwrap();
    assert!(out.status.success() && out.stdout.is_empty());
}

/// A child of `w1:p2`, with the reply its host captured.
fn child_item() -> Value {
    json!([{
        "id":"child","kind":"agent","host":"local","pane":"w1:p3","owner_pane":"w1:p2",
        "owner_session":"origin-session","name":"child","created_ms":1,"closed_ms":null,
        "reply":{"seq":3,"result_id":null,"text":"Found 3 bugs.","captured_ms":2,
            "reported_ms":null,"done":true},
    }])
}

/// The reply records in an inbox file. The check-in note of the watchdog is about the
/// owner's work in general, so it says nothing about the custody of a child.
fn replies(inbox: &Value) -> Vec<&Value> {
    inbox
        .as_array()
        .unwrap()
        .iter()
        .filter(|record| record["kind"] == "reply")
        .collect()
}

/// The custody holder of a child, with the session its pane runs.
fn custody_session(rig: &Rig, pane: &str, session: &str) {
    let mut listed: Value =
        serde_json::from_slice(&fs::read(rig.dir.join("agents.json")).unwrap()).unwrap();
    for agent in listed["result"]["agents"].as_array_mut().unwrap() {
        if agent["pane_id"] == json!(pane) {
            agent["agent_session"] = json!({"kind":"path","value":session});
        }
    }
    rig.put("agents.json", &listed);
    let mut host: Value = rig.host();
    for agent in host["probe"]["agent_panes"].as_array_mut().unwrap() {
        if agent["pane"] == json!(pane) {
            agent["agent_session"] = json!(session);
        }
    }
    rig.put_host(&host);
}

#[test]
fn a_childs_reply_reaches_its_custodian_and_not_its_origin_owner() {
    let rig = Rig::new("inbox-custodian");
    agents(
        &rig,
        "state",
        &[
            ("w1:p1", "term_lead", "lead"),
            ("w1:p2", "term_owner", "owner"),
            ("w1:p3", "term_child", "child"),
            ("w1:p4", "term_claimant", "claimant"),
        ],
    );
    custody_session(&rig, "w1:p4", "claimant-session");
    rig.put_items(&child_item());
    // The custody moved to the claimant: it holds the child now.
    rig.put_state(
        &["state", "custody", "--put"],
        &json!([custody("child", "w1:p4", Some("claimant-session"))]),
    );
    // Both panes read their inbox.
    as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    as_pane(&rig, "w1:p4", &["inbox", "claim", "--harness", "pi"]);
    serve(&rig);
    serve(&rig);
    // The reply reaches the custodian, never the origin owner.
    let custodian = rig.inbox("term_claimant");
    let reached = replies(&custodian);
    assert_eq!(reached.len(), 1, "{custodian}");
    assert_eq!(reached[0]["kind"], "reply");
    assert_eq!(reached[0]["pane"], "w1:p4");
    let (code, owner) = as_pane(&rig, "w1:p2", &["inbox", "list"]);
    assert_eq!(code, 0, "{owner}");
    assert!(replies(&owner["received"]).is_empty(), "{owner}");
}

#[test]
fn a_childs_reply_without_a_custody_record_reaches_its_origin_owner() {
    let rig = Rig::new("inbox-no-custody");
    agents(
        &rig,
        "state",
        &[
            ("w1:p1", "term_lead", "lead"),
            ("w1:p2", "term_owner", "owner"),
            ("w1:p3", "term_child", "child"),
        ],
    );
    // A closed legacy child can retain an untold reply without a custody record.
    // Open children acquire origin custody during the sweep before delivery.
    let mut items = child_item();
    items[0]["closed_ms"] = json!(3);
    rig.put_items(&items);
    as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    serve(&rig);
    serve(&rig);
    assert_eq!(rig.state(&["custody"]), json!([]));
    let owner = rig.inbox("term_owner");
    let reached = replies(&owner);
    assert_eq!(reached.len(), 1, "{owner}");
    assert_eq!(reached[0]["kind"], "reply");
    assert_eq!(reached[0]["pane"], "w1:p2");
}

#[test]
fn a_reused_pane_id_never_inherits_the_custody_of_a_child() {
    let rig = Rig::new("inbox-reused-pane");
    agents(
        &rig,
        "state",
        &[
            ("w1:p1", "term_lead", "lead"),
            ("w1:p2", "term_owner", "owner"),
            ("w1:p3", "term_child", "child"),
        ],
    );
    // The custodian pane is the owner's pane, but it runs another session now.
    custody_session(&rig, "w1:p2", "another-session");
    rig.put_items(&child_item());
    rig.put_state(
        &["state", "custody", "--put"],
        &json!([custody("child", "w1:p2", Some("custodian-session"))]),
    );
    as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    serve(&rig);
    serve(&rig);
    // The reply waits: the pane that answers for the child runs another session.
    let owner = rig.inbox("term_owner");
    assert!(replies(&owner).is_empty(), "{owner}");
}

#[test]
fn a_recorded_custodian_session_that_cannot_be_read_receives_nothing() {
    let rig = Rig::new("inbox-unread-session");
    agents(
        &rig,
        "state",
        &[
            ("w1:p1", "term_lead", "lead"),
            ("w1:p2", "term_owner", "owner"),
            ("w1:p3", "term_child", "child"),
        ],
    );
    // The custody records a session, but no live session of the pane can be read.
    rig.put_items(&child_item());
    rig.put_state(
        &["state", "custody", "--put"],
        &json!([custody("child", "w1:p2", Some("custodian-session"))]),
    );
    as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    serve(&rig);
    serve(&rig);
    let owner = rig.inbox("term_owner");
    assert!(replies(&owner).is_empty(), "{owner}");
}

#[test]
fn delivery_checks_the_live_session_of_the_recipient_not_the_snapshot() {
    let rig = Rig::new("inbox-stale-snapshot");
    agents(
        &rig,
        "state",
        &[
            ("w1:p1", "term_lead", "lead"),
            ("w1:p2", "term_owner", "owner"),
            ("w1:p3", "term_child", "child"),
        ],
    );
    custody_session(&rig, "w1:p2", "custodian-session");
    rig.put_items(&child_item());
    rig.put_state(
        &["state", "custody", "--put"],
        &json!([custody("child", "w1:p2", Some("custodian-session"))]),
    );
    as_pane(&rig, "w1:p2", &["inbox", "claim", "--harness", "pi"]);
    // Publication samples the custodian, then the pane changes session before delivery.
    let mut listed = rig.read("agents.json");
    for agent in listed["result"]["agents"].as_array_mut().unwrap() {
        if agent["pane_id"] == json!("w1:p2") {
            agent["agent_session"] = json!({"kind":"path","value":"another-session"});
        }
    }
    rig.put("live-agents.json", &listed);
    fs::rename(rig.dir.join("bin/herdr"), rig.dir.join("bin/herdr-default")).unwrap();
    rig.script(
        "herdr",
        r#"#!/bin/sh
if test "$*" = 'agent list'; then
  if mkdir "$RIG/agents-switched" 2>/dev/null; then
    cat "$RIG/agents.json"
  else
    cat "$RIG/live-agents.json"
  fi
else
  exec "$RIG/bin/herdr-default" "$@"
fi
"#,
    );
    // Finish one delivery pass before the next publication can refresh the snapshot.
    let out = rig.run(&["serve", "--once", "--interval", "60"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let journal = String::from_utf8_lossy(&out.stderr);
    assert!(!journal.contains("dogsled service lane "), "{journal}");
    let snapshot = rig.host();
    assert_eq!(
        snapshot["probe"]["agent_panes"][1]["agent_session"], "custodian-session",
        "{snapshot}"
    );
    let live = rig.read("live-agents.json");
    assert_eq!(
        live["result"]["agents"][1]["agent_session"]["value"], "another-session",
        "{live}"
    );
    let owner = rig.inbox("term_owner");
    assert!(replies(&owner).is_empty(), "{owner}");
}
