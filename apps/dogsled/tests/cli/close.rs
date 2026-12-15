use super::*;

/// The repository's teardown: it logs where it ran and its placeholders, and fails while
/// `$RIG/hook-fails` exists.
const TEARDOWN: &str = r#"[worktree]
teardown = [
  "printf '%s %s %s %s\\n' \"$(pwd -P)\" {main} {branch} {path} >> \"$RIG/hook.log\"",
  "if test -f \"$RIG/hook-fails\"; then printf 'teardown failed: stack busy\\n' >&2; exit 1; fi",
  "if test -f \"$RIG/hook-commit\"; then printf 'teardown work\\n' > teardown-work.txt && git add teardown-work.txt && git -c user.name=t -c user.email=t@t commit -q -m 'teardown work'; fi",
  "if test -f \"$RIG/hook-dirt\"; then printf 'teardown dirt\\n' > teardown-dirt.txt; fi",
]
"#;

/// A real repository with a `dogsled.toml` teardown and a locked linked worktree on `feat/x`.
/// Fake Herdr serves `panes.json` and `herdr-worktrees`, which shows the worktree in workspace w2.
pub(super) fn close_rig(name: &str) -> (Rig, PathBuf) {
    let rig = Rig::short(name);
    let repo = rig.dir.join("home/repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("dogsled.toml"), TEARDOWN).unwrap();
    git(&repo, &["add", "dogsled.toml"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--lock",
            "--reason",
            "agent:worktree",
            "-b",
            "feat/x",
            ".worktrees/x",
        ],
    );
    let tree = repo.join(".worktrees/x").canonicalize().unwrap();
    rig.put(
        "herdr-worktrees",
        &json!({"result":{"worktrees":[
            {"path":repo.canonicalize().unwrap(),"open_workspace_id":"w1","is_linked_worktree":false},
            {"path":tree,"open_workspace_id":"w2","is_linked_worktree":true}
        ]}}),
    );
    rig.put("workspaces.json", &json!({"result":{"workspaces":[]}}));
    rig.script(
        "herdr",
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$RIG/herdr.log"
case "$*" in
  'machine list --json') cat "$RIG/machines.json" ;;
  'agent list') cat "$RIG/agents.json" ;;
  'pane read w2:p1'*) printf 'worker output\n' ;;
  'pane list') cat "$RIG/panes.json" ;;
  'worktree list --cwd'*) cat "$RIG/herdr-worktrees" ;;
  'workspace list') cat "$RIG/workspaces.json" ;;
  'workspace close w2')
    # Collection can overlap close: publish complete lists, like Herdr's responses.
    if test -f "$RIG/panes-after.json"; then cp "$RIG/panes-after.json" "$RIG/panes.next"
    else printf '%s\n' '{"result":{"panes":[]}}' > "$RIG/panes.next"; fi
    mv "$RIG/panes.next" "$RIG/panes.json"
    sed 's/"w2"/null/' "$RIG/herdr-worktrees" > "$RIG/worktrees.next" && mv "$RIG/worktrees.next" "$RIG/herdr-worktrees"
    printf '{}\n' ;;
  'workspace close'*|'pane close'*) printf '{}\n' ;;
  'pane process-info'*)
    if test -f "$RIG/process-info.json"; then cat "$RIG/process-info.json"
    else printf '%s\n' '{"result":{"process_info":{"shell_pid":10,"foreground_process_group_id":10,"foreground_processes":[{"pid":10,"name":"zsh","argv":["zsh"]}]}}}'; fi ;;
  *) echo unexpected >&2; exit 2 ;;
esac
"#,
    );
    (rig, tree)
}

/// Move `main` past `feat/x`, so the branch is an ancestor of it: integrated.
fn advance_main(rig: &Rig) {
    git(
        &rig.dir.join("home/repo"),
        &["commit", "-q", "--allow-empty", "-m", "main moves on"],
    );
}

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    let out = isolated("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn panes(rig: &Rig, status: &str, cwd: &Path) {
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w1:p1","workspace_id":"w1","agent":"pi","agent_status":"working"},
            {"pane_id":"w2:p1","terminal_id":"term_child","workspace_id":"w2","agent":"pi","agent_status":status,"cwd":cwd},
            {"pane_id":"w2:p2","workspace_id":"w2","agent":null,"agent_status":"unknown","cwd":cwd}
        ]}}),
    );
}

fn item(rig: &Rig, host: &str) {
    rig.put_items(
        &json!([{"id":"i1","kind":"agent","host":host,"pane":"w2:p1","owner_pane":"w1:p1",
            "name":"worker","created_ms":1,"closed_ms":null}]),
    );
}

fn registered(rig: &Rig) -> Vec<Value> {
    rig.state(&["worktrees"])
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["path"].clone())
        .collect()
}

/// The teardown's log line: it ran in the worktree, with every placeholder substituted.
pub(super) fn hook_log(rig: &Rig, tree: &Path) -> String {
    let main = rig.dir.join("home/repo").canonicalize().unwrap();
    format!(
        "{} {} feat/x {}\n",
        tree.display(),
        main.display(),
        tree.display()
    )
}

pub(super) fn branch_exists(rig: &Rig, branch: &str) -> bool {
    !git(&rig.dir.join("home/repo"), &["branch", "--list", branch])
        .trim()
        .is_empty()
}

#[test]
fn native_close_forwards_its_declared_setup_budget_instead_of_the_generic_call_budget() {
    let (rig, _) = close_rig("close-mcp-budget");
    rig.peer();
    // The peer's label is also this machine's hostname, so the close must still reach the
    // published peer: the hostname names this machine only when no host carries it.
    let hostname = nix::unistd::gethostname().unwrap().into_string().unwrap();
    rig.put(
        "machines.json",
        &json!([{"id":"8103","label":hostname,"target":"netcup-dev"}]),
    );
    // The peer still shows the child's pane, so the service keeps its item open and the
    // close reaches the host instead of replaying a saved close.
    let mut remote = rig.read("remote.json");
    remote["probe"]["panes"] = json!([{"pane_id":"w2:p1","terminal_id":"term_child"}]);
    rig.put("remote.json", &remote);
    let _observer = rig.serve();
    wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"]
            .as_array()
            .is_some_and(|hosts| {
                hosts
                    .iter()
                    .any(|host| host["id"] == "8103" && host["target"] == "netcup-dev")
            })
    });
    item(&rig, "8103");
    rig.script(
        "ssh",
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$RIG/ssh.log"
case "$*" in
  *'host snapshot'*) cat "$RIG/remote.json" ;;
  *'host close '*) printf '%s\n' '{"pane":"w2:p1","worktree":null,"pane_closed":true}' ;;
  *) echo unexpected >&2; exit 2 ;;
esac
"#,
    );
    let mut client = super::mcp::Client::start(&rig);
    let (closed, error) = client.call("close", &json!({"pane":"w2:p1","host":hostname}));
    assert!(!error, "{closed}");
    let log = rig.log("ssh.log");
    let call = log
        .lines()
        .find(|line| line.contains("host close w2:p1"))
        .unwrap();
    let args: Vec<_> = call.split_whitespace().collect();
    let budget: u64 = args
        .windows(2)
        .find(|pair| pair[0] == "--budget-ms")
        .unwrap()[1]
        .trim_matches('\'')
        .parse()
        .unwrap();
    assert!(budget > 30_000 && budget <= 600_000, "{call}");
}

#[test]
fn mcp_disconnect_finishes_preservation_and_owner_retry_replays_the_result() {
    use std::io::Write as _;
    for (phase, stage) in [
        ("INTENT", "intent"),
        ("CAPTURED", "captured"),
        ("TEARDOWN_COMPLETE", "teardown_complete"),
    ] {
        let (rig, tree) = close_rig(&format!("close-disconnect-{phase}"));
        advance_main(&rig);
        panes(&rig, "done", &tree);
        item(&rig, "local");
        let base = rig.dir.join("disconnect");
        let fifo = Fifo::new(&rig.dir, "disconnect.go");
        let mut release = fifo.hold();
        let mut client = no_wait_close_client(&rig);
        assert_eq!(queue_close(&mut client, "w2:p1")["state"], "closing");
        let mut command = rig.cmd(&["serve", "--once", "--interval", "1"]);
        command.env(format!("DOGSLED_TEST_LAUNCH_PRESERVATION_{phase}"), &base);
        let mut service = Rig::background(command);
        let deadline = Instant::now() + PROCESS_DEADLINE;
        while !base.with_extension("ready").exists() {
            assert!(Instant::now() < deadline, "no {phase} barrier");
            std::thread::sleep(Duration::from_millis(5));
        }
        let operations = rig.state(&["preservation-operations"]);
        let saved = operations
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .clone();
        assert_eq!(saved["stage"], stage);
        assert!(tree.exists());
        // Disconnect the MCP client while the origin service is inside the close.
        drop(client);
        writeln!(release, "go").unwrap();
        assert!(service.wait().success(), "{:?}", service.output());
        assert!(!tree.exists());
        let finished = rig.state(&["preservation-operations"]);
        let finished = finished.as_object().unwrap().values().next().unwrap();
        assert_eq!(finished["stage"], "finished");
        assert_eq!(finished["id"], saved["id"]);
        assert_eq!(finished["initial_id"], saved["initial_id"]);
        assert!(rig.items()[0]["closed_ms"].is_number());
        assert_eq!(rig.log("hook.log").lines().count(), 1);
        let (code, replay) = rig.json(&["close", "w2:p1"]);
        assert_eq!(code, 0, "{replay}");
        assert_eq!(replay["recovery"], finished["result"]["recovery"]);
        assert_eq!(rig.log("hook.log").lines().count(), 1);
    }
}

fn background_close_rig(name: &str) -> (Rig, PathBuf) {
    let (rig, tree) = close_rig(name);
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    rig.put("agents.json", &json!({"result":{"agents":[
        {"pane_id":"w1:p1","terminal_id":"term_owner","agent":"pi","agent_status":"working"},
        {"pane_id":"w2:p1","terminal_id":"term_child","agent":"pi","agent_status":"idle","cwd":tree}
    ]}}));
    rig.put_inbox_reader(
        "term_owner",
        &json!({"harness":"pi","pane":"w1:p1","registered_ms":1}),
    );
    (rig, tree)
}

pub(super) fn no_wait_close_client(rig: &Rig) -> super::mcp::Client {
    super::mcp::Client::start_with(rig, &[("DOGSLED_TEST_CLOSE_NO_WAIT", Path::new("1"))])
}

fn queue_close(client: &mut super::mcp::Client, target: &str) -> Value {
    let (result, error) = client.call("close", &json!({"pane":target}));
    assert!(!error, "{result}");
    result
}

pub(super) fn serve_close_once(rig: &Rig) {
    let out = rig
        .cmd(&["serve", "--once", "--interval", "1"])
        // An environment-based caller would refuse to close its own pane.
        .env("HERDR_PANE_ID", "w2:p1")
        .env("HERDR_WORKSPACE_ID", "w2")
        .output()
        .unwrap();
    let journal = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{journal}");
    assert!(!journal.contains("dogsled service lane "), "{journal}");
}

fn close_request(rig: &Rig) -> (i64, String, bool) {
    let db = rig.database();
    let count: i64 = db
        .query_row("SELECT count(*) FROM close_requests", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
    db.query_row(
        "SELECT requested_ms, state, told FROM close_requests WHERE item = 'i1'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .unwrap()
}

/// What the service recorded for the close, so a kept checkout names its hold.
fn close_outcome(rig: &Rig) -> Option<String> {
    rig.database()
        .query_row(
            "SELECT outcome FROM close_requests WHERE item = 'i1'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

fn close_notice(rig: &Rig, requested_ms: i64, kind: &str) -> Value {
    let inbox = rig.inbox("term_owner");
    let notices: Vec<_> = inbox
        .as_array()
        .unwrap()
        .iter()
        .filter(|record| matches!(record["kind"].as_str(), Some("closed" | "close-held")))
        .collect();
    assert_eq!(notices.len(), 1, "{inbox}");
    let notice = notices[0];
    assert_eq!(notice["id"], format!("close-i1-{requested_ms}"));
    assert_eq!(notice["kind"], kind);
    notice.clone()
}

#[test]
fn close_returns_closing_then_service_closes_and_notifies_owner() {
    let (rig, tree) = background_close_rig("bg-close-notify");
    let mut client = no_wait_close_client(&rig);
    assert_eq!(
        queue_close(&mut client, "w2:p1"),
        json!({
            "state":"closing", "id":"i1", "pane":"w2:p1", "host":"local"
        })
    );
    let (read, error) = client.call("read", &json!({"target":"i1"}));
    assert!(!error, "{read}");
    assert_eq!(read["closing"], true);
    assert_eq!(read["closed"], false);
    assert!(tree.exists());
    let (requested_ms, state, told) = close_request(&rig);
    assert_eq!(state, "pending");
    assert!(!told);
    serve_close_once(&rig);
    assert!(!tree.exists(), "{:?}", close_outcome(&rig));
    assert!(rig.items()[0]["closed_ms"].is_number());
    assert_eq!(close_request(&rig), (requested_ms, "closed".into(), true));
    close_notice(&rig, requested_ms, "closed");
}

#[test]
fn close_reuses_pending_request_and_replays_after_service_close() {
    let (rig, _) = background_close_rig("bg-close-reuse");
    let mut client = no_wait_close_client(&rig);
    assert_eq!(queue_close(&mut client, "worker")["state"], "closing");
    let request = close_request(&rig);
    assert_eq!(queue_close(&mut client, "i1")["state"], "closing");
    assert_eq!(close_request(&rig), request);
    serve_close_once(&rig);
    assert_eq!(queue_close(&mut client, "w2:p1")["already_closed"], true);
    assert_eq!(close_request(&rig), (request.0, "closed".into(), true));
    assert_eq!(rig.log("hook.log").lines().count(), 1);
    close_notice(&rig, request.0, "closed");
}

#[test]
fn close_hold_names_the_holder_and_service_does_not_retry_it() {
    let (rig, tree) = background_close_rig("bg-close-held");
    let mut holder = detached_tool(&rig, &tree, false);
    let pid = holder.child_mut().id();
    let mut client = no_wait_close_client(&rig);
    assert_eq!(queue_close(&mut client, "i1")["state"], "closing");
    serve_close_once(&rig);
    let (requested_ms, state, told) = close_request(&rig);
    assert_eq!(state, "held");
    assert!(told);
    let note = close_notice(&rig, requested_ms, "close-held");
    assert!(
        note["text"]
            .as_str()
            .unwrap()
            .contains(&format!("process {pid}")),
        "{note}"
    );
    drop(holder);
    serve_close_once(&rig);
    assert!(tree.exists());
    assert!(rig.items()[0]["closed_ms"].is_null());
    assert_eq!(rig.log("hook.log"), "");
    assert_eq!(close_request(&rig), (requested_ms, "held".into(), true));
    assert_eq!(close_notice(&rig, requested_ms, "close-held"), note);

    let (rig, tree) = background_close_rig("bg-close-held-untold");
    rig.delete_inbox_reader("term_owner");
    let holder = detached_tool(&rig, &tree, false);
    let mut client = no_wait_close_client(&rig);
    assert_eq!(queue_close(&mut client, "i1")["state"], "closing");
    serve_close_once(&rig);
    let (first_ms, state, told) = close_request(&rig);
    assert_eq!(state, "held");
    assert!(!told);
    drop(holder);
    rig.put_inbox_reader(
        "term_owner",
        &json!({"harness":"pi","pane":"w1:p1","registered_ms":1}),
    );
    assert_eq!(queue_close(&mut client, "i1")["state"], "closing");
    let (retry_ms, state, told) = close_request(&rig);
    assert!(retry_ms > first_ms);
    assert_eq!(state, "pending");
    assert!(!told);
    serve_close_once(&rig);
    assert!(!tree.exists(), "{:?}", close_outcome(&rig));
    assert_eq!(close_request(&rig), (retry_ms, "closed".into(), true));
    close_notice(&rig, retry_ms, "closed");
}

#[test]
fn first_service_pass_finishes_a_close_saved_before_startup() {
    let (rig, tree) = background_close_rig("bg-close-startup");
    let mut client = no_wait_close_client(&rig);
    assert_eq!(queue_close(&mut client, "i1")["state"], "closing");
    drop(client);
    assert_eq!(close_request(&rig).1, "pending");
    assert!(tree.exists());
    serve_close_once(&rig);
    assert_eq!(close_request(&rig).1, "closed");
    assert!(rig.items()[0]["closed_ms"].is_number());
    assert!(!tree.exists());
}

/// A claim moves the custody of an orphan. Its custodian then closes it by ID, as the
/// origin owner could. Before the claim it cannot, and neither can another session that
/// runs in the custodian's pane.
#[test]
fn a_custodian_closes_the_child_it_claimed() {
    let (rig, tree) = close_rig("close-claimed");
    panes(&rig, "idle", &tree);
    let id = super::claim::ID;
    rig.put_items(
        &json!([{"id":id,"kind":"agent","host":"local","pane":"w2:p1",
        "owner_pane":"w9:p9","owner_session":"owner-session","name":"worker",
        "created_ms":1,"closed_ms":null}]),
    );
    let lead = |session: &str| {
        rig.put(
            "agents.json",
            &json!({"result":{"agents":[
                {"pane_id":"w1:p1","agent_session":{"kind":"id","value":session}},
                {"pane_id":"w2:p1","agent_session":{"kind":"id","value":"child-session"}}
            ]}}),
        );
    };
    lead("lead-session");
    let (code, refused) = rig.json(&["close", id]);
    assert_eq!(code, 2, "{refused}");
    assert!(rig.items()[0]["closed_ms"].is_null());
    let (code, claimed) = rig.json(&["claim", id]);
    assert_eq!(code, 0, "{claimed}");
    lead("other-session");
    let (code, refused) = rig.json(&["close", id]);
    assert_eq!(code, 2, "{refused}");
    assert!(rig.items()[0]["closed_ms"].is_null());
    lead("lead-session");
    let (code, closed) = rig.json(&["close", id]);
    assert_eq!(code, 0, "{closed}");
    assert!(rig.items()[0]["closed_ms"].is_number(), "{closed}");
}

#[test]
fn close_replays_saved_result_by_id_name_and_pane() {
    let (rig, tree) = close_rig("close-replay");
    fs::write(tree.join("work"), "unmerged\n").unwrap();
    git(&tree, &["add", "work"]);
    git(&tree, &["commit", "-q", "-m", "unmerged work"]);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    let (code, closed) = rig.json(&["close", "worker"]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(closed["already_closed"], false);
    assert_eq!(closed["retained_branch"]["name"], "feat/x");
    assert!(closed["recovery"]["id"].is_string(), "{closed}");
    assert_eq!(rig.log("hook.log").lines().count(), 1);
    let herdr = rig.log("herdr.log");
    for target in ["i1", "worker", "w2:p1"] {
        let (code, replay) = rig.json(&["close", target]);
        assert_eq!(code, 0, "{replay}");
        assert_eq!(replay["already_closed"], true);
        for field in ["pane", "retained_branch", "recovery"] {
            assert_eq!(replay[field], closed[field], "{target}: {field}");
        }
    }
    let text = rig.run(&["close", "worker"]);
    assert!(text.status.success(), "{text:?}");
    assert!(
        String::from_utf8_lossy(&text.stdout).contains("pane w2:p1 on local was already closed")
    );
    assert_eq!(rig.log("hook.log").lines().count(), 1);
    assert_eq!(
        rig.log("herdr.log"),
        herdr,
        "replay must not check or close a pane"
    );

    // An open replacement owns the pane name, not the closed item.
    let former = rig.items()[0].clone();
    rig.put_items(
        &json!([former, {"id":"replacement","kind":"agent","host":"local",
        "pane":"w2:p1","owner_pane":"w1:p1","created_ms":2,"closed_ms":null}]),
    );
    let (code, refused) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 2, "{refused}");
    assert_eq!(refused["code"], "CLOSE_PANE_MISSING");
}

#[test]
fn close_runs_teardown_removes_the_worktree_and_deletes_an_integrated_branch() {
    let (rig, tree) = close_rig("close-worktree");
    advance_main(&rig);
    panes(&rig, "done", &tree);
    item(&rig, "local");
    let repo = rig.dir.join("home/repo").canonicalize().unwrap();
    let other = json!({"repo":repo,"path":repo.join(".worktrees/other"),"branch":"other"});
    rig.put_state(
        &["state", "worktrees", "--put"],
        &json!([{"repo":repo,"path":tree,"branch":"feat/x"}, other]),
    );
    // `spawn` names the child, and close accepts that name for its pane.
    let (code, closed) = rig.json(&["close", "worker"]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(
        closed["worktree"],
        json!({"path":tree,"branch":"feat/x","workspace":"w2","branch_deleted":true})
    );
    assert!(!branch_exists(&rig, "feat/x"));
    assert_eq!(closed["pane_closed"], false);
    assert_eq!(rig.log("hook.log"), hook_log(&rig, &tree));
    let herdr = rig.log("herdr.log");
    assert!(herdr.contains("workspace close w2"));
    assert!(!herdr.contains("pane close"));
    assert!(!tree.exists());
    assert!(rig.items()[0]["closed_ms"].is_u64());
    // Close forgets the removed worktree's registration, like prune.
    assert_eq!(registered(&rig), [other["path"].clone()]);
}

#[test]
fn close_deletes_the_checkout_files_after_it_releases_the_repository_lock() {
    let (rig, tree) = close_rig("close-parked");
    advance_main(&rig);
    panes(&rig, "done", &tree);
    item(&rig, "local");
    let repo = rig.dir.join("home/repo");
    fs::create_dir_all(tree.join("node_modules/pkg")).unwrap();
    fs::write(repo.join(".git/info/exclude"), "node_modules/\n").unwrap();
    let ready = Fifo::new(&rig.dir, "parked.ready");
    let go = Fifo::new(&rig.dir, "parked.go");
    let _ready = ready.hold();
    let _go = go.hold();
    let mut command = rig.cmd(&["close", "worker", "--json"]);
    command.env("DOGSLED_TEST_LAUNCH_REMOVAL_PARKED", rig.dir.join("parked"));
    command.stdout(fs::File::create(rig.dir.join("close-output")).unwrap());
    let mut closing = Owned::spawn(&mut command);
    read_fifo(ready.path(), "removal with parked files");
    // Git has forgotten the checkout, its files wait for deletion, and the lock is free.
    assert!(!tree.exists());
    let listed = git(&repo, &["worktree", "list", "--porcelain"]);
    assert!(!listed.contains("worktrees/x"), "{listed}");
    let removing = repo.join(".git/dogsled-removing");
    let parked = |removing: &Path| {
        fs::read_dir(removing)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect::<Vec<_>>()
    };
    let [dir] = parked(&removing).try_into().unwrap();
    assert!(dir.join("files/node_modules/pkg").is_dir());
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(repo.join(".git/dogsled-lifecycle.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    drop(lock);
    std::io::Write::write_all(&mut go.hold(), b"go\n").unwrap();
    assert!(closing.wait().success(), "{}", rig.log("close-output"));
    assert_eq!(parked(&removing), Vec::<PathBuf>::new());
    assert!(!branch_exists(&rig, "feat/x"));
}

/// The teardown runs without the repository's lifecycle lock. Other work in the repository goes
/// on, and the removal's mark holds the checkout. A removal that stops during its teardown
/// leaves a checkout that the next close puts back and can remove.
#[test]
fn close_runs_the_teardown_without_the_repository_lock() {
    let (rig, tree) = close_rig("close-teardown-unlocked");
    advance_main(&rig);
    panes(&rig, "done", &tree);
    item(&rig, "local");
    let repo = rig.dir.join("home/repo");
    let ready = Fifo::new(&rig.dir, "teardown.ready");
    let go = Fifo::new(&rig.dir, "teardown.go");
    let _ready = ready.hold();
    let _go = go.hold();
    let mut command = rig.cmd(&["close", "worker", "--json"]);
    command.env(
        "DOGSLED_TEST_LAUNCH_REMOVAL_TEARDOWN",
        rig.dir.join("teardown"),
    );
    let closing = Owned::spawn(&mut command);
    read_fifo(ready.path(), "teardown without the lifecycle lock");
    // Doctor takes the repository's lifecycle lock, and finds the checkout held.
    rig.put_state(&["state", "repositories", "--put"], &json!([repo]));
    let (code, plan) = rig.json(&["doctor"]);
    assert_eq!(code, 0, "{plan}");
    let held = plan["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["class"] == "worktrees")
        .unwrap_or_else(|| panic!("{plan}"));
    assert!(
        held.to_string()
            .contains("a removal is running its teardown"),
        "{plan}"
    );
    drop(closing);
    let listed = git(&repo, &["worktree", "list", "--porcelain"]);
    assert!(listed.contains("locked agent:removing"), "{listed}");
    // The stopped teardown's outcome is unknown, so only an explicit close runs it again.
    let (code, closed) = rig.json(&["close", "worker"]);
    assert_eq!(code, 2, "{closed}");
    assert!(
        closed["error"]
            .as_str()
            .unwrap()
            .contains("unknown teardown outcome"),
        "{closed}"
    );
    let (code, closed) = rig.json(&["close", "worker", "--rerun-teardown"]);
    assert_eq!(code, 0, "{closed}");
    assert!(!tree.exists());
    assert!(!branch_exists(&rig, "feat/x"));
    assert_eq!(rig.log("hook.log"), hook_log(&rig, &tree));
}

#[test]
fn close_finishes_a_child_tab_in_the_callers_workspace_but_not_the_callers_worktree() {
    let (rig, tree) = close_rig("close-own-workspace");
    rig.put(
        "herdr-worktrees",
        &json!({"result":{"worktrees":[{"path":tree,"open_workspace_id":null}]}}),
    );
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w1:p1","workspace_id":"w1","agent":"pi","agent_status":"working","cwd":tree},
            {"pane_id":"w1:p2","workspace_id":"w1","agent":"pi","agent_status":"done","cwd":tree}
        ]}}),
    );
    // The caller's agent shares the checkout: only the child's pane closes.
    let (code, closed) = rig.json(&["close", "w1:p2"]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(closed["worktree"], Value::Null);
    assert!(rig.log("herdr.log").contains("pane close w1:p2"));
    assert_eq!(rig.log("hook.log"), "");
    assert!(tree.exists());
    fs::write(rig.dir.join("herdr.log"), "").unwrap();
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w1:p1","workspace_id":"w1","agent":"pi","agent_status":"working"},
            {"pane_id":"w1:p2","terminal_id":"term_tab","workspace_id":"w1","agent":"pi","agent_status":"done","cwd":tree}
        ]}}),
    );
    let (code, closed) = rig.json(&["close", "w1:p2"]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(closed["pane_closed"], true);
    assert!(rig.log("herdr.log").contains("pane close w1:p2"));
    assert!(!rig.log("herdr.log").contains("workspace close"));
    assert_eq!(rig.log("hook.log"), hook_log(&rig, &tree));
}

#[test]
fn a_child_in_an_unlocked_worktree_loses_its_pane_and_never_the_checkout() {
    // The checkout belongs to someone else, such as the owner; the child only ran in it.
    let (rig, tree) = close_rig("close-unlocked");
    let repo = rig.dir.join("home/repo");
    git(&repo, &["worktree", "unlock", tree.to_str().unwrap()]);
    fs::write(tree.join("draft"), "the owner's work").unwrap();
    item(&rig, "local");
    panes(&rig, "idle", &tree);
    let out = rig.run(&["close", "w2:p1", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let closed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(closed["worktree"], Value::Null);
    assert!(rig.log("herdr.log").contains("pane close w2:p1"));
    assert!(!rig.log("herdr.log").contains("workspace close"));
    assert_eq!(rig.log("hook.log"), "");
    assert_eq!(
        fs::read_to_string(tree.join("draft")).unwrap(),
        "the owner's work"
    );
    assert!(git(&repo, &["worktree", "list"]).contains(".worktrees/x"));
}

#[test]
fn close_refuses_active_unsupported_foreign_locked_or_own_work_without_changes() {
    let (rig, tree) = close_rig("close-refuse");
    item(&rig, "local");
    for status in ["working", "blocked", "unknown"] {
        panes(&rig, status, &tree);
        let out = rig.run(&["close", "w2:p1"]);
        assert_eq!(out.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&out.stderr).contains(status));
    }
    panes(&rig, "idle", &tree);
    assert!(!rig.run(&["close", "w1:p1"]).status.success());
    let nested = tree.join("nested");
    fs::create_dir(&nested).unwrap();
    git(&nested, &["init", "-q", "-b", "main"]);
    let out = rig.run(&["close", "w2:p1"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("nested repository"));
    fs::remove_dir_all(nested).unwrap();
    let repo = rig.dir.join("home/repo");
    git(&repo, &["worktree", "unlock", tree.to_str().unwrap()]);
    git(
        &repo,
        &[
            "worktree",
            "lock",
            "--reason",
            "mine",
            tree.to_str().unwrap(),
        ],
    );
    let out = rig.run(&["close", "w2:p1"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("locked (mine)"));
    assert_eq!(rig.log("hook.log"), "");
    let herdr = rig.log("herdr.log");
    assert!(!herdr.contains("pane close") && !herdr.contains("workspace close"));
    assert!(tree.exists());
    assert!(rig.items()[0]["closed_ms"].is_null());
}

#[test]
fn a_peer_close_refusal_names_its_reason_to_the_caller() {
    let (rig, tree) = close_rig("close-peer-refuse");
    rig.peer();
    item(&rig, "8103");
    rig.script(
        "remote-close",
        &format!(
            "#!/bin/sh\nwhile test \"$1\" != host; do shift; done\nexec '{}' \"$@\"\n",
            env!("CARGO_BIN_EXE_dogsled")
        ),
    );
    rig.script(
        "ssh",
        r#"#!/bin/sh
case "$*" in
  *'host snapshot'*) cat "$RIG/remote.json" ;;
  *'host close '*) for remote do :; done
    DOGSLED_STATE="$RIG/peer-state" exec sh -c "$RIG/bin/remote-close $remote" ;;
  *) echo unexpected >&2; exit 2 ;;
esac
"#,
    );
    let _publisher = super::observation::resolved(&rig);
    panes(&rig, "working", &tree);
    let out = rig.run(&["close", "w2:p1", "--host", "8103"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("ssh netcup: the child is busy"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = rig.run(&["close", "w7:p1", "--host", "8103"]);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("ssh netcup: the pane does not exist"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(tree.exists());
}

#[test]
fn peer_close_refusal_keeps_only_valid_holder_fields() {
    let (rig, _) = close_rig("close-peer-held");
    rig.peer();
    item(&rig, "8103");
    rig.put("remote-close.json", &json!({
        "code": "CLOSE_HELD",
        "error": "UNTRUSTED peer text",
        "diagnostic": {
            "version": 1,
            "operation": "close",
            "cause": "checkout_held",
            "host": "UNTRUSTED peer host",
            "context": {
                "holders": [
                    {"kind": "job", "job": "peer-job", "pane": "UNTRUSTED pane", "text": "UNTRUSTED holder text"},
                    {"kind": "UNTRUSTED kind", "job": "bogus"}
                ]
            }
        }
    }));
    rig.script(
        "ssh",
        r#"#!/bin/sh
case "$*" in
  *'host snapshot'*) cat "$RIG/remote.json" ;;
  *'host close '*) cat "$RIG/remote-close.json"; exit 2 ;;
  *) echo unexpected >&2; exit 2 ;;
esac
"#,
    );
    let _publisher = super::observation::resolved(&rig);
    let (code, error) = rig.json(&["close", "w2:p1", "--host", "8103"]);
    assert_eq!(code, 2, "{error}");
    assert_eq!(
        error["diagnostic"]["context"]["holders"],
        json!([{"kind":"job","job":"peer-job"}])
    );
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("job peer-job: run `dogsled stop peer-job`")
    );
    assert!(!error.to_string().contains("UNTRUSTED"), "{error}");
}

/// This fixture has no ancestry under fake Herdr's shell (pid 10), and leads its own
/// process group. Only its inherited pane/server identity can attribute it to the agent.
/// macOS returns no environment for Apple platform binaries such as `/bin/sleep`, and kills
/// a copy of one, so the fixture re-executes this test binary, as a real tool server runs
/// its own installed binary.
fn detached_tool(rig: &Rig, tree: &Path, attributed: bool) -> Owned {
    let mut command = isolated(std::env::current_exe().unwrap());
    command
        .args(["--exact", "close::detached_tool_process", "--quiet"])
        .env(DETACHED_TOOL, "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .current_dir(tree);
    if attributed {
        command
            .env("HERDR_PANE_ID", "w2:p1")
            .env("HERDR_SOCKET_PATH", rig.dir.join("herdr.sock"));
    } else {
        command
            .env_remove("HERDR_PANE_ID")
            .env_remove("HERDR_SOCKET_PATH");
    }
    Owned::spawn(&mut command)
}

const DETACHED_TOOL: &str = "DOGSLED_TEST_DETACHED_TOOL";

/// The body of `detached_tool`: it works in its checkout until the test reaps it. Its stdin
/// is the test's pipe, so it also ends when the test does. Run directly by the harness, it
/// returns at once.
#[test]
fn detached_tool_process() {
    if std::env::var_os(DETACHED_TOOL).is_some() {
        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut Vec::new());
    }
}

#[test]
fn detached_agent_tool_environment_allows_close_without_signalling_the_tool() {
    let (rig, tree) = close_rig("close-detached-tool");
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    fs::write(tree.join("draft"), "preserve before closing the pane").unwrap();
    let mut tool = detached_tool(&rig, &tree, true);
    let out = rig.run(&["close", "w2:p1", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!tree.exists());
    assert!(
        tool.child_mut().try_wait().unwrap().is_none(),
        "close must not signal the tool"
    );
    let closed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!closed["recovery"].is_null(), "{closed}");
    let log = rig.log("herdr.log");
    let after = log.split_once("workspace close w2").unwrap().1;
    assert!(
        !after.contains("pane process-info"),
        "hold checks must precede pane closure: {log}"
    );
}

#[test]
fn detached_foreign_tool_refuses_close_with_its_pid() {
    let (rig, tree) = close_rig("close-detached-foreign");
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    let mut tool = detached_tool(&rig, &tree, false);
    let pid = tool.child_mut().id();
    let out = rig.run(&["close", "w2:p1"]);
    assert_eq!(out.status.code(), Some(2));
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains(&format!("held: process {pid} works in {}", tree.display())),
        "{error}"
    );
    assert!(tree.exists());
    assert!(!rig.log("herdr.log").contains("workspace close"));
    assert_eq!(rig.log("hook.log"), "");
}

#[test]
fn close_holds_name_the_job_and_foreign_process_commands() {
    let (rig, tree) = close_rig("close-next-commands");
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    rig.put_job(
        "checkout-job",
        &json!({
            "id":"checkout-job", "cmd":["true"], "cwd":tree,
            "host":"local", "owner":"w1:p1", "pane":"w3:p1", "state":"working"
        }),
    );
    let mut process = detached_tool(&rig, &tree, false);
    let pid = process.child_mut().id();
    let (code, refused) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 2, "{refused}");
    assert_eq!(refused["code"], "CLOSE_HELD");
    let error = refused["error"].as_str().unwrap();
    assert!(
        error.contains("job checkout-job: run `dogsled stop checkout-job`"),
        "{error}"
    );
    assert!(
        error.contains(&format!(
            "process {pid}: run `dogsled run --host local -- ps -o pid,etime,command -p {pid}`"
        )),
        "{error}"
    );
    assert!(tree.exists());
    assert_eq!(rig.log("hook.log"), "");
}

#[test]
fn close_records_three_stage_starts_and_loads_legacy_operations() {
    let (rig, tree) = close_rig("close-stage-times");
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    fs::write(rig.dir.join("hook-fails"), "").unwrap();
    let output = rig.run(&["close", "w2:p1"]);
    assert_eq!(output.status.code(), Some(2));
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("stage TeardownEntered started "), "{text}");
    let operations = rig.state(&["preservation-operations"]);
    let saved = operations.as_object().unwrap().values().next().unwrap();
    let stages = saved["stage_started_ms"].as_object().unwrap();
    assert_eq!(stages.len(), 3, "{saved}");
    let time = |stage: &str| stages.get(stage).and_then(Value::as_u64).unwrap();
    assert!(time("intent") <= time("captured"));
    assert!(time("captured") <= time("teardown_entered"));

    // Recreate revision 15 with an entered teardown whose outcome was not recorded.
    rig.database()
        .execute_batch(
            "DROP TABLE close_stage_times;
        UPDATE store_revision SET revision = 15;
        UPDATE host_operations_entries SET blocker = NULL;",
        )
        .unwrap();
    let operations = rig.state(&["preservation-operations"]);
    let legacy = operations.as_object().unwrap().values().next().unwrap();
    assert_eq!(legacy["id"], saved["id"]);
    assert_eq!(legacy["stage"], "teardown_entered");
    assert!(legacy.get("stage_started_ms").is_none(), "{legacy}");
    let output = rig.run(&["close", "w2:p1"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown teardown outcome"));
    assert_eq!(rig.log("hook.log").lines().count(), 1);
}

#[test]
fn failed_teardown_keeps_the_worktree_its_panes_lock_and_item() {
    let (rig, tree) = close_rig("close-hook-fails");
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    fs::write(rig.dir.join("hook-fails"), "").unwrap();
    let out = rig.run(&["close", "w2:p1"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("teardown command"), "{stderr}");
    assert!(stderr.contains("teardown failed: stack busy"), "{stderr}");
    assert!(tree.exists());
    assert!(branch_exists(&rig, "feat/x"));
    let herdr = rig.log("herdr.log");
    assert!(
        !herdr.contains("workspace close") && !herdr.contains("pane close"),
        "{herdr}"
    );
    let repo = rig.dir.join("home/repo");
    assert!(git(&repo, &["worktree", "list", "--porcelain"]).contains("locked agent:worktree"));
    assert!(rig.items()[0]["closed_ms"].is_null());
}

/// The teardown ran after the loss check and left a commit that no ref holds. The checkout,
/// its lock, its panes, and its item stay: the removal checks the loss rule again.
#[test]
fn a_teardown_commit_no_ref_holds_keeps_the_checkout_its_lock_panes_and_item() {
    let (rig, tree) = close_rig("close-teardown-commit");
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    fs::write(rig.dir.join("hook-commit"), "").unwrap();
    git(&tree, &["checkout", "--detach"]);
    let mut p = rig.read("panes.json");
    p["result"]["panes"][1]["agent"] = Value::Null;
    rig.put("panes.json", &p);
    let out = rig.run(&["host", "close", "w2:p1", "--landed", "--writer"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("the teardown left unsaved work"),
        "{stderr}"
    );
    assert!(tree.exists());
    assert!(branch_exists(&rig, "feat/x"));
    let herdr = rig.log("herdr.log");
    assert!(
        !herdr.contains("workspace close") && !herdr.contains("pane close"),
        "{herdr}"
    );
    let repo = rig.dir.join("home/repo");
    assert!(git(&repo, &["worktree", "list", "--porcelain"]).contains("locked agent:worktree"));
    assert!(rig.items()[0]["closed_ms"].is_null());
}

/// The teardown ran after the loss check and left a file that no ref holds. The checkout,
/// its lock, its panes, and its item stay: the removal checks the loss rule again.
#[test]
fn a_teardown_file_no_ref_holds_keeps_the_checkout_its_lock_panes_and_item() {
    let (rig, tree) = close_rig("close-teardown-dirt");
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    fs::write(rig.dir.join("hook-dirt"), "").unwrap();
    let mut p = rig.read("panes.json");
    p["result"]["panes"][1]["agent"] = Value::Null;
    rig.put("panes.json", &p);
    let out = rig.run(&["host", "close", "w2:p1", "--landed", "--writer"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("the teardown left unsaved work"),
        "{stderr}"
    );
    assert!(tree.exists());
    assert!(branch_exists(&rig, "feat/x"));
    let herdr = rig.log("herdr.log");
    assert!(
        !herdr.contains("workspace close") && !herdr.contains("pane close"),
        "{herdr}"
    );
    let repo = rig.dir.join("home/repo");
    assert!(git(&repo, &["worktree", "list", "--porcelain"]).contains("locked agent:worktree"));
    assert!(rig.items()[0]["closed_ms"].is_null());
}

/// A launch receipt with no result, as an interrupted or failed launch leaves it.
pub(super) fn unfinished_launch(rig: &Rig, id: &str, tree: &Path, pane: &str) {
    rig.put_launch_progress(id,
        &json!({"request":{"id":id,"action":{"type":"agent","kind":"pi","name":"worker","message":"go"},
            "host":"local","cwd":tree,"pane":null,"workspace":"w2","workspace_name":"x","owner":"w1:p1"},
            "pane":pane,"terminal":"term_gone","attempted":true,"confirmed":false,
            "result":{"host":"local","name":"worker","pane":pane},"error":"startup response lost"}),
    );
}

#[test]
fn host_stopped_orphan_flag_cannot_override_launch_progress() {
    for progress in ["allocated", "attempted", "ambiguous"] {
        let (rig, tree) = close_rig(&format!("close-stopped-launch-{progress}"));
        panes(&rig, "idle", &tree);
        rig.put(
            "agents.json",
            &json!({"result":{"agents":[{
                "pane_id":"w2:p1","terminal_id":"term_child","agent":"pi","agent_status":"idle",
                "agent_session":{"kind":"id","value":"child-session"},"state_change_seq":1
            }]}}),
        );
        unfinished_launch(&rig, "pending", &tree, "w2:p1");
        if progress == "allocated" {
            let mut record = rig.launch_progress("pending");
            record["attempted"] = json!(false);
            rig.put_launch_progress("pending", &record);
        } else if progress == "ambiguous" {
            unfinished_launch(&rig, "competing", &tree, "w2:p1");
        }
        let episode = json!({"pane":"w2:p1","agent_session":"child-session",
            "turn":{"state_change_seq":1,"state_since_ms":null}});
        let out = rig.run(&[
            "host",
            "close",
            "w2:p1",
            "--stopped-orphan",
            &episode.to_string(),
        ]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{progress}: {stderr}");
        assert!(
            stderr.contains("stopped orphan session or turn changed"),
            "{progress}: {stderr}"
        );
        assert!(tree.exists(), "{progress}");
        let log = rig.log("herdr.log");
        assert!(
            !log.contains("workspace close") && !log.contains("pane close"),
            "{progress}: {log}"
        );
        assert!(rig.log("hook.log").is_empty(), "{progress}");
    }
}

#[test]
fn host_stopped_orphan_close_fails_closed_when_lifecycle_facts_cannot_be_read() {
    for source in ["launch", "snapshot", "done", "probe"] {
        let (rig, tree) = close_rig(&format!("close-stopped-facts-{source}"));
        panes(&rig, "idle", &tree);
        rig.put(
            "agents.json",
            &json!({"result":{"agents":[{
                "pane_id":"w2:p1","terminal_id":"term_child","agent":"pi","agent_status":"idle",
                "agent_session":{"kind":"id","value":"child-session"},"state_change_seq":1
            }]}}),
        );
        match source {
            "launch" => {
                rig.refuse_launch_record("bad", "progress", &json!({}));
                continue;
            }
            "snapshot" => rig.fault_host_store("host", false),
            "done" => rig.fault_host_store("done", false),
            "probe" => fs::write(rig.dir.join("agents.json"), "{").unwrap(),
            _ => unreachable!(),
        }
        let episode = json!({"pane":"w2:p1","agent_session":"child-session",
            "turn":{"state_change_seq":1,"state_since_ms":null}});
        let out = rig.run(&[
            "host",
            "close",
            "w2:p1",
            "--stopped-orphan",
            &episode.to_string(),
        ]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{source}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(tree.exists(), "{source}");
        let log = rig.log("herdr.log");
        assert!(
            !log.contains("workspace close") && !log.contains("pane close"),
            "{source}: {log}"
        );
        assert!(rig.log("hook.log").is_empty(), "{source}");
    }
}

#[test]
fn an_unfinished_launch_holds_its_checkout_only_with_the_matching_agent() {
    let (rig, tree) = close_rig("close-unfinished-launch");
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    // Startup has no receipt yet, but its matching agent still runs in w2:p2.
    unfinished_launch(&rig, "live", &tree, "w2:p2");
    rig.put("agents.json", &json!({"result":{"agents":[{
        "pane_id":"w2:p2","terminal_id":"term_gone","name":"worker","agent":"pi","agent_status":"idle"
    }]}}));
    let out = rig.run(&["close", "w2:p1"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("pending preparation or launch"), "{stderr}");
    assert!(tree.exists());
    // Its agent is gone: an empty shell cannot finish startup and no longer holds the path.
    rig.put("agents.json", &json!({"result":{"agents":[]}}));
    let (code, closed) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(closed["worktree"]["branch_deleted"], true);
    assert!(!tree.exists());
}

#[test]
fn a_settled_preparation_no_longer_holds_its_landed_checkout() {
    let (rig, tree) = close_rig("close-disposed-preparation");
    let repo = rig.dir.join("home/repo");
    rig.put("prepared-workspace.json", &json!({"result":{"workspace":{"workspace_id":"w2"},"root_pane":{"pane_id":"w2:p1","terminal_id":"term_child"},"worktree":{"path":tree}}}));
    let script = fs::read_to_string(rig.dir.join("bin/herdr")).unwrap();
    rig.script(
        "herdr",
        &script.replace(
            "case \"$*\" in",
            "case \"$*\" in\n  'worktree open'*) cat \"$RIG/prepared-workspace.json\" ;;",
        ),
    );
    let (code, prepared) = rig.json(&[
        "host",
        "prepare",
        "--repo",
        repo.to_str().unwrap(),
        "--branch",
        "feat/x",
        "--request-id",
        "settled",
    ]);
    assert_eq!(code, 0, "{prepared}");
    assert_eq!(
        rig.preparation_record("state", "claims", "")
            .read()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (code, ack) = rig.json(&[
        "host",
        "prepared",
        "--input",
        &rig.disposition_request("settled"),
    ]);
    assert_eq!(code, 0, "{ack}");
    assert_eq!(ack["released"], true);
    assert_eq!(rig.preparations(), json!([]));
    assert_eq!(
        rig.preparation_record("state", "disposition", "settled")
            .read()["progress"],
        "released"
    );
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    let (code, closed) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(closed["worktree"]["branch_deleted"], true);
    assert!(!tree.exists());
}

#[test]
fn inference_only_preparation_settlement_keeps_its_checkout_held() {
    let (rig, tree) = close_rig("close-settled-preparation");
    advance_main(&rig);
    panes(&rig, "idle", &tree);
    item(&rig, "local");
    let repo = rig.dir.join("home/repo");
    let hold =
        |id: &str| json!({"repo":repo,"path":tree,"branch":"feat/x","head":"","request_id":id});
    // Each request settled without releasing its hold: Herdr refused the start, Herdr refused
    // the prepared workspace, and a started request's checkout launched.
    unfinished_launch(&rig, "refused", &tree, "w9:p1");
    rig.put_launch(
        "refused",
        &json!({"failed":"herdr agent start: agent_pane_busy"}),
    );
    unfinished_launch(&rig, "started", &tree, "w9:p2");
    rig.put_launch(
        "started",
        &json!({"host":"local","name":"worker","pane":"w9:p2"}),
    );
    rig.put_admission(
        "failed",
        &json!({"request":place_request("failed"),"host":{"id":"local","label":"local"},"launch":null,
            "error":"Herdr workspace w2 already shows the checkout; a child may own it"}),
    );
    // A launch with no final receipt whose own terminal still runs in its pane is unresolved,
    // and its preparation still holds.
    unfinished_launch(&rig, "live", &tree, "w9:p3");
    let mut listed = rig.read("panes.json");
    listed["result"]["panes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"pane_id":"w9:p3","workspace_id":"w9","terminal_id":"term_gone"}));
    rig.put("panes.json", &listed);
    let holds = json!([
        hold("refused"),
        hold("failed"),
        hold("started"),
        hold("live")
    ]);
    rig.preparation_record("state", "claims", "").put(&holds);
    let out = rig.run(&["close", "w2:p1"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("pending preparation or launch"), "{stderr}");
    assert!(tree.exists());
    // Even a final launch cannot replace the missing preparation disposition.
    rig.put_launch(
        "live",
        &json!({"host":"local","name":"worker","pane":"w9:p3"}),
    );
    let (code, error) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 2, "{error}");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("matching preparation disposition missing"),
        "{error}"
    );
    assert!(tree.exists());
    assert_eq!(rig.preparations(), holds);
}

#[test]
fn explicit_close_retires_only_the_unfinished_launch_pane_without_inventing_a_receipt() {
    let (rig, tree) = close_rig("close-own-unfinished-launch");
    advance_main(&rig);
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w2:p2","terminal_id":"term_gone","workspace_id":"w2","cwd":tree}
        ]}}),
    );
    unfinished_launch(&rig, "own", &tree, "w2:p2");
    let before = rig.launch_progress("own");
    let holds = json!([{"repo":rig.dir.join("home/repo"),"path":tree,"branch":"feat/x","head":"","request_id":"own"}]);
    rig.preparation_record("state", "claims", "").put(&holds);
    rig.put_items(&json!([{
        "id":"remote-item","kind":"agent","host":"remote","pane":"w2:p2",
        "owner_pane":"w1:p1","created_ms":1
    }]));
    let (code, result) = rig.json(&["close", "w2:p2", "--host", "local"]);
    assert_eq!(code, 0, "{result}");
    assert_eq!(result["pane_closed"], true);
    assert!(result["worktree"].is_null());
    assert_eq!(rig.preparations(), holds);
    assert!(rig.items()[0]["closed_ms"].is_null());
    assert!(tree.exists());
    assert!(branch_exists(&rig, "feat/x"));
    assert!(!rig.dir.join("hook.log").exists());
    assert_eq!(rig.launch_progress("own"), before);
    assert!(rig.launch_record("own", "receipt").is_null());
    assert!(!rig.log("herdr.log").contains("agent start"));
    rig.put("panes.json", &json!({"result":{"panes":[]}}));
    let request = before["request"].to_string();
    let (code, _) = rig.json(&[
        "host",
        "launch",
        "--job-validity",
        "2",
        "--request",
        &request,
    ]);
    assert_eq!(code, 2);
    assert_eq!(rig.launch_progress("own"), before);
    assert!(!rig.log("herdr.log").contains("agent start"));
    assert!(!rig.log("herdr.log").contains("tab create"));
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[{
            "pane_id":"w2:p2","terminal_id":"replacement","cwd":tree
        }]}}),
    );
    assert_eq!(
        rig.json(&[
            "host",
            "launch",
            "--job-validity",
            "2",
            "--request",
            &request
        ])
        .0,
        2
    );
    assert_eq!(rig.launch_progress("own"), before);
    assert!(!rig.log("herdr.log").contains("agent start"));
}

#[test]
fn interrupted_launch_recovery_refuses_ambiguous_or_changed_ownership() {
    for conflict in [
        "other-launch",
        "terminal",
        "agent",
        "item",
        "focused",
        "automatic",
        "missing-process",
        "foreign-pgid",
        "malformed",
        "close-fails",
    ] {
        let (rig, tree) = close_rig(&format!("close-launch-{conflict}"));
        let mut pane =
            json!({"pane_id":"w2:p2","terminal_id":"term_gone","workspace_id":"w2","cwd":tree});
        unfinished_launch(&rig, "own", &tree, "w2:p2");
        match conflict {
            "other-launch" => unfinished_launch(&rig, "other", &tree, "w2:p2"),
            "terminal" => pane["terminal_id"] = json!("replacement"),
            "agent" => {
                pane["agent"] = json!("pi");
                pane["agent_status"] = json!("idle");
            }
            "item" => rig.put_items(&json!([{
                "id":"different","kind":"agent","host":"local","pane":"w2:p2",
                "owner_pane":"w1:p1","created_ms":1
            }])),
            "missing-process" => rig.put("process-info.json", &json!({"result":{"process_info":{}}})),
            "foreign-pgid" => rig.put("process-info.json", &json!({"result":{"process_info":{
                "shell_pid":10,"foreground_process_group_id":99,"foreground_processes":[{"pid":10,"name":"zsh","argv":["zsh"]}]
            }}})),
            "malformed" => { rig.refuse_launch_record("bad", "progress", &json!({})); continue; },
            "close-fails" => {
                let script = fs::read_to_string(rig.dir.join("bin/herdr")).unwrap();
                rig.script("herdr", &script.replace("'workspace close'*|'pane close'*) printf '{}\\n' ;;", "'pane close'*) exit 2 ;;\n  'workspace close'*) printf '{}\\n' ;;"));
            }
            "focused" => pane["focused"] = json!(true),
            _ => (),
        }
        rig.put("panes.json", &json!({"result":{"panes":[pane]}}));
        let before = rig.launch_progress("own");
        let args = if conflict == "automatic" {
            vec!["host", "close", "w2:p2", "--pushed"]
        } else {
            vec!["close", "w2:p2"]
        };
        let out = rig.run(&args);
        assert_eq!(out.status.code(), Some(2), "{conflict}: {out:?}");
        assert!(tree.exists());
        if conflict != "close-fails" {
            assert!(!rig.log("herdr.log").contains("pane close"));
        }
        assert!(!rig.log("herdr.log").contains("workspace close"));
        assert_eq!(rig.launch_progress("own"), before);
    }
}

#[test]
fn final_unattempted_launch_recovers_but_confirmed_unreceipted_launch_cannot_fall_through() {
    for confirmed in [false, true] {
        let (rig, tree) = close_rig("close-unresolved-plain-pane");
        let repo = rig.dir.join("home/repo").canonicalize().unwrap();
        rig.put(
            "panes.json",
            &json!({"result":{"panes":[{
                "pane_id":"w2:p2","terminal_id":"term_gone","workspace_id":"w2","cwd":repo
            }]}}),
        );
        unfinished_launch(&rig, "own", &repo, "w2:p2");
        let mut progress = rig.launch_progress("own");
        progress["attempted"] = json!(confirmed);
        progress["confirmed"] = json!(confirmed);
        rig.put_launch_progress("own", &progress);
        let out = rig.run(&["close", "w2:p2"]);
        assert_eq!(out.status.success(), !confirmed, "{out:?}");
        assert_eq!(rig.log("herdr.log").contains("pane close"), !confirmed);
        assert!(tree.exists());
        assert_eq!(rig.launch_progress("own"), progress);
        assert!(rig.launch_record("own", "receipt").is_null());
    }
}

#[test]
fn close_keeps_local_only_work_and_deletes_a_branch_at_the_default_tip() {
    let (rig, tree) = close_rig("close-unmerged");
    fs::write(tree.join("work"), "unmerged\n").unwrap();
    git(&tree, &["add", "work"]);
    git(&tree, &["commit", "-q", "-m", "unmerged work"]);
    panes(&rig, "idle", &tree);
    let (code, closed) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert!(closed["recovery"]["id"].is_string());
    assert!(!tree.exists());
    assert!(branch_exists(&rig, "feat/x"));
    assert_eq!(closed["retained_branch"]["name"], "feat/x");
    assert_eq!(closed["retained_branch"]["landed"], false);
    // A branch at the default tip loses nothing without a preparation hold.
    let (rig, tree) = close_rig("close-new-branch");
    panes(&rig, "idle", &tree);
    let (code, closed) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(closed["worktree"]["branch_deleted"], true);
    assert!(!branch_exists(&rig, "feat/x"));
}

#[test]
fn close_shuts_the_anchor_after_its_last_child_only_when_idle() {
    let (rig, tree) = close_rig("close-anchor");
    let repo = rig.dir.join("home/repo").canonicalize().unwrap();
    fs::write(repo.join(".git/agent-worktree-anchor"), "w5\n").unwrap();
    let anchored = |rig: &Rig| {
        rig.put(
            "herdr-worktrees",
            &json!({"result":{"worktrees":[
                {"path":repo,"open_workspace_id":"w5","is_linked_worktree":false},
                {"path":tree,"open_workspace_id":"w2","is_linked_worktree":true}
            ]}}),
        );
    };
    anchored(&rig);
    let workspace = |agent: Value| {
        json!({"result":{"panes":[
            {"pane_id":"w2:p1","terminal_id":"term_child","workspace_id":"w2","agent":"pi","agent_status":"done","cwd":tree},
            {"pane_id":"w5:p1","workspace_id":"w5","agent":agent,"cwd":repo}
        ]}})
    };
    rig.put(
        "workspaces.json",
        &json!({"result":{"workspaces":[{"workspace_id":"w5","focused":false,"pane_count":1}]}}),
    );
    // An agent in the anchor keeps it; the record stays for the next child's close.
    let after = |agent: Value| json!({"result":{"panes":[{"pane_id":"w5:p1","workspace_id":"w5","agent":agent,"cwd":repo}]}});
    rig.put("panes.json", &workspace(json!("pi")));
    rig.put("panes-after.json", &after(json!("pi")));
    let (code, closed) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(closed["worktree"].get("anchor_closed"), None);
    assert!(!rig.log("herdr.log").contains("workspace close w5"));
    assert!(repo.join(".git/agent-worktree-anchor").exists());
    // An idle anchor with one agentless pane closes after the last child.
    git(&repo, &["branch", "feat/x"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--lock",
            "--reason",
            "agent:worktree",
            ".worktrees/x",
            "feat/x",
        ],
    );
    anchored(&rig);
    item(&rig, "local");
    rig.put("panes.json", &workspace(Value::Null));
    rig.put("panes-after.json", &after(Value::Null));
    let (code, closed) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(closed["worktree"]["anchor_closed"], "w5");
    assert!(rig.log("herdr.log").contains("workspace close w5"));
    assert!(!repo.join(".git/agent-worktree-anchor").exists());
}

#[test]
fn remote_prune_applies_nonempty_plan_and_reports_teardown_failures() {
    for (selector, fail) in [("8103", false), ("netcup", true)] {
        let (rig, tree) = close_rig(&format!("remote-prune-{fail}"));
        advance_main(&rig);
        rig.put_state(
            &["state", "worktrees", "--put"],
            &json!([{
                "repo":rig.dir.join("home/repo"), "path":tree, "branch":"feat/x"
            }]),
        );
        panes(&rig, "working", &tree);
        rig.peer();
        let _observer = place::peer_observer(&rig);
        rig.put("panes.json", &json!({"result":{"panes":[]}}));
        rig.config(&format!(
            "remote_command = [{}]\n",
            json!(env!("CARGO_BIN_EXE_dogsled"))
        ));
        // Replace only SSH transport: both host doctor and host prune use the real
        // CLI, repository checks, teardown, serialization, and client decoding.
        rig.script(
            "ssh",
            "#!/bin/sh\nfor last; do :; done\nexec sh -c \"$last\"\n",
        );
        if fail {
            fs::write(rig.dir.join("hook-fails"), "").unwrap();
        }
        let out = rig.run(&["prune", "--yes", "worktrees", "--host", selector]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(if fail { 2 } else { 0 }),
            "{stdout}\n{stderr}"
        );
        assert!(stdout.contains("[remove]"), "{stdout}");
        assert_eq!(tree.exists(), fail, "{stdout}\n{stderr}");
        if fail {
            assert!(stdout.contains("failed: teardown command"), "{stdout}");
        }
    }
}

#[test]
fn prune_tries_every_entry_and_reports_each_failure() {
    let (rig, tree) = close_rig("prune-continues");
    let repo = rig.dir.join("home/repo").canonicalize().unwrap();
    // The feature is merged; its teardown fails. A stale registration comes after it.
    git(&tree, &["commit", "-q", "--allow-empty", "-m", "feature"]);
    let ahead = git(
        &tree,
        &[
            "commit-tree",
            "-p",
            "feat/x",
            "-m",
            "after the feature",
            "feat/x^{tree}",
        ],
    );
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/main", ahead.trim()],
    );
    let gone = repo.join(".worktrees/gone");
    rig.put_state(&["state", "worktrees", "--put"],
        &json!([{"repo":repo,"path":tree,"branch":"feat/x"},{"repo":repo,"path":gone,"branch":"gone"}]),
    );
    rig.put("panes.json", &json!({"result":{"panes":[]}}));
    fs::write(rig.dir.join("hook-fails"), "").unwrap();
    let out = rig.run(&["prune", "--yes", "worktrees"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains(&format!(
        "dropped the stale registration of {}",
        gone.display()
    )));
    assert!(stdout.contains("failed: teardown command"), "{stdout}");
    // The command's own message.
    assert!(stdout.contains("teardown failed: stack busy"), "{stdout}");
    assert!(tree.exists());
    assert_eq!(registered(&rig), [json!(tree)]);
}

#[test]
fn doctor_lists_each_linked_worktree_once_and_never_the_main_checkout() {
    let (rig, tree) = close_rig("close-repo-identity");
    let repo = rig.dir.join("home/repo");
    // The remote default branch is ahead of the main checkout, and the feature is in it.
    git(&tree, &["commit", "-q", "--allow-empty", "-m", "feature"]);
    let ahead = git(
        &tree,
        &[
            "commit-tree",
            "-p",
            "feat/x",
            "-m",
            "after the feature",
            "feat/x^{tree}",
        ],
    );
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/main", ahead.trim()],
    );
    git(
        &repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    // The same repository is registered under its path and through a symlink.
    let link = rig.dir.join("home/link");
    std::os::unix::fs::symlink(&repo, &link).unwrap();
    rig.put_state(&["state", "repositories", "--put"], &json!([repo, link]));
    rig.put("panes.json", &json!({"result":{"panes":[]}}));
    let (_, plan) = rig.json(&["doctor"]);
    let trees: Vec<_> = plan["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["class"] == "worktrees")
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(trees, [tree.display().to_string()], "{plan}");
}

#[test]
fn doctor_finds_a_squashed_branch_held_only_by_an_idle_shell_and_prune_removes_it() {
    let (rig, tree) = close_rig("close-squash");
    let repo = rig.dir.join("home/repo");
    fs::write(tree.join("feature"), "work\n").unwrap();
    git(&tree, &["add", "feature"]);
    git(&tree, &["commit", "-q", "-m", "feature"]);
    fs::write(repo.join("other"), "main\n").unwrap();
    git(&repo, &["add", "other"]);
    git(&repo, &["commit", "-q", "-m", "main moves"]);
    git(&repo, &["merge", "-q", "--squash", "feat/x"]);
    git(&repo, &["commit", "-q", "-m", "feature (#1)"]);
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w2:p1","workspace_id":"w2","agent":"pi","agent_status":"done","cwd":tree},
            {"pane_id":"w2:p2","workspace_id":"w2","agent":null,"cwd":tree}
        ]}}),
    );
    rig.put(
        "agents.json",
        &json!({"result":{"agents":[{"pane_id":"w2:p1","agent":"pi","agent_status":"done",
            "terminal_id":"term_child","completion_seq":2,"state_change_seq":2}]}}),
    );
    rig.done("term_child", "w2:p1", 2);
    let (_, plan) = rig.json(&["doctor"]);
    let entry = |plan: &Value| {
        plan["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["class"] == "worktrees")
            .cloned()
            .unwrap_or_else(|| panic!("{plan}"))
    };
    assert_eq!(entry(&plan)["removable"], true);
    assert!(
        entry(&plan)["detail"]
            .as_str()
            .unwrap()
            .contains("applied to main by")
    );
    // The child is closed by its owner's `dogsled close`; only its shell tab remains.
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[{"pane_id":"w2:p2","workspace_id":"w2","agent":null,"cwd":tree}]}}),
    );
    let (_, plan) = rig.json(&["doctor"]);
    assert_eq!(entry(&plan)["removable"], true, "{plan}");
    let out = rig.run(&["prune", "--yes", "worktrees"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(rig.log("herdr.log").contains("workspace close w2"));
    assert_eq!(rig.log("hook.log"), hook_log(&rig, &tree));
    assert!(!tree.exists());
    // The squashed branch is not an ancestor, but dogsled's integration check finds it applied.
    assert!(!branch_exists(&rig, "feat/x"));
    assert!(String::from_utf8_lossy(&out.stdout).contains("branch deleted"));
}

#[test]
fn close_shuts_a_pane_outside_any_worktree_and_routes_remote_items_over_ssh() {
    let (rig, _) = close_rig("close-pane");
    panes(&rig, "idle", &rig.dir.join("home"));
    let out = rig.run(&["close", "w2:p1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(rig.log("herdr.log").contains("pane close w2:p1"));
    assert_eq!(rig.log("hook.log"), "");

    rig.peer();
    let _observer = rig.serve();
    wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"]
            .as_array()
            .is_some_and(|hosts| {
                hosts
                    .iter()
                    .any(|host| host["id"] == "8103" && host["target"] == "netcup-dev")
            })
    });
    item(&rig, "8103");
    rig.script(
        "ssh",
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$RIG/ssh.log"
case "$*" in
  *'host close w2:p1'*) printf '%s\n' '{"pane":"w2:p1","worktree":null,"pane_closed":true}' ;;
  *) echo unexpected >&2; exit 2 ;;
esac
"#,
    );
    let (code, closed) = rig.json(&["close", "w2:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert!(rig.log("ssh.log").contains("netcup-dev"));
    assert!(rig.items()[0]["closed_ms"].is_u64());
}

#[test]
fn doctor_reports_a_worktree_made_on_a_branch_that_already_had_commits() {
    let (rig, _) = close_rig("close-made-on-work");
    rig.config("[cleanup]\nrepositories = [\"~/repo\"]\n");
    let repo = rig.dir.join("home/repo");
    // feat/y gets a commit of its own, adding a file, in a worktree that is then removed.
    git(&repo, &["worktree", "add", "-q", "-b", "feat/y", "scratch"]);
    fs::write(repo.join("scratch/work.txt"), "work\n").unwrap();
    git(&repo.join("scratch"), &["add", "work.txt"]);
    git(&repo.join("scratch"), &["commit", "-q", "-m", "work"]);
    git(&repo, &["worktree", "remove", "scratch"]);
    git(&repo, &["worktree", "add", "-q", ".worktrees/y", "feat/y"]);
    fs::write(rig.dir.join("clock"), (now() + 2 * 86_400_000).to_string()).unwrap();
    let (_, plan) = rig.json(&["doctor"]);
    let entry = plan["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["tree"]["branch"] == "feat/y")
        .cloned()
        .unwrap();
    // Its HEAD never moved, but the branch holds a commit main does not have.
    assert!(
        entry["detail"]
            .as_str()
            .unwrap()
            .contains("commits are not held"),
        "{entry}"
    );
    assert_eq!(entry["removable"], false);
}

#[test]
fn doctor_removes_a_worktree_with_no_commits_without_an_age_rule() {
    let (rig, tree) = close_rig("close-empty");
    // The configured repository is how doctor finds it: nothing registered, no pane in it.
    rig.config("[cleanup]\nrepositories = [\"~/repo\", \"~/gone\"]\n");
    let found = |rig: &Rig| {
        let (_, plan) = rig.json(&["doctor"]);
        plan["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["class"] == "worktrees")
            .cloned()
    };
    // Main moves on, so feat/x is an ancestor of main. That is not a merge: a new worktree
    // whose HEAD never moved is ordinary work.
    git(
        &rig.dir.join("home/repo"),
        &["commit", "-q", "--allow-empty", "-m", "main moves on"],
    );
    assert_eq!(found(&rig).unwrap()["removable"], true);
    fs::write(rig.dir.join("clock"), (now() + 2 * 86_400_000).to_string()).unwrap();
    let entry = found(&rig).unwrap();
    assert_eq!(entry["detail"], "branch feat/x merged into main; no holds");
    assert_eq!(entry["removable"], true);
    let (_, plan) = rig.json(&["doctor"]);
    assert!(
        plan["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["class"] == "repositories"
                && e["id"] == rig.dir.join("home/gone").display().to_string()
                && e["removable"] == false)
    );
    let out = rig.run(&["prune", "--yes", "worktrees"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(rig.log("hook.log"), hook_log(&rig, &tree));
    assert!(!tree.exists());
}

#[test]
fn doctor_finds_integrated_and_pushed_branches_without_a_worktree_and_prune_deletes_them() {
    let (rig, _) = close_rig("close-branches");
    let repo = rig.dir.join("home/repo");
    rig.put_state(&["state", "repositories", "--put"], &json!([repo]));
    let branch = |name: &str| {
        let path = rig.dir.join(format!("home/{name}"));
        git(
            &repo,
            &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()],
        );
        fs::write(path.join(name), "work\n").unwrap();
        git(&path, &["add", name]);
        git(&path, &["commit", "-q", "-m", name]);
        git(&repo, &["worktree", "remove", path.to_str().unwrap()]);
    };
    for name in ["done", "local", "pushed"] {
        branch(name);
    }
    git(&repo, &["merge", "-q", "--squash", "done"]);
    git(&repo, &["commit", "-q", "-m", "done (#1)"]);
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/pushed", "pushed"],
    );
    let (_, plan) = rig.json(&["doctor"]);
    let branches: Vec<_> = plan["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["class"] == "branches")
        .map(|e| {
            let id = e["id"].as_str().unwrap();
            (
                id.rsplit_once(' ').unwrap().1.to_owned(),
                e["detail"]
                    .as_str()
                    .unwrap()
                    .split(", the last")
                    .next()
                    .unwrap()
                    .to_owned(),
                e["removable"].as_bool().unwrap(),
            )
        })
        .collect();
    let done = git(&repo, &["rev-parse", "--short=10", "main"]);
    assert_eq!(
        branches,
        [
            (
                "done".into(),
                format!("applied to main by {}", done.trim()),
                true
            ),
            (
                "local".into(),
                "commits are not held by the default branch or a refreshed remote ref".into(),
                false
            ),
            (
                "pushed".into(),
                "every commit is on a refreshed remote ref".into(),
                true
            ),
        ],
        "{plan}"
    );
    let out = rig.run(&["prune", "--yes", "branches"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let left = git(&repo, &["branch", "--format=%(refname:short)"]);
    assert_eq!(
        left.lines().collect::<Vec<_>>(),
        ["feat/x", "local", "main"]
    );
}

/// A locked detached worktree with one commit, as an agent checkout whose branch is gone. It
/// has no branch to land, so its commits must be held by the default branch or a remote.
fn detached_rig(name: &str) -> (Rig, PathBuf) {
    let (rig, _) = close_rig(name);
    let repo = rig.dir.join("home/repo");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--lock",
            "--reason",
            "agent:worktree",
            "--detach",
            ".worktrees/detached",
        ],
    );
    let detached = repo.join(".worktrees/detached").canonicalize().unwrap();
    fs::write(detached.join("work"), "detached work").unwrap();
    git(&detached, &["add", "work"]);
    git(&detached, &["commit", "-q", "-m", "detached work"]);
    // Herdr shows the detached checkout in its own workspace, as any agent checkout.
    let mut worktrees = rig.read("herdr-worktrees");
    worktrees["result"]["worktrees"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path":detached,"open_workspace_id":"w3","is_linked_worktree":true}));
    rig.put("herdr-worktrees", &worktrees);
    (rig, detached)
}

/// The detached checkout's own commit, which no ref holds until a test says so.
fn detached_head(rig: &Rig) -> String {
    git(
        &rig.dir.join("home/repo/.worktrees/detached"),
        &["rev-parse", "HEAD"],
    )
    .trim()
    .to_string()
}

/// A pane that works in `tree`, as the child of a close.
fn detached_panes(rig: &Rig, tree: &Path) {
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w1:p1","workspace_id":"w1","agent":"pi","agent_status":"working"},
            {"pane_id":"w3:p1","terminal_id":"term_detached","workspace_id":"w3","agent":"pi","agent_status":"idle","cwd":tree}
        ]}}),
    );
}

#[test]
fn close_removes_a_clean_detached_checkout_without_inventing_a_branch() {
    let (rig, tree) = detached_rig("close-detached-native");
    let repo = rig.dir.join("home/repo");
    // The default branch holds the detached commit, so nothing is lost with the checkout.
    git(
        &repo,
        &["merge", "-q", "--ff-only", detached_head(&rig).trim()],
    );
    detached_panes(&rig, &tree);
    item(&rig, "local");
    let before = git(&repo, &["branch", "--format=%(refname:short)"]);
    let (code, closed) = rig.json(&["close", "w3:p1"]);
    assert_eq!(code, 0, "{closed}");
    // The checkout is gone, and no branch was named for it or deleted.
    assert!(!tree.exists());
    assert_eq!(
        closed["worktree"]["path"],
        json!(tree.display().to_string())
    );
    assert_eq!(closed["worktree"]["branch"], "");
    assert_eq!(closed["worktree"]["branch_deleted"], false);
    assert_eq!(
        git(&repo, &["branch", "--format=%(refname:short)"]),
        before,
        "close must not invent or delete a branch for a detached checkout"
    );
    // The teardown ran in the checkout, with an empty branch placeholder.
    let main = repo.canonicalize().unwrap().display().to_string();
    assert_eq!(
        rig.log("hook.log"),
        format!("{} {}  {}\n", tree.display(), main, tree.display())
    );
    assert!(rig.log("herdr.log").contains("workspace close w3"));
}

#[test]
fn close_removes_a_detached_checkout_a_remote_holds_once_its_owner_is_gone() {
    let (rig, tree) = detached_rig("close-detached-remote");
    let repo = rig.dir.join("home/repo");
    // A refreshed remote ref holds the commit, so nothing is lost with the checkout.
    git(
        &repo,
        &[
            "update-ref",
            "refs/remotes/origin/detached",
            detached_head(&rig).trim(),
        ],
    );
    detached_panes(&rig, &tree);
    // No item: no owner holds the checkout, so the close takes it.
    let (code, closed) = rig.json(&["close", "w3:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert!(!tree.exists());
    assert_eq!(closed["worktree"]["branch_deleted"], false);
    assert_eq!(
        git(&repo, &["branch", "--format=%(refname:short)"]),
        "feat/x\nmain\n"
    );
}

#[test]
fn close_saves_a_detached_checkout_whose_commits_no_other_ref_holds() {
    let (rig, tree) = detached_rig("close-detached-unheld");
    // A commit no ref holds: its work would be lost with the checkout.
    fs::write(tree.join("more"), "more work").unwrap();
    git(&tree, &["add", "more"]);
    git(&tree, &["commit", "-q", "-m", "more work"]);
    detached_panes(&rig, &tree);
    item(&rig, "local");
    let head = git(&tree, &["rev-parse", "HEAD"]);
    let (code, closed) = rig.json(&["close", "w3:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert!(!tree.exists());
    assert!(closed["recovery"]["id"].is_string());
    let reference = format!(
        "refs/dogsled/recovery/{}^",
        closed["recovery"]["id"].as_str().unwrap()
    );
    assert_eq!(
        git(&rig.dir.join("home/repo"), &["rev-parse", &reference]),
        head
    );
}

#[test]
fn close_saves_a_dirty_detached_checkout_before_removal() {
    let (rig, tree) = detached_rig("close-detached-dirty");
    detached_panes(&rig, &tree);
    item(&rig, "local");
    fs::write(tree.join("scratch"), "untracked").unwrap();
    let (code, closed) = rig.json(&["close", "w3:p1"]);
    assert_eq!(code, 0, "{closed}");
    assert!(!tree.exists());
    let reference = format!(
        "refs/dogsled/recovery/{}:scratch",
        closed["recovery"]["id"].as_str().unwrap()
    );
    assert_eq!(
        git(&rig.dir.join("home/repo"), &["show", &reference]),
        "untracked"
    );
}

#[test]
fn doctor_lists_a_detached_worktree_and_prune_removes_it_once_a_remote_holds_its_head() {
    let (rig, _) = close_rig("close-detached");
    let repo = rig.dir.join("home/repo");
    rig.put_state(&["state", "repositories", "--put"], &json!([repo]));
    rig.put("panes.json", &json!({"result":{"panes":[]}}));
    git(
        &repo,
        &["worktree", "add", "-q", "--detach", ".worktrees/probe"],
    );
    let probe = repo.join(".worktrees/probe").canonicalize().unwrap();
    fs::write(probe.join("work"), "detached work").unwrap();
    git(&probe, &["add", "work"]);
    git(&probe, &["commit", "-q", "-m", "detached work"]);
    let head = git(&probe, &["rev-parse", "--short=10", "HEAD"]);
    let entry = |rig: &Rig| {
        let (_, plan) = rig.json(&["doctor"]);
        plan["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == json!(probe))
            .cloned()
            .unwrap_or_else(|| panic!("{plan}"))
    };
    let found = entry(&rig);
    assert_eq!(found["tree"]["branch"], "");
    assert!(
        found["detail"]
            .as_str()
            .unwrap()
            .starts_with(&format!("detached at {} commits are not held", head.trim())),
        "{found}"
    );
    assert_eq!(found["removable"], false);
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/feature", head.trim()],
    );
    fs::write(probe.join("scratch"), "x").unwrap();
    let found = entry(&rig);
    assert_eq!(
        found["detail"],
        format!(
            "detached at {} every commit is on a refreshed remote ref; uncommitted changes (1 paths): scratch; no holds",
            head.trim()
        )
    );
    assert_eq!(found["removable"], false);
    fs::remove_file(probe.join("scratch")).unwrap();
    assert_eq!(entry(&rig)["removable"], true);
    // `close` removes an agent worktree. This probe is unlocked, so it is someone's own
    // checkout: the pane closes and the checkout stays.
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[{"pane_id":"w3:p1","workspace_id":"w3","agent":"pi","agent_status":"idle","cwd":probe}]}}),
    );
    let out = rig.run(&["close", "w3:p1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(probe.exists());
    rig.put("panes.json", &json!({"result":{"panes":[]}}));
    let out = rig.run(&["prune", "--yes", "worktrees"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(
        stdout.contains(&format!("removed {}", probe.display())),
        "{stdout}"
    );
    assert!(!probe.exists());
    assert!(rig.log("hook.log").contains(&format!(
        "{} {}  {}",
        probe.display(),
        repo.canonicalize().unwrap().display(),
        probe.display()
    )));
}

#[test]
fn lead_holder_blocks_checkout_removal() {
    let (rig, tree) = close_rig("close-lead-holder");
    let repo = rig.dir.join("home/repo");
    fs::write(tree.join("feature"), "work\n").unwrap();
    git(&tree, &["add", "feature"]);
    git(&tree, &["commit", "-q", "-m", "feature"]);
    git(&repo, &["merge", "-q", "--squash", "feat/x"]);
    git(&repo, &["commit", "-q", "-m", "feature (#1)"]);
    // Only an exited lead's shell remains in the landed checkout.
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w2:p2","workspace_id":"w2","agent":null,"cwd":tree,"terminal_id":"lead-term"}
        ]}}),
    );
    let (_, plan) = rig.json(&["doctor"]);
    let entry = |plan: &Value| {
        plan["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["class"] == "worktrees")
            .cloned()
            .unwrap_or_else(|| panic!("{plan}"))
    };
    assert_eq!(entry(&plan)["removable"], true, "{plan}");
    rig.database()
        .execute(
            "INSERT INTO leads (id, name, repository_path, repository_origin,
                repository_relative, repository_working_root, prompt, validity_version,
                validity_created_ms, created_ms, phase, pane, terminal, workspace, updated_ms)
             VALUES ('x', 'lead-x', ?1, 'https://example.org/repo.git', 'repo', ?1, 'first',
                1, 1, 1, 'ready', 'w2:p2', 'lead-term', 'w2', 1)",
            [repo.display().to_string()],
        )
        .unwrap();
    let (_, plan) = rig.json(&["doctor"]);
    assert_eq!(entry(&plan)["removable"], false, "{plan}");
    assert!(
        entry(&plan)["detail"]
            .as_str()
            .unwrap()
            .contains("lead lead-x works in this checkout"),
        "{plan}"
    );
    let out = rig.run(&["prune", "--yes", "worktrees"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!rig.log("herdr.log").contains("workspace close w2"));
    assert!(!rig.log("herdr.log").contains("pane close w2:p2"));
    assert_eq!(rig.log("hook.log"), "");
    assert!(tree.join("feature").exists());
}

/// Herdr reuses pane IDs. A close request names its item, so a peer close of an earlier
/// launch removes that launch's own checkout, never the checkout of a later launch in the
/// same pane. local-mac answered a close of `refactor-api-event-family-reads` on `w1KC:p1`
/// with the checkout of a later launch there.
#[test]
fn a_requested_close_removes_its_own_launchs_checkout_in_a_reused_pane() {
    let (rig, earlier) = close_rig("close-reused-pane-request");
    let repo = rig.dir.join("home/repo");
    fs::write(earlier.join("work"), b"committed\n").unwrap();
    git(&earlier, &["add", "work"]);
    git(&earlier, &["commit", "-qm", "work"]);
    git(&repo, &["merge", "--ff-only", "feat/x"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--lock",
            "--reason",
            "agent:worktree",
            "-b",
            "feat/later",
            ".worktrees/later",
        ],
    );
    let later = repo.join(".worktrees/later").canonicalize().unwrap();
    // The pane is gone: only the caller's pane is live.
    rig.put(
        "panes.json",
        &json!({"result":{"panes":[
            {"pane_id":"w1:p1","workspace_id":"w1","agent":"pi","agent_status":"working"}
        ]}}),
    );
    rig.put_items(&json!([]));
    let common = repo.join(".git").canonicalize().unwrap();
    for (id, tree, generation, confirmed) in
        [("earlier", &earlier, "a", 10), ("later", &later, "b", 20)]
    {
        let gitdir = PathBuf::from(git(tree, &["rev-parse", "--absolute-git-dir"]).trim())
            .canonicalize()
            .unwrap();
        let generation = generation.repeat(32);
        fs::write(gitdir.join("dogsled-checkout-id"), &generation).unwrap();
        let checkout = json!({"repo":repo.canonicalize().unwrap(),"path":tree,
            "branch":git(tree, &["branch", "--show-current"]).trim(),
            "head":git(tree, &["rev-parse", "HEAD"]).trim(),
            "identity":{"common":common,"gitdir":gitdir,"generation":generation}});
        rig.put_launch_progress(id, &json!({"request":{"id":id,
            "action":{"type":"agent","kind":"pi","name":id,"message":"go"},
            "host":"local","cwd":tree,"pane":null,"workspace":"w2","workspace_name":"x","owner":"w1:p1"},
            "pane":"w2:p1","terminal":format!("term_{id}"),"attempted":true,"confirmed":true,
            "result":{"checkout":checkout,"launch_confirmed_ms":confirmed},"error":null}));
    }
    let request = json!({"item":"earlier","created_ms":1,"owner_pane":"w1:p1",
        "owner_session":"owner-session","host":"local"});
    let (code, closed) = rig.json(&[
        "host",
        "close",
        "w2:p1",
        "--preservation-request",
        &request.to_string(),
    ]);
    assert_eq!(code, 0, "{closed}");
    assert_eq!(closed["worktree"]["path"], json!(earlier), "{closed}");
    assert!(!earlier.exists());
    assert!(later.exists());
}
