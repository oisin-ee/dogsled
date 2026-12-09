use super::*;

fn serve(rig: &Rig) -> String {
    let mut child = rig.start(&["serve", "--once", "--interval", "1"]);
    let status = child.wait();
    let (_, stderr) = child.output();
    assert!(status.success(), "{stderr}");
    stderr
}

fn context(rig: &Rig) -> String {
    use std::io::Read as _;
    let mut cmd = rig.cmd(&["hook", "context", "--harness", "pi"]);
    cmd.env("HERDR_ENV", "1").stdout(Stdio::piped());
    let mut child = Owned::spawn(&mut cmd);
    assert!(child.wait().success());
    let mut text = String::new();
    child
        .child_mut()
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn lanes(rig: &Rig) -> Value {
    let (code, status) = rig.json(&["status"]);
    assert_eq!(code, 0, "{status}");
    status["hosts"][0]["service_lanes"].clone()
}

#[test]
fn quota_cli_only_requests_and_serve_consumes_the_request() {
    let rig = Rig::new("quota-cli-request");
    let (code, plain) = rig.json(&["quota"]);
    assert_eq!(code, 0, "{plain}");
    assert!(rig.state(&["quota-request"]).is_null());
    let (code, refreshed) = rig.json(&["quota", "--refresh"]);
    assert_eq!(code, 0, "{refreshed}");
    assert_eq!(refreshed, plain);
    assert!(!rig.state(&["quota-request"]).is_null());
    // The CLI reads storage only: no fleet discovery, Herdr, SSH or Keychain.
    assert_eq!(rig.log("herdr.log"), "");
    assert_eq!(rig.log("ssh.log"), "");
    serve(&rig);
    assert!(rig.state(&["quota-request"]).is_null());
}

#[test]
fn lane_status_write_failure_does_not_stop_service() {
    let rig = Rig::new("service-lane-write-refused");
    serve(&rig);
    let db = rig.database();
    db.execute_batch(
        "CREATE TRIGGER fail_lanes_insert BEFORE INSERT ON service_lanes
         BEGIN SELECT RAISE(ABORT, 'lane write refused'); END;
         CREATE TRIGGER fail_lanes_update BEFORE UPDATE ON service_lanes
         BEGIN SELECT RAISE(ABORT, 'lane write refused'); END;",
    )
    .unwrap();
    drop(db);
    rig.fault_host_store("quota", false);
    let lane_error = "dogsled service lane quota: invalid quota snapshot";
    let recording_error =
        "dogsled service lane quota: cannot record lane status: SQLite: lane write refused";
    let journal = serve(&rig);
    assert!(journal.contains(lane_error), "{journal}");
    assert!(journal.contains(recording_error), "{journal}");

    let before = rig.state(&["samples"]).as_array().unwrap().len();
    let mut child = rig.start(&["serve", "--interval", "1"]);
    let deadline = Instant::now() + PROCESS_DEADLINE;
    // Observe publication passes, rather than assuming how long each pass takes.
    while rig.state(&["samples"]).as_array().unwrap().len() < before + 4 {
        assert!(Instant::now() < deadline, "service did not keep publishing");
        std::thread::yield_now();
    }
    child.owned.terminate();
    let (_, journal) = child.output();
    assert_eq!(journal.matches(lane_error).count(), 1, "{journal}");
    assert_eq!(journal.matches(recording_error).count(), 1, "{journal}");
}

#[test]
fn lane_errors_persist_across_service_runs_and_recover_once() {
    let rig = Rig::new("service-lane-recovery");
    let first_ms = now();
    fs::write(rig.dir.join("clock"), first_ms.to_string()).unwrap();
    // Only the quota lane reads this cache. Publication and status remain available.
    rig.fault_host_store("quota", false);
    let mut journal = String::new();
    for pass in 0..2 {
        fs::write(rig.dir.join("clock"), (first_ms + pass * 1_000).to_string()).unwrap();
        journal.push_str(&serve(&rig));
    }
    fs::write(rig.dir.join("clock"), (first_ms + 2_000).to_string()).unwrap();
    let mut observer = rig.serve_at(&rig.dir.join("state"), "3600");
    super::wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"][0]["service_lanes"]
            .as_array()
            .is_some_and(|lanes| {
                lanes
                    .iter()
                    .any(|lane| lane["lane"] == "quota" && lane["repeats"] == 3)
            })
    });
    assert_eq!(
        journal.matches("dogsled service lane quota:").count(),
        1,
        "{journal}"
    );
    let failing = lanes(&rig);
    assert_eq!(failing.as_array().unwrap().len(), 1, "{failing}");
    let lane = &failing[0];
    assert_eq!(lane["lane"], "quota");
    assert_eq!(lane["since_ms"], first_ms);
    assert_eq!(lane["last_ms"], first_ms + 2_000);
    assert_eq!(lane["repeats"], 3);
    let error = lane["error"].as_str().unwrap();
    assert!(error.contains("invalid quota snapshot"), "{error}");
    let time = chrono::DateTime::from_timestamp_millis(i64::try_from(first_ms).unwrap())
        .unwrap()
        .format("%H:%M UTC")
        .to_string();
    let expected = format!("local service: quota lane failing since {time} (x3): {error}");
    for args in [vec!["status"], vec!["status", "--brief"]] {
        let out = rig.start(&args).output().0;
        assert!(out.contains(&expected), "{out}");
    }
    // Hook context keeps the failure but not its growing repeat count.
    let context = context(&rig);
    let stable = format!("local service: quota lane failing since {time}: {error}");
    assert!(context.contains(&stable), "{context}");
    assert!(!context.contains("(x3)"), "{context}");
    let (_, snapshot) = rig.json(&["host", "snapshot"]);
    assert_eq!(snapshot["service_lanes"], failing);

    assert_eq!(lanes(&rig)[0]["repeats"], 3);
    observer.owned.terminate();
    journal.push_str(&observer.output().1);
    drop(observer);
    assert_eq!(
        journal.matches("dogsled service lane quota:").count(),
        1,
        "{journal}"
    );
    rig.fault_host_store("clear-quota", false);
    let mut observer = rig.serve_at(&rig.dir.join("state"), "3600");
    super::wait_publication(&rig, |frame| {
        frame["local"]["host"]["service_lanes"] == json!([])
    });
    observer.owned.terminate();
    let recovered = observer.output().1;
    assert_eq!(
        recovered
            .matches("dogsled service lane quota: recovered")
            .count(),
        1,
        "{recovered}"
    );
    drop(observer);
    assert!(!serve(&rig).contains("dogsled service lane quota:"));
    let _observer = rig.serve_at(&rig.dir.join("state"), "3600");
    super::wait_publication(&rig, |frame| {
        frame["local"]["host"]["service_lanes"] == json!([])
    });
    assert_eq!(lanes(&rig), json!([]));
    for args in [vec!["status"], vec!["status", "--brief"]] {
        let out = rig.start(&args).output().0;
        assert!(!out.contains("lane failing"), "{out}");
    }
    let db = rig.database();
    let (error, since, repeats): (Option<String>, Option<i64>, i64) = db
        .query_row(
            "SELECT error, since_ms, repeats FROM service_lanes WHERE lane = 'quota'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((error, since, repeats), (None, None, 0));
}

#[test]
fn remote_lane_failures_reach_full_brief_and_context_status() {
    let rig = Rig::new("service-lane-remote");
    rig.peer();
    let mut remote = rig.read("remote.json");
    remote["service_lanes"] = json!([{
        "lane":"admission", "error":"remote admission cannot read state",
        "since_ms":43_260_000, "last_ms":43_600_000, "repeats":340
    }]);
    rig.put("remote.json", &remote);
    let _observer = rig.serve();
    super::wait_publication(&rig, |frame| {
        frame["views"]["hosts"]["data"][1]["service_lanes"] == remote["service_lanes"]
    });
    let expected = "netcup service: admission lane failing since 12:01 UTC (x340): remote admission cannot read state";
    for args in [vec!["status"], vec!["status", "--brief"]] {
        let out = rig.start(&args).output().0;
        assert!(out.contains(expected), "{out}");
        assert!(!out.contains("local service:"), "{out}");
    }
    let context = context(&rig);
    assert!(
        context.contains("netcup service: admission lane failing since 12:01 UTC: remote admission cannot read state"),
        "{context}"
    );
    let (_, status) = rig.json(&["status"]);
    assert_eq!(status["hosts"][1]["service_lanes"], remote["service_lanes"]);
}

#[test]
fn handoff_passes_take_no_handoff_file_lock() {
    let rig = Rig::new("service-handoff-no-file-lock");
    rig.done("missing-terminal", "gone:p1", 10);
    // Both the handoff lane and the children lane run a handoff pass here.
    serve(&rig);
    serve(&rig);
    assert!(!rig.dir.join("state/handoff.lock").exists());
    let _observer = rig.serve();
    let failing = lanes(&rig);
    assert!(
        failing
            .as_array()
            .unwrap()
            .iter()
            .all(|lane| lane["lane"] != "children" && lane["lane"] != "handoff"),
        "{failing}"
    );
}

#[test]
fn repeated_handoff_warning_prints_once_across_lane_threads() {
    let rig = Rig::new("service-handoff-warning");
    rig.done("missing-terminal", "gone:p1", 10);
    let original = rig.state(&["done"]);
    // Each lane pass has a new worker thread, but the diagnostic source is the same.
    let mut child = rig.start(&["serve", "--interval", "1"]);
    let deadline = Instant::now() + PROCESS_DEADLINE;
    let mut last_ms = 0;
    let mut passes = 0;
    while passes < 3 {
        assert!(
            Instant::now() < deadline,
            "handoff lane did not complete three passes"
        );
        if rig.dir.join("state/state.db").exists() {
            let db = rusqlite::Connection::open(rig.dir.join("state/state.db")).unwrap();
            db.busy_timeout(Duration::from_secs(5)).unwrap();
            if let Ok(ms) = db.query_row::<i64, _, _>(
                "SELECT last_ms FROM service_lanes WHERE lane = 'handoff'",
                [],
                |row| row.get(0),
            ) && ms > last_ms
            {
                last_ms = ms;
                passes += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.owned.terminate();
    let (_, journal) = child.output();
    assert_eq!(
        journal
            .matches("dogsled handoff: gone:p1: removed checkout handoff is unproven")
            .count(),
        1,
        "{journal}"
    );
    assert_eq!(rig.state(&["done"]), original);
}

const OBSERVER_DF: &str = "#!/bin/sh\nprintf 'Filesystem 1024-blocks Used Available Capacity Mounted on\nfixture 1000 500 500 50%% /\n'\n";

/// A real serve with Herdr events held by the test.
pub(super) struct Observer {
    pub(super) rig: Rig,
    child: Owned,
    events: std::os::unix::net::UnixStream,
    subscriptions: Vec<Value>,
    /// The subscriptions the fixture acknowledged, up to and including the held one.
    acknowledged: u64,
}

impl Observer {
    pub(super) fn start(name: &str, interval: &str) -> Self {
        Self::start_rig(Rig::short(name), interval)
    }

    /// Pin the host clock while leaving the real-time CPU baseline and waits intact.
    pub(super) fn start_at(name: &str, interval: &str, now: u64) -> Self {
        let mut rig = Rig::short(name);
        rig.origin_ms = now - 1_000;
        fs::write(rig.dir.join("clock"), now.to_string()).unwrap();
        Self::start_rig(rig, interval)
    }

    fn start_rig(rig: Rig, interval: &str) -> Self {
        let observer = Self::spawn(rig, interval, |_| {});
        observer.wait_ready();
        observer
    }

    fn spawn(rig: Rig, interval: &str, configure: impl FnOnce(&mut Command)) -> Self {
        rig.script("df", OBSERVER_DF);
        let (subscribed, subscriptions) = std::sync::mpsc::channel();
        let mut acknowledged = 0;
        rig.on_herdr("events.subscribe", move |mut stream, request| {
            let filters = request["params"]["subscriptions"].as_array().unwrap();
            if herdr_fixture::Server::reply(
                &mut stream,
                &request,
                json!({"result":{"type":"subscription_started"}}),
            ) {
                acknowledged += 1;
                if filters.iter().any(|filter| filter["pane_id"] == "w1:p1") {
                    let _ = subscribed.send((stream, filters.clone(), acknowledged));
                }
            }
        });
        let mut cmd = rig.cmd(&["serve", "--interval", interval]);
        cmd.env(
            "DOGSLED_TEST_OBSERVATION_SETTLED",
            rig.dir.join("observation.settled"),
        );
        configure(&mut cmd);
        cmd.stdout(Stdio::null())
            .stderr(fs::File::create(rig.dir.join("journal")).unwrap());
        let child = Owned::spawn(&mut cmd);
        let (events, subscriptions, acknowledged) = subscriptions
            .recv_timeout(PROCESS_DEADLINE)
            .unwrap_or_else(|error| panic!("Herdr subscription missing: {error}"));
        Self {
            rig,
            child,
            events,
            subscriptions,
            acknowledged,
        }
    }

    fn wait_ready(&self) {
        // Reconciliation samples can satisfy the pinned timestamp below before the
        // one-second baseline. Wait for that scheduled publication, not a quiet window.
        self.wait(|_| {
            self.rig
                .log("journal")
                .lines()
                .any(|line| line == "dogsled service: baseline sample published")
        });
        self.wait(|_| {
            let db = self.rig.database();
            // The eight action lanes; the observation and producer socket lanes are not passes.
            db.query_row::<i64, _, _>(
                "SELECT count(*) FROM service_lanes WHERE lane NOT IN ('observation', 'producer')",
                [],
                |row| row.get(0),
            )
            .unwrap()
                == 8
        });
        self.wait(|frame| {
            let samples: i64 = self
                .rig
                .database()
                .query_row("SELECT COUNT(*) FROM samples", [], |row| row.get(0))
                .unwrap();
            samples >= 2
                && frame["local"]["host"]["sampled_ms"]
                    .as_u64()
                    .is_some_and(|at| at >= self.rig.origin_ms + 1_000)
                && frame["local"]["host"]["probe"]["busy"].is_number()
        });
        // Each subscription marks a reconcile pass. A quiet window can end before that pass
        // starts on a loaded host, so wait until serve reports it taken and published.
        let settled = self.rig.dir.join("observation.settled");
        self.wait(|_| {
            fs::read_to_string(&settled)
                .ok()
                .and_then(|opened| opened.parse::<u64>().ok())
                .is_some_and(|opened| opened >= self.acknowledged)
        });
    }

    pub(super) fn current(&self) -> Value {
        use std::io::{BufRead as _, BufReader, Write as _};
        let mut stream =
            std::os::unix::net::UnixStream::connect(self.rig.dir.join("state/observation.sock"))
                .unwrap();
        stream.set_read_timeout(Some(PROCESS_DEADLINE)).unwrap();
        writeln!(stream, "{{\"version\":2,\"operation\":\"current\"}}").unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    pub(super) fn wait(&self, condition: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + PROCESS_DEADLINE;
        loop {
            let frame = self.current();
            if condition(&frame) {
                return frame;
            }
            assert!(
                Instant::now() < deadline,
                "observation did not change: {frame}"
            );
            std::thread::yield_now();
        }
    }

    pub(super) fn quiet(&self) -> Value {
        let deadline = Instant::now() + PROCESS_DEADLINE;
        let mut frame = self.current();
        let mut stable = Instant::now();
        loop {
            assert!(Instant::now() < deadline, "observation never became quiet");
            let next = self.current();
            if next["revision"] != frame["revision"] {
                stable = Instant::now();
                frame = next;
            }
            if stable.elapsed() >= Duration::from_millis(200) {
                return frame;
            }
            std::thread::yield_now();
        }
    }

    pub(super) fn event(&mut self, name: &str) {
        use std::io::Write as _;
        writeln!(
            self.events,
            "{}",
            json!({"event":name,"data":{"pane_id":"w1:p1"}})
        )
        .unwrap();
    }

    pub(super) fn samples(&self) -> usize {
        self.rig.state(&["samples"]).as_array().unwrap().len()
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.child.terminate();
    }
}

#[test]
fn cold_serve_samples_cpu_before_long_interval_without_local_events() {
    let rig = Rig::short("observe-baseline");
    rig.script("df", "#!/bin/sh\nprintf 'Filesystem 1024-blocks Used Available Capacity Mounted on\nfixture 1000 500 500 50%% /\n'\n");
    // The fixture supports native reads but rejects event subscriptions.
    let _observer = Rig::background(rig.cmd(&["serve", "--interval", "3600"]));
    // Wait for the publication of the baseline sample itself. A first sample can
    // already carry `busy` (the Darwin sampler measures its own first interval) and
    // can land after `origin_ms + 1 s` when startup is slow, so neither proves the
    // second sample.
    let frame = wait_publication(&rig, |frame| {
        let samples = rig.state(&["samples"]);
        let baseline = samples
            .as_array()
            .and_then(|samples| samples.get(1))
            .and_then(|sample| sample["ts_ms"].as_u64());
        frame["local"]["host"]["probe"]["busy"].is_number()
            && baseline.is_some_and(|baseline| {
                frame["local"]["host"]["sampled_ms"]
                    .as_u64()
                    .is_some_and(|at| at >= baseline)
            })
    });
    let probe = &frame["local"]["host"]["probe"];
    let cores = probe["cores"].as_f64().unwrap();
    let busy = probe["busy"].as_f64().unwrap();
    let memory = &probe["memory"];
    let free_memory =
        memory["total_bytes"].as_u64().unwrap() - memory["used_bytes"].as_u64().unwrap();
    // The untouched default policy requires 25% free cores, 3 GiB free RAM and 15% disk.
    let expected = cores * (1.0 - busy) >= cores * 0.25
        && free_memory >= 3 * 1024 * 1024 * 1024
        && probe["disk_free_percent"].as_f64().unwrap() >= 15.0
        && memory["pressure_level"]
            .as_u64()
            .is_none_or(|level| level < 4);
    assert_eq!(frame["local"]["headroom"]["eligible"], expected, "{frame}");
    assert_ne!(frame["local"]["headroom"]["reason"], "no CPU sample yet");
    assert!(frame["local"]["host"]["probe"]["busy"].is_number());
    let samples = rig.state(&["samples"]);
    let samples = samples.as_array().unwrap();
    assert_eq!(samples.len(), 2);
    let first = samples[0]["ts_ms"].as_u64().unwrap();
    let second = samples[1]["ts_ms"].as_u64().unwrap();
    // service::BASELINE_SAMPLE_DELAY is 1 s. Keep the 5 s behaviour bound,
    // including collection headroom, but exclude startup before the first sample.
    assert!(second - first < 5_000, "{samples:?}");
}

#[test]
fn baseline_publication_is_logged_once_and_never_for_once() {
    let mut observer = Observer::start("observe-baseline-log", "3600");
    let before = observer.samples();
    observer.event("pane.updated");
    observer.wait(|_| observer.samples() > before);
    observer.quiet();
    assert_eq!(
        observer
            .rig
            .log("journal")
            .lines()
            .filter(|line| *line == "dogsled service: baseline sample published")
            .count(),
        1
    );
    let once = Rig::short("observe-once-baseline-log");
    assert!(
        !serve(&once)
            .lines()
            .any(|line| line == "dogsled service: baseline sample published")
    );
}

#[test]
fn observation_commit_wakes_inventory_without_terminal_resampling() {
    let observer = Observer::start("observe-commit", "3600");
    let before = observer.samples();
    let item = json!({"id":"new","kind":"agent","host":"local","pane":"gone:p1","owner_pane":"w1:p1","created_ms":1,"closed_ms":2});
    observer.rig.put_items(&json!([item]));
    let frame = observer.wait(|frame| frame["views"]["status"]["data"]["items"][0]["id"] == "new");
    assert_eq!(frame["views"]["status"]["data"]["items"][0]["closed_ms"], 2);
    assert_eq!(
        observer.samples(),
        before,
        "ledger input resampled terminals"
    );
}

/// The failure of 2026-11-13: the store grew until the publication was larger than one
/// frame. Serve then exited on every start, and no reader or lane worked. Serve now
/// publishes it, a reader gets every record, and no frame is over the limit.
#[test]
fn serve_publishes_a_store_larger_than_one_frame() {
    use std::io::{BufRead as _, BufReader, Write as _};
    const FRAME: usize = 1024 * 1024;
    let observer = Observer::start("observe-large", "3600");
    // Larger than the old 16 MiB publication cap, though each item is published once.
    let reply = "r".repeat(3072);
    let items: Vec<Value> = (0..2500)
        .map(|index| {
            json!({"id":format!("item-{index:04}"),"kind":"agent","host":"local",
                "pane":format!("gone:p{index}"),"owner_pane":"w1:p1","created_ms":1,
                "closed_ms":2,"reply":{"seq":1,"text":reply,"captured_ms":2}})
        })
        .collect();
    observer.rig.put_items(&Value::Array(items));
    let deadline = Instant::now() + PROCESS_DEADLINE;
    let listed = loop {
        let (code, listed) = observer.rig.json(&["items"]);
        assert_eq!(code, 0, "{listed}");
        if listed["items"]
            .as_array()
            .is_some_and(|items| items.len() == 2500)
        {
            break listed;
        }
        assert!(Instant::now() < deadline, "items were not published");
        std::thread::yield_now();
    };
    for (index, item) in listed["items"].as_array().unwrap().iter().enumerate() {
        assert_eq!(item["id"], format!("item-{index:04}"));
        assert_eq!(item["reply"]["text"], reply);
    }
    let mut stream =
        std::os::unix::net::UnixStream::connect(observer.rig.dir.join("state/observation.sock"))
            .unwrap();
    stream.set_read_timeout(Some(PROCESS_DEADLINE)).unwrap();
    writeln!(stream, "{{\"version\":2,\"operation\":\"current\"}}").unwrap();
    let frames: Vec<Vec<u8>> = BufReader::new(stream)
        .split(b'\n')
        .map(Result::unwrap)
        .collect();
    let total: usize = frames.iter().map(Vec::len).sum();
    assert!(total > 16 * FRAME, "the publication has only {total} bytes");
    assert!(frames.iter().all(|frame| frame.len() < FRAME));
    let head: Value = serde_json::from_slice(&frames[0]).unwrap();
    assert_eq!(head["continues"], true);
    // Serve is still running: a later reader gets its own, smaller selection.
    let (code, status) = observer.rig.json(&["status"]);
    assert_eq!(code, 0, "{status}");
    assert!(!observer.rig.log("journal").contains("too large"));
}

#[test]
fn observation_herdr_status_event_wakes_local_collection() {
    let mut observer = Observer::start("observe-herdr", "3600");
    for event in [
        "pane.created",
        "pane.closed",
        "pane.updated",
        "pane.exited",
        "pane.agent_detected",
        "worktree.created",
        "worktree.opened",
        "worktree.removed",
    ] {
        assert!(
            observer
                .subscriptions
                .iter()
                .any(|filter| filter["type"] == event),
            "missing {event}"
        );
    }
    assert!(observer.subscriptions.iter().any(|filter| filter["type"]
        == "pane.agent_status_changed"
        && filter["pane_id"] == "w1:p1"));
    let before = observer.samples();
    let mut panes = observer.rig.read("panes.json");
    panes["result"]["panes"][0]["name"] = json!("changed");
    observer.rig.put("panes.json", &panes);
    let sent = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    observer.event("pane.agent_status_changed");
    // A local collection that started after the event samples the host and reads the changed
    // pane. The coalescing test owns the pass count.
    let frame = observer.wait(|frame| {
        frame["local"]["host"]["probe"]["panes"][0]["name"] == "changed"
            && frame["local"]["host"]["sampled_ms"]
                .as_u64()
                .is_some_and(|at| u128::from(at) >= sent)
    });
    assert!(observer.samples() > before, "{frame}");
}

#[test]
fn observation_commit_burst_coalesces_after_inflight_collection() {
    let mut observer = Observer::start("observe-coalesce", "3600");
    let before = observer.quiet();
    let samples = observer.samples();
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(observer.rig.dir.join("state/host.lock"))
        .unwrap();
    lock.lock().unwrap();
    let calls = fs::read_to_string(observer.rig.dir.join("herdr.log"))
        .unwrap()
        .matches("agent list")
        .count();
    observer.event("pane.updated");
    let deadline = Instant::now() + PROCESS_DEADLINE;
    while fs::read_to_string(observer.rig.dir.join("herdr.log"))
        .unwrap()
        .matches("agent list")
        .count()
        == calls
    {
        assert!(Instant::now() < deadline, "collection did not start");
        std::thread::yield_now();
    }
    for id in 0..12 {
        observer.rig.put_state(
            &["state", "ingress", &format!("burst-{id}"), "--put"],
            &json!({"version":1}),
        );
    }
    lock.unlock().unwrap();
    observer.wait(|frame| {
        frame["revision"].as_u64().unwrap() >= before["revision"].as_u64().unwrap() + 2
    });
    let after = observer.quiet();
    assert_eq!(
        after["revision"].as_u64().unwrap(),
        before["revision"].as_u64().unwrap() + 2
    );
    assert_eq!(
        observer.samples(),
        samples + 1,
        "commit follow-up must reuse the terminal sample"
    );
    let db = observer.rig.database();
    assert_eq!(
        db.query_row::<i64, _, _>("SELECT count(*) FROM request_ingress", [], |row| row.get(0))
            .unwrap(),
        12
    );
}

/// Take the host snapshot lock after a later refresh enters capacity collection.
fn hold_lane_observation(observer: &mut Observer) -> (fs::File, Value) {
    use std::io::Write as _;
    let ready = Fifo::new(&observer.rig.dir, "refresh.ready");
    let go = Fifo::new(&observer.rig.dir, "refresh.go");
    // Rendezvous before taking host.lock. A scheduled refresh might have reached
    // terminal capture before this helper was called.
    observer.rig.script(
        "df",
        &format!(
            "#!/bin/sh\nprintf 'ready\\n' > \"$RIG/refresh.ready\"\nread -r go < \"$RIG/refresh.go\"\nprintf 'released\\n' > \"$RIG/refresh.ready\"\n{OBSERVER_DF}"
        ),
    );
    observer.event("pane.updated");
    read_fifo(ready.path(), "refresh entered capacity collection");
    let lock = fs::OpenOptions::new()
        .write(true)
        .open(observer.rig.dir.join("state/host.lock"))
        .unwrap();
    lock.lock().unwrap();
    let frame = observer.current();
    assert!(frame["revision"].is_number(), "{frame}");
    observer.rig.script("df", OBSERVER_DF);
    go.hold().write_all(b"go\n").unwrap();
    read_fifo(ready.path(), "refresh left the capacity barrier");
    (lock, frame)
}

fn lane_record(db: &rusqlite::Connection, lane: &str) -> Option<i64> {
    use rusqlite::OptionalExtension as _;
    db.query_row(
        "SELECT last_ms FROM service_lanes WHERE lane = ?1",
        [lane],
        |row| row.get(0),
    )
    .optional()
    .unwrap()
}

struct AdmissionBarrier {
    ready: Fifo,
    go: Fifo,
}

impl AdmissionBarrier {
    fn new(rig: &Rig) -> Self {
        Self {
            ready: Fifo::new(&rig.dir, "admission.ready"),
            go: Fifo::new(&rig.dir, "admission.go"),
        }
    }

    fn configure(&self, cmd: &mut Command) {
        cmd.env(
            "DOGSLED_TEST_LAUNCH_PLACEMENT_SERVICE_BEFORE_ADMISSION",
            self.ready.path().with_extension(""),
        );
    }

    fn release(&self) {
        use std::io::Write as _;
        self.go.hold().write_all(b"go\n").unwrap();
    }
}

#[test]
fn lane_scheduler_starts_and_records_during_refresh() {
    let rig = Rig::short("lane-scheduler-refresh");
    let admission = AdmissionBarrier::new(&rig);
    let mut observer = Observer::spawn(rig, "1", |cmd| admission.configure(cmd));
    read_fifo(admission.ready.path(), "first admission pass started");
    let (refresh, before) = hold_lane_observation(&mut observer);
    let db = observer.rig.database();
    assert_eq!(lane_record(&db, "admission"), None);

    admission.release();
    observer.wait(|_| lane_record(&db, "admission").is_some());
    let first = lane_record(&db, "admission").unwrap();
    read_fifo(
        admission.ready.path(),
        "next admission pass started during refresh",
    );
    assert_eq!(observer.current()["revision"], before["revision"]);

    admission.release();
    observer.wait(|_| lane_record(&db, "admission").is_some_and(|record| record > first));
    assert_eq!(observer.current()["revision"], before["revision"]);
    refresh.unlock().unwrap();
    observer.wait(|frame| frame["revision"] != before["revision"]);
}

#[test]
fn lane_scheduler_does_not_overlap_a_held_lane() {
    let rig = Rig::short("lane-scheduler-held");
    let admission = AdmissionBarrier::new(&rig);
    let mut observer = Observer::spawn(rig, "1", |cmd| admission.configure(cmd));
    read_fifo(admission.ready.path(), "held admission pass started");
    let (refresh, before) = hold_lane_observation(&mut observer);
    let db = observer.rig.database();
    observer.wait(|_| lane_record(&db, "handoff").is_some());
    let handoff = lane_record(&db, "handoff").unwrap();
    observer.wait(|_| lane_record(&db, "handoff").is_some_and(|record| record > handoff));
    assert!(
        read_fifo_within(
            admission.ready.path(),
            "overlapping admission",
            Duration::from_secs(1)
        )
        .is_none()
    );
    assert_eq!(lane_record(&db, "admission"), None);
    assert_eq!(observer.current()["revision"], before["revision"]);

    admission.release();
    observer.wait(|_| lane_record(&db, "admission").is_some());
    refresh.unlock().unwrap();
}

#[test]
fn lane_scheduler_restart_drains_the_running_lane() {
    use std::io::Write as _;
    let rig = Rig::short("lane-scheduler-restart");
    let admission = AdmissionBarrier::new(&rig);
    let restart_ready = Fifo::new(&rig.dir, "restart.ready");
    let restart_go = Fifo::new(&rig.dir, "restart.go");
    let mut observer = Observer::spawn(rig, "1", |cmd| {
        admission.configure(cmd);
        cmd.env(
            "DOGSLED_TEST_LAUNCH_SERVICE_RESTART",
            restart_ready.path().with_extension(""),
        );
    });
    read_fifo(
        admission.ready.path(),
        "admission pass started before restart",
    );
    read_fifo(restart_ready.path(), "restart request barrier");
    let db = observer.rig.database();
    restart_go.hold().write_all(b"go\n").unwrap();
    observer.wait(|_| {
        observer
            .rig
            .log("journal")
            .contains("draining action lanes for restart")
    });
    assert_eq!(lane_record(&db, "admission"), None);

    admission.release();
    assert!(observer.child.wait().success());
    assert!(lane_record(&db, "admission").is_some());
    assert!(
        observer
            .rig
            .log("journal")
            .contains("exiting to start the new release")
    );
}

#[test]
fn observation_fallback_collects_without_supported_event_or_commit() {
    let observer = Observer::start("observe-fallback", "1");
    let before = observer.samples();
    let mut panes = observer.rig.read("panes.json");
    panes["result"]["panes"][0]["foreground_cwd"] = json!("/changed-without-event");
    observer.rig.put("panes.json", &panes);
    observer.wait(|frame| {
        frame["local"]["host"]["probe"]["panes"][0]["foreground_cwd"] == "/changed-without-event"
    });
    assert!(observer.samples() > before);
}

#[test]
fn observation_producer_writes_do_not_create_feedback_or_reschedule_lanes() {
    let observer = Observer::start("observe-no-feedback", "3600");
    let before = observer.quiet();
    let samples = observer.samples();
    let lanes: Vec<(String, i64)> = observer
        .rig
        .database()
        .prepare("SELECT lane, last_ms FROM service_lanes ORDER BY lane")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    observer.rig.put_state(
        &["state", "ingress", "input", "--put"],
        &json!({"version":1}),
    );
    observer
        .wait(|frame| frame["revision"].as_u64().unwrap() > before["revision"].as_u64().unwrap());
    let after = observer.quiet();
    assert_eq!(
        after["revision"].as_u64().unwrap(),
        before["revision"].as_u64().unwrap() + 1
    );
    assert_eq!(observer.samples(), samples);
    let after_lanes: Vec<(String, i64)> = observer
        .rig
        .database()
        .prepare("SELECT lane, last_ms FROM service_lanes ORDER BY lane")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(after_lanes, lanes, "input wake reran action lanes");
}
