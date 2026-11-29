use super::*;
use crate::checkout;
use crate::config::Policy;
use crate::hosts::{Fleet, Host};
use crate::leads::{Phase, Record};
use crate::observation::{
    Domains, Publication, Publisher, Sources, collect::Collector, peers, peers_runtime, project,
};
use crate::shell::{Fake, Output};
use project::pull_requests::HostPullRequests;
use serde_json::{Value, json};

const ORIGIN: &str = "git@github.com:Owner/Repo.git";
const NOW: u64 = 100_000;

fn lead(ledger: &Ledger, id: &str) {
    crate::lead_store::insert(
        ledger,
        &Record {
            id: id.into(),
            name: id.into(),
            repository: checkout::Repository {
                path: "/repo".into(),
                origin: ORIGIN.into(),
                relative: "repo".into(),
                working_root: String::new(),
            },
            prompt: String::new(),
            validity: crate::jobs::Validity {
                version: 1,
                created_ms: 1,
            },
            created_ms: 1,
            phase: Phase::Ready,
            pane: None,
            terminal: None,
            workspace: None,
            updated_ms: 1,
            error: None,
            close_requested_ms: None,
            closed_ms: None,
        },
    )
    .unwrap();
}

fn member(ledger: &Ledger, lead: &str, id: &str, kind: &str, branch: &str, head: Option<&str>) {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "INSERT INTO lead_members
             (item_id,kind,host,pane,owner_pane,lead_id,repository,branch,head,created_ms,recorded_ms)
             VALUES (?1,?2,'local',?1,?3,?3,?4,?5,?6,1,1)",
            rusqlite::params![id, kind, lead, checkout::identity(ORIGIN), branch, head],
        )?;
        Ok(())
    }).unwrap();
}

fn pull(number: u64, branch: &str, head: &str) -> Value {
    json!({
        "number": number, "title": format!("PR {number}"),
        "url": format!("https://github.com/Owner/Repo/pull/{number}"),
        "state": "OPEN", "isDraft": false, "author": {"login": "author"},
        "headRefName": branch, "headRefOid": head, "headRepository": {"nameWithOwner": "Owner/Repo"},
        "baseRefName": "main", "mergedAt": null, "mergeCommit": null,
        "createdAt": "2026-11-30T12:00:00Z", "updatedAt": "2026-11-30T13:00:00Z",
        "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "SUCCESS"}}}]}
    })
}

fn command(branches: &[&str]) -> String {
    format!(
        "gh {}",
        args(
            "owner",
            "repo",
            &branches.iter().map(ToString::to_string).collect()
        )
        .join(" ")
    )
}

fn collector_shell() -> Fake {
    let shell = Fake::new();
    shell
        .on("herdr pane list", r#"{"result":{"panes":[]}}"#)
        .on("herdr agent list", r#"{"result":{"agents":[]}}"#)
        .on("read /proc/stat", "cpu 100 20 30 400 50 6 7 8 9 10")
        .on("read /proc/loadavg", "0.5 0.2 0.1 1/10 42")
        .on(
            "read /proc/meminfo",
            "MemTotal: 100 kB\nMemAvailable: 75 kB",
        )
        .on("df -Pk /home", "FS 1000 500 400 60% /");
    shell
}

fn index(collector: &mut Collector, ledger: &Ledger, now: u64) -> PullRequestIndex {
    let policy = Policy::default();
    let shell = collector_shell();
    let node = crate::node::Node::new(&shell, ledger, &policy, "/home");
    let publication = collector.refresh(&node, now, false).input;
    let HostPullRequests::Ready(index) =
        serde_json::from_value(publication.local[DOMAIN].clone()).unwrap()
    else {
        panic!("index unavailable")
    };
    index
}

fn until<T>(mut ready: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + crate::test_support::WAIT_DEADLINE;
    loop {
        if let Some(result) = ready() {
            return result;
        }
        assert!(Instant::now() < deadline, "no background result");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn batches_teams_matches_reused_refs_and_retains_the_complete_result_on_failure() {
    let ledger = Ledger::temporary();
    lead(&ledger, "lead-one");
    lead(&ledger, "lead-two");
    member(
        &ledger,
        "lead-one",
        "old",
        "agent",
        "reused",
        Some("old-head"),
    );
    member(
        &ledger,
        "lead-two",
        "new",
        "job",
        "reused",
        Some("new-head"),
    );
    member(&ledger, "lead-one", "worker", "agent", "worker", None);
    let shell = Arc::new(Fake::new());
    let original = command(&["reused", "worker"]);
    let mut old = pull(1, "reused", "old-head");
    old["state"] = json!("MERGED");
    old["mergedAt"] = json!("2026-11-30T13:00:00Z");
    old["mergeCommit"] = json!({"oid":"merge-head"});
    let mut other_fork = pull(4, "reused", "new-head");
    other_fork["headRepository"]["nameWithOwner"] = json!("other/repo");
    let mut worker = pull(3, "worker", "worker-head");
    worker["isDraft"] = json!(true);
    worker["commits"] = json!({"nodes": []});
    let repo = json!({"b0":{"nodes":[old, pull(2, "reused", "new-head"), other_fork]},"b1":{"nodes":[worker]}});
    shell.on(&original, &json!({"data":{"repository":repo}}).to_string());
    let mut collector = Collector::with_scripted_shell().with_pull_request_shell(shell.clone());
    let good = until(|| {
        let entry = index(&mut collector, &ledger, NOW).repositories.remove(0);
        entry.fetched_ms.map(|_| entry)
    });
    assert_eq!(good.fetched_ms, Some(NOW));
    assert_eq!(good.revision, 1);
    assert_eq!(
        good.pulls
            .iter()
            .map(|row| (row.number, row.lead_id.as_deref(), row.member_id.as_deref()))
            .collect::<Vec<_>>(),
        [
            (1, Some("lead-one"), Some("old")),
            (2, Some("lead-two"), Some("new")),
            (3, Some("lead-one"), Some("worker"))
        ]
    );
    assert_eq!(good.pulls[0].state, State::Merged);
    assert_eq!(good.pulls[0].merged_ms, Some(1_796_043_600_000));
    assert_eq!(good.pulls[0].merge_oid.as_deref(), Some("merge-head"));
    assert_eq!(good.pulls[1].checks, Checks::Success);
    assert_eq!(good.pulls[2].state, State::Draft);
    assert_eq!(good.pulls[2].checks, Checks::Unknown);
    assert_eq!(
        index(&mut collector, &ledger, NOW + ACTIVE_MS - 1).repositories,
        std::slice::from_ref(&good)
    );
    assert_eq!(*shell.calls.lock().unwrap(), [original]);

    member(&ledger, "lead-two", "added", "agent", "z-new", None);
    let changed = command(&["reused", "worker", "z-new"]);
    let refusal = NOW + ACTIVE_MS - 1;
    shell.on_output(&changed, Output {
        status: 1,
        stdout: format!("HTTP/2.0 429 Too Many Requests\r\nRetry-After: 180\r\nX-Ratelimit-Remaining: 0\r\nX-Ratelimit-Reset: {}\r\n\r\n{{}}", (refusal + 240_001) / 1000),
        stderr: "rate limit".into(),
    });
    let stale = until(|| {
        let entry = index(&mut collector, &ledger, refusal)
            .repositories
            .remove(0);
        entry.error.is_some().then_some(entry)
    });
    assert_eq!(stale.availability, Availability::Stale);
    assert_eq!(stale.revision, good.revision);
    assert_eq!(stale.fetched_ms, good.fetched_ms);
    assert_eq!(stale.pulls, good.pulls);
    assert_eq!(shell.calls.lock().unwrap().len(), 2);
    assert_eq!(shell.calls.lock().unwrap()[1], changed);
    let reset = (refusal + 240_001) / 1000 * 1000;
    assert_eq!(
        index(&mut collector, &ledger, reset - 1).repositories,
        [stale]
    );
    assert_eq!(shell.calls.lock().unwrap().len(), 2);
    let mut repo = repo;
    repo["b2"] = json!({"nodes":[]});
    shell.on(&changed, &json!({"data":{"repository":repo}}).to_string());
    let recovered = until(|| {
        let entry = index(&mut collector, &ledger, reset).repositories.remove(0);
        (entry.availability == Availability::Available).then_some(entry)
    });
    assert_eq!(recovered.revision, good.revision);
    assert_eq!(recovered.pulls, good.pulls);
    assert_eq!(recovered.fetched_ms, Some(reset));
}

fn publication(now: u64) -> Publication {
    Publication {
        published_ms: now,
        sources: Sources::default(),
        local: Domains::from([(
            "host".into(),
            json!({"sampled_ms":now,"running":true,"probe":{
            "host":"local", "label":"local", "load1":0.0, "cores":8,
            "cpu_ticks":null, "busy":0.0, "memory":{"used_bytes":0,"total_bytes":100},
            "disk_free_percent":50.0, "agents":{"total":0,"by_status":{}},
            "agent_panes":[],"reservations":[],"panes":[]
        }, "handoffs":[], "holds":[], "jobs":[]}),
        )]),
        views: Domains::new(),
        gaps: Vec::new(),
    }
}

#[test]
fn held_export_distinguishes_older_empty_and_oversized_indexes() {
    let ledger = Ledger::temporary();
    let shell = Fake::new();
    let policy = Policy::default();
    let host = Host {
        id: "peer-id".into(),
        label: "peer-label".into(),
        target: Some("peer-ssh".into()),
    };
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/home".into(), vec![host.clone()]);
    let mut publisher = Publisher::new().unwrap();
    let old = peers::Export::of(&publisher.replace(publication(NOW)).unwrap());
    assert!(old.local["host"].get(DOMAIN).is_none());
    let mut modern = publication(NOW);
    let empty = HostPullRequests::Ready(PullRequestIndex::default());
    modern
        .local
        .insert(DOMAIN.into(), serde_json::to_value(&empty).unwrap());
    let ready = peers::Export::of(&publisher.replace(modern.clone()).unwrap());
    assert_eq!(
        ready.local["host"][DOMAIN],
        json!({"status":"ready","index":{"repositories":[]}})
    );
    let limit = serde_json::to_vec(&ready).unwrap().len() + 1;
    modern.local.get_mut(DOMAIN).unwrap()["index"]["repositories"] = json!(["big".repeat(1024)]);
    let wire = peers::Export::of(&publisher.replace(modern).unwrap())
        .into_wire_value(limit)
        .unwrap();
    assert_eq!(wire["local"]["host"][DOMAIN], json!({"status":"too_large"}));
    let oversized = serde_json::from_value(wire).unwrap();
    let mut ingestion = peers::Ingestion::default();
    for (export, expected) in [
        (old, Some("upgrade peer-label to show its pull requests")),
        (ready, None),
        (oversized, Some("pull requests too large to export")),
    ] {
        ingestion.pushed(&fleet, &host, NOW, export).unwrap();
        let report = fleet.cached_report(&host, ingestion.cached.clone().unwrap(), NOW);
        let mut input = publication(NOW);
        input
            .local
            .insert(DOMAIN.into(), serde_json::to_value(&empty).unwrap());
        let local = project::Projector::default().inputs(&fleet, &input);
        peers_runtime::peer_gaps(
            &host,
            &report,
            ingestion.source.clone().unwrap(),
            &ingestion.gaps(),
            &mut input,
            NOW,
        );
        let extensions = peers::PeerExtensions {
            pull_requests: ingestion
                .pull_requests
                .iter()
                .map(|pulls| (host.id.clone(), pulls.clone()))
                .collect(),
            ..Default::default()
        };
        project::compose(
            &local,
            vec![report],
            &fleet.thresholds(),
            &mut input,
            BTreeMap::new(),
            &extensions,
        )
        .unwrap();
        let portal = &input.views["portal"]["data"];
        assert_eq!(portal[DOMAIN], json!({"repositories":[]}));
        let gap = portal["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gap| gap["domain"] == "pull_requests:peer-id");
        assert_eq!(gap.and_then(|gap| gap["detail"].as_str()), expected);
    }
    assert!(
        shell
            .calls
            .lock()
            .unwrap()
            .iter()
            .all(|call| !call.starts_with("gh "))
    );
}
