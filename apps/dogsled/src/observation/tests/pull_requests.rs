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
    assert_receipt_replay(&ledger, &good);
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

fn assert_receipt_replay(ledger: &Ledger, good: &RepositoryPulls) {
    let receipts = crate::lead_receipts::list(ledger, "lead-one").unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].number, 1);
    assert_eq!(receipts[0].branch_removed, None);
    assert_eq!(
        crate::lead_receipts::refresh(
            ledger,
            Some(&PullRequestIndex {
                repositories: vec![good.clone()]
            }),
            NOW + 1
        )
        .unwrap(),
        0
    );
    assert_eq!(
        crate::lead_receipts::list(ledger, "lead-one").unwrap(),
        receipts
    );
    assert_eq!(crate::lead_receipts::list(ledger, "lead-two").unwrap(), []);
    let mut closed = good.clone();
    closed.pulls[1].state = State::Closed;
    assert_eq!(
        crate::lead_receipts::refresh(
            ledger,
            Some(&PullRequestIndex {
                repositories: vec![closed],
            }),
            NOW + 2
        )
        .unwrap(),
        0
    );
    assert_eq!(crate::lead_receipts::list(ledger, "lead-two").unwrap(), []);
}

#[test]
fn removal_proof_updates_only_the_matching_members_receipt() -> Result<()> {
    let ledger = Ledger::temporary();
    lead(&ledger, "lead-one");
    let repo = Repository::new("owner/repo");
    let mut team = Team::new();
    let mut pulls = Vec::new();
    let cases = [("retired", 1), ("item", 2), ("mark", 3), ("unproven", 4)];
    for (id, number) in cases {
        member(&ledger, "lead-one", id, "agent", "reused", Some(id));
        team.entry("reused".into()).or_default().push(Member {
            lead_id: Some("lead-one".into()),
            id: Some(id.into()),
            head: Some(id.into()),
            created_ms: Some(1),
            live: false,
        });
        let mut row = pull(number, "reused", id);
        row["state"] = json!("MERGED");
        pulls.push(serde_json::from_value(row)?);
    }
    let index = PullRequestIndex {
        repositories: vec![RepositoryPulls {
            pulls: attribute(pulls, &repo.view, &team),
            ..repo.view
        }],
    };
    assert_eq!(
        crate::lead_receipts::refresh(&ledger, Some(&index), NOW)?,
        4
    );
    let removed = || -> Result<Vec<Option<bool>>> {
        Ok(crate::lead_receipts::list(&ledger, "lead-one")?
            .into_iter()
            .map(|receipt| receipt.branch_removed)
            .collect())
    };
    assert_eq!(removed()?, [None; 4]);
    let branch =
        |gone| json!({"repo":"/repo","name":"reused","ahead":0,"landed":false,"gone":gone});
    crate::store::put_items(
        &ledger,
        &json!([
            {"id":"retired","kind":"agent","host":"local","pane":"retired","owner_pane":"lead-one","created_ms":1,"closed_ms":2,"branch_retired":"reused"},
            {"id":"item","kind":"agent","host":"local","pane":"item","owner_pane":"lead-one","created_ms":1,"closed_ms":2,"branch":branch(Some(3))},
            {"id":"unproven","kind":"agent","host":"local","pane":"unproven","owner_pane":"lead-one","created_ms":1,"closed_ms":2,"branch_retired":"other"}
        ]),
    )?;
    let mark = |id: &str, pane: &str| -> Result<_> {
        Ok(serde_json::from_value(
            json!({"item":id,"pane":pane,"session":"session",
            "marked_ms":1,"closed_ms":2,"branch":branch(Some(3))}),
        )?)
    };
    crate::host_store::put_marks(
        &ledger,
        &BTreeMap::from([
            ("mark".into(), mark("mark", "mark")?),
            ("unrelated".into(), mark("unrelated", "unproven")?),
        ]),
    )?;
    assert_eq!(crate::lead_receipts::refresh(&ledger, None, NOW + 1)?, 0);
    assert_eq!(removed()?, [Some(true), Some(true), Some(true), None]);

    // A later index cannot reassign the existing receipt to a different member.
    let mut replay = index;
    replay.repositories[0].pulls[3].member_id = Some("retired".into());
    assert_eq!(
        crate::lead_receipts::refresh(&ledger, Some(&replay), NOW + 2)?,
        0
    );
    assert_eq!(removed()?, [Some(true), Some(true), Some(true), None]);

    crate::store::put_items(&ledger, &json!([]))?;
    crate::host_store::put_marks(&ledger, &BTreeMap::new())?;
    assert_eq!(crate::lead_receipts::refresh(&ledger, None, NOW + 3)?, 0);
    assert_eq!(removed()?, [Some(true), Some(true), Some(true), None]);
    Ok(())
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
        views: super::super::Views::default(),
        gaps: Vec::new(),
    }
}

#[test]
fn publication_keeps_closed_and_ended_team_members_in_creation_order() -> Result<()> {
    let ledger = Ledger::temporary();
    lead(&ledger, "lead-one");
    for (id, kind, time) in [
        ("live", "agent", 10),
        ("closed", "agent", 20),
        ("job", "job", 30),
        ("unproved", "agent", 40),
    ] {
        crate::items::record(
            &ledger,
            crate::items::Item {
                id: id.into(),
                kind: kind.into(),
                host: "local".into(),
                pane: id.into(),
                name: Some(format!("name-{id}")),
                owner_pane: "owner".into(),
                created_ms: time,
                ..Default::default()
            },
        )?;
    }
    crate::store::write(&ledger, |tx| {
        tx.execute(
            "UPDATE lead_members SET lead_id='lead-one' WHERE item_id <> 'unproved'",
            [],
        )?;
        Ok(())
    })?;
    crate::items::close(&ledger, "local", "closed", 80)?;
    crate::items::job_finished(
        &ledger,
        &serde_json::from_value(json!({
            "id":"job", "cmd":["true"], "cwd":"/repo", "host":"local", "owner":"owner",
            "pane":"job", "state":"idle", "started_ms":30,"ended_ms":90
        }))?,
    )?;
    let shell = collector_shell();
    shell.on(
        "herdr pane list",
        r#"{"result":{"panes":[{"pane_id":"live"}]}}"#,
    );
    let policy = Policy::default();
    let node = crate::node::Node::new(&shell, &ledger, &policy, "/home");
    let mut collector = Collector::with_scripted_shell();
    let mut input = collector.refresh(&node, NOW, false).input;
    let fleet = Fleet::cold(
        &shell,
        &ledger,
        &policy,
        "/home".into(),
        vec![Host::local()],
    );
    let local = project::Projector::default().inputs(&fleet, &input);
    project::derive(&local, collector.reports(), &fleet.thresholds(), &mut input)?;
    let portal = &input.views["portal"]["data"];
    let members = portal["lead_teams"][0]["members"].as_array().unwrap();
    assert_eq!(
        members
            .iter()
            .map(|member| (
                member["item_id"].as_str().unwrap(),
                member["state"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [("live", "working"), ("closed", "closed"), ("job", "ended")]
    );
    assert_eq!(members[0]["address"], json!({"host":"local","pane":"live"}));
    assert_eq!(members[0]["name"], "name-live");
    assert!(members[1]["address"].is_null());
    assert_eq!(members[1]["closed_ms"], 80);
    assert_eq!(members[2]["closed_ms"], 90);
    assert!(
        portal["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap["detail"] == "1 workers or jobs have no provable lead")
    );
    let rows = input.views["board"]["data"]["rows"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|row| row["id"] == "live" && row["lead_id"] == "lead-one")
    );
    assert!(
        rows.iter()
            .any(|row| row["id"] == "unproved" && row.get("lead_id").is_none())
    );
    Ok(())
}

#[test]
fn lead_team_keeps_receipts_without_members_and_checks_root_terminal() -> Result<()> {
    let ledger = Ledger::temporary();
    lead(&ledger, "lead-one");
    crate::lead_store::update(&ledger, "lead-one", |record| {
        record.pane = Some("root".into());
        record.terminal = Some("root-terminal".into());
        Ok(())
    })?;
    crate::store::write(&ledger, |tx| {
        tx.execute(
            "INSERT INTO lead_receipts (lead_id, repository, number, member_id, head_ref,
             workers_closed, jobs_closed, recorded_ms) VALUES
             ('lead-one','github.com/owner/repo',1,'old-worker','work',1,0,2),
             ('lead-gone','github.com/owner/repo',2,'old-worker','work',1,0,2)",
            [],
        )?;
        Ok(())
    })?;
    let shell = collector_shell();
    shell.on(
        "herdr pane list",
        r#"{"result":{"panes":[{"pane_id":"root"}]}}"#,
    );
    let policy = Policy::default();
    let node = crate::node::Node::new(&shell, &ledger, &policy, "/home");
    for terminal in ["root-terminal", "reused-terminal"] {
        shell.on(
            "herdr agent list",
            &json!({"result":{"agents":[{
                "pane_id":"root", "agent":"pi", "agent_status":"idle", "terminal_id":terminal
            }]}})
            .to_string(),
        );
        let mut collector = Collector::with_scripted_shell();
        let fleet = Fleet::cold(
            &shell,
            &ledger,
            &policy,
            "/home".into(),
            vec![Host::local()],
        );
        let mut input = collector.refresh(&node, NOW, false).input;
        let local = project::Projector::default().inputs(&fleet, &input);
        project::derive(&local, collector.reports(), &fleet.thresholds(), &mut input)?;
        let teams: Vec<dogsled_contract::lead_work::LeadTeam> =
            serde_json::from_value(input.views["portal"]["data"]["lead_teams"].clone())?;
        assert_eq!(teams.len(), 2);
        assert_eq!(teams[0].lead_id, "lead-one");
        assert_eq!(teams[0].host, "local");
        assert_eq!(teams[0].pane.as_deref(), Some("root"));
        assert_eq!(teams[0].address.is_some(), terminal == "root-terminal");
        assert_eq!(
            teams[0].members,
            [] as [dogsled_contract::lead_work::TeamMember; 0]
        );
        assert_eq!(teams[0].receipts[0].number, 1);
        assert_eq!(teams[1].lead_id, "lead-gone");
        assert_eq!(teams[1].pane, None);
        assert_eq!(teams[1].address, None);
        assert_eq!(teams[1].receipts[0].number, 2);
    }
    Ok(())
}

#[derive(Debug)]
struct RecordingGit(Fake);
impl Shell for RecordingGit {
    fn run(&self, program: &str, args: &[String]) -> Result<Output> {
        if program == "git" {
            self.0
                .calls
                .lock()
                .unwrap()
                .push(format!("git {}", args.join(" ")));
            System::default().run(program, args)
        } else {
            self.0.run(program, args)
        }
    }
}

fn origin_checkouts(ledger: &Ledger) -> Result<(String, String)> {
    let checkout = ledger.dir.join("with-origin");
    let unknown = ledger.dir.join("without-origin");
    for path in [&checkout, &unknown] {
        assert!(
            System::default()
                .run("git", &["init".into(), path.display().to_string()])?
                .ok()
        );
    }
    let checkout = checkout.display().to_string();
    let unknown = unknown.display().to_string();
    assert!(
        System::default()
            .run(
                "git",
                &[
                    "-C".into(),
                    checkout.clone(),
                    "remote".into(),
                    "add".into(),
                    "origin".into(),
                    ORIGIN.into()
                ]
            )?
            .ok()
    );
    Ok((checkout, unknown))
}

#[test]
fn publishes_unled_branches_from_real_checkout_origins() -> Result<()> {
    let ledger = Ledger::temporary();
    let (checkout, unknown) = origin_checkouts(&ledger)?;
    lead(&ledger, "lead-one");
    member(
        &ledger,
        "lead-one",
        "worker",
        "agent",
        "led",
        Some("led-head"),
    );
    crate::items::record(
        &ledger,
        crate::items::Item {
            id: "unled-worker".into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "unled-pane".into(),
            owner_pane: "unled-owner".into(),
            created_ms: NOW,
            closed_ms: Some(NOW),
            branch: Some(crate::done::Branch {
                repo: checkout.clone(),
                name: "alpha".into(),
                ahead: 2,
                landed: false,
                gone: None,
            }),
            ..Default::default()
        },
    )?;
    let marks = [
        (&checkout, "beta", 4, None),
        (&checkout, "led", 8, Some("worker")),
        (&unknown, "other", 1, None),
    ];
    let marks = marks
        .into_iter()
        .map(|(repo, name, ahead, item)| {
            let mark = serde_json::from_value(json!({"item":item,"pane":name,"marked_ms":NOW,
            "branch":{"repo":repo,"name":name,"ahead":ahead,"landed":false}}))
            .unwrap();
            (name.into(), mark)
        })
        .collect();
    crate::host_store::put_marks(&ledger, &marks)?;
    let shell = Arc::new(RecordingGit(Fake::new()));
    shell.0.on(
        &command(&["led"]),
        &json!({"data":{"repository":{"b0":{"nodes":[pull(3,"led","led-head")]}}}}).to_string(),
    );
    shell.0.on(
        &command(&["alpha", "beta", "led"]),
        &json!({"data":{"repository":{
            "b0":{"nodes":[pull(1,"alpha","a-head"),pull(9,"unrelated","x-head")]},
            "b1":{"nodes":[pull(2,"beta","b-head")]},"b2":{"nodes":[pull(3,"led","led-head")]}
        }}})
        .to_string(),
    );
    let mut cache = Cache::with_shell(shell.clone());
    let (index, decisions) = until(|| {
        let (index, decisions) = cache.refresh(&ledger, NOW).unwrap();
        (index.repositories.iter().any(|repo| repo.pulls.len() == 3)).then_some((index, decisions))
    });
    assert_eq!(index.repositories[0].repository, "owner/repo");
    assert_eq!(
        index.repositories[0]
            .pulls
            .iter()
            .map(|row| (row.number, row.lead_id.as_deref()))
            .collect::<Vec<_>>(),
        [(1, None), (2, None), (3, Some("lead-one"))]
    );
    assert_unled_decisions(&decisions, &unknown);
    cache.refresh(&ledger, NOW + ACTIVE_MS - 1)?;
    let calls = shell.0.calls.lock().unwrap();
    assert_eq!(
        calls.iter().filter(|call| call.starts_with("git ")).count(),
        2
    );
    Ok(())
}

fn assert_unled_decisions(decisions: &repository_decisions::HostDecisions, unknown: &str) {
    let mut gaps = Vec::new();
    let decisions = repository_decisions::merge(
        Some(decisions),
        std::iter::once(("peer", decisions)),
        None,
        &mut gaps,
    )
    .unwrap();
    let repo = decisions
        .iter()
        .find(|decision| decision.repository == "github.com/owner/repo")
        .unwrap();
    assert_eq!(
        repo.branches
            .iter()
            .map(|branch| (
                branch.host.as_str(),
                branch.name.as_str(),
                branch.item.as_deref(),
                branch.ahead,
                branch.pull_request,
            ))
            .collect::<Vec<_>>(),
        [
            (
                "local",
                "alpha",
                Some("unled-worker"),
                2,
                Some((1, State::Open))
            ),
            ("local", "beta", None, 4, Some((2, State::Open))),
            (
                "peer",
                "alpha",
                Some("unled-worker"),
                2,
                Some((1, State::Open))
            ),
            ("peer", "beta", None, 4, Some((2, State::Open))),
        ]
    );
    let no_origin = decisions
        .iter()
        .find(|decision| decision.repository == unknown)
        .unwrap();
    assert_eq!(no_origin.branches[0].pull_request, None);
    assert_eq!(gaps.len(), 2);
    assert!(
        gaps.iter()
            .all(|gap| gap.detail == "repository identity unavailable")
    );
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
    assert!(old.local["host"].get("lead_teams").is_none());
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
        assert!(portal.get("lead_teams").is_none());
        assert!(
            portal["gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["domain"] == "lead_teams:peer-id"
                    && gap["availability"] == "unsupported")
        );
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

#[test]
fn decisions_offer_drop_only_for_recorded_agents_and_omit_merged_heads() {
    use dogsled_contract::lead_work::{PullRequestChecks, PullRequestRow, RepositoryPulls};
    let row = |state| PullRequestRow {
        lead_id: None,
        member_id: Some("worker".into()),
        number: 7,
        title: "PR 7".into(),
        url: "https://github.com/owner/repo/pull/7".into(),
        state,
        checks: PullRequestChecks::Success,
        author: None,
        head_repository: "owner/repo".into(),
        head_ref: "feature".into(),
        head_oid: "head".into(),
        base_ref: "main".into(),
        merged_ms: None,
        merge_oid: None,
    };
    let index = |state| PullRequestIndex {
        repositories: vec![RepositoryPulls {
            repository: "owner/repo".into(),
            revision: 1,
            fetched_ms: Some(NOW),
            availability: crate::observation::Availability::Available,
            error: None,
            pulls: vec![row(state)],
        }],
    };
    let candidate = |droppable, head: Option<&str>| repository_decisions::Candidate {
        item_id: Some("worker".into()),
        droppable,
        branch: crate::done::Branch {
            repo: "/repo".into(),
            name: "feature".into(),
            ahead: 1,
            landed: false,
            gone: None,
        },
        repository: None,
        head: head.map(str::to_owned),
        created_ms: None,
    };
    let repo = Some("github.com/owner/repo");
    let open = candidate(true, Some("head"))
        .decision(repo, &index(State::Open), false)
        .expect("an open pull request leaves a decision");
    assert_eq!(open.branch.item.as_deref(), Some("worker"));
    assert_eq!(open.branch.pull_request, Some((7, State::Open)));
    // An item that expired from the ledger cannot be dropped through the portal route.
    let expired = candidate(false, Some("head"))
        .decision(repo, &index(State::Open), false)
        .unwrap();
    assert_eq!(expired.branch.item, None);
    assert_eq!(expired.item_id.as_deref(), Some("worker"));
    // The exact head merged: the work landed, so nothing is left to decide.
    assert!(
        candidate(true, Some("head"))
            .decision(repo, &index(State::Merged), false)
            .is_none()
    );
    // An unknown head cannot prove that the merged pull request holds every commit.
    let unknown = candidate(true, None);
    assert!(
        unknown
            .needs_containment(repo, &index(State::Merged))
            .is_some()
    );
    assert_eq!(
        unknown
            .decision(repo, &index(State::Merged), false)
            .unwrap()
            .branch
            .pull_request,
        Some((7, State::Merged))
    );
    // Git proved the tip is inside the merged head: the work landed.
    assert!(
        unknown
            .decision(repo, &index(State::Merged), true)
            .is_none()
    );
    // Only a merged pull request needs the proof; a closed one stays a decision.
    assert!(
        unknown
            .needs_containment(repo, &index(State::Closed))
            .is_none()
    );
    assert!(
        unknown
            .decision(repo, &index(State::Closed), true)
            .is_some()
    );
}

#[test]
fn a_branch_tip_is_contained_only_when_the_merged_head_holds_it() {
    let dir = std::env::temp_dir().join(format!("dogsled-containment-{}", crate::ledger::new_id()));
    let origin = dir.join("origin");
    let checkout = dir.join("checkout");
    let git = |cwd: &std::path::Path, args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "-b", "main"]);
    git(&origin, &["commit", "-q", "--allow-empty", "-m", "base"]);
    git(&origin, &["checkout", "-q", "-b", "topic"]);
    git(&origin, &["commit", "-q", "--allow-empty", "-m", "worker"]);
    let worker = git(&origin, &["rev-parse", "HEAD"]);
    git(&origin, &["checkout", "-q", "main"]);
    git(&dir, &["clone", "-q", origin.to_str().unwrap(), "checkout"]);
    git(&checkout, &["branch", "-q", "topic", "origin/topic"]);
    // The lead added a commit and the pull request merged at it. Only the pull request's
    // own ref holds that head, so the checkout must fetch it.
    git(&origin, &["checkout", "-q", "topic"]);
    git(&origin, &["commit", "-q", "--allow-empty", "-m", "lead"]);
    let merged = git(&origin, &["rev-parse", "HEAD"]);
    git(&origin, &["update-ref", "refs/pull/7/head", &merged]);
    git(&origin, &["checkout", "-q", "main"]);
    git(&origin, &["branch", "-q", "-D", "topic"]);
    let shell = crate::shell::System::default();
    let key = |head: &str| {
        (
            checkout.display().to_string(),
            "topic".to_owned(),
            7,
            head.to_owned(),
        )
    };
    let limit = std::time::Duration::from_secs(30);
    assert!(contained(&shell, &key(&merged), limit));
    // The proof stays in the checkout, so the landing check finds the merged head.
    assert_eq!(
        git(&checkout, &["rev-parse", "refs/dogsled/merged/topic"]),
        merged
    );
    // A commit after the merge is not in the merged head.
    git(&checkout, &["checkout", "-q", "topic"]);
    git(&checkout, &["commit", "-q", "--allow-empty", "-m", "later"]);
    assert!(!contained(&shell, &key(&merged), limit));
    // A head that no ref of the remote holds cannot be proved.
    git(&checkout, &["reset", "-q", "--hard", &worker]);
    assert!(!contained(&shell, &key(&"0".repeat(40)), limit));
    std::fs::remove_dir_all(dir).unwrap();
}
