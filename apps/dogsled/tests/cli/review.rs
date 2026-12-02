use super::*;
use std::io::{BufRead as _, Write as _};
use std::process::Stdio;
use std::time::{Duration, Instant};

#[test]
fn closed_wrapper_stdout_preserves_full_log_and_child_exit() {
    let rig = Rig::new("closed-output");
    let fifo = rig.dir.join("continue");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    // The command records its own process id, so the test can name the process the
    // wrapper started. That command leads a process group of its own.
    let script = "echo $$ > \"$RIG/command-pid\"; echo first; read -r ready < \"$RIG/continue\"; echo second; echo third >&2; exit 7";
    rig.claim("closed-output", &["sh", "-c", script]);
    let mut command = rig.cmd(&["exec", "closed-output", "--", "sh", "-c", script]);
    command.stdout(Stdio::piped());
    // The test owns the wrapper as its own child, so the test reaps it and reads its
    // exit status. A failed assertion kills the wrapper and its own group.
    let mut owned = Owned::spawn(&mut command);
    // The command leads a group of its own, so the wrapper's group does not cover it.
    // The test owns that group too, or the command outlives the test.
    let command_pid = read_pid(&rig.dir.join("command-pid"), "the command");
    let command = Owned::adopt(command_pid);
    let mut output = std::io::BufReader::new(owned.child_mut().stdout.take().unwrap());
    // The read is bounded, so a wrapper that never prints fails the test on the bound
    // instead of hanging it. The reader thread sends the first line and ends, so the
    // test joins it without waiting for the still-running wrapper.
    let (send, recv) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut first = String::new();
        let read = output.read_line(&mut first);
        let _ = send.send((read, first));
    });
    let (read, first) = recv
        .recv_timeout(PROCESS_DEADLINE)
        .unwrap_or_else(|error| panic!("the wrapper wrote no line: {error}"));
    reader.join().unwrap();
    let read = read.unwrap_or_else(|error| panic!("the wrapper's first line failed: {error}"));
    assert!(
        read > 0,
        "the wrapper closed its output before the first line"
    );
    assert_eq!(first, "first\n");
    // The FIFO is opened without blocking, so the write never waits for an open that
    // may never come. The writer stays open through the acknowledgement, so the reader
    // never sees an early end.
    let mut writer = open_fifo(&fifo);
    writer.write_all(b"go\n").unwrap();
    writer.flush().unwrap();
    // The wrapper's reaped exit status is the proof that it ended.
    assert_eq!(owned.wait().code(), Some(7));
    let log = rig.log("state/jobs/closed-output.log");
    for line in ["first\n", "second\n", "third\n"] {
        assert!(log.contains(line), "{log}");
    }
    assert_eq!(rig.job("closed-output")["exit"], 7);
    // The command's group is gone before the test ends, so no command outlives its test.
    drop(command);
    assert!(
        wait_gone(command_pid, PROCESS_DEADLINE),
        "the command outlived its test"
    );
}

/// An entry rendezvous with no open descriptor until the fake tool connects.
struct ToolEntry {
    path: PathBuf,
    entered: std::sync::mpsc::Receiver<Instant>,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl ToolEntry {
    fn new(rig: &Rig) -> Self {
        let path = rig.dir.join("tool-entry");
        assert!(
            Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let fifo = path.clone();
        let (send, entered) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            let opened = fs::File::open(fifo).unwrap();
            let _ = send.send(Instant::now());
            drop(opened);
        });
        Self {
            path,
            entered,
            reader: Some(reader),
        }
    }
}

impl Drop for ToolEntry {
    fn drop(&mut self) {
        // A failure before tool entry must also release and join the blocked reader.
        let _release = open_fifo(&self.path);
        if let Some(reader) = self.reader.take() {
            reader.join().unwrap();
        }
        fs::remove_file(&self.path).unwrap();
    }
}

fn deadline_output(
    rig: &Rig,
    tool: &str,
    args: &[&str],
) -> (std::process::ExitStatus, String, String) {
    let entry = ToolEntry::new(rig);
    rig.script(
        tool,
        "#!/bin/sh\nexec 3>\"$RIG/tool-entry\"\nexec sleep 30\n",
    );
    let started = Instant::now();
    let mut command = rig.start(args);
    let status = command.wait();
    let exited = Instant::now();
    let (stdout, stderr) = command.output();
    // Liveness bounds startup; FIFO open proves the measured operation really began.
    let entered = entry
        .entered
        .recv_timeout((started + PROCESS_DEADLINE).saturating_duration_since(Instant::now()))
        .unwrap_or_else(|error| panic!("{tool} was not entered for {args:?}: {error}; status={status:?}, stdout={stdout:?}, stderr={stderr:?}, tickets={:?}", rig.tickets()));
    let max_ms: u64 = args.windows(2).find(|pair| pair[0] == "--max").unwrap()[1]
        .strip_suffix("ms")
        .unwrap()
        .parse()
        .unwrap();
    // --max covers setup too; overshoot is measured only from tool entry.
    assert!(
        exited.duration_since(entered) < Duration::from_millis(max_ms) + Duration::from_secs(2)
    );
    assert!(started.elapsed() < PROCESS_DEADLINE);
    (status, stdout, stderr)
}

#[test]
fn deadline_includes_discovery_and_placement_ssh() {
    for (name, args) in [
        ("wait-discovery", vec!["wait", "unknown", "--max", "1500ms"]),
        // --max starts at process start. The placement cases must reach ssh before it
        // expires even on a loaded host; overshoot is still measured from ssh entry.
        (
            "run-placement",
            vec![
                "run", "--host", "netcup", "--wait", "--max", "5000ms", "--", "true",
            ],
        ),
        (
            "agent-placement",
            vec![
                "agent",
                "--host",
                "netcup",
                "--kind",
                "pi",
                "--name",
                "worker",
                "--message",
                "hello",
                "--max",
                "5000ms",
            ],
        ),
    ] {
        let rig = Rig::new(name);
        if name == "wait-discovery" {
            rig.peer();
            rig.ingest_peers();
        } else {
            rig.placement_capacity();
            rig.launch_peer();
        }
        let _publisher = super::observation::seeded(&rig);
        let (status, stdout, stderr) = if name == "wait-discovery" {
            rig.script("ssh", "#!/bin/sh\nexec sleep 30\n");
            let start = Instant::now();
            let out = rig.run(&args);
            assert!(start.elapsed() < Duration::from_secs(2));
            (
                out.status,
                String::from_utf8(out.stdout).unwrap(),
                String::from_utf8(out.stderr).unwrap(),
            )
        } else {
            deadline_output(&rig, "ssh", &args)
        };
        let diagnostic = format!("{name}: status={status:?}, stdout={stdout:?}, stderr={stderr:?}");
        if name == "wait-discovery" {
            // Unknown-name lookup consumes the publication and makes no discovery SSH call.
            // --max starts at process start, so it leaves room for startup on a loaded host;
            // an SSH call would still hit this deadline inside the 2 s elapsed check and exit 124.
            assert_eq!(status.code(), Some(2), "{diagnostic}");
            assert!(!stderr.contains("deadline reached"), "{diagnostic}");
        } else if name == "agent-placement" {
            assert_eq!(status.code(), Some(2), "{diagnostic}");
            assert!(stderr.contains("deadline reached"), "{diagnostic}");
            let mut json_args = args.clone();
            json_args.push("--json");
            let (status, stdout, _) = deadline_output(&rig, "ssh", &json_args);
            let report: Value = serde_json::from_str(&stdout).unwrap();
            assert_eq!(status.code(), Some(2), "{report}");
            assert_eq!(report["deadline"], true, "{report}");
        } else {
            assert_eq!(status.code(), Some(124), "{diagnostic}");
            assert_eq!(stdout, "still running\n", "{diagnostic}");
        }
    }
}

#[test]
fn command_deadline_bounds_local_git_and_remote_report() {
    let rig = Rig::new("hung-git");
    rig.snapshot("state", now(), 0.0, 8);
    let _publisher = super::observation::seeded(&rig);
    // Entry is liveness, not the behaviour bound: 5 s is above 3x the loaded
    // startup maximum (106 ms), with a 5 s floor for Mac startup exceeding 1.5 s.
    // The entry-to-exit overshoot remains --max + 2 s.
    let (status, _, _) = deadline_output(
        &rig,
        "git",
        &["run", "--wait", "--max", "5000ms", "--", "true"],
    );
    assert_eq!(status.code(), Some(124));

    let rig = Rig::new("remote-deadline-report");
    rig.peer();
    rig.put_items(&json!([{"id":"remote","kind":"job","host":"8103","pane":"w9:p1","owner_pane":"w1:p1","name":null,"created_ms":0,"closed_ms":null}]));
    rig.ingest_peers();
    let _publisher = super::observation::seeded(&rig);
    let entry = ToolEntry::new(&rig);
    rig.script("ssh", "#!/bin/sh\nexec 3>\"$RIG/tool-entry\"\nprintf '%s\\n' '{\"deadline\":true,\"error\":\"deadline reached: git clone\"}'; exit 2\n");
    // Give SSH the same entry allowance; its immediate deadline report must still
    // be handled within the original short bound, independently of startup.
    let started = Instant::now();
    let mut command = rig.start(&["wait", "remote", "--max", "5000ms"]);
    let status = command.wait();
    let exited = Instant::now();
    let (stdout, stderr) = command.output();
    let entered = entry
        .entered
        .recv_timeout((started + PROCESS_DEADLINE).saturating_duration_since(Instant::now()))
        .unwrap_or_else(|error| panic!("remote report was not entered: {error}; status={status:?}, stdout={stdout:?}, stderr={stderr:?}"));
    assert_eq!(status.code(), Some(124));
    assert_eq!(stdout, "still running\n");
    assert!(exited.duration_since(entered) < Duration::from_secs(2));
    assert!(started.elapsed() < PROCESS_DEADLINE);
}

#[test]
fn command_deadline_bounds_host_lock_wait() {
    let rig = Rig::new("locked-placement");
    rig.snapshot("state", now(), 0.0, 8);
    let _publisher = super::observation::seeded(&rig);
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(rig.dir.join("state/host.lock"))
        .unwrap();
    lock.lock().unwrap();
    let start = Instant::now();
    // The command is the test's own child, so the test owns and reaps it. Its output and
    // its exit status come from bounded waits: a command that never ends fails the test
    // on the bound instead of hanging the suite, and a failed assertion kills the
    // command and its group.
    // Behaviour budget includes startup before the already-held host lock.
    let mut placement = rig.start(&["place", "--wait", "--max", "1500ms"]);
    let status = placement.wait();
    let (stdout, stderr) = placement.output();
    // The command's own deadline ends the wait for the held lock, so it reports the
    // deadline and exits. The exit status, not a wall-clock guess, is the proof.
    assert_eq!(
        status.code(),
        Some(124),
        "stdout={stdout:?}, stderr={stderr:?}"
    );
    assert_eq!(stdout, "still running\n");
    // The bounded waits above already cap this test at the process bound, so a command
    // that never ends fails the test instead of hanging the suite. This assertion asks
    // for the command to have finished well inside that bound, with room for a loaded
    // machine. The command's own deadline is what the test is about; this clock only
    // proves the command did not stall.
    assert!(
        start.elapsed() < PROCESS_DEADLINE / 2,
        "the command outlived the test bound"
    );
}

#[test]
fn service_publishes_snapshots_while_remote_action_times_out() {
    let rig = Rig::new("service-hung-peer");
    rig.peer();
    rig.snapshot("state", now(), 9999.0, 1);
    rig.config("free_core_fraction_min = 2\n");
    rig.ingest_peers();
    // Queue without consulting a hung peer, then make that peer hang for admission.
    let publisher = super::observation::seeded(&rig);
    let (_, ticket) = rig.json(&["place", "--host", "netcup"]);
    drop(publisher);
    rig.expire_cache();
    // Admission must have an eligible peer; only the reservation call should hang.
    rig.config("");
    // The blocked admission itself records publications, so every record proves SSH was
    // still running. It never replies: the real SSH deadline must end the admission.
    rig.script(
        "ssh",
        r#"#!/bin/sh
case "$*" in
 *'host observation'*) exit 2 ;;
 *'host snapshot'*) cat "$RIG/remote.json" ;;
 *'host reserve'*)
    "$DOGSLED_BINARY" observation subscribe > "$RIG/publications" &
    subscriber=$!
    printf '%s\n' "$$" > "$RIG/ssh-pid"
    printf '%s\n' "$subscriber" > "$RIG/subscriber-pid"
    ps -o pgid= -p "$$" > "$RIG/ssh-group"
    ps -o pgid= -p "$subscriber" > "$RIG/subscriber-group"
    # Keep SSH blocked even if subscribing fails; both processes inherit its group.
    exec sleep 60
    ;;
 *) exit 2 ;;
esac
"#,
    );
    let out = rig.run(&["serve", "--once", "--interval", "1"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let group: u32 = rig.log("ssh-group").trim().parse().unwrap();
    let subscriber_group: u32 = rig.log("subscriber-group").trim().parse().unwrap();
    assert_eq!(subscriber_group, group);
    for role in ["ssh", "subscriber"] {
        let pid: u32 = rig.log(&format!("{role}-pid")).trim().parse().unwrap();
        if role == "ssh" {
            assert_eq!(pid, group);
        }
        assert!(
            wait_gone(pid, PROCESS_DEADLINE),
            "{role} outlived the admission deadline"
        );
    }
    let mut records: Vec<Value> = rig
        .log("publications")
        .split_inclusive('\n')
        // The deadline can interrupt the subscriber while it writes its final frame.
        .filter(|line| line.ends_with('\n'))
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["local"]["host"].clone())
        .collect();
    // Ledger-only publications can retain the same capacity sample.
    records.dedup_by(|a, b| a["sampled_ms"] == b["sampled_ms"]);
    // The subscription starts inside admission SSH. A newer sample on that connection
    // proves publication advanced while SSH was blocked, regardless of interval counts.
    assert!(
        records.windows(2).any(|pair| {
            pair[1]["sampled_ms"].as_u64().unwrap() > pair[0]["sampled_ms"].as_u64().unwrap()
        }),
        "no sample advanced while admission SSH was blocked: {records:?}"
    );
    for pair in records.windows(2) {
        assert!(pair[1]["sampled_ms"].as_u64().unwrap() > pair[0]["sampled_ms"].as_u64().unwrap());
    }
    let queue = rig.tickets();
    assert_eq!(queue[0]["id"], ticket["ticket"]);
    assert_eq!(queue[0]["state"], "failed");
    assert!(
        queue[0]["error"]
            .as_str()
            .unwrap()
            .contains("deadline reached")
    );
}
