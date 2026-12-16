use super::*;
use crate::done::Branch;
use crate::hosts::Host;
use crate::leads::Phase;
use crate::shell::{Fake, Output, Shell, System};
use crate::work::{Action, Request};
use serde_json::json;
use std::path::{Path, PathBuf};

const LEAD: &str = "w1:p1";
const BRANCH: &str = "feat/x";
const REF: &str = "refs/heads/feat/x";

/// Herdr is scripted. Git and the store are real.
#[derive(Debug)]
struct GitShell(Fake);

impl Shell for GitShell {
    fn run(&self, program: &str, args: &[String]) -> Result<Output> {
        if program == "herdr" {
            self.0.run(program, args)
        } else {
            System::default().run(program, args)
        }
    }
}

fn git(repo: &Path, args: &[&str]) -> Output {
    crate::drop::git(&System::default(), repo.to_str().unwrap(), args).unwrap()
}

fn git_ok(repo: &Path, args: &[&str]) {
    let out = git(repo, args);
    assert!(out.ok(), "git {args:?}: {}", out.stderr);
}

/// A repository whose unmerged branch is also on origin.
fn repository(ledger: &Ledger) -> PathBuf {
    let repo = ledger.dir.join("repo");
    let origin = ledger.dir.join("origin.git");
    std::fs::create_dir_all(&repo).unwrap();
    git_ok(&repo, &["init", "-q", "-b", "main"]);
    git_ok(&repo, &["config", "user.email", "test@example.test"]);
    git_ok(&repo, &["config", "user.name", "Test"]);
    git_ok(&repo, &["config", "commit.gpgsign", "false"]);
    git_ok(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
    git_ok(&repo, &["switch", "-q", "-c", BRANCH]);
    git_ok(&repo, &["commit", "-q", "--allow-empty", "-m", "unmerged"]);
    git_ok(&repo, &["switch", "-q", "main"]);
    let bare = origin.to_str().unwrap();
    git_ok(&repo, &["init", "-q", "--bare", "-b", "main", bare]);
    git_ok(&repo, &["remote", "add", "origin", bare]);
    git_ok(&repo, &["push", "-q", "origin", "main", BRANCH]);
    git_ok(&repo, &["remote", "set-head", "origin", "main"]);
    repo
}

fn lead(ledger: &Ledger, closed: bool) -> Record {
    let lead = Record {
        id: "lead".into(),
        name: "tidy-lead".into(),
        repository: crate::checkout::Repository {
            path: "/home/repo".into(),
            origin: "https://github.com/oisin-ee/dogsled".into(),
            relative: "repo".into(),
            working_root: "/home/repo".into(),
        },
        prompt: "go\n".into(),
        validity: crate::jobs::Validity::new(100),
        created_ms: 100,
        phase: Phase::Ready,
        pane: Some(LEAD.into()),
        terminal: Some("lead-terminal".into()),
        workspace: Some("w1".into()),
        updated_ms: 100,
        error: None,
        close_requested_ms: closed.then_some(200),
        closed_ms: closed.then_some(200),
    };
    crate::lead_store::insert(ledger, &lead).unwrap();
    lead
}

/// A child of the lead. The host's observation of the lead's session attributes it.
fn child(id: &str, pane: &str, closed: Option<u64>, branch: Option<&Path>) -> Item {
    Item {
        id: id.into(),
        kind: "agent".into(),
        host: crate::hosts::LOCAL.into(),
        pane: pane.into(),
        name: Some(id.into()),
        owner_pane: LEAD.into(),
        created_ms: 150,
        closed_ms: closed,
        branch: branch.map(|repo| Branch {
            repo: repo.display().to_string(),
            name: BRANCH.into(),
            ahead: 1,
            landed: false,
            gone: None,
        }),
        owner_session: Some("lead-session".into()),
        ..Item::default()
    }
}

/// The host observed the lead's session in its terminal, which attributes its children.
fn observe_lead(ledger: &Ledger) {
    let snapshot: crate::node::Snapshot = serde_json::from_value(json!({"sampled_ms":120,"probe":{
        "host":"local","label":"local","load1":0,"cores":4,"busy":0,
        "memory":{"used_bytes":0,"total_bytes":1},"disk_free_percent":50,
        "agents":{"total":1,"by_status":{"working":1}},
        "agent_panes":[{"pane":LEAD,"agent":"pi","state":"working",
            "terminal_id":"lead-terminal","agent_session":"lead-session"}],
        "reservations":[],"panes":[]
    }}))
    .unwrap();
    crate::host_store::put_snapshot(ledger, &snapshot).unwrap();
}

fn queued(ledger: &Ledger, id: &str, owner: &str) -> String {
    let validity = crate::jobs::origin_validity(ledger).unwrap();
    crate::jobs::record_request_validity(ledger, id, Some(validity)).unwrap();
    let request = Request {
        validity: Some(validity),
        id: id.into(),
        action: Action::Place,
        host: None,
        branch: None,
        base: None,
        cwd: "/".into(),
        repository: None,
        workspace: None,
        workspace_name: None,
        owner: owner.into(),
        owner_host: Some("origin".into()),
    };
    crate::work::enqueue(ledger, request, false, 100).unwrap()
}

fn lead_pane(shell: &Fake, terminal: &str, status: &str) {
    shell
        .on(
            "herdr pane list",
            &json!({"result":{"panes":[
                {"pane_id":LEAD,"workspace_id":"w1","agent":"pi","agent_status":status,
                 "cwd":"/home/repo","terminal_id":terminal},
                {"pane_id":"w1:p2","workspace_id":"w1","cwd":"/home/repo","terminal_id":"shell"}
            ]}})
            .to_string(),
        )
        .on(
            "herdr workspace list",
            r#"{"result":{"workspaces":[{"workspace_id":"w1","label":"repo"}]}}"#,
        )
        .on("herdr pane close w1:p1", r#"{"result":{}}"#);
}

fn calls(shell: &Fake) -> Vec<String> {
    shell.calls.lock().unwrap().clone()
}

/// The children sweep's view of this host: each child pane and its Herdr state.
fn report(agents: &[(&str, &str)]) -> HostReport {
    serde_json::from_value(json!({
        "id":"local","label":"local","service":"up","reachable":true,"sampled_ms":1,
        "probe":{"host":"local","label":"local","load1":0,"cores":4,"busy":0,
            "memory":{"used_bytes":0,"total_bytes":1},"disk_free_percent":50,
            "agents":{"total":0,"by_status":{}},
            "agent_panes":agents.iter().map(|(pane, state)| json!({"pane":pane,"agent":"pi","state":state})).collect::<Vec<_>>(),
            "reservations":[],
            "panes":agents.iter().map(|(pane, _)| json!({"pane_id":pane})).collect::<Vec<_>>()},
        "headroom":null,"error":null,"jobs":[]
    }))
    .unwrap()
}

#[test]
fn the_owner_closes_a_busy_lead_first_and_cancels_its_queued_work() {
    let ledger = Ledger::temporary();
    let saved = lead(&ledger, false);
    observe_lead(&ledger);
    crate::items::record(&ledger, child("worker", "w2:p1", None, None)).unwrap();
    let ticket = queued(&ledger, "lead-launch", LEAD);
    let other = queued(&ledger, "other-launch", "w9:p9");
    let shell = Fake::new();
    lead_pane(&shell, "lead-terminal", "working");

    let (closed, pruning) = owner_close(&shell, &ledger, &saved).unwrap();

    assert!(closed.pane_closed);
    // The lead's pane alone closed now: the sweep closes the children.
    let ran = calls(&shell);
    assert!(
        ran.contains(&"herdr pane close w1:p1".to_owned()),
        "{ran:?}"
    );
    assert!(
        ran.iter()
            .filter(|call| call.contains(" close "))
            .all(|call| call == "herdr pane close w1:p1"),
        "{ran:?}"
    );
    let record = crate::lead_store::get(&ledger, &saved.id).unwrap().unwrap();
    assert!(record.closed_ms.is_some());
    assert_eq!(
        pruning,
        Pruning {
            lead: "tidy-lead".into(),
            cancelled: vec![ticket.clone()],
            children: 1,
            branches: 0,
        }
    );
    let states: Vec<_> = crate::work::queue(&ledger)
        .unwrap()
        .into_iter()
        .map(|queued| (queued.id, queued.state))
        .collect();
    assert!(states.contains(&(ticket, "cancelled".into())), "{states:?}");
    assert!(states.contains(&(other, "pending".into())), "{states:?}");
    assert_eq!(state(&ledger, &saved.id).unwrap(), Some((false, None)));
    std::fs::remove_dir_all(ledger.dir).unwrap();

    // Another terminal reuses the lead's pane ID, and the lead's terminal is in no pane. The
    // lead is gone: it closes and its prune is recorded, and the reused pane stays open.
    let ledger = Ledger::temporary();
    let saved = lead(&ledger, false);
    let shell = Fake::new();
    lead_pane(&shell, "replacement", "idle");
    let (closed, _) = owner_close(&shell, &ledger, &saved).unwrap();
    assert!(!closed.pane_closed);
    assert!(!calls(&shell).contains(&"herdr pane close w1:p1".to_owned()));
    let record = crate::lead_store::get(&ledger, &saved.id).unwrap().unwrap();
    assert!(record.closed_ms.is_some());
    assert_eq!(state(&ledger, &saved.id).unwrap(), Some((false, None)));
    std::fs::remove_dir_all(ledger.dir).unwrap();

    // A pane without a terminal identity does not prove the lead gone: the close is refused
    // and records no prune.
    let ledger = Ledger::temporary();
    let saved = lead(&ledger, false);
    let shell = Fake::new();
    shell.on(
        "herdr pane list",
        &json!({"result":{"panes":[{"pane_id":LEAD,"workspace_id":"w1","cwd":"/home/repo"}]}})
            .to_string(),
    );
    let error = owner_close(&shell, &ledger, &saved).unwrap_err();
    assert!(error.to_string().contains("does not prove"), "{error}");
    assert!(!calls(&shell).contains(&"herdr pane close w1:p1".to_owned()));
    assert_eq!(state(&ledger, &saved.id).unwrap(), None);
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn the_sweep_drops_ended_work_and_waits_for_a_child_in_a_turn() {
    let ledger = Ledger::temporary();
    let repo = repository(&ledger);
    let saved = lead(&ledger, true);
    observe_lead(&ledger);
    request(&ledger, &saved.id, 200).unwrap();
    crate::items::record(&ledger, child("finished", "w2:p1", Some(180), Some(&repo))).unwrap();
    crate::items::record(&ledger, child("busy", "w2:p2", None, None)).unwrap();
    crate::items::record(&ledger, child("vanished", "w2:p3", None, None)).unwrap();
    let shell = GitShell(Fake::new());
    let policy = crate::config::Policy::default();
    let fleet = Fleet::cold(&shell, &ledger, &policy, "/".into(), vec![Host::local()]);

    pass(&fleet, &[report(&[("w2:p2", "working")])], 300).unwrap();

    // The finished child's branch is gone locally and on origin.
    assert_eq!(
        git(&repo, &["show-ref", "--verify", "--quiet", REF]).status,
        1
    );
    assert_eq!(
        git(&repo, &["ls-remote", "--exit-code", "origin", REF]).status,
        2
    );
    let items = crate::items::list(&ledger).unwrap();
    let item = |id: &str| items.iter().find(|item| item.id == id).unwrap();
    assert!(item("finished").dropped_ms.is_some());
    // The child in a turn stays open; the prune waits for it.
    assert_eq!(item("busy").closed_ms, None);
    assert!(!calls(&shell.0).iter().any(|call| call.contains(" close ")));
    let (finished, detail) = state(&ledger, &saved.id).unwrap().unwrap();
    assert!(!finished);
    let detail = detail.unwrap();
    assert!(
        detail.contains("busy: the child is working; it closes when its turn ends"),
        "{detail}"
    );
    // A pane gone without a close waits for item reconciliation to end it.
    assert!(detail.contains("vanished: its pane is gone"), "{detail}");
    crate::items::close(&ledger, crate::hosts::LOCAL, "w2:p3", 350).unwrap();

    // Its turn ended: the sweep closes it as the owner's close does, and the prune finishes.
    shell
        .0
        .on(
            "herdr pane list",
            &json!({"result":{"panes":[{"pane_id":"w2:p2","workspace_id":"w2",
                "agent":"pi","agent_status":"idle","terminal_id":"child"}]}})
            .to_string(),
        )
        .on("herdr workspace list", r#"{"result":{"workspaces":[]}}"#)
        .on("herdr pane close w2:p2", r#"{"result":{}}"#);
    pass(&fleet, &[report(&[("w2:p2", "idle")])], 400).unwrap();
    assert!(calls(&shell.0).contains(&"herdr pane close w2:p2".to_owned()));
    let items = crate::items::list(&ledger).unwrap();
    assert!(
        items
            .iter()
            .find(|item| item.id == "busy")
            .unwrap()
            .closed_ms
            .is_some(),
        "{:?}",
        state(&ledger, &saved.id)
    );
    assert_eq!(state(&ledger, &saved.id).unwrap(), Some((true, None)));
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn only_a_close_from_outside_every_agent_is_the_owners() {
    let panes: Vec<crate::probe::Pane> = serde_json::from_value(json!([
        {"pane_id":"w1:p1","agent":"pi"},
        {"pane_id":"w1:p2"}
    ]))
    .unwrap();
    let caller = |pane: Option<&str>| crate::close::Caller {
        pane: pane.map(str::to_owned),
        ..crate::close::Caller::default()
    };
    // The portal and SSH carry no pane; a plain terminal or the sidebar runs no agent.
    assert!(caller(None).is_owner(&panes));
    assert!(caller(Some("w1:p2")).is_owner(&panes));
    // An agent, or a pane this host does not list, never prunes a lead.
    assert!(!caller(Some("w1:p1")).is_owner(&panes));
    assert!(!caller(Some("w9:p9")).is_owner(&panes));
}
