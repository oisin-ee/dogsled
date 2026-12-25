use super::super::{Availability, Publication, Publisher, Sources, ipc, peers};
use crate::config::Policy;
use crate::drop::Checked;
use crate::hosts::{Fleet, Host};
use crate::ledger::Ledger;
use crate::node::Node;
use crate::shell::{Fake, Output, Shell};
use serde_json::json;
use std::collections::BTreeMap;
use std::time::Duration;

struct Fixture {
    ledger: Ledger,
    shell: Fake,
    policy: Policy,
    host: Host,
}

impl Fixture {
    fn new() -> Self {
        Self {
            ledger: Ledger::temporary(),
            shell: Fake::new(),
            policy: Policy::default(),
            host: Host {
                id: "peer-id".into(),
                label: "peer-label".into(),
                target: Some("peer-ssh".into()),
            },
        }
    }

    fn fleet(&self) -> Fleet<'_> {
        Fleet::cold(
            &self.shell,
            &self.ledger,
            &self.policy,
            "/home".into(),
            vec![self.host.clone()],
        )
    }

    fn sample(&self, now: u64) {
        let report: crate::node::SnapshotReport =
            serde_json::from_value(input(now).local["host"].clone()).unwrap();
        crate::host_store::put_snapshot(&self.ledger, &report.snapshot.unwrap()).unwrap();
    }

    fn request(&self, request: &peers::Request) -> String {
        let args = [
            "observation".into(),
            "--request".into(),
            serde_json::to_string(request).unwrap(),
        ];
        format!(
            "ssh {}",
            self.fleet().remote_argv(&self.host, &args).join(" ")
        )
    }

    fn answer(&self, export: &peers::Export) {
        self.shell.on(
            &self.request(&peers::Request::default()),
            &serde_json::to_string(export).unwrap(),
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.ledger.dir);
    }
}

fn input(value: u64) -> Publication {
    let host = json!({"sampled_ms":value,"running":true,"probe":{
        "host":"local", "label":"local", "load1":0.0, "cores":8,
        "cpu_ticks":null, "busy":0.0, "memory":{"used_bytes":0,"total_bytes":100},
        "disk_free_percent":50.0, "agents":{"total":0,"by_status":{}},
        "agent_panes":[],"reservations":[],"panes":[]
    }, "handoffs":[], "holds":[], "jobs":[]});
    Publication {
        published_ms: value,
        sources: Sources {
            local: BTreeMap::from([("host".into(), value)]),
            peers: BTreeMap::new(),
        },
        local: BTreeMap::from([("host".into(), host)]),
        views: super::super::Views::default(),
        gaps: Vec::new(),
    }
}

#[test]
fn autonomy_peer_retains_stale_extension_and_detects_unsupported() {
    let mut publication = input(100);
    let mut source = peers::Ownership::default();
    let host = publication.local.get_mut("host").unwrap();
    source.replace(Some(host), true);
    assert_eq!(source.autonomy_state, Some(Availability::Unsupported));
    assert!(source.autonomy.is_none());

    host["autonomy"] = json!({"version":1,"fleet":true,"agents":[],"decisions":[]});
    source.replace(Some(host), true);
    assert!(source.autonomy.as_ref().unwrap().fleet);
    host["autonomy"]["fleet"] = false.into();
    source.replace(Some(host), false);
    assert!(source.autonomy.as_ref().unwrap().fleet);
    source.replace(None, false);
    assert!(source.autonomy.as_ref().unwrap().fleet);
    source.replace(Some(host), true);
    assert!(!source.autonomy.as_ref().unwrap().fleet);
}

#[test]
fn owned_work_wire_preserves_base_report_at_reply_limit() {
    let mut publication = input(100);
    let mut publisher = Publisher::new().unwrap();
    let base = publisher.replace(publication.clone()).unwrap();
    let base_len = serde_json::to_vec(&peers::Export::of(&base)).unwrap().len();
    publication.local.get_mut("host").unwrap()["owned_work"] = json!({
        "version":1, "status":"ready", "hostname":"origin", "owned":[], "executions":[],
        "padding":"x".repeat(1024)
    });
    let frame = publisher.replace(publication).unwrap();
    assert!(frame.local_revision > base.local_revision);
    for limit in [base_len + 1, base_len + 128] {
        let wire = peers::Export::of(&frame).into_wire_value(limit).unwrap();
        assert!(
            serde_json::to_vec(&wire).unwrap().len() < limit,
            "newline must also fit"
        );
        let host = &wire["local"]["host"];
        assert_eq!(host["running"], true);
        assert!(host.get("owned_work").is_none() || host["owned_work"]["status"] == "unavailable");
        serde_json::from_value::<crate::node::SnapshotReport>(host.clone()).unwrap();
    }
}

#[test]
fn owned_work_wire_retains_last_good_until_a_fresh_replacement() {
    let mut capture = peers::Ownership::default();
    let ready = |owned| json!({"owned_work":{"version":1,"status":"ready","hostname":"netcup","owned":owned,"executions":[]}});
    let full = ready(
        json!([{"request_id":"r1","kind":"job","owner_pane":"owner","phase":"pending","name":"cargo"}]),
    );
    capture.replace(Some(&full), true);
    assert!(capture.current);
    let first = capture.evidence.clone().unwrap();
    let empty = ready(json!([]));
    for host in [
        None,
        Some(json!({})),
        Some(json!({"owned_work":{"version":2}})),
        Some(json!({"owned_work":"invalid"})),
    ] {
        capture.replace(host.as_ref(), true);
        assert!(!capture.current);
        assert!(std::sync::Arc::ptr_eq(
            &first,
            capture.evidence.as_ref().unwrap()
        ));
    }
    capture.replace(Some(&empty), false);
    assert!(std::sync::Arc::ptr_eq(
        &first,
        capture.evidence.as_ref().unwrap()
    ));
    capture.replace(Some(&empty), true);
    assert!(capture.current);
    assert_eq!(capture.evidence.unwrap().owned.len(), 0);
}

fn check() -> Checked {
    Checked {
        item: "child".into(),
        branch: crate::done::Branch {
            repo: "/execution-only/repo".into(),
            name: "retained".into(),
            ahead: 3,
            landed: false,
            gone: None,
        },
    }
}

#[test]
fn export_has_no_fleet_projection_and_foreign_paths_survive() {
    let mut publisher = Publisher::new().unwrap();
    let mut original = input(100);
    original.local.insert(
        "branches".into(),
        serde_json::to_value([peers::BranchObservation {
            checked: check(),
            measured_ms: 100,
        }])
        .unwrap(),
    );
    original
        .local
        .insert("status".into(), json!({"foreign_items":["from-peer"]}));
    original
        .views
        .insert("fleet".into(), json!({"peer":"aggregated"}));
    let first = publisher.replace(original.clone()).unwrap();
    let export = peers::Export::of(&first);
    assert!(!export.local.contains_key("status"));
    assert!(!export.local.contains_key("fleet"));
    assert_eq!(
        export.local["branches"][0]["checked"]["branch"]["repo"],
        "/execution-only/repo"
    );
    original
        .local
        .insert("status".into(), json!({"foreign_items":["new-peer-value"]}));
    original
        .views
        .insert("fleet".into(), json!({"peer":"new-view"}));
    let second = publisher.replace(original).unwrap();
    assert!(second.revision > first.revision);
    assert_eq!(
        second.local_revision, first.local_revision,
        "peer-derived inventory must not feed back into local revisions"
    );
}

#[test]
fn bounded_peer_long_poll_ignores_fleet_only_publications() {
    let fixture = Fixture::new();
    let mut publisher = Publisher::new().unwrap();
    let mut server = ipc::Server::new(&fixture.ledger.dir).unwrap();
    server.bind(publisher.subscribe()).unwrap();
    let first = publisher.replace(input(100)).unwrap();
    let client = ipc::Client::at(&fixture.ledger.dir);
    let request = peers::Request {
        epoch: Some(first.epoch.clone()),
        local_revision: Some(first.local_revision),
        wait: true,
        ..peers::Request::default()
    };
    let (send, recv) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || send.send(client.peer(request)).unwrap());
    let mut peer_only = input(100);
    peer_only.views.insert("peer".into(), json!(200));
    publisher.replace(peer_only).unwrap();
    assert!(recv.recv_timeout(Duration::from_millis(100)).is_err());
    let next = publisher.replace(input(200)).unwrap();
    let export = recv
        .recv_timeout(crate::test_support::WAIT_DEADLINE)
        .unwrap()
        .unwrap();
    assert_eq!(export.local_revision, next.local_revision);
    assert_eq!(export.measured["host"], 200);
    worker.join().unwrap();
}

/// Run real Git against a checkout; script only the `ls-remote` response.
#[derive(Debug)]
struct BranchGit {
    repo: super::super::details::fixture::Repository,
    calls: std::sync::Mutex<Vec<String>>,
    ls_remote: Fake,
}

impl BranchGit {
    fn new() -> Self {
        let git = Self {
            repo: super::super::details::fixture::Repository::new(),
            calls: std::sync::Mutex::new(Vec::new()),
            ls_remote: Fake::new(),
        };
        git.run_ok(
            "git",
            &[
                "-C".into(),
                git.repo.0.to_str().unwrap().into(),
                "remote".into(),
                "add".into(),
                "origin".into(),
                "./origin.git".into(),
            ],
        )
        .unwrap();
        git
    }

    fn checked(&self) -> Checked {
        let mut checked = check();
        checked.branch.repo = self.repo.0.to_str().unwrap().into();
        checked
    }

    fn answer(&self, status: i32) {
        self.ls_remote.on_output(
            &format!(
                "git -C {} ls-remote --exit-code origin refs/heads/retained",
                self.repo.0.display()
            ),
            Output {
                status,
                stdout: String::new(),
                stderr: "scripted origin result".into(),
            },
        );
    }
}

impl Shell for BranchGit {
    fn run(&self, program: &str, args: &[String]) -> crate::error::Result<Output> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{program} {}", args.join(" ")));
        if args.get(2).is_some_and(|arg| arg == "ls-remote") {
            self.ls_remote.run(program, args)
        } else {
            crate::shell::System::default().run(program, args)
        }
    }
}

#[test]
fn missing_mark_branch_observation_is_host_owned_and_guarded_on_import() {
    let fixture = Fixture::new();
    let git = BranchGit::new();
    let checked = git.checked();
    git.answer(2);
    crate::items::record(
        &fixture.ledger,
        crate::items::Item {
            id: checked.item.clone(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "gone".into(),
            owner_pane: "owner".into(),
            closed_ms: Some(1),
            branch: Some(checked.branch.clone()),
            ..crate::items::Item::default()
        },
    )
    .unwrap();
    let node = Node::new(&git, &fixture.ledger, &fixture.policy, "/home");
    let mut branches = peers::Branches::default();
    fixture.sample(100);
    assert_eq!(branches.observe(&node, &[], 100).unwrap(), []);
    let item = crate::items::list(&fixture.ledger).unwrap().remove(0);
    assert_eq!(item.branch.as_ref().unwrap().gone, Some(100));
    assert!(!item.branch.as_ref().unwrap().landed);
    assert_eq!(item.branch_checked_ms, Some(100));
    assert!(
        crate::done::list(&fixture.ledger).unwrap().is_empty(),
        "no mark was invented"
    );
    assert_eq!(branches.results()[0].measured_ms, 100);
    let calls = git.calls.lock().unwrap().len();
    branches
        .observe(&node, std::slice::from_ref(&checked), 200)
        .unwrap();
    assert_eq!(
        git.calls.lock().unwrap().len(),
        calls,
        "interests share the hourly bound"
    );
    let mut replacement = item;
    replacement.branch = Some(crate::done::Branch {
        name: "replacement".into(),
        ..checked.branch
    });
    replacement.branch_checked_ms = None;
    crate::store::write(&fixture.ledger, |tx| {
        crate::tables::sync_items(tx, &[replacement])
    })
    .unwrap();
    peers::import(&fixture.ledger, "local", &branches.results()).unwrap();
    let item = crate::items::list(&fixture.ledger).unwrap().remove(0);
    assert_eq!(item.branch.unwrap().name, "replacement");
    assert_eq!(item.branch_checked_ms, None);
}

#[test]
fn failed_branch_observation_retains_success_and_measurement_time() {
    let fixture = Fixture::new();
    let git = BranchGit::new();
    let checked = git.checked();
    git.answer(2);
    let node = Node::new(&git, &fixture.ledger, &fixture.policy, "/home");
    let mut branches = peers::Branches::default();
    fixture.sample(100);
    branches
        .observe(&node, std::slice::from_ref(&checked), 100)
        .unwrap();
    let successful = branches.results();
    assert_eq!(successful[0].checked.branch.gone, Some(100));
    // Another observer spends the reservation just as this one becomes due.
    assert!(
        crate::host_store::reserve_branch_probe(
            &fixture.ledger,
            git.repo.0.join(".git").to_str().unwrap(),
            &checked.branch.name,
            3_600_100,
            3_600_000,
        )
        .unwrap()
    );
    fixture.sample(3_600_100);
    assert_eq!(
        branches
            .observe(&node, std::slice::from_ref(&checked), 3_600_100)
            .unwrap(),
        []
    );
    assert_eq!(branches.results(), successful);
    assert_eq!(git.ls_remote.calls.lock().unwrap().len(), 1);

    git.answer(128);
    fixture.sample(7_200_100);
    let gaps = branches
        .observe(&node, std::slice::from_ref(&checked), 7_200_100)
        .unwrap();
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].availability, Availability::Failed);
    assert_eq!(branches.results(), successful);
    assert_eq!(branches.results()[0].measured_ms, 100);
    assert_eq!(
        branches.gaps(),
        gaps,
        "peer-only composition retains branch failures"
    );
    let mut cold = input(100);
    cold.gaps = gaps;
    let mut publisher = Publisher::new().unwrap();
    let export = peers::Export::of(&publisher.replace(cold).unwrap());
    assert_eq!(
        export.gaps.len(),
        1,
        "cold branch failures must be exported without a successful branches domain"
    );

    drop(git); // Removes the checkout. The previous failure no longer applies.
    let shell = crate::shell::System::default();
    let node = Node::new(&shell, &fixture.ledger, &fixture.policy, "/home");
    fixture.sample(10_800_100);
    assert_eq!(branches.observe(&node, &[checked], 10_800_100).unwrap(), []);
    assert!(branches.results().is_empty(), "no proof of origin absence");
}

#[test]
fn missing_mark_peer_proof_is_saved_until_references_are_released() {
    let execution = Fixture::new();
    let origin = Fixture::new();
    let git = BranchGit::new();
    let checked = git.checked();
    record_missing_peer(&origin, &checked);
    let ticket = serde_json::from_value(json!({
        "id": "active-ticket", "request": {"id": checked.item,
            "action": {"type":"place"}, "cwd": git.repo.0, "owner": "owner"},
        "created_ms": 1, "state": "pending", "waiting": false, "notified": false,
    }))
    .unwrap();
    crate::store::write(&origin.ledger, |tx| {
        crate::tables::sync_tickets(tx, &[ticket])
    })
    .unwrap();
    let fleet = origin.fleet();
    let node = Node::new(&git, &execution.ledger, &execution.policy, "/home");
    let mut publisher = Publisher::new().unwrap();
    let mut branches = peers::Branches::default();
    let mut ingestion = peers::Ingestion::default();
    for (now, status, gone) in [
        (100, 2, Some(100)),
        (3_600_100, 0, None),
        (7_200_100, 2, Some(7_200_100)),
    ] {
        git.answer(status);
        execution.sample(now);
        assert_eq!(
            branches
                .observe(&node, std::slice::from_ref(&checked), now)
                .unwrap(),
            []
        );
        let observation = branches.results().remove(0);
        let export = peers::Export::of(
            &publisher
                .replace(branch_input(
                    now,
                    observation.checked,
                    observation.measured_ms,
                ))
                .unwrap(),
        );
        ingestion.pushed(&fleet, &origin.host, now, export).unwrap();
        crate::items::retire_gone_branches(&origin.ledger, now, None).unwrap();
        let item = crate::items::list(&origin.ledger).unwrap().remove(0);
        let branch = item.branch.unwrap();
        assert_eq!(branch.gone, gone);
        assert!(!branch.landed);
        assert_eq!(item.branch_checked_ms, Some(now));
    }
    crate::store::write(&origin.ledger, |tx| crate::tables::sync_tickets(tx, &[])).unwrap();
    // Neither a new peer publication nor a fresh probe is needed after release.
    crate::items::retire_gone_branches(&origin.ledger, 7_200_100 + crate::node::STALE_MS + 1, None)
        .unwrap();
    let item = crate::items::list(&origin.ledger).unwrap().remove(0);
    assert!(item.branch.is_none());
    assert_eq!(item.branch_retired, Some(checked.branch.name));
    assert_eq!(item.branch_checked_ms, Some(7_200_100));
    assert_eq!(crate::done::list(&origin.ledger).unwrap(), []);
}

#[test]
fn stale_peers_keep_original_measurement_and_cannot_become_eligible() {
    let fixture = Fixture::new();
    let mut publisher = Publisher::new().unwrap();
    let export = peers::Export::of(&publisher.replace(input(100)).unwrap());
    fixture.answer(&export);
    let fleet = fixture.fleet();
    let mut ingestion = peers::Ingestion::default();
    ingestion
        .refresh(&fleet, &fixture.host, 31_001, Vec::new(), false)
        .unwrap();
    assert_eq!(ingestion.source.unwrap().availability, Availability::Stale);
    let calls = fixture.shell.calls.lock().unwrap().len();
    let report = fleet.cached_report(&fixture.host, ingestion.cached.clone().unwrap(), 31_002);
    assert_eq!(report.sampled_ms, Some(100));
    assert!(!report.fresh(31_002));
    assert!(!report.headroom.unwrap().eligible);
    assert_eq!(
        fixture.shell.calls.lock().unwrap().len(),
        calls,
        "status must not refresh the peer"
    );
}

#[test]
fn explicit_retry_forces_a_peer_request_even_after_an_inflight_cache_write() {
    let fixture = Fixture::new();
    let mut publisher = Publisher::new().unwrap();
    let initial = peers::Export::of(&publisher.replace(input(100)).unwrap());
    fixture.answer(&initial);
    let mut ingestion = peers::Ingestion::default();
    ingestion
        .refresh(&fixture.fleet(), &fixture.host, 100, Vec::new(), false)
        .unwrap();
    let previous_calls = fixture.shell.calls.lock().unwrap().len();
    // This recent cache represents a request completing after retry reset the ledger row.
    // The explicit retry must not be swallowed by its TTL or backoff.
    let mut cached = ingestion.cached.clone().unwrap();
    cached.fetched_ms = 101;
    cached.retry.fail(101, &fixture.host.id);
    crate::host_store::put_peer(&fixture.ledger, &fixture.host.id, &cached).unwrap();
    let recovered = peers::Export::of(&publisher.replace(input(102)).unwrap());
    fixture.answer(&recovered);
    ingestion.reset();
    ingestion
        .refresh(&fixture.fleet(), &fixture.host, 102, Vec::new(), false)
        .unwrap();
    assert_eq!(
        fixture.shell.calls.lock().unwrap().len(),
        previous_calls + 1
    );
    assert_eq!(ingestion.source.as_ref().unwrap().received_ms, 102);
    assert_eq!(
        ingestion
            .cached
            .as_ref()
            .unwrap()
            .snapshot
            .as_ref()
            .unwrap()
            .sampled_ms,
        102
    );
}

#[test]
fn peer_pushes_rewrite_only_the_handoffs_and_holds_that_changed() {
    let fixture = Fixture::new();
    let fleet = fixture.fleet();
    let mark = |pane: &str| -> crate::done::Mark {
        serde_json::from_value(json!({"pane":pane,"item":pane,"marked_ms":1})).unwrap()
    };
    let hold = |resource: &str| -> crate::holds::Hold {
        serde_json::from_value(json!({
            "host":"peer-id", "resource":resource, "owner":"owner", "code":"code",
            "reason":"reason", "next_command":"next", "command_host":"peer-id",
            "command_argv":["dogsled", resource],
        }))
        .unwrap()
    };
    let mut publisher = Publisher::new().unwrap();
    let mut ingestion = peers::Ingestion::default();
    let mut push = |now: u64, marks: &[crate::done::Mark], holds: &[crate::holds::Hold]| {
        let mut input = input(now);
        let host = input.local.get_mut("host").unwrap();
        host["handoffs"] = json!(marks);
        host["holds"] = json!(holds);
        let export = peers::Export::of(&publisher.replace(input).unwrap());
        assert!(
            ingestion
                .pushed(&fleet, &fixture.host, now, export)
                .unwrap()
        );
    };
    push(100, &[mark("a"), mark("b")], &[hold("x"), hold("y")]);
    let tables = [
        ("host_peer_handoffs", "pane"),
        ("host_peer_holds", "resource"),
    ];
    let events = [
        ("INSERT", "+", "new"),
        ("UPDATE", "~", "new"),
        ("DELETE", "-", "old"),
    ];
    let triggers = tables
        .iter()
        .flat_map(|table| events.iter().map(move |event| (table, event)))
        .map(|((table, key), (event, sign, row))| {
            format!(
                "CREATE TRIGGER {table}_{event} AFTER {event} ON {table} \
                 BEGIN INSERT INTO writes VALUES ('{sign}' || {row}.{key}); END;"
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    crate::store::write(&fixture.ledger, |tx| {
        Ok(tx.execute_batch(&format!("CREATE TABLE writes (row TEXT);\n{triggers}"))?)
    })
    .unwrap();
    let writes = || -> Vec<String> {
        crate::store::write(&fixture.ledger, |tx| {
            let rows = tx
                .prepare("SELECT row FROM writes ORDER BY row")?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            tx.execute("DELETE FROM writes", [])?;
            Ok(rows)
        })
        .unwrap()
    };

    // Each push carries a new sample, so the peer row changes, but its lists do not.
    push(101, &[mark("a"), mark("b")], &[hold("x"), hold("y")]);
    assert_eq!(writes(), [] as [String; 0]);

    // An added, changed, or removed value writes its own row only.
    let mut closed = mark("b");
    closed.closed_ms = Some(2);
    let marks = [mark("0"), mark("a"), closed];
    push(102, &marks, &[hold("y"), hold("z")]);
    assert_eq!(writes(), ["+0", "+z", "-x", "~b"]);
    let stored = crate::host_store::peer(&fixture.ledger, &fixture.host.id)
        .unwrap()
        .unwrap();
    let mut handoffs = stored.handoffs;
    handoffs.sort_by(|a, b| a.pane.cmp(&b.pane));
    assert_eq!(handoffs, marks);
    assert_eq!(stored.holds, [hold("y"), hold("z")]);
    assert_eq!(stored.snapshot.unwrap().sampled_ms, 102);
}

#[test]
fn retry_receipt_window_keeps_the_latest_64_attempts() {
    let mut previous = None;
    for token in 0..65 {
        let mut source: super::super::PeerSource = serde_json::from_value(
            json!({"epoch":"peer","local_revision":1,"received_ms":100,"availability":"available"}),
        )
        .unwrap();
        super::super::peers_runtime::receipt(
            &mut source,
            previous.as_ref(),
            Some(token.to_string()),
        );
        previous = Some(source);
    }
    let source = previous.unwrap();
    assert_eq!(source.retry_tokens.len(), 64);
    assert!(!source.retry_tokens.contains(&"0".into()));
    assert!(source.retry_tokens.contains(&"64".into()));
    assert_eq!(source.received_ms, 100);
}

#[derive(Debug)]
struct GatedPeer<'a> {
    shell: &'a Fake,
    entered: std::sync::mpsc::SyncSender<()>,
    resume: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl Shell for GatedPeer<'_> {
    fn run(&self, program: &str, args: &[String]) -> crate::error::Result<Output> {
        self.entered
            .send(())
            .map_err(|_| crate::error::Error::Invalid("test peer entry closed".into()))?;
        self.resume
            .lock()
            .unwrap()
            .recv()
            .map_err(|_| crate::error::Error::Invalid("test peer release closed".into()))?;
        self.shell.run(program, args)
    }
}

fn gated_refresh(
    fixture: &Fixture,
    ingestion: &mut peers::Ingestion,
    now: u64,
    wait: bool,
    during: impl FnOnce(),
) {
    let (entered, receive) = std::sync::mpsc::sync_channel(0);
    let (resume, release) = std::sync::mpsc::channel();
    let shell = GatedPeer {
        shell: &fixture.shell,
        entered,
        resume: std::sync::Mutex::new(release),
    };
    let fleet = Fleet::cold(
        &shell,
        fixture.fleet().ledger,
        fixture.fleet().policy,
        fixture.fleet().home,
        fixture.fleet().hosts,
    );
    std::thread::scope(|scope| {
        let pending =
            scope.spawn(|| ingestion.refresh(&fleet, &fixture.host, now, Vec::new(), wait));
        receive
            .recv_timeout(crate::test_support::WAIT_DEADLINE)
            .unwrap();
        during();
        resume.send(()).unwrap();
        pending.join().unwrap().unwrap();
    });
}

#[test]
fn retry_attempts_coalesce_before_take_and_split_during_inflight_refresh() {
    let fixture = Fixture::new();
    let queue = crate::service::wake::PeerRetries::default();
    let mut publisher = Publisher::new().unwrap();
    let initial = peers::Export::of(&publisher.replace(input(100)).unwrap());
    fixture.answer(&initial);
    let mut ingestion = peers::Ingestion::default();
    ingestion
        .refresh(&fixture.fleet(), &fixture.host, 100, Vec::new(), false)
        .unwrap();
    let ordinary = peers::Request {
        epoch: Some(initial.epoch),
        local_revision: Some(initial.local_revision),
        interests: Vec::new(),
        wait: true,
    };
    let old = peers::Export::of(&publisher.replace(input(101)).unwrap());
    fixture.shell.on(
        &fixture.request(&ordinary),
        &serde_json::to_string(&old).unwrap(),
    );
    let tokens = std::sync::Mutex::new(Vec::new());
    gated_refresh(&fixture, &mut ingestion, 101, true, || {
        for _ in 0..2 {
            tokens
                .lock()
                .unwrap()
                .push(queue.enqueue(fixture.host.id.clone(), false));
        }
        // Retry resets the ledger while the old request is still in flight.
        let mut cached = crate::host_store::peer(&fixture.ledger, &fixture.host.id)
            .unwrap()
            .unwrap();
        cached.fetched_ms = 0;
        cached.retry.reset();
        crate::host_store::put_peer(&fixture.ledger, &fixture.host.id, &cached).unwrap();
    });
    let tokens = tokens.into_inner().unwrap();
    assert_eq!(tokens[0], tokens[1]);
    assert_eq!(
        ingestion.source.as_ref().unwrap().retry_tokens,
        Vec::<String>::new()
    );
    assert_eq!(ingestion.cached.as_ref().unwrap().fetched_ms, 101);
    let attempt = queue.take(&fixture.host.id).unwrap();
    let answer = peers::Export::of(&publisher.replace(input(102)).unwrap());
    fixture.answer(&answer);
    ingestion.reset();
    let calls = fixture.shell.calls.lock().unwrap().len();
    let third = std::sync::Mutex::new(None);
    gated_refresh(&fixture, &mut ingestion, 102, false, || {
        *third.lock().unwrap() = Some(queue.enqueue(fixture.host.id.clone(), false));
    });
    assert_eq!(fixture.shell.calls.lock().unwrap().len(), calls + 1);
    let third = third.into_inner().unwrap().unwrap();
    assert_ne!(attempt, third);
    let mut first = ingestion.source.clone().unwrap();
    super::super::peers_runtime::receipt(&mut first, None, Some(attempt.clone()));
    assert!(
        tokens
            .iter()
            .all(|token| first.retry_tokens.contains(token))
    );
    assert!(!first.retry_tokens.contains(&third));
    assert!(queue.finish(&fixture.host.id, &attempt));
    assert_eq!(queue.take(&fixture.host.id), Some(third.clone()));
    ingestion.reset();
    let next = peers::Export::of(&publisher.replace(input(103)).unwrap());
    fixture.answer(&next);
    ingestion
        .refresh(&fixture.fleet(), &fixture.host, 103, Vec::new(), false)
        .unwrap();
    assert_eq!(fixture.shell.calls.lock().unwrap().len(), calls + 2);
    let mut second = ingestion.source.clone().unwrap();
    super::super::peers_runtime::receipt(&mut second, Some(&first), Some(third.clone()));
    let request = peers::Request {
        epoch: Some(next.epoch.clone()),
        local_revision: Some(next.local_revision),
        interests: Vec::new(),
        wait: true,
    };
    fixture.shell.on(
        &fixture.request(&request),
        &serde_json::to_string(&next).unwrap(),
    );
    ingestion
        .refresh(&fixture.fleet(), &fixture.host, 104, Vec::new(), true)
        .unwrap();
    let mut ordinary = ingestion.source.clone().unwrap();
    super::super::peers_runtime::receipt(&mut ordinary, Some(&second), None);
    assert!(
        tokens
            .iter()
            .all(|token| ordinary.retry_tokens.contains(token))
    );
    assert!(ordinary.retry_tokens.contains(&third));
    assert_eq!(ordinary.received_ms, second.received_ms);
}

#[test]
fn unsupported_peer_export_does_not_downgrade_or_break_status() {
    let fixture = Fixture::new();
    let mut publisher = Publisher::new().unwrap();
    let mut export = peers::Export::of(&publisher.replace(input(100)).unwrap());
    export.version += 1;
    fixture.answer(&export);
    let fleet = fixture.fleet();
    let mut ingestion = peers::Ingestion::default();
    ingestion
        .refresh(&fleet, &fixture.host, 100, Vec::new(), false)
        .unwrap();
    assert_eq!(
        ingestion.source.as_ref().unwrap().availability,
        Availability::Unsupported
    );
    let report = fleet.cached_report(&fixture.host, ingestion.cached.clone().unwrap(), 101);
    assert!(!report.reachable);
    assert_eq!(
        fixture.shell.calls.lock().unwrap().len(),
        1,
        "unsupported versions cannot fall back to an older protocol"
    );
    let mut good = peers::Export::of(&publisher.replace(input(200)).unwrap());
    fixture.answer(&good);
    ingestion.reset();
    ingestion
        .refresh(&fleet, &fixture.host, 200, Vec::new(), false)
        .unwrap();
    good.version += 1;
    fixture.answer(&good);
    ingestion.reset();
    ingestion
        .refresh(&fleet, &fixture.host, 201, Vec::new(), false)
        .unwrap();
    let report = fleet.cached_report(&fixture.host, ingestion.cached.clone().unwrap(), 201);
    assert_eq!(report.sampled_ms, Some(200));
    assert!(!report.headroom.as_ref().unwrap().eligible);
    let mut input = input(201);
    input.local.insert(
        "status".into(),
        serde_json::to_value(
            super::super::collect::status(&fixture.ledger, Vec::new(), 201).unwrap(),
        )
        .unwrap(),
    );
    input.local.insert("todos".into(), json!([]));
    super::super::peers_runtime::peer_gaps(
        &fixture.host,
        &report,
        ingestion.source.clone().unwrap(),
        &ingestion.gaps(),
        &mut input,
        201,
    );
    let captured = super::super::project::Projector::default().inputs(&fleet, &input);
    super::super::project::derive(&captured, vec![report], &fleet.thresholds(), &mut input)
        .unwrap();
    let frame = publisher.replace(input).unwrap();
    assert_eq!(
        frame.sources.peers[&fixture.host.id].availability,
        Availability::Unsupported
    );
    assert_eq!(frame.views["hosts"]["data"][0]["sampled_ms"], 200);
    assert!(
        frame
            .gaps
            .iter()
            .any(|gap| gap.domain == format!("peer:{}", fixture.host.id)
                && gap.availability == Availability::Unsupported)
    );
}

#[test]
fn native_export_recovers_after_a_temporary_legacy_fallback() {
    let fixture = Fixture::new();
    let mut publisher = Publisher::new().unwrap();
    let original = peers::Export::of(&publisher.replace(input(100)).unwrap());
    fixture.answer(&original);
    let fleet = fixture.fleet();
    let mut ingestion = peers::Ingestion::default();
    ingestion
        .refresh(&fleet, &fixture.host, 100, Vec::new(), false)
        .unwrap();
    assert_eq!(ingestion.source.as_ref().unwrap().epoch, original.epoch);
    let native = fixture.request(&peers::Request {
        epoch: Some(original.epoch.clone()),
        local_revision: Some(original.local_revision),
        ..peers::Request::default()
    });
    fixture.shell.on_output(
        &native,
        Output {
            status: 2,
            stdout: json!({"error":"observation unavailable"}).to_string(),
            stderr: String::new(),
        },
    );
    let legacy = format!(
        "ssh {}",
        fleet
            .remote_argv(&fixture.host, &["snapshot".into()])
            .join(" ")
    );
    fixture
        .shell
        .on(&legacy, &input(10_100).local["host"].to_string());
    ingestion
        .refresh(&fleet, &fixture.host, 10_100, Vec::new(), false)
        .unwrap();
    assert_eq!(ingestion.source.as_ref().unwrap().epoch, "legacy");
    assert_eq!(
        fleet
            .cached_report(&fixture.host, ingestion.cached.clone().unwrap(), 10_100)
            .sampled_ms,
        Some(10_100)
    );
    let recovered = peers::Export::of(&publisher.replace(input(20_100)).unwrap());
    fixture
        .shell
        .on(&native, &serde_json::to_string(&recovered).unwrap());
    ingestion
        .refresh(&fleet, &fixture.host, 20_100, Vec::new(), false)
        .unwrap();
    assert_eq!(ingestion.source.as_ref().unwrap().epoch, recovered.epoch);
    assert_eq!(
        fleet
            .cached_report(&fixture.host, ingestion.cached.clone().unwrap(), 20_100)
            .sampled_ms,
        Some(20_100)
    );
    assert_eq!(
        fixture.shell.calls.lock().unwrap().as_slice(),
        &[
            fixture.request(&peers::Request::default()),
            native.clone(),
            legacy,
            native
        ]
    );
}

#[test]
fn unavailable_peer_retains_known_capability_until_a_downgraded_epoch_recovers() {
    let fixture = Fixture::new();
    let mut publisher = Publisher::new().unwrap();
    let mut original = input(100);
    original.local.get_mut("host").unwrap()["job_validity"] =
        json!(crate::jobs::VALIDITY_PROTOCOL_VERSION);
    let original = peers::Export::of(&publisher.replace(original).unwrap());
    fixture.answer(&original);
    let fleet = fixture.fleet();
    let mut ingestion = peers::Ingestion::default();
    ingestion
        .refresh(&fleet, &fixture.host, 100, Vec::new(), false)
        .unwrap();
    let request = peers::Request {
        epoch: Some(original.epoch.clone()),
        local_revision: Some(original.local_revision),
        ..peers::Request::default()
    };
    fixture.shell.on_output(
        &fixture.request(&request),
        Output {
            status: 255,
            stdout: String::new(),
            stderr: "Connection refused".into(),
        },
    );
    ingestion
        .refresh(&fleet, &fixture.host, 10_100, Vec::new(), false)
        .unwrap();
    let report = fleet.cached_report(&fixture.host, ingestion.cached.clone().unwrap(), 10_100);
    assert_eq!(
        report.job_validity,
        Some(crate::jobs::VALIDITY_PROTOCOL_VERSION)
    );
    assert_eq!(report.sampled_ms, Some(100));
    assert!(!report.headroom.unwrap().eligible);
    assert_eq!(ingestion.source.as_ref().unwrap().epoch, original.epoch);
    assert_eq!(
        ingestion.source.as_ref().unwrap().local_revision,
        original.local_revision
    );
    assert_eq!(
        ingestion.source.as_ref().unwrap().availability,
        Availability::Unavailable
    );
    let mut recovered = input(20_100);
    recovered.local.get_mut("host").unwrap()["job_validity"] = json!(1);
    let recovered = peers::Export::of(&Publisher::new().unwrap().replace(recovered).unwrap());
    assert_ne!(recovered.epoch, original.epoch);
    fixture.shell.on(
        &fixture.request(&request),
        &serde_json::to_string(&recovered).unwrap(),
    );
    ingestion
        .refresh(&fleet, &fixture.host, 20_100, Vec::new(), false)
        .unwrap();
    let report = fleet.cached_report(&fixture.host, ingestion.cached.clone().unwrap(), 20_100);
    assert_eq!(report.job_validity, Some(1));
    assert_eq!(report.sampled_ms, Some(20_100));
    assert_eq!(ingestion.source.as_ref().unwrap().epoch, recovered.epoch);
    assert_eq!(
        ingestion.source.as_ref().unwrap().availability,
        Availability::Available
    );
    let actions = crate::observation::captured_actions(&fleet, 20_100).unwrap();
    let error = crate::commands::place_with(
        &actions,
        Some(&fixture.host.id),
        "downgraded-job",
        20_100,
        Some(crate::jobs::Validity::new(crate::ledger::now_ms())),
        None,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("host too old for job startup ownership")
    );
    assert!(
        !fixture
            .shell
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call.contains("host reserve") || call.contains("host launch"))
    );
}

#[test]
fn known_capability_does_not_follow_a_reconfigured_transport_source() {
    let fixture = Fixture::new();
    let mut original = input(100);
    original.local.get_mut("host").unwrap()["job_validity"] =
        json!(crate::jobs::VALIDITY_PROTOCOL_VERSION);
    let original = peers::Export::of(&Publisher::new().unwrap().replace(original).unwrap());
    fixture.answer(&original);
    peers::Ingestion::default()
        .refresh(&fixture.fleet(), &fixture.host, 100, Vec::new(), false)
        .unwrap();
    let mut changed = fixture.host.clone();
    changed.target = Some("replacement-target".into());
    let argv = fixture.fleet().remote_argv(
        &changed,
        &[
            "observation".into(),
            "--request".into(),
            serde_json::to_string(&peers::Request::default()).unwrap(),
        ],
    );
    fixture.shell.on_output(
        &format!("ssh {}", argv.join(" ")),
        Output {
            status: 255,
            stdout: String::new(),
            stderr: "Connection refused".into(),
        },
    );
    let mut ingestion = peers::Ingestion::default();
    ingestion
        .refresh(&fixture.fleet(), &changed, 10_100, Vec::new(), false)
        .unwrap();
    let cached = ingestion.cached.unwrap();
    assert_eq!(cached.job_validity, None);
    assert!(cached.snapshot.is_none());
}

#[test]
fn failed_peer_refresh_never_doubles_ssh_and_keeps_original_failure() {
    for (status, stdout, stderr, failure) in [
        (
            255,
            "",
            "Connection refused",
            crate::hosts::Failure::ConnectionRefused,
        ),
        (
            2,
            r#"{"deadline":true,"error":"PRIVATE_REMOTE_DEADLINE"}"#,
            "",
            crate::hosts::Failure::Deadline,
        ),
    ] {
        let fixture = Fixture::new();
        let mut publisher = Publisher::new().unwrap();
        let original = peers::Export::of(&publisher.replace(input(100)).unwrap());
        fixture.answer(&original);
        let fleet = fixture.fleet();
        let mut ingestion = peers::Ingestion::default();
        ingestion
            .refresh(&fleet, &fixture.host, 100, Vec::new(), false)
            .unwrap();
        let native = fixture.request(&peers::Request {
            epoch: Some(original.epoch),
            local_revision: Some(original.local_revision),
            ..peers::Request::default()
        });
        fixture.shell.on_output(
            &native,
            Output {
                status,
                stdout: stdout.into(),
                stderr: stderr.into(),
            },
        );
        for (attempt, now) in [(1, 10_100), (2, 20_100)] {
            let before = fixture.shell.calls.lock().unwrap().len();
            ingestion
                .refresh(&fleet, &fixture.host, now, Vec::new(), false)
                .unwrap();
            let report = fleet.cached_report(&fixture.host, ingestion.cached.clone().unwrap(), now);
            assert!(!report.reachable);
            assert_eq!(report.failure, Some(failure));
            assert_eq!(report.error, Some(failure.to_string()));
            assert_eq!(report.sampled_ms, Some(100));
            assert_eq!(fixture.shell.calls.lock().unwrap().len(), before + 1);
            let cached = crate::host_store::peer(&fixture.ledger, &fixture.host.id)
                .unwrap()
                .unwrap();
            assert_eq!(cached.retry.attempts, attempt);
            assert!(cached.retry.next_ms > now);
            assert_eq!(
                ingestion.source.as_ref().unwrap().availability,
                Availability::Unavailable
            );
        }
    }
}

fn branch_input(sampled_ms: u64, checked: crate::drop::Checked, measured_ms: u64) -> Publication {
    let mut value = input(sampled_ms);
    value.local.insert(
        "branches".into(),
        serde_json::to_value([peers::BranchObservation {
            checked,
            measured_ms,
        }])
        .unwrap(),
    );
    value
}

fn record_missing_peer(fixture: &Fixture, checked: &crate::drop::Checked) {
    crate::items::record(
        &fixture.ledger,
        crate::items::Item {
            id: checked.item.clone(),
            kind: "agent".into(),
            host: fixture.host.id.clone(),
            pane: "gone".into(),
            owner_pane: "owner".into(),
            closed_ms: Some(1),
            branch: Some(checked.branch.clone()),
            ..crate::items::Item::default()
        },
    )
    .unwrap();
}

#[test]
fn missing_mark_interests_and_imports_require_fresh_peer_facts_and_resume() {
    let fixture = Fixture::new();
    let checked = check();
    record_missing_peer(&fixture, &checked);
    let fleet = fixture.fleet();
    let mut publisher = Publisher::new().unwrap();
    let initial = peers::Export::of(&publisher.replace(input(100)).unwrap());
    fixture.answer(&initial);
    let mut ingestion = peers::Ingestion::default();
    ingestion
        .refresh(&fleet, &fixture.host, 100, Vec::new(), false)
        .unwrap();
    let host = &fixture.host.id;
    let checks = ingestion.interests(&fixture.ledger, host, 101).unwrap();
    assert_eq!(checks, vec![checked.clone()]);
    let request = peers::Request {
        epoch: Some(initial.epoch.clone()),
        local_revision: Some(initial.local_revision),
        interests: checks.clone(),
        wait: true,
    };
    let mut measured = checked.clone();
    measured.branch.ahead = 7;
    let fresh = branch_input(101, measured, 101);
    let fresh = peers::Export::of(&publisher.replace(fresh).unwrap());
    fixture.shell.on(
        &fixture.request(&request),
        &serde_json::to_string(&fresh).unwrap(),
    );
    ingestion
        .refresh(&fleet, &fixture.host, 101, checks, true)
        .unwrap();
    let successful = crate::items::list(&fixture.ledger).unwrap();
    assert_eq!(successful[0].branch_checked_ms, Some(101));
    assert_eq!(successful[0].branch.as_ref().unwrap().ahead, 7);
    assert!(
        fixture
            .shell
            .calls
            .lock()
            .unwrap()
            .contains(&fixture.request(&request))
    );

    let stale_now = 3_600_102;
    let expired = ingestion.interests(&fixture.ledger, host, stale_now);
    assert_eq!(expired.unwrap(), []);
    let stale_request = peers::Request {
        epoch: Some(fresh.epoch.clone()),
        local_revision: Some(fresh.local_revision),
        interests: Vec::new(),
        wait: true,
    };
    let mut stale = input(101);
    let mut unexpected = checked.clone();
    unexpected.branch.landed = true;
    unexpected.branch.ahead = 0;
    stale.local.insert(
        "branches".into(),
        serde_json::to_value([peers::BranchObservation {
            checked: unexpected,
            measured_ms: stale_now,
        }])
        .unwrap(),
    );
    let stale = peers::Export::of(&publisher.replace(stale).unwrap());
    fixture.shell.on(
        &fixture.request(&stale_request),
        &serde_json::to_string(&stale).unwrap(),
    );
    // Even a caller supplying obsolete interests cannot make refresh send them.
    ingestion
        .refresh(
            &fleet,
            &fixture.host,
            stale_now,
            vec![checked.clone()],
            true,
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(crate::items::list(&fixture.ledger).unwrap()).unwrap(),
        serde_json::to_value(&successful).unwrap()
    );
    assert_eq!(
        fixture.shell.calls.lock().unwrap().last(),
        Some(&fixture.request(&stale_request))
    );
    assert!(
        ingestion
            .gaps()
            .iter()
            .any(|gap| gap.domain == "branches" && gap.availability == Availability::Stale)
    );

    resume_peer_checks(
        &fixture,
        &mut publisher,
        &mut ingestion,
        stale,
        checked,
        stale_now + 10_000,
    );
}

fn resume_peer_checks(
    fixture: &Fixture,
    publisher: &mut Publisher,
    ingestion: &mut peers::Ingestion,
    stale: peers::Export,
    checked: crate::drop::Checked,
    resumed_now: u64,
) {
    let request = peers::Request {
        epoch: Some(stale.epoch),
        local_revision: Some(stale.local_revision),
        interests: Vec::new(),
        wait: true,
    };
    let recovered = peers::Export::of(&publisher.replace(input(resumed_now)).unwrap());
    fixture.shell.on(
        &fixture.request(&request),
        &serde_json::to_string(&recovered).unwrap(),
    );
    ingestion
        .refresh(
            &fixture.fleet(),
            &fixture.host,
            resumed_now,
            Vec::new(),
            true,
        )
        .unwrap();
    let checks = ingestion
        .interests(&fixture.ledger, &fixture.host.id, resumed_now)
        .unwrap();
    assert_eq!(checks.len(), 1);
    let request = peers::Request {
        epoch: Some(recovered.epoch),
        local_revision: Some(recovered.local_revision),
        interests: checks.clone(),
        wait: true,
    };
    let mut resumed = input(resumed_now + 1);
    let mut measured = checked;
    measured.branch.ahead = 9;
    resumed.local.insert(
        "branches".into(),
        serde_json::to_value([peers::BranchObservation {
            checked: measured,
            measured_ms: resumed_now + 1,
        }])
        .unwrap(),
    );
    let resumed = peers::Export::of(&publisher.replace(resumed).unwrap());
    fixture.shell.on(
        &fixture.request(&request),
        &serde_json::to_string(&resumed).unwrap(),
    );
    ingestion
        .refresh(
            &fixture.fleet(),
            &fixture.host,
            resumed_now + 1,
            checks,
            true,
        )
        .unwrap();
    let item = crate::items::list(&fixture.ledger).unwrap().remove(0);
    assert_eq!(item.branch_checked_ms, Some(resumed_now + 1));
    assert_eq!(item.branch.unwrap().ahead, 9);
    assert!(
        !ingestion
            .gaps()
            .iter()
            .any(|gap| gap.availability == Availability::Stale)
    );
}

#[test]
fn local_missing_mark_checks_preserve_items_while_local_facts_are_stale() {
    let fixture = Fixture::new();
    let checked = check();
    crate::items::record(
        &fixture.ledger,
        crate::items::Item {
            id: checked.item.clone(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "gone".into(),
            owner_pane: "owner".into(),
            closed_ms: Some(1),
            branch: Some(checked.branch),
            ..crate::items::Item::default()
        },
    )
    .unwrap();
    fixture.sample(100);
    let original = serde_json::to_value(crate::items::list(&fixture.ledger).unwrap()).unwrap();
    let node = Node::new(&fixture.shell, &fixture.ledger, &fixture.policy, "/home");
    let mut branches = peers::Branches::default();
    let gaps = branches.observe(&node, &[], 30_101).unwrap();
    assert!(
        gaps.iter()
            .any(|gap| gap.domain == "branches" && gap.availability == Availability::Stale)
    );
    assert_eq!(branches.gaps(), gaps);
    assert!(fixture.shell.calls.lock().unwrap().is_empty());
    assert_eq!(
        serde_json::to_value(crate::items::list(&fixture.ledger).unwrap()).unwrap(),
        original
    );
}

fn marked_item(fixture: &Fixture, host: &str) -> crate::done::Mark {
    let checked = check();
    crate::items::record(
        &fixture.ledger,
        crate::items::Item {
            id: checked.item.clone(),
            kind: "agent".into(),
            host: host.into(),
            pane: "gone".into(),
            owner_pane: "owner".into(),
            closed_ms: Some(1),
            branch: Some(checked.branch.clone()),
            ..crate::items::Item::default()
        },
    )
    .unwrap();
    serde_json::from_value(json!({"pane":"gone","item":checked.item,"marked_ms":1,"closed_ms":2,"branch":checked.branch})).unwrap()
}

#[test]
fn marked_items_are_not_missing_mark_interests_or_check_timestamp_updates() {
    let fixture = Fixture::new();
    let git = BranchGit::new();
    git.answer(2);
    let mut mark = marked_item(&fixture, "local");
    let mut item = crate::items::list(&fixture.ledger).unwrap().remove(0);
    item.branch = Some(git.checked().branch);
    mark.branch.clone_from(&item.branch);
    crate::store::write(&fixture.ledger, |tx| crate::tables::sync_items(tx, &[item])).unwrap();
    crate::host_store::put_marks(
        &fixture.ledger,
        &BTreeMap::from([(crate::done::key(&mark), mark)]),
    )
    .unwrap();
    fixture.sample(100);
    assert_eq!(peers::local_interests(&fixture.ledger, 100).unwrap(), []);
    let node = Node::new(&git, &fixture.ledger, &fixture.policy, "/home");
    let mut branches = peers::Branches::default();
    assert_eq!(branches.observe(&node, &[], 100).unwrap(), []);
    assert!(
        !git.ls_remote.calls.lock().unwrap().is_empty(),
        "the marked branch really was observed"
    );
    let item = crate::items::list(&fixture.ledger).unwrap().remove(0);
    assert_eq!(item.branch_checked_ms, None);
    let marks = crate::done::list(&fixture.ledger).unwrap();
    let branch = marks[0].branch.as_ref().unwrap();
    assert_eq!(branch.gone, Some(100));
    assert!(!branch.landed);
}

#[test]
fn an_open_mark_leaves_its_closed_item_to_its_own_check() {
    let fixture = Fixture::new();
    let mut mark = marked_item(&fixture, "local");
    // The owner closed the item, but the execution host's mark never recorded the close,
    // so no probe refreshes that mark.
    mark.closed_ms = None;
    crate::host_store::put_marks(
        &fixture.ledger,
        &BTreeMap::from([(crate::done::key(&mark), mark)]),
    )
    .unwrap();
    fixture.sample(100);
    let interests = peers::local_interests(&fixture.ledger, 100).unwrap();
    assert_eq!(interests.len(), 1);
    let mut checked = interests.into_iter().next().unwrap();
    checked.branch.gone = Some(100);
    assert!(
        peers::import(
            &fixture.ledger,
            "local",
            &[peers::BranchObservation {
                checked,
                measured_ms: 100
            }]
        )
        .unwrap()
    );
    let item = crate::items::list(&fixture.ledger).unwrap().remove(0);
    assert_eq!(item.branch_checked_ms, Some(100));
    assert!(!crate::board::visible_item(&item));
}

#[test]
fn local_mark_arriving_between_interest_and_import_is_guarded_atomically() {
    let fixture = Fixture::new();
    let mark = marked_item(&fixture, "local");
    fixture.sample(100);
    let interests = peers::local_interests(&fixture.ledger, 100).unwrap();
    assert_eq!(interests.len(), 1);
    crate::host_store::put_marks(
        &fixture.ledger,
        &BTreeMap::from([(crate::done::key(&mark), mark)]),
    )
    .unwrap();
    let mut checked = interests.into_iter().next().unwrap();
    checked.branch.landed = true;
    assert!(
        !peers::import(
            &fixture.ledger,
            "local",
            &[peers::BranchObservation {
                checked,
                measured_ms: 100
            }]
        )
        .unwrap()
    );
    let item = crate::items::list(&fixture.ledger).unwrap().remove(0);
    assert_eq!(item.branch_checked_ms, None);
    assert!(!item.branch.unwrap().landed);
}

#[test]
fn peer_marks_correlate_with_results_from_the_same_export() {
    let fixture = Fixture::new();
    let mark = marked_item(&fixture, &fixture.host.id);
    let mut input = input(100);
    input.local.get_mut("host").unwrap()["handoffs"] = json!([mark]);
    input.local.insert(
        "branches".into(),
        serde_json::to_value([peers::BranchObservation {
            checked: check(),
            measured_ms: 100,
        }])
        .unwrap(),
    );
    let mut publisher = Publisher::new().unwrap();
    let export = peers::Export::of(&publisher.replace(input).unwrap());
    fixture.answer(&export);
    let mut ingestion = peers::Ingestion::default();
    ingestion
        .refresh(&fixture.fleet(), &fixture.host, 100, Vec::new(), false)
        .unwrap();
    assert_eq!(
        ingestion
            .interests(&fixture.ledger, &fixture.host.id, 100)
            .unwrap(),
        []
    );
    assert_eq!(
        crate::items::list(&fixture.ledger).unwrap()[0].branch_checked_ms,
        None
    );
}

#[test]
fn branch_interest_registration_does_not_run_git_and_is_idempotent() {
    let fixture = Fixture::new();
    let publisher = Publisher::new().unwrap();
    let mut server = ipc::Server::new(&fixture.ledger.dir).unwrap();
    server.bind(publisher.subscribe()).unwrap();
    let interests = peers::Interests::default();
    let checked = check();
    assert!(interests.register(std::slice::from_ref(&checked)).unwrap());
    assert!(!interests.register(std::slice::from_ref(&checked)).unwrap());
    assert_eq!(interests.current().unwrap(), vec![checked]);
    assert!(fixture.shell.calls.lock().unwrap().is_empty());
}
// The unit-test executable does not enter main. Pass the production command's
// framed output on fd 3 so libtest's own stdout cannot enter the protocol.
const CHANNEL_CHILD: &str = "observation::tests::peer::channel_child";

#[test]
#[ignore = "child process for the held-channel tests"]
fn channel_child() {
    use clap::Parser as _;
    if std::env::var_os("DOGSLED_TEST_OLD_PEER").is_some() {
        #[derive(clap::Parser)]
        #[command(name = "dogsled")]
        struct Legacy {
            #[command(subcommand)]
            command: HostGroup,
        }
        #[derive(clap::Subcommand)]
        enum HostGroup {
            Host {
                #[command(subcommand)]
                command: LegacyHost,
            },
        }
        #[derive(clap::Subcommand)]
        enum LegacyHost {
            Observation,
        }
        let _ = Legacy::parse_from(["dogsled", "host", "channel"]);
        unreachable!("old peer accepted the channel command");
    }
    let ledger = Ledger::new(crate::ledger::default_dir());
    let output = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/fd/3")
        .unwrap();
    super::super::peer_channel::serve_to(&ledger, output).unwrap();
}

fn channel_child_command(ledger: &Ledger) -> std::process::Command {
    let mut child = std::process::Command::new("sh");
    child
        .args([
            "-c",
            r#"exec "$1" --ignored --exact "$2" --nocapture 3>&1 1>&2"#,
            "channel-test",
        ])
        .arg(std::env::current_exe().unwrap())
        .arg(CHANNEL_CHILD)
        .env("DOGSLED_STATE", &ledger.dir);
    child
}

fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = std::time::Instant::now() + crate::test_support::WAIT_DEADLINE;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "held channel did not make progress"
        );
        std::thread::park_timeout(Duration::from_millis(20));
    }
}

fn seed_history_peer_tickets(ledger: &Ledger, ids: &[&str], program: &str, body: &str) {
    crate::store::write(ledger, |tx| {
        for &id in ids {
            let ticket = serde_json::from_value(json!({
                "id": id, "created_ms": 10,
                "request": {"id": format!("request-{id}"), "cwd": "/", "owner": "owner",
                            "action": {"type": "job", "cmd": [program, body]}},
                "state": "pending", "waiting": false, "notified": false
            }))?;
            crate::tables::put_ticket(tx, &ticket)?;
        }
        Ok(())
    })
    .unwrap();
}

fn history_peer_publication(ledger: &Ledger) -> Publication {
    use super::super::owned_work::{WorkerClocks, serialize_host};

    let now = crate::ledger::now_ms();
    let mut publication = input(now);
    let status = super::super::collect::status(ledger, vec![], now).unwrap();
    let report = serde_json::from_value(publication.local["host"].clone()).unwrap();
    let host = serialize_host(
        ledger,
        &report,
        Some(&status),
        Some(&[]),
        &mut WorkerClocks::default(),
    )
    .unwrap();
    publication.local.insert("host".into(), host);
    publication.local.insert("status".into(), json!(status));
    publication
}

fn assert_history_peer_exact_bounds(
    remote: &Ledger,
    local: &ipc::Client,
    read: impl Fn(
        &super::super::history::Query,
    ) -> Result<super::super::history::Reply, super::super::history::Failure>,
) {
    use super::super::history::{self, Failure, Key, Kind, Query, Reply};

    let exact = |id: &str| Query::Exact {
        kind: Kind::Ticket,
        key: Key::Id(id.into()),
    };
    seed_history_peer_tickets(
        remote,
        &["framed"],
        "remote",
        &"x".repeat(ipc::MAX_FRAME_BYTES),
    );
    let framed = exact("framed");
    let reply = read(&framed);
    assert!(matches!(reply, Ok(Reply::Found(_))));
    assert_eq!(reply, local.history(&framed));

    seed_history_peer_tickets(
        remote,
        &["oversized"],
        "remote",
        &"x".repeat(history::EXACT_LIMIT_BYTES),
    );
    let oversized = exact("oversized");
    assert_eq!(read(&oversized), Err(Failure::TooLarge));
    assert_eq!(local.history(&oversized), Err(Failure::TooLarge));
}

#[test]
fn history_peer_reads_the_recording_host_without_changing_publication() {
    use super::super::history::{Failure, Key, Kind, Query, Reply, Scope};
    use super::super::peer_channel::{Connection, Registry, Session, Start};

    let fixture = Fixture::new();
    let remote = Ledger::temporary();
    let ids = ["a", "b", "c"];
    let body = "x".repeat(540);
    seed_history_peer_tickets(&fixture.ledger, &ids, "origin", &body);
    seed_history_peer_tickets(&remote, &ids, "remote", &body);
    let registry = Registry::default();
    let origin_publisher = Publisher::new().unwrap();
    let mut origin_server = ipc::Server::new(&fixture.ledger.dir).unwrap();
    origin_server.peers(registry.clone());
    origin_server.bind(origin_publisher.subscribe()).unwrap();
    let mut remote_publisher = Publisher::new().unwrap();
    let mut remote_server = ipc::Server::new(&remote.dir).unwrap();
    remote_server.bind(remote_publisher.subscribe()).unwrap();
    remote_publisher
        .replace(history_peer_publication(&remote))
        .unwrap();

    let local = ipc::Client::at(&remote.dir);
    let origin = ipc::Client::at(&fixture.ledger.dir);
    let Start::Ready(mut session) =
        Session::start(&fixture.host, channel_child_command(&remote)).unwrap()
    else {
        panic!("the current peer must offer a channel");
    };
    registry.set(&fixture.host, Connection::Ready(session.link.clone()));
    assert!(session.export(Vec::new(), None, true));
    let published = local.current(&ipc::Select::All).unwrap();
    let exported = wait_for(|| session.take_export());
    assert_eq!(
        published.local["status"]["queue"].as_array().unwrap().len(),
        ids.len()
    );
    let owned = exported.local["host"]["owned_work"]["owned"]
        .as_array()
        .unwrap();
    assert_eq!(owned.len(), ids.len());
    for (row, id) in owned.iter().zip(ids) {
        assert_eq!(row["request_id"], format!("request-{id}"));
        assert_eq!(row["name"], "remote");
    }

    let read = |query: &Query| origin.peer_history(&fixture.host.id, query);
    let page = |kind, scope, after| Query::Page {
        kind,
        scope,
        after,
        max_bytes: 1200,
    };
    let exact = |id: &str| Query::Exact {
        kind: Kind::Ticket,
        key: Key::Id(id.into()),
    };
    let mut after = None;
    for id in ids {
        let query = page(Kind::Ticket, Scope::All, after);
        let reply = read(&query);
        assert_eq!(reply, local.history(&query));
        assert_ne!(reply, origin.history(&query));
        let Reply::Page { rows, next } = reply.unwrap() else {
            panic!("expected a page");
        };
        let [row] = rows.as_slice() else {
            panic!("expected one ticket per page");
        };
        assert_eq!(row.key, Key::Id(id.into()));
        assert_eq!(next.is_none(), id == "c");
        if id == "a" {
            let wrong_cursor = page(Kind::Item, Scope::All, next.clone());
            assert_eq!(read(&wrong_cursor), Err(Failure::InvalidCursor));
        }
        after = next;
    }

    let first = exact("a");
    let reply = read(&first);
    assert!(matches!(reply, Ok(Reply::Found(_))));
    assert_eq!(reply, local.history(&first));
    assert_ne!(reply, origin.history(&first));
    assert_eq!(read(&exact("missing")), Ok(Reply::NotFound));
    let invalid = page(Kind::Ticket, Scope::Lead("lead".into()), None);
    assert_eq!(read(&invalid), Err(Failure::InvalidQuery));

    assert_history_peer_exact_bounds(&remote, &local, read);

    let unchanged = local.current(&ipc::Select::All).unwrap();
    assert_eq!(unchanged.revision, published.revision);
    assert_eq!(unchanged.local["status"], published.local["status"]);
    assert!(session.export(Vec::new(), None, true));
    let again = wait_for(|| session.take_export());
    assert_eq!(again.local_revision, exported.local_revision);
    assert_eq!(
        again.local["host"]["owned_work"],
        exported.local["host"]["owned_work"]
    );

    drop(session);
    assert!(
        matches!(read(&first), Err(Failure::Unavailable(reason)) if reason.contains("peer channel unavailable"))
    );
}

#[test]
fn a_failed_channel_keeps_its_ssh_category() {
    use super::super::peer_channel::{Session, Start};

    let fixture = Fixture::new();
    let mut refused = std::process::Command::new("sh");
    refused.args([
        "-c",
        "echo 'ssh: connect to host netcup-dev port 22: Connection refused' >&2; exit 255",
    ]);
    let Err(error) = Session::start(&fixture.host, refused) else {
        panic!("a refused connection opened a channel");
    };
    assert_eq!(
        crate::hosts::Failure::of(&error),
        crate::hosts::Failure::ConnectionRefused
    );

    let mut dropped = std::process::Command::new("sh");
    dropped.args([
        "-c",
        r#"
        printf '%s\n' '{"version":1,"capabilities":["export"]}'
        echo 'Timeout, server not responding.' >&2
        exit 255
    "#,
    ]);
    let Start::Ready(mut session) = Session::start(&fixture.host, dropped).unwrap() else {
        panic!("the peer must offer a channel");
    };
    wait_for(|| session.is_closed().then_some(()));
    assert_eq!(
        crate::hosts::Failure::of(&session.ended()),
        crate::hosts::Failure::Timeout
    );
}

/// Names the directory of a process that holds a channel's stdio in a session of its own,
/// as an SSH `ControlMaster` holds a multiplexed client's descriptors.
const STDIO_HOLDER: &str = "DOGSLED_CHANNEL_STDIO_HOLDER";

#[test]
fn a_stopped_channel_does_not_wait_for_another_holder_of_its_stdio() {
    use super::super::peer_channel::{Session, Start};
    if let Some(root) = std::env::var_os(STDIO_HOLDER) {
        let root = std::path::PathBuf::from(root);
        nix::unistd::setsid().unwrap();
        std::fs::write(root.join("ready"), "").unwrap();
        // Outlive the test's own deadline, so only the release ends this holder.
        let end = std::time::Instant::now() + 2 * crate::test_support::WAIT_DEADLINE;
        while !root.join("release").exists() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        return;
    }
    let fixture = Fixture::new();
    let root = fixture.ledger.dir.clone();
    std::fs::create_dir_all(&root).unwrap();
    let mut command = std::process::Command::new("sh");
    command
        .args([
            "-c",
            r#"
        printf '%s\n' '{"version":1,"capabilities":["export"]}'
        exec 4<&0
        "$1" --exact "$2" --nocapture 0<&4 3>&1 1>&2 &
        exec cat >/dev/null
    "#,
            "stdio-holder",
        ])
        .arg(std::env::current_exe().unwrap())
        .arg("observation::tests::peer::a_stopped_channel_does_not_wait_for_another_holder_of_its_stdio")
        .env(STDIO_HOLDER, &root);
    let Start::Ready(session) = Session::start(&fixture.host, command).unwrap() else {
        panic!("the peer must offer a channel");
    };
    wait_for(|| root.join("ready").exists().then_some(()));
    let (dropped, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(session);
        let _ = dropped.send(());
    });
    let stopped = done.recv_timeout(crate::test_support::WAIT_DEADLINE);
    std::fs::write(root.join("release"), "").unwrap();
    assert!(
        stopped.is_ok(),
        "stopping the channel waited for another holder of its stdio"
    );
}

#[test]
fn history_peer_refuses_older_channels_before_sending_a_read() {
    use super::super::history::{Failure, Kind, Query, Scope};
    use super::super::peer_channel::{Connection, Registry, Session, Start};

    let fixture = Fixture::new();
    let registry = Registry::default();
    let publisher = Publisher::new().unwrap();
    let mut server = ipc::Server::new(&fixture.ledger.dir).unwrap();
    server.peers(registry.clone());
    server.bind(publisher.subscribe()).unwrap();
    let client = ipc::Client::at(&fixture.ledger.dir);
    let query = Query::Page {
        kind: Kind::Ticket,
        scope: Scope::All,
        after: None,
        max_bytes: 1200,
    };
    let assert_upgrade = || {
        assert!(matches!(
            client.peer_history(&fixture.host.id, &query),
            Err(Failure::Unavailable(reason)) if reason.contains("upgrade it to read history")
        ));
    };

    let mut legacy = channel_child_command(&fixture.ledger);
    legacy.env("DOGSLED_TEST_OLD_PEER", "1");
    assert!(matches!(
        Session::start(&fixture.host, legacy).unwrap(),
        Start::Older
    ));
    registry.set(&fixture.host, Connection::Older);
    assert_upgrade();

    // A previous v1 peer advertises generic reads but cannot decode history.
    let request = fixture.ledger.dir.join("first-request.json");
    let mut previous = std::process::Command::new("sh");
    previous
        .args([
            "-c",
            r#"
        printf '%s\n' '{"version":1,"capabilities":["export","read","follow","metrics"]}'
        IFS= read -r line && printf '%s\n' "$line" > "$1"
        IFS= read -r unused
    "#,
            "previous-channel",
        ])
        .arg(&request);
    let Start::Ready(mut session) = Session::start(&fixture.host, previous).unwrap() else {
        panic!("the previous peer must offer a channel");
    };
    registry.set(&fixture.host, Connection::Ready(session.link.clone()));
    assert_upgrade();
    assert!(session.export(Vec::new(), None, true));
    let first: serde_json::Value =
        wait_for(|| serde_json::from_slice(&std::fs::read(&request).ok()?).ok());
    assert_eq!(first["kind"], "export");
}

/// An export after the first comes as a patch on the one before, here with `running`
/// false. The receiver rebuilds the peer's export exactly.
fn assert_rebuilt(received: &peers::Export, published: &super::super::Published) {
    let exported = peers::Export::of(published).into_wire_value(crate::shell::OUTPUT_LIMIT);
    assert_eq!(serde_json::to_value(received).unwrap(), exported.unwrap());
}

#[test]
fn held_channel_routes_reads_and_shared_follows_without_delaying_exports() {
    use super::super::peer_channel::{Connection, Registry, Session, Start, Stream};
    use crate::web::{agents::PeerOperation, producer::Interactive};
    let fixture = Fixture::new();
    let remote = Ledger::temporary();
    let native = crate::herdr_socket::fake::Server::start(move |method, _| match method {
        "agent.list" => json!({"result":{"agents":[{
            "pane_id":"w1:p1", "agent":"pi", "agent_status":"working", "terminal_id":"terminal-1"
        }]}}),
        "pane.read" => json!({"result":{"read":{"text":"screen", "revision":1}}}),
        other => panic!("unexpected Herdr method {other}"),
    });
    // The real observation server and detail collector publish over a real Unix socket.
    let details = super::super::details::fixture::Fixture::new(native.client());
    let initial = details.client.current(&ipc::Select::All).unwrap();
    let mut publication = input(crate::ledger::now_ms());
    publication.local.extend(initial.local.clone());
    publication.views = initial.views.clone();
    let mut remote_publisher = Publisher::new().unwrap();
    remote_publisher.details(details.collector.lock().unwrap().payloads.clone());
    let mut remote_server = ipc::Server::new(&remote.dir).unwrap();
    remote_server.details(details.interests.clone());
    remote_server.bind(remote_publisher.subscribe()).unwrap();
    let initial = remote_publisher.replace(publication.clone()).unwrap();
    let registry = Registry::default();
    let mut origin = ipc::Server::new(&fixture.ledger.dir).unwrap();
    origin.peers(registry.clone());
    let origin_publisher = Publisher::new().unwrap();
    origin.bind(origin_publisher.subscribe()).unwrap();
    let client = ipc::Client::at(&fixture.ledger.dir);
    let Start::Ready(mut session) =
        Session::start(&fixture.host, channel_child_command(&remote)).unwrap()
    else {
        panic!("the current peer must offer a channel");
    };
    registry.set(&fixture.host, Connection::Ready(session.link.clone()));
    assert!(session.export(Vec::new(), None, true));
    let received = wait_for(|| session.take_export());
    assert_eq!(received.epoch, initial.epoch);
    assert_eq!(received.local_revision, initial.local_revision);

    std::thread::scope(|scope| {
        let inbox = scope.spawn(|| {
            client
                .peer_read(&fixture.host.id, "", PeerOperation::Inbox)
                .unwrap()
        });
        let asks = scope.spawn(|| {
            client
                .peer_read(
                    &fixture.host.id,
                    "",
                    PeerOperation::Interactive(Interactive::Ask(crate::web::asks::Command::List)),
                )
                .unwrap()
        });
        assert!(inbox.join().unwrap().body.is_object());
        let asks = asks.join().unwrap();
        assert_eq!(asks.status, 200);
        assert!(asks.body["asks"].is_array(), "{:?}", asks.body);
    });
    let refusal = client
        .peer_read(&fixture.host.id, "w1:p1", PeerOperation::Event)
        .unwrap_err();
    assert!(refusal.to_string().contains("not a read"));

    let mut fast = client
        .peer_follow(&fixture.host.id, "w1:p1", Stream::Detail)
        .unwrap();
    fast.read_timeout(Duration::from_secs(10));
    wait_for(|| (!details.no_viewers()).then_some(()));
    details.wake();
    let first = fast.recv().unwrap();
    let mut slow = registry
        .follow(&fixture.host.id, "w1:p1".into(), Stream::Detail)
        .unwrap();
    assert_eq!(first.body["pane"], "w1:p1");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert_eq!(
        runtime.block_on(slow.next()).unwrap().body["pane"],
        first.body["pane"]
    );
    for change in 0..8 {
        let state = if change % 2 == 0 { "idle" } else { "working" };
        publication.views.get_mut("portal").unwrap()["data"]["agents"][0]["state"] = json!(state);
        remote_publisher.replace(publication.clone()).unwrap();
        while fast.recv().unwrap().body["state"] != state {}
    }
    publication.local.get_mut("host").unwrap()["running"] = false.into();
    let revised = remote_publisher.replace(publication).unwrap();
    let received = wait_for(|| session.take_export());
    assert_eq!(received.epoch, initial.epoch);
    assert_eq!(received.local_revision, revised.local_revision);
    assert_rebuilt(&received, &revised);
    let error = runtime.block_on(slow.next()).unwrap_err();
    assert_eq!(error.code(), "slow_consumer");
    drop(fast);
    drop(slow);
    wait_for(|| details.no_viewers().then_some(()));
}

fn inbox_publication(fleet: &Fleet<'_>, now: u64, agents: &[crate::probe::Agent]) -> Publication {
    let mut frame = input(now);
    frame.local.insert(
        "status".into(),
        json!(super::super::collect::status(fleet.ledger, Vec::new(), now).unwrap()),
    );
    frame.local.insert("todos".into(), json!([]));
    frame
        .local
        .insert("terminals".into(), json!({"agents": agents, "panes": []}));
    frame.sources.local.insert("status".into(), now);
    frame
}

#[test]
fn unchanged_composition_reuses_views_and_invalidates_on_input_changes() {
    use super::super::{PeerSource, peers_runtime::Observers, project};
    use crate::node::STALE_MS;
    use project::inbox::OwnerInbox;

    let mut fixture = Fixture::new();
    fixture.policy.reservation_ttl_ms = 5_000;
    let fleet = fixture.fleet();
    let sampled = 100;
    let mut base = inbox_publication(&fleet, sampled, &[]);
    let cached = composition_peer(&base, sampled);
    let mut source = PeerSource {
        epoch: "peer".into(),
        local_revision: 1,
        received_ms: sampled,
        retry_tokens: Vec::new(),
        availability: Availability::Available,
    };
    let mut observers = Observers::default();
    let mut full = Observers::default();
    let calls = || project::COMPOSE_CALLS.with(std::cell::Cell::get);
    let mut run =
        |input: &Publication, now, source: &PeerSource, inbox: Option<OwnerInbox>, compose| {
            let mut actual = input.clone();
            let mut expected = input.clone();
            for runtime in [&mut observers, &mut full] {
                runtime.set_peer(&fixture.host, cached.clone(), source.clone(), inbox.clone());
            }
            let before = calls();
            observers.compose(&fleet, &mut actual, now, vec![]).unwrap();
            assert_eq!(calls() - before, compose);
            full.clear_composed();
            full.compose(&fleet, &mut expected, now, vec![]).unwrap();
            assert_eq!(
                serde_json::to_vec(&actual.views).unwrap(),
                serde_json::to_vec(&expected.views).unwrap()
            );
            assert_eq!(actual.local, expected.local);
            assert_eq!(actual.sources, expected.sources);
            assert_eq!(actual.gaps, expected.gaps);
            actual
        };

    let first = run(&base, sampled, &source, None, 1);
    let reused = run(&base, sampled, &source, None, 0);
    let published = assert_wire_reused(first, reused);

    base.published_ms += 1;
    let later = run(&base, sampled, &source, None, 0);
    assert_eq!(later.views["portal"]["data"]["published_ms"], sampled + 1);
    assert!(std::ptr::eq(
        later.views.get("status").unwrap(),
        published.views.get("status").unwrap()
    ));

    base.local
        .insert("repos".into(), json!({"repos":[],"error":null}));
    let local = run(&base, sampled + 1, &source, None, 1);
    assert_eq!(
        local.views["repos"]["data"],
        json!({"repos":[],"error":null})
    );
    source.local_revision += 1;
    let missing = run(&base, sampled + 1, &source, None, 1);
    assert_eq!(
        missing.views["portal"]["data"]["inbox"]["gaps"][0]["host"],
        fixture.host.label
    );
    let inbox = Some(OwnerInbox::Ready(Vec::new()));
    let available = run(&base, sampled + 1, &source, inbox.clone(), 1);
    assert!(
        available.views["portal"]["data"]["inbox"]
            .get("gaps")
            .is_none()
    );

    base.published_ms = sampled + STALE_MS + 1;
    let agents = run(&base, sampled + 1, &source, inbox.clone(), 1);
    assert_eq!(agents.views["agents"]["data"][0]["state"], "unknown");
    assert_eq!(
        agents.sources.peers[&fixture.host.id].availability,
        Availability::Available
    );

    let expired = sampled + fleet.thresholds().reservation_ttl_ms;
    let report = run(&base, expired, &source, inbox.clone(), 1);
    assert_eq!(
        report.views["hosts"]["data"][0]["probe"]["reservations"],
        json!([])
    );
    let stale = run(&base, sampled + STALE_MS + 1, &source, inbox.clone(), 1);
    assert_eq!(
        stale.sources.peers[&fixture.host.id].availability,
        Availability::Stale
    );
    // The service is up, so the gap says why its facts are not current.
    let domain = format!("peer:{}", fixture.host.id);
    let gap = stale.gaps.iter().find(|gap| gap.domain == domain).unwrap();
    assert_eq!(gap.detail, "snapshot: stale (last snapshot 30s ago)");
    run(&base, sampled + STALE_MS + 2, &source, inbox.clone(), 0);
    let later_stale = run(&base, sampled + STALE_MS + 1_001, &source, inbox, 1);
    assert_ne!(
        stale.views["hosts"]["data"][0]["headroom"]["reason"],
        later_stale.views["hosts"]["data"][0]["headroom"]["reason"]
    );
}

fn composition_peer(base: &Publication, sampled: u64) -> crate::hosts::Cached {
    use crate::hosts::Cached;
    use crate::node::SnapshotReport;
    let mut snapshot = serde_json::from_value::<SnapshotReport>(base.local["host"].clone())
        .unwrap()
        .snapshot
        .unwrap();
    snapshot.probe.agent_panes.push(crate::probe::Agent {
        pane: "peer:p1".into(),
        state: "working".into(),
        ..Default::default()
    });
    snapshot
        .probe
        .reservations
        .push(crate::ledger::Reservation {
            id: "reservation".into(),
            created_ms: sampled,
        });
    Cached {
        snapshot: Some(snapshot),
        available: true,
        reachable: true,
        running: Some(true),
        ..Default::default()
    }
}

fn assert_wire_reused(
    first: Publication,
    reused: Publication,
) -> std::sync::Arc<super::super::Published> {
    assert!(std::ptr::eq(
        first.views.get("status").unwrap(),
        reused.views.get("status").unwrap()
    ));
    let mut publisher = Publisher::new().unwrap();
    let receiver = publisher.subscribe();
    let first = publisher.replace(first).unwrap();
    let first_wire = serde_json::to_vec(&first).unwrap();
    let frames = || receiver.borrow().as_ref().unwrap().reply(None).unwrap();
    let first_frames = frames();
    // Publish into an empty publisher too: deduplication must not mask a wire difference.
    let mut independent = Publisher {
        epoch: publisher.epoch().into(),
        ..Publisher::new().unwrap()
    };
    let independent_receiver = independent.subscribe();
    let reused_wire = serde_json::to_vec(&independent.replace(reused.clone()).unwrap()).unwrap();
    assert_eq!(reused_wire, first_wire);
    let reused_frames = independent_receiver
        .borrow()
        .as_ref()
        .unwrap()
        .reply(None)
        .unwrap();
    assert_eq!(reused_frames, first_frames);
    assert!(std::sync::Arc::ptr_eq(
        &publisher.replace(reused).unwrap(),
        &first
    ));
    assert_eq!(frames(), first_frames);
    first
}

/// A peer observer can judge a snapshot stale on a later clock than the composition
/// that reports it, and a peer can fail to observe itself. Either way the peer gap says
/// why, never only that the service is up.
#[test]
fn a_peer_gap_names_why_its_source_is_not_available() {
    use super::super::{Gap, peers_runtime};
    use crate::node::STALE_MS;
    let fixture = Fixture::new();
    let fleet = fixture.fleet();
    let mut publisher = Publisher::new().unwrap();
    let mut compose = |exported: Publication, received: u64, composed: u64| {
        let export = peers::Export::of(&publisher.replace(exported).unwrap());
        let mut ingestion = peers::Ingestion::default();
        ingestion
            .pushed(&fleet, &fixture.host, received, export)
            .unwrap();
        let report =
            fleet.cached_report(&fixture.host, ingestion.cached.clone().unwrap(), composed);
        let mut frame = input(composed);
        peers_runtime::peer_gaps(
            &fixture.host,
            &report,
            ingestion.source.clone().unwrap(),
            &ingestion.gaps(),
            &mut frame,
            composed,
        );
        frame.gaps
    };
    let peer = format!("peer:{}", fixture.host.id);
    let detail = |gaps: &[Gap], domain: &str| {
        gaps.iter()
            .find(|gap| gap.domain == domain)
            .map(|gap| (gap.availability.clone(), gap.detail.clone()))
    };

    // Received just after the snapshot aged out; composed with a clock from just before.
    let gaps = compose(input(100), 100 + STALE_MS + 1, 100 + STALE_MS);
    assert_eq!(
        detail(&gaps, &peer),
        Some((
            Availability::Stale,
            "snapshot: stale (last snapshot 30s ago)".into()
        ))
    );

    let mut failed = input(200);
    failed.gaps.push(Gap {
        domain: "host".into(),
        availability: Availability::Failed,
        detail: "deadline reached: lock".into(),
    });
    let gaps = compose(failed, 200, 200);
    assert_eq!(
        detail(&gaps, &peer),
        Some((
            Availability::Failed,
            "host observation failed: deadline reached: lock".into()
        ))
    );
    // The host gap is the peer gap's detail: no other gap repeats it, as a branch
    // observation failure or otherwise.
    assert_eq!(
        gaps.iter()
            .filter(|gap| gap.domain.starts_with(&peer))
            .count(),
        1,
        "{gaps:?}"
    );
}

fn receive_inbox(
    fixture: &Fixture,
    ingestion: &mut peers::Ingestion,
    export: peers::Export,
    now: u64,
) -> serde_json::Value {
    use super::super::{peers_runtime, project};
    let fleet = fixture.fleet();
    ingestion
        .pushed(&fleet, &fixture.host, now, export)
        .unwrap();
    let report = fleet.cached_report(&fixture.host, ingestion.cached.clone().unwrap(), now);
    let mut frame = inbox_publication(&fleet, now, &[]);
    let local = project::Projector::default().inputs(&fleet, &frame);
    peers_runtime::peer_gaps(
        &fixture.host,
        &report,
        ingestion.source.clone().unwrap(),
        &ingestion.gaps(),
        &mut frame,
        now,
    );
    let inboxes = ingestion
        .inbox
        .iter()
        .map(|value| (fixture.host.id.clone(), std::sync::Arc::clone(value)))
        .collect();
    project::compose(
        &local,
        vec![report],
        &fleet.thresholds(),
        &mut frame,
        BTreeMap::new(),
        &peers::PeerExtensions {
            inboxes,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        frame.local["owner_inbox"],
        json!({"status": "ready", "items": []})
    );
    frame.views["portal"]["data"]["inbox"].clone()
}

#[test]
fn held_export_pushes_question_without_restarting_the_peer() {
    use super::super::{
        peer_channel::{Session, Start},
        project,
    };
    let origin = Fixture::new();
    let peer = Fixture::new();
    let fleet = peer.fleet();
    let now = crate::ledger::now_ms();
    let mut frame = inbox_publication(
        &fleet,
        now,
        &[crate::probe::Agent {
            pane: "worker-pane".into(),
            state: "idle".into(),
            ..Default::default()
        }],
    );
    let mut projector = project::Projector::default();
    // Projection consumes the collected status, so each collection supplies it again.
    let status = frame.local["status"].clone();
    let collect = |projector: &mut project::Projector, frame: &mut Publication, at| {
        frame.published_ms = at;
        frame.sources.local.insert("status".into(), at);
        frame.local.insert("status".into(), status.clone());
        frame.local.remove("owner_inbox");
        let local = projector.inputs(&fleet, frame);
        project::derive(&local, Vec::new(), &fleet.thresholds(), frame).unwrap();
    };
    let mut publisher = Publisher::new().unwrap();
    let mut server = ipc::Server::new(&peer.ledger.dir).unwrap();
    server.bind(publisher.subscribe()).unwrap();
    collect(&mut projector, &mut frame, now);
    let before = publisher.replace(frame.clone()).unwrap();
    let Start::Ready(mut session) =
        Session::start(&origin.host, channel_child_command(&peer.ledger)).unwrap()
    else {
        panic!("the current peer must offer a channel");
    };
    assert!(session.export(Vec::new(), None, true));
    let mut ingestion = peers::Ingestion::default();
    let initial = receive_inbox(
        &origin,
        &mut ingestion,
        wait_for(|| session.take_export()),
        now,
    );
    assert_eq!(initial, json!({"count": 0, "items": []}));

    let agent = crate::probe::Agent {
        pane: "worker-pane".into(),
        state: "working".into(),
        cwd: Some("/repo".into()),
        agent_session: Some("session".into()),
        terminal_id: Some("term_worker".into()),
        state_change_seq: Some(1),
        ..crate::probe::Agent::default()
    };
    let form = serde_json::from_value(
        json!({"questions": [{"id":"q", "type":"text", "question":"Which?"}]}),
    )
    .unwrap();
    let working = (crate::done::Turn::of_agent(&agent), "session".into());
    let entry = crate::asks::prepare(
        &agent,
        &working,
        "term_worker".into(),
        crate::asks::Input::Questions(form),
        now,
    )
    .unwrap();
    let id = crate::store::write(&peer.ledger, |tx| {
        crate::asks::submit(tx, &peer.ledger, entry, false, &agent, now)
    })
    .unwrap()
    .ask
    .id;
    collect(&mut projector, &mut frame, now + 1);
    let changed = publisher.replace(frame.clone()).unwrap();
    let pushed = wait_for(|| session.take_export());
    assert!(changed.local_revision > before.local_revision);
    assert_eq!(pushed.epoch, before.epoch);
    assert_eq!(pushed.local_revision, changed.local_revision);
    let inbox = receive_inbox(&origin, &mut ingestion, pushed, now + 1);
    assert_eq!(inbox["count"], 1);
    assert_eq!(inbox["items"][0]["id"], id);
    assert_eq!(inbox["items"][0]["host"], origin.host.label);
    assert_eq!(inbox["items"][0]["kind"], "ask");
    assert!(origin.shell.calls.lock().unwrap().is_empty());

    collect(&mut projector, &mut frame, now + 5_000);
    let later = publisher.replace(frame).unwrap();
    assert_eq!(later.local_revision, changed.local_revision);
    assert!(later.revision > changed.revision);
}

#[test]
fn absent_and_oversized_owner_inboxes_are_distinct_gaps() {
    let fixture = Fixture::new();
    let now = crate::ledger::now_ms();
    let mut frame = input(now);
    let mut publisher = Publisher::new().unwrap();
    let mut ingestion = peers::Ingestion::default();
    let old = peers::Export::of(&publisher.replace(frame.clone()).unwrap());
    let older = receive_inbox(&fixture, &mut ingestion, old.clone(), now);
    assert_eq!(older["items"], json!([]));
    assert_eq!(
        older["gaps"],
        json!([{ "host": fixture.host.label,
            "error": "peer-label runs an older dogsled; upgrade it to show its inbox"
        }])
    );

    frame.local.insert(
        "owner_inbox".into(),
        json!({"status":"ready", "items":[{
            "id": "one", "kind": "ask", "pane": "worker", "title": "x".repeat(4096),
            "revision": 0, "created_ms": now
        }]}),
    );
    let limit = serde_json::to_vec(&old).unwrap().len() + 128;
    let wire = peers::Export::of(&publisher.replace(frame).unwrap())
        .into_wire_value(limit)
        .unwrap();
    assert!(serde_json::to_vec(&wire).unwrap().len() < limit);
    assert_eq!(
        wire["local"]["host"]["owner_inbox"],
        json!({"status": "too_large"})
    );
    let local = wire["local"].as_object().unwrap();
    assert!(
        local
            .keys()
            .all(|key| matches!(key.as_str(), "host" | "headroom" | "todos" | "branches"))
    );
    serde_json::from_value::<crate::node::SnapshotReport>(local["host"].clone()).unwrap();
    let oversized = receive_inbox(
        &fixture,
        &mut ingestion,
        serde_json::from_value(wire).unwrap(),
        now,
    );
    assert_eq!(oversized["items"], json!([]));
    assert_eq!(
        oversized["gaps"],
        json!([{ "host": fixture.host.label, "error": "inbox too large to export" }])
    );
}

#[test]
fn older_peer_polls_base_export_and_refuses_routed_reads() {
    use super::super::peer_channel::{Registry, Session};
    use super::super::peers_runtime::{Driver, State};
    use crate::web::agents::PeerOperation;
    let fixture = Fixture::new();
    let mut publisher = Publisher::new().unwrap();
    let now = crate::ledger::now_ms();
    fixture.answer(&peers::Export::of(&publisher.replace(input(now)).unwrap()));
    let registry = Registry::default();
    let mut origin = ipc::Server::new(&fixture.ledger.dir).unwrap();
    origin.peers(registry.clone());
    origin.bind(publisher.subscribe()).unwrap();
    let (events, _receiver) = std::sync::mpsc::channel();
    let dirty = crate::service::wake::Dirty::new(events);
    let state = std::sync::Arc::new(std::sync::Mutex::new(State::default()));
    let fleet = fixture.fleet();
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let driver = Driver {
                host: &fixture.host,
                fleet: &fleet,
                shared: &state,
                dirty: &dirty,
                channels: &registry,
            };
            driver.run(|| {
                attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut cmd = channel_child_command(&fixture.ledger);
                cmd.env("DOGSLED_TEST_OLD_PEER", "1");
                Session::start(&fixture.host, cmd)
            });
        });
        let client = ipc::Client::at(&fixture.ledger.dir);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let reason = loop {
            let result = client.peer_read(&fixture.host.id, "", PeerOperation::Inbox);
            let reason = result.err().map(|err| err.to_string()).unwrap_or_default();
            if reason.contains("upgrade") || std::time::Instant::now() >= deadline {
                break reason;
            }
            std::thread::park_timeout(Duration::from_millis(20));
        };
        state.lock().unwrap().stopped = true;
        worker.thread().unpark();
        worker.join().unwrap();
        assert!(
            reason.contains("peer-label runs an older dogsled; upgrade it to read inbox"),
            "{reason}"
        );
    });
    assert_eq!(attempts.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert!(
        crate::host_store::peer(&fixture.ledger, &fixture.host.id)
            .unwrap()
            .unwrap()
            .reachable
    );
}
