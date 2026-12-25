use super::*;
use crate::launch::checkout_for_pane;
use crate::shell::Output;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug)]
struct LockedShell {
    ledger: Ledger,
    closed: AtomicUsize,
}

impl Shell for LockedShell {
    fn run(&self, program: &str, args: &[String]) -> Result<Output> {
        assert_eq!(program, "herdr");
        // Candidate selection samples the terminal before taking the locks. The
        // foreground checks and the close itself must still hold both locks.
        if args != ["pane", "list"] {
            let receipt = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(self.ledger.child("launches").dir.join("own.lock"))?;
            assert!(matches!(
                receipt.try_lock(),
                Err(std::fs::TryLockError::WouldBlock)
            ));
            let panes = self.ledger.child("launch-panes");
            let file = std::fs::read_dir(&panes.dir)?.next().unwrap()?.path();
            let pane = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(file)?;
            assert!(matches!(
                pane.try_lock(),
                Err(std::fs::TryLockError::WouldBlock)
            ));
        }
        let value = match args
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["pane", "list"] => json!({"result":{"panes":[{
                "pane_id":"w2:p2","terminal_id":"term_shell","cwd":"/checkout"
            }]}}),
            ["agent", "list"] => json!({"result":{"agents":[]}}),
            ["pane", "process-info", "--pane", "w2:p2"] => json!({"result":{"process_info":{
                "shell_pid":10,"foreground_process_group_id":10,
                "foreground_processes":[{"pid":10,"name":"zsh"}]
            }}}),
            ["pane", "close", "w2:p2"] => {
                self.closed.fetch_add(1, Ordering::SeqCst);
                json!({})
            }
            _ => panic!("unexpected command {args:?}"),
        };
        Ok(Output {
            status: 0,
            stdout: value.to_string(),
            stderr: String::new(),
        })
    }
}

fn fixture() -> Ledger {
    let ledger = Ledger::temporary();
    crate::launch_store::put_progress_value(&ledger, "own", &json!({
        "request":{"id":"own","action":{"type":"agent","kind":"pi","name":"worker","message":"go"},
            "host":"local","cwd":"/checkout","pane":"w2:p2","terminal":"term_shell","owner":"w1:p1"},
        "pane":"w2:p2","terminal":"term_shell","attempted":true,"confirmed":false,
        "result":{},"error":"response lost"
    })).unwrap();
    ledger
}

#[test]
fn receipt_and_pane_locks_span_foreground_verification_and_native_close() {
    let ledger = fixture();
    let shell = LockedShell {
        ledger: ledger.clone(),
        closed: AtomicUsize::new(0),
    };
    assert!(close_unfinished(&ledger, &shell, "w2:p2").unwrap());
    assert_eq!(shell.closed.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn explicit_recovery_closes_unattempted_and_refused_shells_without_changing_evidence() {
    for refused in [false, true] {
        let ledger = fixture();
        let mut progress = crate::launch_store::progress(&ledger, "own")
            .unwrap()
            .unwrap();
        progress.attempted = false;
        crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
        if refused {
            crate::launch_store::put_receipt(
                &ledger,
                "own",
                &Receipt::Refused {
                    failed: "agent_pane_busy".into(),
                },
            )
            .unwrap();
        }
        assert_pane_state(
            &ledger,
            if refused {
                PaneLaunch::Final
            } else {
                PaneLaunch::Unresolved
            },
        );
        let before = crate::launch_store::progress_value(&ledger, "own")
            .unwrap()
            .unwrap();
        let receipt = crate::launch_store::receipt(&ledger, "own").unwrap();
        let shell = LockedShell {
            ledger: ledger.clone(),
            closed: AtomicUsize::new(0),
        };
        if !refused {
            assert!(close_final(&ledger, &shell, "w2:p2").is_err());
            assert_eq!(shell.closed.load(Ordering::SeqCst), 0);
        }
        assert!(close_unfinished(&ledger, &shell, "w2:p2").unwrap());
        assert_eq!(shell.closed.load(Ordering::SeqCst), 1);
        assert_eq!(
            crate::launch_store::progress_value(&ledger, "own")
                .unwrap()
                .unwrap(),
            before
        );
        assert_eq!(
            crate::launch_store::receipt(&ledger, "own").unwrap(),
            receipt
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}

#[test]
fn survey_retains_one_launch_snapshot_but_recovery_rereads_before_closing() {
    let ledger = fixture();
    let panes = vec![crate::probe::Pane {
        pane_id: "w2:p2".into(),
        cwd: Some("/checkout".into()),
        ..Default::default()
    }];
    let terminals = std::collections::BTreeMap::from([("w2:p2".into(), "term_shell".into())]);
    let survey = Survey::load(&ledger, &panes, &terminals, &[]).unwrap();
    assert_eq!(survey.pane("w2:p2"), PaneLaunch::Final);
    assert_eq!(survey.pane("unrecorded"), PaneLaunch::Unrecorded);
    crate::launch_store::put_receipt(&ledger, "own", &Receipt::Started(json!({"pane":"w2:p2"})))
        .unwrap();
    assert_eq!(survey.pane("w2:p2"), PaneLaunch::Final);
    let shell = LockedShell {
        ledger: ledger.clone(),
        closed: AtomicUsize::new(0),
    };
    assert!(!close_unfinished(&ledger, &shell, "w2:p2").unwrap());
    assert_eq!(shell.closed.load(Ordering::SeqCst), 0);
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[derive(Debug)]
struct CurrentShell;

impl Shell for CurrentShell {
    fn run(&self, program: &str, args: &[String]) -> Result<Output> {
        assert_eq!(program, "herdr");
        let value = match args
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["pane", "list"] => json!({"result":{"panes":[{
                "pane_id":"w2:p2","terminal_id":"term_shell","cwd":"/checkout"
            }]}}),
            ["agent", "list"] => json!({"result":{"agents":[]}}),
            ["pane", "process-info", "--pane", "w2:p2"] => json!({"result":{"process_info":{
                "shell_pid":10,"foreground_process_group_id":10,
                "foreground_processes":[{"pid":10,"name":"zsh"}]
            }}}),
            _ => panic!("unexpected command {args:?}"),
        };
        Ok(Output {
            status: 0,
            stdout: value.to_string(),
            stderr: String::new(),
        })
    }
}

fn assert_pane_state(ledger: &Ledger, expected: PaneLaunch) {
    let panes = crate::cleanup::current_panes(&CurrentShell).unwrap();
    let terminals = std::collections::BTreeMap::from([("w2:p2".into(), "term_shell".into())]);
    let survey = Survey::load(ledger, &panes, &terminals, &[]).unwrap();
    assert_eq!(survey.pane("w2:p2"), expected);
    assert_eq!(
        final_pane(ledger, &CurrentShell, "w2:p2").unwrap(),
        expected
    );
}

#[test]
fn changed_terminals_release_launch_records_even_if_started() {
    for state in ["refused", "unconfirmed", "confirmed", "started"] {
        for changed in [false, true] {
            let ledger = fixture();
            let mut progress = crate::launch_store::progress(&ledger, "own")
                .unwrap()
                .unwrap();
            progress.confirmed = state == "confirmed";
            if changed {
                progress.terminal = Some("term_before_restore".into());
            }
            crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
            match state {
                "refused" => crate::launch_store::put_receipt(
                    &ledger,
                    "own",
                    &Receipt::Refused {
                        failed: "agent_pane_busy".into(),
                    },
                )
                .unwrap(),
                "started" => crate::launch_store::put_receipt(
                    &ledger,
                    "own",
                    &Receipt::Started(json!({"pane":"w2:p2"})),
                )
                .unwrap(),
                _ => (),
            }
            let before = crate::launch_store::progress_value(&ledger, "own")
                .unwrap()
                .unwrap();
            let receipt = crate::launch_store::receipt(&ledger, "own").unwrap();
            let expected = if changed {
                PaneLaunch::Unrecorded
            } else if state == "started" {
                PaneLaunch::Started
            } else if state == "confirmed" {
                PaneLaunch::Unresolved
            } else {
                PaneLaunch::Final
            };
            assert_pane_state(&ledger, expected);
            assert_eq!(
                crate::launch_store::progress_value(&ledger, "own")
                    .unwrap()
                    .unwrap(),
                before
            );
            assert_eq!(
                crate::launch_store::receipt(&ledger, "own").unwrap(),
                receipt
            );
            std::fs::remove_dir_all(ledger.dir).unwrap();
        }
    }
}

#[test]
fn obsolete_records_do_not_compete_but_multiple_remaining_owners_still_hold() {
    for matching in [1, 2] {
        for started in [false, true] {
            let ledger = fixture();
            let mut progress = crate::launch_store::progress(&ledger, "own")
                .unwrap()
                .unwrap();
            progress.terminal = Some("term_obsolete".into());
            if started {
                crate::launch_store::put_receipt(
                    &ledger,
                    "obsolete",
                    &Receipt::Started(json!({"pane":"w2:p2"})),
                )
                .unwrap();
            }
            progress.request.id = "obsolete".into();
            crate::launch_store::put_progress_value(&ledger, "obsolete", &progress).unwrap();
            for index in 0..matching {
                let id = if index == 0 {
                    "own".into()
                } else {
                    format!("matching-{index}")
                };
                progress.request.id = id.clone();
                progress.terminal = Some("term_shell".into());
                crate::launch_store::put_progress_value(&ledger, &id, &progress).unwrap();
            }
            let expected = match matching {
                1 => PaneLaunch::Final,
                _ => PaneLaunch::Unresolved,
            };
            assert_pane_state(&ledger, expected);
            let shell = LockedShell {
                ledger: ledger.clone(),
                closed: AtomicUsize::new(0),
            };
            // Filtering classification never weakens recovery's locked competing-record check.
            assert!(close_unfinished(&ledger, &shell, "w2:p2").is_err());
            assert_eq!(shell.closed.load(Ordering::SeqCst), 0);
            std::fs::remove_dir_all(ledger.dir).unwrap();
        }
    }
}

#[test]
fn checkout_for_reused_pane_selects_current_terminal() {
    let ledger = fixture();
    let pane = "w2:p2";
    let mut progress = crate::launch_store::progress(&ledger, "own")
        .unwrap()
        .unwrap();
    let current = crate::cleanup::Tree {
        repo: "/repo".into(),
        path: "/checkout".into(),
        branch: "current".into(),
        head: "current-head".into(),
        identity: None,
    };
    progress.result = json!({"checkout": current});
    crate::launch_store::put_progress(&ledger, "own", &progress).unwrap();
    progress.request.id = "previous".into();
    progress.request.cwd = "/previous".into();
    progress.terminal = Some("term_previous".into());
    progress.confirmed = true;
    progress.closed_ms = Some(2);
    progress.result = json!({"checkout": crate::cleanup::Tree {
        path: "/previous".into(),
        branch: "previous".into(),
        ..current.clone()
    }});
    crate::launch_store::put_progress(&ledger, "previous", &progress).unwrap();
    crate::launch_store::put_receipt(&ledger, "previous", &Receipt::Started(progress.result))
        .unwrap();

    assert_eq!(
        checkout_for_pane(&ledger, pane, Some("term_shell")).unwrap(),
        Some(current)
    );
    assert!(checkout_for_pane(&ledger, pane, None).is_err());
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

/// Herdr reuses pane IDs after its server restarts. A finished launch whose close was never
/// recorded must not claim the pane that a later launch got: local-mac `w1HG:p1` refused every
/// close with "conflicting checkout identities".
#[test]
fn a_later_launch_in_another_terminal_replaces_a_reused_panes_earlier_launch() {
    let tree = |path: &str| crate::cleanup::Tree {
        repo: "/repo".into(),
        path: path.into(),
        branch: path.trim_start_matches('/').into(),
        head: "head".into(),
        identity: None,
    };
    // `w1HG:p1` kept an open earlier launch; `w1HF:p1` kept a closed one with no current terminal.
    for earlier_closed in [None, Some(15)] {
        let ledger = Ledger::temporary();
        let pane = "w2:p2";
        for (id, terminal, confirmed, closed) in [
            ("earlier", "term_earlier", 10, earlier_closed),
            ("later", "term_later", 20, None),
        ] {
            crate::launch_store::put_progress_value(&ledger, id, &json!({
                "request":{"id":id,"action":{"type":"agent","kind":"pi","name":id,"message":"go"},
                    "host":"local","cwd":format!("/{id}"),"owner":"w1:p1"},
                "pane":pane,"terminal":terminal,"attempted":true,"confirmed":true,"closed_ms":closed,
                "result":{"checkout":tree(&format!("/{id}")),"launch_confirmed_ms":confirmed},
                "error":null
            }))
            .unwrap();
        }

        let later = Some(tree("/later"));
        assert_eq!(
            checkout_for_pane(&ledger, pane, Some("term_later")).unwrap(),
            later
        );
        // The pane is gone: the later launch still proves that the earlier one lost it.
        assert_eq!(checkout_for_pane(&ledger, pane, None).unwrap(), later);
        crate::launch::validate_checkout_owner(&ledger, pane, Some("later"), None).unwrap();
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}

#[test]
fn missing_terminal_identity_is_not_proof_that_a_record_has_lost_ownership() {
    for saved in [None, Some("")] {
        let ledger = fixture();
        let mut progress = crate::launch_store::progress(&ledger, "own")
            .unwrap()
            .unwrap();
        progress.terminal = saved.map(str::to_owned);
        crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
        assert_pane_state(&ledger, PaneLaunch::Unresolved);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}

/// After a Herdr restart the pane keeps its ID, gets a new terminal, and Pi resumes the
/// launch's own session. Only that session proves the restored agent is the launch's; a
/// closed launch and an agent with another session leave the saved terminal alone.
#[test]
fn a_restored_agent_in_its_launch_session_takes_the_launch_to_its_new_terminal() {
    let ledger = fixture();
    let own = ledger.child("launches").dir.join("own.sessions");
    let agent = |session: std::path::PathBuf| crate::probe::Agent {
        pane: "w2:p2".into(),
        terminal_id: Some("term_restored".into()),
        agent_session: Some(session.display().to_string()),
        ..crate::probe::Agent::default()
    };
    let owns = |ledger: &Ledger| {
        crate::launch::item_owns_pane(ledger, "own", "w2:p2", Some("term_restored")).unwrap()
    };
    assert!(!owns(&ledger));
    let other = ledger
        .child("launches")
        .dir
        .join("other.sessions/1_other.jsonl");
    rebind_restored(&ledger, &[agent(other)]).unwrap();
    assert!(!owns(&ledger));

    let mut closed = crate::launch_store::progress(&ledger, "own")
        .unwrap()
        .unwrap();
    closed.closed_ms = Some(5);
    crate::launch_store::put_progress_value(&ledger, "own", &closed).unwrap();
    rebind_restored(&ledger, &[agent(own.join("1_own.jsonl"))]).unwrap();
    let saved = crate::launch_store::progress(&ledger, "own")
        .unwrap()
        .unwrap();
    assert_eq!(saved.terminal.as_deref(), Some("term_shell"));

    closed.closed_ms = None;
    crate::launch_store::put_progress_value(&ledger, "own", &closed).unwrap();
    rebind_restored(&ledger, &[agent(own.join("1_own.jsonl"))]).unwrap();
    assert!(owns(&ledger));
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

fn pending_paths(ledger: &Ledger, agents: &[crate::probe::Agent]) -> Result<Vec<String>> {
    Ok(Survey::load(ledger, &[], &std::collections::BTreeMap::new(), agents)?.pending_paths)
}

#[test]
fn pending_paths_require_an_allocating_launch_or_its_matching_attempted_agent() {
    let ledger = fixture();
    let mut progress = crate::launch_store::progress(&ledger, "own")
        .unwrap()
        .unwrap();
    let matching = crate::probe::Agent {
        pane: "w2:p2".into(),
        name: Some("worker".into()),
        agent: Some("pi".into()),
        terminal_id: Some("term_shell".into()),
        ..Default::default()
    };
    assert_eq!(pending_paths(&ledger, &[]).unwrap(), Vec::<String>::new());
    assert_eq!(
        pending_paths(&ledger, std::slice::from_ref(&matching)).unwrap(),
        ["/checkout"]
    );
    for field in ["pane", "name", "kind", "terminal"] {
        let mut changed = matching.clone();
        match field {
            "pane" => changed.pane = "w3:p1".into(),
            "name" => changed.name = Some("foreign".into()),
            "kind" => changed.agent = Some("claude".into()),
            _ => changed.terminal_id = Some("replacement".into()),
        }
        assert_eq!(
            pending_paths(&ledger, &[changed]).unwrap(),
            Vec::<String>::new()
        );
    }
    progress.attempted = false;
    crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
    assert_eq!(
        pending_paths(&ledger, &[matching]).unwrap(),
        Vec::<String>::new()
    );
    progress.pane = None;
    crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
    assert_eq!(pending_paths(&ledger, &[]).unwrap(), ["/checkout"]);
    progress.preflight_refusal = Some(crate::launch::PreflightRefusal::Job {
        detail: "refuse: execution directory disappeared; nothing was closed".into(),
    });
    crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
    assert_eq!(pending_paths(&ledger, &[]).unwrap(), Vec::<String>::new());
    progress.preflight_refusal = None;
    crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
    crate::launch_store::put_receipt(
        &ledger,
        "own",
        &Receipt::Refused {
            failed: "agent_pane_busy".into(),
        },
    )
    .unwrap();
    assert_eq!(pending_paths(&ledger, &[]).unwrap(), Vec::<String>::new());
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn occupied_receipt_lock_prevents_all_terminal_operations() {
    let mut ledger = fixture();
    std::fs::create_dir_all(ledger.child("launches").dir).unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(ledger.child("launches").dir.join("own.lock"))
        .unwrap();
    lock.lock().unwrap();
    ledger.budget = crate::budget::Budget::until(
        crate::budget::Moment::now() + std::time::Duration::from_millis(30),
    );
    let shell = LockedShell {
        ledger: ledger.clone(),
        closed: AtomicUsize::new(0),
    };
    assert!(matches!(
        close_unfinished(&ledger, &shell, "w2:p2"),
        Err(Error::Deadline(_))
    ));
    assert_eq!(shell.closed.load(Ordering::SeqCst), 0);
    drop(lock);
    ledger.budget = crate::budget::Budget::default();
    assert!(close_unfinished(&ledger, &shell, "w2:p2").unwrap());
    assert_eq!(shell.closed.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(ledger.dir).unwrap();
}

#[test]
fn recovery_rereads_a_changed_candidate_after_the_request_lock() {
    for change in ["confirmed", "receipt", "terminal", "busy"] {
        let ledger = fixture();
        let receipts = ledger.child("launches");
        std::fs::create_dir_all(&receipts.dir).unwrap();
        let original = crate::launch_store::progress(&ledger, "own")
            .unwrap()
            .unwrap();
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(receipts.dir.join("own.lock"))
            .unwrap();
        lock.lock().unwrap();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let worker_ledger = ledger.clone();
        let worker = std::thread::spawn(move || {
            let shell = LockedShell {
                ledger: worker_ledger.clone(),
                closed: AtomicUsize::new(0),
            };
            ready_tx.send(()).unwrap();
            let result = close_selected(
                &worker_ledger,
                &shell,
                "w2:p2",
                "own",
                &original,
                finalizable,
            );
            assert_eq!(shell.closed.load(Ordering::SeqCst), 0);
            result
        });
        ready_rx.recv().unwrap();
        let mut progress = crate::launch_store::progress(&ledger, "own")
            .unwrap()
            .unwrap();
        match change {
            "confirmed" => progress.confirmed = true,
            "busy" => progress.attempted = false,
            "terminal" => progress.terminal = Some("replacement".into()),
            "receipt" => crate::launch_store::put_receipt(
                &ledger,
                "own",
                &Receipt::Started(json!({"pane":"w2:p2"})),
            )
            .unwrap(),
            _ => unreachable!(),
        }
        crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
        drop(lock);
        assert!(matches!(worker.join().unwrap(), Err(Error::Invalid(_))));
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}

#[test]
fn launch_survey_never_substitutes_for_a_preparation_disposition() {
    let ledger = fixture();
    let receipts = ledger.child("launches");
    crate::preparation_store::put_pending(
        &ledger,
        &serde_json::from_value::<Vec<crate::prepare::Pending>>(
            json!([{ "repo":"/repo", "path":"/checkout", "branch":"worker", "request_id":"own" }]),
        )
        .unwrap(),
    )
    .unwrap();
    let original = crate::preparation_store::pending(&ledger).unwrap();
    let shell_pane = |pane: &str| crate::probe::Pane {
        pane_id: pane.into(),
        cwd: Some("/checkout".into()),
        ..Default::default()
    };
    let held = |panes: &[crate::probe::Pane], terminals: &[(&str, &str)], agents: &[_]| {
        let terminals = terminals
            .iter()
            .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
            .collect();
        let survey = Survey::load(&ledger, panes, &terminals, agents).unwrap();
        let trees = crate::prepare::pending_trees(&ledger, &survey).unwrap();
        let progress = crate::launch_store::progress(&ledger, "own")
            .unwrap()
            .unwrap();
        assert!(crate::prepare::disposition::allow_launch(&ledger, &progress.request).is_err());
        assert_eq!(
            crate::preparation_store::pending(&ledger).unwrap(),
            original
        );
        trees.len() == 1
    };
    let agent = crate::probe::Agent {
        pane: "w2:p2".into(),
        name: Some("worker".into()),
        agent: Some("pi".into()),
        terminal_id: Some("term_shell".into()),
        ..Default::default()
    };
    // Its own terminal still runs in the pane: the outcome is unknown and the hold stays.
    let live = [shell_pane("w2:p2")];
    assert!(held(&live, &[("w2:p2", "term_shell")], &[]));
    // Gone or replaced is not a persisted fence: its preparation stays held.
    assert!(held(&[], &[], &[]));
    assert!(held(&live, &[("w2:p2", "term_new")], &[]));
    // A matching agent still running holds, whatever the snapshot says.
    assert!(held(&[], &[], std::slice::from_ref(&agent)));
    // A launch that holds its request lock may be writing its receipt now.
    receipts
        .with_lock("own", || {
            assert!(held(&[], &[], &[]));
            Ok(())
        })
        .unwrap();
    // A missing saved identity proves nothing.
    let mut progress = crate::launch_store::progress(&ledger, "own")
        .unwrap()
        .unwrap();
    progress.terminal = None;
    crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
    assert!(held(&[], &[], &[]));
    // An allocating launch has no pane yet.
    progress.terminal = Some("term_shell".into());
    progress.pane = None;
    crate::launch_store::put_progress_value(&ledger, "own", &progress).unwrap();
    assert!(held(&[], &[], &[]));
    std::fs::remove_dir_all(ledger.dir).unwrap();
}
