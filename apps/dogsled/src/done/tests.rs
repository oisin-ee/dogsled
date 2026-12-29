#[test]
fn legacy_mark_without_signals_loads_unchanged() {
    let mark: Mark = serde_json::from_value(serde_json::json!({
        "pane": "w1:p1", "marked_ms": 42
    }))
    .unwrap();
    assert!(mark.signal.is_none());
    assert_eq!(mark.marked_ms, 42);
}

use super::*;
use crate::shell::Fake;
use serde_json::json;

fn live_signal_agent(shell: &Fake, child: &Agent) {
    shell.on(
        "herdr agent list",
        &json!({"result":{"agents":[{
            "pane_id": child.pane, "agent":"pi", "agent_status":child.state,
            "terminal_id": child.terminal_id,
            "agent_session": child.agent_session.as_ref().map(|s| json!({"kind":"path","value":s})),
            "state_change_seq":child.state_change_seq, "state_since_ms":child.state_since_ms
        }]}})
        .to_string(),
    );
}

#[test]
fn signals_record_without_terminal_evidence_and_derive_after_the_turn() {
    for (kind, state) in [
        (crate::lifecycle::Signal::Ask, "asking"),
        (crate::lifecycle::Signal::Blocked, "blocked"),
    ] {
        let ledger = ledger();
        let shell = Fake::new();
        let mut child = agent("working");
        child.state_since_ms = Some(100);
        live_signal_agent(&shell, &child);
        let saved = signal(&ledger, &shell, &child.pane, kind, "need input", 110).unwrap();
        assert_eq!(saved.session, "session");
        assert_eq!(saved.turn.state_change_seq, Some(10));
        assert_eq!(saved.turn.state_since_ms, Some(100));
        let mut agents = vec![child.clone()];
        observe(&ledger, &mut agents).unwrap();
        assert_eq!(agents[0].lifecycle.as_deref(), Some("working"));
        child.state = "idle".into();
        let mut agents = vec![child];
        observe(&ledger, &mut agents).unwrap();
        assert_eq!(agents[0].lifecycle.as_deref(), Some(state));
        assert!(!agents[0].done);
        assert!(!agents[0].finishing);
        let mark = list(&ledger).unwrap().remove(0);
        assert!(mark.sealed.is_none());
        assert!(mark.reply.is_none());
        assert!(!mark.native_done);
    }
}

#[test]
fn identical_signals_deduplicate_and_newer_signals_keep_history() {
    let ledger = ledger();
    let shell = Fake::new();
    live_signal_agent(&shell, &agent("working"));
    let first = signal(
        &ledger,
        &shell,
        "w2:p1",
        crate::lifecycle::Signal::Ask,
        "question",
        1,
    )
    .unwrap();
    let again = signal(
        &ledger,
        &shell,
        "w2:p1",
        crate::lifecycle::Signal::Ask,
        "question",
        2,
    )
    .unwrap();
    assert_eq!(first, again);
    let mut history = vec![first];
    for (kind, text) in [
        (crate::lifecycle::Signal::Ask, "different"),
        (crate::lifecycle::Signal::Blocked, "question"),
    ] {
        let next = signal(&ledger, &shell, "w2:p1", kind, text, 3).unwrap();
        let mark = list(&ledger).unwrap().remove(0);
        assert_eq!(mark.signal_history, history);
        assert_eq!(mark.signal.as_ref(), Some(&next));
        assert!(!mark.signal_delivered);
        history.push(next);
    }
}

#[test]
fn signals_are_session_bound_and_clear_only_on_a_proven_next_turn() {
    for (session, before_seq, before_since, seq, since, visible, cleared) in [
        (
            "other",
            Some(10),
            Some(100),
            Some(11),
            Some(200),
            false,
            false,
        ),
        (
            "session",
            Some(10),
            Some(100),
            Some(9),
            Some(200),
            false,
            true,
        ),
        ("session", None, Some(100), None, Some(200), false, true),
        ("session", Some(10), Some(100), Some(11), None, false, true),
        (
            "session",
            Some(10),
            Some(100),
            Some(11),
            Some(200),
            false,
            true,
        ),
        (
            "session",
            Some(10),
            Some(100),
            Some(9),
            Some(100),
            true,
            false,
        ),
        ("session", Some(10), Some(100), Some(9), None, true, false),
        (
            "session",
            Some(10),
            Some(100),
            Some(10),
            Some(100),
            true,
            false,
        ),
        ("session", None, None, None, None, true, false),
    ] {
        let ledger = ledger();
        let shell = Fake::new();
        let mut child = agent("working");
        child.state_change_seq = before_seq;
        child.state_since_ms = before_since;
        live_signal_agent(&shell, &child);
        let mut saved = signal(
            &ledger,
            &shell,
            &child.pane,
            crate::lifecycle::Signal::Ask,
            "question",
            110,
        )
        .unwrap();
        child.agent_session = Some(session.into());
        child.state_change_seq = seq;
        child.state_since_ms = since;
        let mut agents = vec![child];
        observe(&ledger, &mut agents).unwrap();
        let context = format!("{session}: {before_seq:?}/{before_since:?} -> {seq:?}/{since:?}");
        assert_eq!(agents[0].signal.is_some(), visible, "{context}");
        let current = list(&ledger).unwrap().remove(0).signal.unwrap();
        assert_eq!(current.cleared_ms.is_some(), cleared, "{context}");
        saved.cleared_ms = current.cleared_ms;
        assert_eq!(current, saved, "{context}");
    }
}

#[test]
fn unmatched_turns_never_block_a_new_signal_or_done() {
    for (before_seq, before_since, seq, since) in [
        (Some(10), Some(100), Some(11), None),
        (None, Some(100), None, Some(200)),
        (Some(10), Some(100), Some(9), Some(200)),
        (Some(10), Some(100), Some(9), Some(100)),
        (Some(10), Some(100), Some(9), None),
        (None, None, None, None),
        (Some(10), None, None, Some(100)),
        (Some(10), Some(100), None, None),
    ] {
        for finish in [false, true] {
            let ledger = ledger();
            let shell = Fake::new();
            let mut child = agent("working");
            child.state_change_seq = before_seq;
            child.state_since_ms = before_since;
            live_signal_agent(&shell, &child);
            let old = signal(
                &ledger,
                &shell,
                &child.pane,
                crate::lifecycle::Signal::Ask,
                "question",
                110,
            )
            .unwrap();
            child.state_change_seq = seq;
            child.state_since_ms = since;
            live_signal_agent(&shell, &child);
            shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
            if finish {
                let done = mark(&ledger, &shell, &child.pane, 210).unwrap();
                assert!(done.signal.is_none());
                assert_eq!(done.done_turn, Some(Turn::of_agent(&child)));
            } else {
                let next = signal(
                    &ledger,
                    &shell,
                    &child.pane,
                    crate::lifecycle::Signal::Ask,
                    "question",
                    210,
                )
                .unwrap();
                assert_ne!(next.event_id, old.event_id);
                assert_eq!(next.recorded_ms, 210);
                assert_eq!(next.turn, Turn::of_agent(&child));
                assert!(next.cleared_ms.is_none());
                assert_eq!(list(&ledger).unwrap()[0].signal.as_ref(), Some(&next));
            }
            assert_eq!(list(&ledger).unwrap().len(), 1);
        }
    }
}

#[test]
fn shared_equal_axes_do_not_prove_an_unchanged_native_turn() {
    for (before_seq, before_since, seq, since) in [
        (Some(10), Some(100), Some(10), None),
        (Some(10), None, Some(10), Some(100)),
        (Some(10), Some(100), None, Some(100)),
        (None, Some(100), Some(10), Some(100)),
    ] {
        let ledger = ledger();
        let shell = Fake::new();
        let mut child = agent("working");
        child.state_change_seq = before_seq;
        child.state_since_ms = before_since;
        live_signal_agent(&shell, &child);
        let old = signal(
            &ledger,
            &shell,
            &child.pane,
            crate::lifecycle::Signal::Ask,
            "question",
            110,
        )
        .unwrap();
        child.state_change_seq = seq;
        child.state_since_ms = since;
        live_signal_agent(&shell, &child);
        assert_eq!(
            signal(&ledger, &shell, &child.pane, old.kind, "question", 210).unwrap(),
            old
        );
        shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
        let next = signal(&ledger, &shell, &child.pane, old.kind, "different", 210).unwrap();
        assert_ne!(next.event_id, old.event_id);
        assert!(matches!(
            mark(&ledger, &shell, &child.pane, 210).unwrap_err(),
            Error::Refused {
                code: crate::error::Refusal::SignalConflict,
                ..
            }
        ));
        let saved = list(&ledger).unwrap().remove(0);
        assert_eq!(saved.signal.as_ref(), Some(&next));
        assert_eq!(saved.signal_history, [old]);
    }
}

#[test]
fn an_equal_counter_with_a_later_timestamp_clears_a_signal() {
    let ledger = ledger();
    let shell = Fake::new();
    let mut child = agent("working");
    child.state_since_ms = Some(100);
    live_signal_agent(&shell, &child);
    signal(
        &ledger,
        &shell,
        "w2:p1",
        crate::lifecycle::Signal::Blocked,
        "reason",
        110,
    )
    .unwrap();
    child.state_since_ms = Some(200);
    let mut agents = vec![child];
    observe(&ledger, &mut agents).unwrap();
    assert!(agents[0].signal.is_none());
}

#[test]
fn done_and_signals_conflict_in_both_orders() {
    for signal_first in [true, false] {
        let ledger = ledger();
        let shell = Fake::new();
        live_signal_agent(&shell, &agent("working"));
        shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
        if signal_first {
            signal(
                &ledger,
                &shell,
                "w2:p1",
                crate::lifecycle::Signal::Ask,
                "question",
                1,
            )
            .unwrap();
            assert!(matches!(
                mark(&ledger, &shell, "w2:p1", 2),
                Err(Error::Refused {
                    code: crate::error::Refusal::SignalConflict,
                    ..
                })
            ));
        } else {
            mark(&ledger, &shell, "w2:p1", 1).unwrap();
            assert!(matches!(
                signal(
                    &ledger,
                    &shell,
                    "w2:p1",
                    crate::lifecycle::Signal::Ask,
                    "question",
                    2
                ),
                Err(Error::Refused {
                    code: crate::error::Refusal::SignalConflict,
                    ..
                })
            ));
        }
    }
}

#[test]
fn signal_refuses_missing_session_and_nonworking_agents() {
    for state in ["working", "idle", "done", "blocked", "unknown"] {
        let ledger = ledger();
        let shell = Fake::new();
        let mut child = agent(state);
        if state == "working" {
            child.agent_session = None;
        }
        live_signal_agent(&shell, &child);
        let error = signal(
            &ledger,
            &shell,
            "w2:p1",
            crate::lifecycle::Signal::Ask,
            "question",
            1,
        )
        .unwrap_err();
        if state == "working" {
            assert!(matches!(
                error,
                Error::Refused {
                    code: crate::error::Refusal::SignalUnproven,
                    ..
                }
            ));
        }
        assert_eq!(list(&ledger).unwrap(), []);
    }
}

#[test]
fn end_turn_routes_each_kind_and_a_refusal_records_nothing() {
    use dogsled_contract::agents::EndTurnKind;
    let ledger = ledger();
    let shell = Fake::new();
    let child = agent("working");
    live_signal_agent(&shell, &child);
    read_inbox(&ledger, &child);
    let pane = || Ok(child.pane.clone());
    // A reply needs no pane, and no kind accepts an empty message.
    let no_pane = || Err(Error::Invalid("no pane".into()));
    let reply = end_turn(
        &ledger,
        &shell,
        no_pane(),
        EndTurnKind::Reply,
        "answer",
        None,
        1,
    )
    .unwrap();
    assert!(reply.mark.is_none() && reply.signal.is_none());
    for (kind, message, questions) in [
        (EndTurnKind::Reply, " ", None),
        (EndTurnKind::Waiting, "waiting", None),
        (EndTurnKind::Ask, "which one?", None),
        (
            EndTurnKind::Blocked,
            "stuck",
            Some(crate::asks::Input::Questions(form())),
        ),
    ] {
        assert!(end_turn(&ledger, &shell, pane(), kind, message, questions, 1).is_err());
    }
    assert_eq!(list(&ledger).unwrap(), []);
    assert_eq!(open_asks(&ledger, &child.pane), 0);
    let blocked = end_turn(
        &ledger,
        &shell,
        pane(),
        EndTurnKind::Blocked,
        "stuck",
        None,
        1,
    )
    .unwrap();
    assert_eq!(
        blocked.signal.unwrap().kind,
        crate::lifecycle::Signal::Blocked
    );
    crate::items::record(
        &ledger,
        crate::items::Item {
            id: "open-child".into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "w3:p1".into(),
            owner_pane: child.pane.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    end_turn(
        &ledger,
        &shell,
        pane(),
        EndTurnKind::Waiting,
        "waiting",
        None,
        2,
    )
    .unwrap();
}

/// A question form with one question.
fn form() -> dogsled_contract::questions::QuestionSet {
    serde_json::from_value(json!({
        "title": "Format",
        "questions": [{"id": "q", "type": "single", "question": "Which one?", "options": ["CSV", "JSON"]}]
    }))
    .unwrap()
}

/// Give the agent's terminal an inbox reader, so an answer can get to it.
fn read_inbox(ledger: &Ledger, agent: &Agent) {
    let terminal = agent.terminal_id.clone().unwrap();
    crate::store::write(ledger, |tx| {
        crate::web_store::inbox::put_reader(
            tx,
            &terminal,
            &crate::inbox::Reader {
                harness: "pi".into(),
                pane: agent.pane.clone(),
                registered_ms: 1,
            },
        )
    })
    .unwrap();
}

fn open_asks(ledger: &Ledger, pane: &str) -> usize {
    crate::web_store::asks::pending(ledger)
        .unwrap()
        .iter()
        .filter(|ask| ask.pane == pane)
        .count()
}

#[test]
fn end_turn_ask_posts_its_form_and_signal_together() {
    use dogsled_contract::agents::EndTurnKind;
    let ledger = ledger();
    let shell = Fake::new();
    let child = agent("working");
    live_signal_agent(&shell, &child);
    let pane = || Ok(child.pane.clone());
    // With no inbox reader, nothing could deliver the answer.
    assert!(
        end_turn(
            &ledger,
            &shell,
            pane(),
            EndTurnKind::Ask,
            "which one?",
            Some(crate::asks::Input::Questions(form())),
            1
        )
        .is_err()
    );
    assert_eq!(list(&ledger).unwrap(), []);
    read_inbox(&ledger, &child);
    let asked = end_turn(
        &ledger,
        &shell,
        pane(),
        EndTurnKind::Ask,
        "which one?",
        Some(crate::asks::Input::Questions(form())),
        1,
    )
    .unwrap();
    let signal = asked.signal.unwrap();
    assert_eq!(signal.kind, crate::lifecycle::Signal::Ask);
    assert_eq!(signal.text, "which one?");
    let id = asked.ask.as_deref().unwrap();
    let saved = crate::store::read(&ledger, |tx| crate::web_store::asks::get(tx, id))
        .unwrap()
        .unwrap();
    assert_eq!(saved.ask.session, "session");
    assert_eq!(saved.ask.questions().next().unwrap().id, "q");
    assert_eq!(saved.terminal, "old");
    assert_eq!(saved.turn, signal.turn);
    // A retry in the same turn keeps the one form.
    let again = end_turn(
        &ledger,
        &shell,
        pane(),
        EndTurnKind::Ask,
        "which one?",
        Some(crate::asks::Input::Questions(form())),
        2,
    )
    .unwrap();
    assert_eq!(again.ask, asked.ask);
    assert_eq!(open_asks(&ledger, &child.pane), 1);
}

fn working_lead(ledger: &Ledger, shell: &Fake) -> Agent {
    let mut lead = agent("working");
    lead.state_since_ms = Some(100);
    live_signal_agent(shell, &lead);
    read_inbox(ledger, &lead);
    crate::lead_store::insert(
        ledger,
        &crate::leads::Record {
            id: "lead".into(),
            name: "lead".into(),
            repository: crate::checkout::Repository {
                path: "/repo".into(),
                origin: "https://example.org/repo.git".into(),
                relative: "repo".into(),
                working_root: "/repo".into(),
            },
            prompt: "first".into(),
            validity: crate::jobs::Validity::new(1),
            created_ms: 1,
            phase: crate::leads::Phase::Ready,
            pane: Some(lead.pane.clone()),
            terminal: lead.terminal_id.clone(),
            workspace: None,
            updated_ms: 1,
            error: None,
            close_requested_ms: None,
            closed_ms: None,
        },
    )
    .unwrap();
    lead
}

#[test]
fn a_lead_ask_posts_the_form_without_a_signal() {
    use dogsled_contract::agents::EndTurnKind;
    let ledger = ledger();
    let shell = Fake::new();
    let lead = working_lead(&ledger, &shell);
    let pane = || Ok(lead.pane.clone());
    let asked = end_turn(
        &ledger,
        &shell,
        pane(),
        EndTurnKind::Ask,
        "which one?",
        Some(crate::asks::Input::Questions(form())),
        1,
    )
    .unwrap();
    assert!(asked.signal.is_none());
    assert!(asked.ask.is_some());
    assert_eq!(list(&ledger).unwrap(), []);
    assert_eq!(open_asks(&ledger, &lead.pane), 1);
    // Blocked stays refused for a lead.
    assert!(
        end_turn(
            &ledger,
            &shell,
            pane(),
            EndTurnKind::Blocked,
            "stuck",
            None,
            1
        )
        .is_err()
    );
}

#[test]
fn a_new_lead_turn_does_not_withdraw_an_unanswered_ask() {
    let ledger = ledger();
    let shell = Fake::new();
    let mut lead = working_lead(&ledger, &shell);
    let (_, submitted) = ask(
        &ledger,
        &shell,
        &lead.pane,
        "which one?",
        crate::asks::Input::Questions(form()),
        110,
    )
    .unwrap();

    lead.state_change_seq = Some(11);
    lead.state_since_ms = Some(200);
    observe(&ledger, std::slice::from_mut(&mut lead)).unwrap();

    let pending = crate::web_store::asks::pending(&ledger).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, submitted.id);
}

fn saved_ask(ledger: &Ledger, id: &str) -> crate::web_store::asks::Entry {
    crate::store::read(ledger, |tx| crate::web_store::asks::get(tx, id))
        .unwrap()
        .unwrap()
}

/// After a Herdr restart the pane keeps its ID, gets a new terminal, and counts its turns
/// again from a low number.
fn restored(agent: &Agent, state: &str, turn: u64) -> Agent {
    Agent {
        state: state.into(),
        terminal_id: Some("restored".into()),
        state_change_seq: Some(turn),
        state_since_ms: None,
        ..agent.clone()
    }
}

#[test]
fn a_restored_lead_stays_a_lead_and_its_ask_follows_it() {
    let ledger = ledger();
    let shell = Fake::new();
    let mut lead = working_lead(&ledger, &shell);
    let (_, submitted) = ask(
        &ledger,
        &shell,
        &lead.pane,
        "which one?",
        crate::asks::Input::Questions(form()),
        110,
    )
    .unwrap();
    observe(&ledger, std::slice::from_mut(&mut lead)).unwrap();

    // Another session in the pane proves nothing: the lead and its ask keep their terminal.
    let mut other = restored(&lead, "idle", 1);
    other.agent_session = Some("another".into());
    observe(&ledger, std::slice::from_mut(&mut other)).unwrap();
    assert_eq!(saved_ask(&ledger, &submitted.id).terminal, "old");
    let on_pane = |terminal| crate::leads::on_pane(&ledger, &lead.pane, Some(terminal)).unwrap();
    assert!(on_pane("restored").is_none());

    observe(&ledger, &mut [restored(&lead, "idle", 1)]).unwrap();
    assert!(on_pane("restored").is_some());
    observe(&ledger, &mut [restored(&lead, "working", 2)]).unwrap();
    let saved = saved_ask(&ledger, &submitted.id);
    assert_eq!(saved.terminal, "restored");
    assert_eq!(saved.ask.withdrawn_ms, None);
}

#[test]
fn a_restored_child_keeps_its_ask_until_its_next_turn() {
    let ledger = ledger();
    let shell = Fake::new();
    let child = agent("working");
    live_signal_agent(&shell, &child);
    read_inbox(&ledger, &child);
    let (_, submitted) = ask(
        &ledger,
        &shell,
        &child.pane,
        "which one?",
        crate::asks::Input::Questions(form()),
        110,
    )
    .unwrap();

    observe(&ledger, &mut [restored(&child, "idle", 1)]).unwrap();
    let saved = saved_ask(&ledger, &submitted.id);
    assert_eq!(saved.terminal, "restored");
    assert_eq!(saved.ask.withdrawn_ms, None);
    observe(&ledger, &mut [restored(&child, "working", 2)]).unwrap();
    assert!(saved_ask(&ledger, &submitted.id).ask.withdrawn_ms.is_some());
}

#[test]
fn a_later_lead_ask_releases_the_old_form() {
    let ledger = ledger();
    let shell = Fake::new();
    let mut lead = working_lead(&ledger, &shell);
    let (_, old) = ask(
        &ledger,
        &shell,
        &lead.pane,
        "which one?",
        crate::asks::Input::Questions(form()),
        110,
    )
    .unwrap();

    lead.state_change_seq = Some(11);
    lead.state_since_ms = Some(200);
    live_signal_agent(&shell, &lead);
    let mut replacement = form();
    replacement.title = Some("Replacement".into());
    let (_, new) = ask(
        &ledger,
        &shell,
        &lead.pane,
        "new question",
        crate::asks::Input::Questions(replacement),
        210,
    )
    .unwrap();

    let pending = crate::web_store::asks::pending(&ledger).unwrap();
    assert_eq!(pending.len(), 1);
    assert_ne!(old.id, new.id);
    assert_eq!(pending[0].id, new.id);
    assert_eq!(pending[0].title, "Replacement");
    let old = crate::store::read(&ledger, |tx| crate::web_store::asks::get(tx, &old.id))
        .unwrap()
        .unwrap();
    assert_eq!(old.ask.withdrawn_ms, Some(210));
}

#[test]
fn autonomous_mode_refuses_an_ask_without_a_recommendation() {
    use dogsled_contract::agents::EndTurnKind;
    let ledger = ledger();
    let shell = Fake::new();
    let child = agent("working");
    live_signal_agent(&shell, &child);
    read_inbox(&ledger, &child);
    let _publication = crate::autonomy::test_publication(&ledger, &child.pane);
    let error = end_turn(
        &ledger,
        &shell,
        Ok(child.pane.clone()),
        EndTurnKind::Ask,
        "which one?",
        Some(crate::asks::Input::Questions(form())),
        1,
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("needs a recommended answer"),
        "{error}"
    );
    assert_eq!(list(&ledger).unwrap(), []);
    assert_eq!(open_asks(&ledger, &child.pane), 0);
}

#[test]
fn end_turn_done_keeps_its_message_as_the_final_reply() {
    use dogsled_contract::agents::EndTurnKind;
    let ledger = ledger();
    let shell = Fake::new();
    live_signal_agent(&shell, &agent("working"));
    shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
    let pane = || Ok("w2:p1".to_owned());
    end_turn(
        &ledger,
        &shell,
        pane(),
        EndTurnKind::Done,
        "First.",
        None,
        1,
    )
    .unwrap();
    // Only a new call replaces the message.
    end_turn(
        &ledger,
        &shell,
        pane(),
        EndTurnKind::Done,
        " Merged in #12. ",
        None,
        2,
    )
    .unwrap();
    let marks = list(&ledger).unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].end_turn_message.as_deref(), Some("Merged in #12."));
    assert!(marks[0].reply.is_none() && !marks[0].native_done);
}

#[test]
fn signals_do_not_require_clean_source_or_finished_children() {
    let ledger = ledger();
    let shell = Fake::new();
    let child = agent("working");
    live_signal_agent(&shell, &child);
    crate::items::record(
        &ledger,
        crate::items::Item {
            id: "open-child".into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "w3:p1".into(),
            owner_pane: child.pane.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    // The fake has no Git responses: source preflight must not run.
    signal(
        &ledger,
        &shell,
        &child.pane,
        crate::lifecycle::Signal::Blocked,
        "dependency",
        1,
    )
    .unwrap();
    let mut agents = vec![agent("idle")];
    observe(&ledger, &mut agents).unwrap();
    assert_eq!(agents[0].lifecycle.as_deref(), Some("blocked"));
    assert!(agents[0].owns_open);
}

#[test]
fn later_idle_observation_does_not_clear_a_signal() {
    let ledger = ledger();
    let shell = Fake::new();
    let mut child = agent("working");
    child.state_since_ms = Some(100);
    live_signal_agent(&shell, &child);
    let saved = signal(
        &ledger,
        &shell,
        &child.pane,
        crate::lifecycle::Signal::Ask,
        "question",
        110,
    )
    .unwrap();
    child.state = "idle".into();
    child.state_change_seq = Some(11);
    child.state_since_ms = Some(200);
    let mut agents = vec![child];
    observe(&ledger, &mut agents).unwrap();
    assert_eq!(agents[0].signal.as_deref(), Some("ask"));
    assert_eq!(list(&ledger).unwrap()[0].signal.as_ref(), Some(&saved));
}

#[test]
fn next_turn_can_record_a_new_event() {
    let ledger = ledger();
    let shell = Fake::new();
    let mut child = agent("working");
    child.state_since_ms = Some(100);
    live_signal_agent(&shell, &child);
    let first = signal(
        &ledger,
        &shell,
        &child.pane,
        crate::lifecycle::Signal::Ask,
        "question",
        110,
    )
    .unwrap();
    child.state_change_seq = Some(11);
    child.state_since_ms = Some(200);
    live_signal_agent(&shell, &child);
    let next = signal(
        &ledger,
        &shell,
        &child.pane,
        crate::lifecycle::Signal::Blocked,
        "dependency",
        210,
    )
    .unwrap();
    assert_ne!(first.event_id, next.event_id);
    let projection = crate::items::ItemSignal::from(&next);
    assert_eq!(projection.event_id, next.event_id);
    assert_eq!(projection.text, "dependency");
    assert_eq!(projection.recorded_ms, 210);
    assert!(list(&ledger).unwrap()[0].reply.is_none());
}

#[test]
fn delivered_input_opens_a_new_signal_turn_without_a_herdr_transition() {
    for kind in ["message", "task", "check-in", "reply", "blocked", "failed"] {
        for finish in [false, true] {
            let ledger = ledger();
            let shell = Fake::new();
            let child = agent("working");
            live_signal_agent(&shell, &child);
            shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
            let previous = signal(
                &ledger,
                &shell,
                &child.pane,
                crate::lifecycle::Signal::Blocked,
                "need approval",
                1,
            )
            .unwrap();
            // A poll with no input must not release the equal-counter guard.
            assert_eq!(
                crate::inbox::claim_for(&ledger, &shell, &child.pane, "pi", 2).unwrap(),
                Vec::<crate::inbox::Record>::new()
            );
            assert!(matches!(
                mark(&ledger, &shell, &child.pane, 2),
                Err(Error::Refused {
                    code: crate::error::Refusal::SignalConflict,
                    ..
                })
            ));
            let record: crate::inbox::Record = serde_json::from_value(json!({
                "id":"input-1", "terminal":"old", "pane":child.pane,
                "from":{"host":"local"}, "kind":kind, "text":"new input",
                "created_ms":2, "state":"pending", "attempts":0, "next_ms":0
            }))
            .unwrap();
            crate::store::write(&ledger, |tx| {
                crate::web_store::inbox::put_records(tx, "old", &[record])
            })
            .unwrap();
            let claimed = crate::inbox::claim_for(&ledger, &shell, &child.pane, "pi", 3).unwrap();
            assert_eq!(claimed.len(), 1);
            let accepted = matches!(kind, "message" | "task");
            let saved = list(&ledger).unwrap().remove(0);
            assert_eq!(saved.signal_delivered, accepted);
            assert_peer_signal_round_trip(&ledger, saved.clone());
            // Delivery releases only the guard. The owner still sees the earlier event.
            assert_eq!(saved.signal.as_ref(), Some(&previous));
            let mut observed = vec![child.clone()];
            observe(&ledger, &mut observed).unwrap();
            assert_eq!(observed[0].signal.as_deref(), Some("blocked"));
            if !accepted {
                assert!(matches!(
                    mark(&ledger, &shell, &child.pane, 4),
                    Err(Error::Refused {
                        code: crate::error::Refusal::SignalConflict,
                        ..
                    })
                ));
                continue;
            }
            if finish {
                let done = mark(&ledger, &shell, &child.pane, 4).unwrap();
                assert!(done.done_turn.is_some());
                assert_eq!(done.signal_history, [previous]);
            } else {
                let next = signal(
                    &ledger,
                    &shell,
                    &child.pane,
                    crate::lifecycle::Signal::Ask,
                    "another question",
                    4,
                )
                .unwrap();
                assert_ne!(next.event_id, previous.event_id);
                assert_eq!(next.turn, previous.turn);
                // Claiming the same ID after its lease expires cannot open another turn.
                let replay = crate::inbox::claim_for(
                    &ledger,
                    &shell,
                    &child.pane,
                    "pi",
                    claimed[0].lease.next_ms,
                )
                .unwrap();
                assert_eq!(replay[0].id, claimed[0].id);
                let saved = list(&ledger).unwrap().remove(0);
                assert_eq!(saved.signal_history, [previous]);
                assert!(!saved.signal_delivered);
                assert!(matches!(
                    mark(&ledger, &shell, &child.pane, 5),
                    Err(Error::Refused {
                        code: crate::error::Refusal::SignalConflict,
                        ..
                    })
                ));
                assert_peer_signal_round_trip(&ledger, saved);
            }
        }
    }
}

#[test]
fn resumed_native_signal_and_done_calls_do_not_require_a_herdr_transition() {
    for finish in [true, false] {
        let ledger = ledger();
        let shell = Fake::new();
        let child = agent("working");
        live_signal_agent(&shell, &child);
        shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
        let first = signal(
            &ledger,
            &shell,
            &child.pane,
            crate::lifecycle::Signal::Blocked,
            "need approval",
            1,
        )
        .unwrap();
        if finish {
            let record: crate::inbox::Record = serde_json::from_value(json!({
                "id":"new-task", "terminal":"old", "pane":child.pane,
                "from":{"host":"local"}, "kind":"task", "text":"approved",
                "created_ms":2, "state":"pending", "attempts":0, "next_ms":0
            }))
            .unwrap();
            crate::store::write(&ledger, |tx| {
                crate::web_store::inbox::put_records(tx, "old", &[record])
            })
            .unwrap();
            assert_eq!(
                crate::inbox::claim_for(&ledger, &shell, &child.pane, "pi", 3)
                    .unwrap()
                    .len(),
                1
            );
            assert!(
                mark(&ledger, &shell, &child.pane, 4)
                    .unwrap()
                    .done_turn
                    .is_some()
            );
        } else {
            let next = signal(
                &ledger,
                &shell,
                &child.pane,
                crate::lifecycle::Signal::Ask,
                "another question",
                2,
            )
            .unwrap();
            assert_ne!(next.event_id, first.event_id);
        }
    }
}

#[test]
fn failed_input_claim_does_not_release_the_signal_guard() {
    let ledger = ledger();
    let shell = Fake::new();
    let child = agent("working");
    live_signal_agent(&shell, &child);
    shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
    signal(
        &ledger,
        &shell,
        &child.pane,
        crate::lifecycle::Signal::Ask,
        "question",
        1,
    )
    .unwrap();
    let failed: Result<()> = input(&ledger, &child, Input::Claim, || {
        Err(Error::Invalid("claim failed".into()))
    });
    assert!(failed.is_err());
    assert!(matches!(
        mark(&ledger, &shell, &child.pane, 2),
        Err(Error::Refused {
            code: crate::error::Refusal::SignalConflict,
            ..
        })
    ));
}

fn assert_peer_signal_round_trip(ledger: &Ledger, saved: Mark) {
    let peer = crate::hosts::Cached {
        handoffs: vec![saved.clone()],
        ..Default::default()
    };
    crate::host_store::put_peer(ledger, "peer", &peer).unwrap();
    let imported = crate::host_store::peer(ledger, "peer").unwrap().unwrap();
    assert_eq!(imported.handoffs, [saved]);
}

#[test]
fn inbox_acceptance_does_not_remove_turn_signals() {
    let ledger = ledger();
    let shell = Fake::new();
    live_signal_agent(&shell, &agent("working"));
    let saved = signal(
        &ledger,
        &shell,
        "w2:p1",
        crate::lifecycle::Signal::Ask,
        "question",
        1,
    )
    .unwrap();
    input(
        &ledger,
        &agent("working"),
        Input::Put { from: None },
        || Ok(((), true, Vec::new())),
    )
    .unwrap();
    assert_eq!(list(&ledger).unwrap()[0].signal.as_ref(), Some(&saved));
}

fn ledger() -> Ledger {
    Ledger::temporary()
}

#[test]
fn busy_handoff_pass_is_skipped_without_waiting() {
    let ledger = ledger();
    let shell = Fake::default();
    let running = PASS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert!(!handoff_if_free(&ledger, &shell, 1).unwrap());
    drop(running);
    assert!(handoff_if_free(&ledger, &shell, 1).unwrap());
    assert!(!ledger.dir.join("handoff.lock").exists());
}

fn agent(state: &str) -> Agent {
    Agent {
        pane: "w2:p1".into(),
        state: state.into(),
        agent: Some("pi".into()),
        agent_session: Some("session".into()),
        terminal_id: Some("old".into()),
        state_change_seq: Some(10),
        ..Agent::default()
    }
}

fn mark_at() -> Mark {
    Mark {
        pane: "w2:p1".into(),
        item: Some("launch".into()),
        session: Some("session".into()),
        name: Some("worker".into()),
        after: Some(10),
        sealed: None,
        marked_ms: 1,
        done_turn: None,
        signal: None,
        signal_history: Vec::new(),
        signal_inputs: BTreeSet::new(),
        signal_delivered: false,
        branch: None,
        detached: false,
        reply: None,
        native_done: false,
        end_turn_message: None,
        closed_ms: None,
        dropped_ms: None,
    }
}

fn put(ledger: &Ledger, mark: Mark) {
    crate::host_store::put_marks(ledger, &Marks::from([(key(&mark), mark)])).unwrap();
}

#[derive(Debug)]
struct BranchRepo {
    path: std::path::PathBuf,
    calls: std::sync::Mutex<Vec<String>>,
    /// A mark another writer stores while a handoff pass runs its first `show-ref`.
    during_refresh: std::sync::Mutex<Option<(std::path::PathBuf, Mark)>>,
}

impl crate::shell::Shell for BranchRepo {
    fn run(&self, program: &str, args: &[String]) -> Result<crate::shell::Output> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{program} {}", args.join(" ")));
        if args.iter().any(|arg| arg == "show-ref")
            && let Some((dir, mark)) = self.during_refresh.lock().unwrap().take()
        {
            put(&Ledger::new(dir), mark);
        }
        if program == "herdr" {
            assert_eq!(args, ["agent", "list"]);
            return Ok(crate::shell::Output {
                status: 0,
                stdout: r#"{"result":{"agents":[]}}"#.into(),
                stderr: String::new(),
            });
        }
        let mut command = std::process::Command::new(program);
        // A commit hook's repository environment must not leak into this fixture.
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                command.env_remove(key);
            }
        }
        let out = command.args(args).output()?;
        Ok(crate::shell::Output {
            status: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

impl BranchRepo {
    fn new() -> Self {
        let repo = Self {
            path: std::env::temp_dir().join(crate::ledger::new_id()),
            calls: std::sync::Mutex::new(Vec::new()),
            during_refresh: std::sync::Mutex::new(None),
        };
        std::fs::create_dir(&repo.path).unwrap();
        repo.git(&["init", "--quiet", "-b", "main"]);
        repo.git(&[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "base",
        ]);
        repo
    }

    fn git(&self, args: &[&str]) {
        use crate::shell::Shell as _;
        let mut words = vec!["-C".into(), self.path.display().to_string()];
        words.extend(args.iter().map(ToString::to_string));
        self.run_ok("git", &words).unwrap();
    }

    /// Run git in another directory of the same repository.
    fn git_in(&self, dir: &std::path::Path, args: &[&str]) -> String {
        use crate::shell::Shell as _;
        let mut words = vec!["-C".into(), dir.display().to_string()];
        words.extend(args.iter().map(ToString::to_string));
        self.run_ok("git", &words).unwrap().stdout
    }

    /// A locked detached worktree with one commit, as an agent checkout whose branch is gone.
    fn detached_worktree(&self) -> std::path::PathBuf {
        self.git(&[
            "worktree",
            "add",
            "-q",
            "--lock",
            "--reason",
            "agent:worktree",
            "--detach",
            ".worktrees/detached",
        ]);
        let detached = self.path.join(".worktrees/detached");
        std::fs::write(detached.join("work"), "detached work\n").unwrap();
        self.git_in(&detached, &["add", "work"]);
        self.git_in(
            &detached,
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.test",
                "commit",
                "-q",
                "-m",
                "detached work",
            ],
        );
        detached
    }

    fn mark(&self, ledger: &Ledger) {
        let mut mark = mark_at();
        mark.closed_ms = Some(2);
        mark.branch = Some(Branch {
            repo: self.path.display().to_string(),
            name: "feature".into(),
            ahead: 7,
            landed: false,
            gone: None,
        });
        put(ledger, mark);
    }
}

impl Drop for BranchRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn retention_only_proves_a_gone_branch_with_two_absent_heads() -> Result<()> {
    let repo = BranchRepo::new();
    let origin = repo.path.join("origin.git");
    repo.git(&["init", "--bare", origin.to_str().unwrap()]);
    repo.git(&["remote", "add", "origin", origin.to_str().unwrap()]);
    repo.git(&["push", "origin", "main", "main:refs/heads/remote-only"]);
    repo.git(&["branch", "local-only"]);
    let ledger = ledger();
    repo.mark(&ledger);
    let mut marks = crate::host_store::marks(&ledger)?;
    let original = marks.values().next().unwrap().clone();
    for name in ["remote-only", "local-only"] {
        let mut mark = original.clone();
        mark.item = Some(name.into());
        mark.branch.as_mut().unwrap().name = name.into();
        marks.insert(key(&mark), mark);
    }
    // A mark saved before items carried IDs is probed too.
    let mut itemless = original.clone();
    itemless.item = None;
    itemless.pane = "w9:p9".into();
    itemless.branch.as_mut().unwrap().name = "itemless".into();
    marks.insert(key(&itemless), itemless);
    crate::host_store::put_marks(&ledger, &marks)?;
    crate::items::record(
        &ledger,
        crate::items::Item {
            id: "launch".into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: original.pane,
            created_ms: 1,
            closed_ms: Some(2),
            branch: original.branch,
            ..Default::default()
        },
    )?;

    let mut probes = BranchProbes::default();
    let now = 10;
    probes.run(&ledger, &repo, now)?;
    let observed = list(&ledger)?;
    for mark in &observed {
        let branch = mark.branch.as_ref().unwrap();
        assert_eq!(
            branch.gone,
            ["feature", "itemless"]
                .contains(&branch.name.as_str())
                .then_some(now)
        );
        assert!(!branch.landed);
        assert_eq!(branch.ahead, 7);
    }
    let item = crate::items::list(&ledger)?.pop().unwrap();
    assert!(item.branch.is_none());
    assert_eq!(item.branch_retired.as_deref(), Some("feature"));
    repo.git(&["show-ref", "--verify", "refs/heads/local-only"]);
    repo.git_in(&origin, &["show-ref", "--verify", "refs/heads/remote-only"]);

    let probes_count = || {
        repo.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.contains(" ls-remote "))
            .count()
    };
    assert_eq!(probes_count(), 3);
    BranchProbes::default().run(&ledger, &repo, now + BRANCH_PROBE_INTERVAL_MS - 1)?;
    assert_eq!(probes_count(), 3);

    repo.git(&["remote", "set-url", "origin", "./missing.git"]);
    probes.run(&ledger, &repo, now + BRANCH_PROBE_INTERVAL_MS)?;
    assert_eq!(probes_count(), 6);
    assert_eq!(list(&ledger)?, observed);
    Ok(())
}

#[test]
fn a_detached_checkout_is_preflighted_without_a_branch() {
    let repo = BranchRepo::new();
    let detached = repo.detached_worktree();
    // The default branch holds the detached commit, so nothing is lost with the checkout.
    let head = repo.git_in(&detached, &["rev-parse", "HEAD"]);
    repo.git(&["merge", "-q", "--ff-only", head.trim()]);
    let mut child = agent("working");
    child.cwd = Some(detached.display().to_string());

    match preflight(&repo, &child).unwrap() {
        Preflight::Detached => {}
        other => panic!("a detached checkout must have no branch: {other:?}"),
    }
}

#[test]
fn a_detached_checkout_with_unheld_commits_is_refused() {
    let repo = BranchRepo::new();
    let detached = repo.detached_worktree();
    let mut child = agent("working");
    child.cwd = Some(detached.display().to_string());

    let error = preflight(&repo, &child).unwrap_err();
    let text = error.to_string();
    assert!(text.contains("not held"), "{text}");
    assert!(text.contains("Preserve the work"), "{text}");
}

#[test]
fn closed_handoff_deleted_local_landed_branch_settles_once() {
    let ledger = ledger();
    let repo = BranchRepo::new();
    repo.git(&["branch", "feature"]);
    repo.git(&["update-ref", "refs/remotes/origin/feature", "main"]);
    repo.git(&["branch", "-d", "feature"]);
    repo.mark(&ledger);

    let origin = self::ledger();
    let retained = list(&ledger).unwrap().remove(0);
    crate::items::record(
        &origin,
        crate::items::Item {
            id: "launch".into(),
            kind: "agent".into(),
            host: "execution".into(),
            pane: retained.pane.clone(),
            closed_ms: retained.closed_ms,
            branch: retained.branch.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let policy = crate::config::Policy::default();
    let node = crate::node::Node::new(&repo, &ledger, &policy, "/home");
    let mut observations = crate::observation::peers::Branches::default();
    assert_eq!(observations.observe(&node, &[], 3).unwrap(), []);
    crate::observation::peers::import(&origin, "execution", &observations.results()).unwrap();
    assert_eq!(
        crate::items::list(&origin).unwrap()[0].branch_checked_ms,
        Some(3)
    );
    repo.calls.lock().unwrap().clear();
    handoff(&ledger, &repo, 3).unwrap();
    assert_eq!(
        *repo.calls.lock().unwrap(),
        ["herdr agent list"],
        "handoff must not repeat closed-branch Git observation"
    );
    assert_eq!(
        list(&ledger).unwrap()[0].branch,
        crate::items::list(&origin).unwrap()[0].branch
    );
    let branch = list(&ledger).unwrap().remove(0).branch.unwrap();
    assert!(branch.landed);
    assert_eq!(branch.ahead, 0);
    repo.calls.lock().unwrap().clear();
    handoff(&ledger, &repo, 4).unwrap();
    assert_eq!(*repo.calls.lock().unwrap(), ["herdr agent list"]);
}

#[test]
fn a_branch_pass_stops_at_its_budget_and_the_next_pass_continues() {
    let ledger = ledger();
    let repo = BranchRepo::new();
    let marks: Marks = ["first", "second"]
        .into_iter()
        .map(|name| {
            repo.git(&["branch", name]);
            let mut mark = mark_at();
            mark.pane = format!("w2:{name}");
            mark.item = Some(name.into());
            mark.closed_ms = Some(2);
            mark.branch = Some(Branch {
                repo: repo.path.display().to_string(),
                name: name.into(),
                ahead: 1,
                landed: false,
                gone: None,
            });
            (key(&mark), mark)
        })
        .collect();
    crate::host_store::put_marks(&ledger, &marks).unwrap();
    let policy = crate::config::Policy::default();
    let node = crate::node::Node::new(&repo, &ledger, &policy, "/home");
    let mut branches = crate::observation::peers::Branches::with_budget(std::time::Duration::ZERO);

    branches.observe(&node, &[], 3).unwrap();
    assert_eq!(branches.results().len(), 1);
    assert!(branches.due(), "the second branch waits for the next pass");

    branches.observe(&node, &[], 4).unwrap();
    let checked: Vec<_> = branches
        .results()
        .into_iter()
        .map(|result| (result.checked.item, result.checked.branch.landed))
        .collect();
    assert_eq!(checked, [("first".into(), true), ("second".into(), true)]);
    assert!(!branches.due());
}

#[test]
fn closed_handoff_pushed_only_branch_still_has_one_commit_to_land() {
    let ledger = ledger();
    let repo = BranchRepo::new();
    repo.git(&["checkout", "-q", "-b", "feature"]);
    std::fs::write(repo.path.join("feature.txt"), "work\n").unwrap();
    repo.git(&["add", "feature.txt"]);
    repo.git(&[
        "-c",
        "user.name=test",
        "-c",
        "user.email=test@example.test",
        "commit",
        "--quiet",
        "-m",
        "feature",
    ]);
    repo.git(&["update-ref", "refs/remotes/origin/feature", "HEAD"]);
    repo.git(&["checkout", "-q", "main"]);
    repo.git(&["branch", "-D", "feature"]);
    repo.mark(&ledger);

    let origin = self::ledger();
    let retained = list(&ledger).unwrap().remove(0);
    crate::items::record(
        &origin,
        crate::items::Item {
            id: "launch".into(),
            kind: "agent".into(),
            host: "execution".into(),
            pane: retained.pane.clone(),
            closed_ms: retained.closed_ms,
            branch: retained.branch.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let policy = crate::config::Policy::default();
    let node = crate::node::Node::new(&repo, &ledger, &policy, "/home");
    let mut observations = crate::observation::peers::Branches::default();
    assert_eq!(observations.observe(&node, &[], 3).unwrap(), []);
    crate::observation::peers::import(&origin, "execution", &observations.results()).unwrap();
    assert_eq!(
        crate::items::list(&origin).unwrap()[0].branch_checked_ms,
        Some(3)
    );
    repo.calls.lock().unwrap().clear();
    handoff(&ledger, &repo, 3).unwrap();
    assert_eq!(
        *repo.calls.lock().unwrap(),
        ["herdr agent list"],
        "handoff must not repeat closed-branch Git observation"
    );
    assert_eq!(
        list(&ledger).unwrap()[0].branch,
        crate::items::list(&origin).unwrap()[0].branch
    );
    let branch = list(&ledger).unwrap().remove(0).branch.unwrap();
    assert!(!branch.landed);
    assert_eq!(branch.ahead, 1);
}

#[test]
fn closed_handoff_without_cached_refs_remains_unsettled() {
    let ledger = ledger();
    let repo = BranchRepo::new();
    repo.mark(&ledger);

    let origin = self::ledger();
    let retained = list(&ledger).unwrap().remove(0);
    crate::items::record(
        &origin,
        crate::items::Item {
            id: "launch".into(),
            kind: "agent".into(),
            host: "execution".into(),
            pane: retained.pane.clone(),
            closed_ms: retained.closed_ms,
            branch: retained.branch.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let policy = crate::config::Policy::default();
    let node = crate::node::Node::new(&repo, &ledger, &policy, "/home");
    let mut observations = crate::observation::peers::Branches::default();
    assert_eq!(observations.observe(&node, &[], 3).unwrap(), []);
    crate::observation::peers::import(&origin, "execution", &observations.results()).unwrap();
    assert_eq!(
        crate::items::list(&origin).unwrap()[0].branch_checked_ms,
        None
    );
    repo.calls.lock().unwrap().clear();
    handoff(&ledger, &repo, 3).unwrap();
    assert_eq!(
        *repo.calls.lock().unwrap(),
        ["herdr agent list"],
        "handoff must not repeat closed-branch Git observation"
    );
    assert_eq!(
        list(&ledger).unwrap()[0].branch,
        crate::items::list(&origin).unwrap()[0].branch
    );
    let mark = list(&ledger).unwrap().remove(0);
    let branch = mark.branch.as_ref().unwrap();
    assert!(!branch.landed);
    assert_eq!(branch.ahead, 7);
    assert_eq!(branch.gone, None);

    let status = crate::commands::Status {
        hosts: vec![],
        items: crate::items::list(&origin).unwrap(),
        queue: vec![],
        orphans: vec![],
        sweep: None,
        stopped_activity: std::collections::BTreeMap::new(),
        holds: Vec::new(),
    };
    assert_eq!(crate::board::build(&status, None, 3).rows.len(), 1);
    repo.calls.lock().unwrap().clear();
    handoff(&ledger, &repo, 4).unwrap();
    assert_eq!(*repo.calls.lock().unwrap(), ["herdr agent list"]);
}

#[test]
fn handoff_local_ref_takes_precedence_over_a_landed_origin_ref() {
    let ledger = ledger();
    let repo = BranchRepo::new();
    repo.git(&["update-ref", "refs/remotes/origin/feature", "main"]);
    repo.git(&["checkout", "-q", "-b", "feature"]);
    std::fs::write(repo.path.join("feature.txt"), "local work\n").unwrap();
    repo.git(&["add", "feature.txt"]);
    repo.git(&[
        "-c",
        "user.name=test",
        "-c",
        "user.email=test@example.test",
        "commit",
        "--quiet",
        "-m",
        "feature",
    ]);
    repo.mark(&ledger);

    let origin = self::ledger();
    let retained = list(&ledger).unwrap().remove(0);
    crate::items::record(
        &origin,
        crate::items::Item {
            id: "launch".into(),
            kind: "agent".into(),
            host: "execution".into(),
            pane: retained.pane.clone(),
            closed_ms: retained.closed_ms,
            branch: retained.branch.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let policy = crate::config::Policy::default();
    let node = crate::node::Node::new(&repo, &ledger, &policy, "/home");
    let mut observations = crate::observation::peers::Branches::default();
    assert_eq!(observations.observe(&node, &[], 3).unwrap(), []);
    crate::observation::peers::import(&origin, "execution", &observations.results()).unwrap();
    assert_eq!(
        crate::items::list(&origin).unwrap()[0].branch_checked_ms,
        Some(3)
    );
    repo.calls.lock().unwrap().clear();
    handoff(&ledger, &repo, 3).unwrap();
    assert_eq!(
        *repo.calls.lock().unwrap(),
        ["herdr agent list"],
        "handoff must not repeat closed-branch Git observation"
    );
    assert_eq!(
        list(&ledger).unwrap()[0].branch,
        crate::items::list(&origin).unwrap()[0].branch
    );
    let branch = list(&ledger).unwrap().remove(0).branch.unwrap();
    assert!(!branch.landed);
    assert_eq!(branch.ahead, 1);
}

#[test]
fn a_branch_refresh_keeps_what_another_writer_saved_meanwhile() {
    let ledger = ledger();
    let repo = BranchRepo::new();
    repo.git(&["checkout", "-q", "-b", "feature"]);
    std::fs::write(repo.path.join("feature.txt"), "work\n").unwrap();
    repo.git(&["add", "feature.txt"]);
    repo.git(&[
        "-c",
        "user.name=test",
        "-c",
        "user.email=test@example.test",
        "commit",
        "--quiet",
        "-m",
        "feature",
    ]);
    repo.git(&["checkout", "-q", "main"]);
    repo.mark(&ledger);
    let mut mark = list(&ledger).unwrap().remove(0);
    mark.closed_ms = None;
    put(&ledger, mark.clone());
    mark.signal_delivered = true;
    *repo.during_refresh.lock().unwrap() = Some((ledger.dir.clone(), mark));

    handoff(&ledger, &repo, 3).unwrap();
    let mark = list(&ledger).unwrap().remove(0);
    assert!(
        mark.signal_delivered,
        "the refresh erased a concurrent change"
    );
    assert_eq!(mark.branch.unwrap().ahead, 1);
}

#[test]
fn unclosed_settled_handoff_still_refreshes_its_branch() {
    let ledger = ledger();
    let repo = BranchRepo::new();
    repo.mark(&ledger);
    let mut mark = list(&ledger).unwrap().remove(0);
    mark.closed_ms = None;
    mark.branch.as_mut().unwrap().landed = true;
    put(&ledger, mark);
    repo.calls.lock().unwrap().clear();

    handoff(&ledger, &repo, 3).unwrap();
    assert!(
        repo.calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call.contains("show-ref"))
    );
    assert!(list(&ledger).unwrap()[0].closed_ms.is_none());
}

#[test]
fn branch_refresh_keeps_real_git_failures_as_errors_without_settling() {
    for status in [2, 128] {
        let shell = Fake::new();
        shell.on_output(
            "git -C /repo show-ref --verify --quiet refs/heads/feature",
            crate::shell::Output {
                status,
                stdout: String::new(),
                stderr: "repository is unavailable".into(),
            },
        );
        let mut branch: Branch = serde_json::from_value(json!({
            "repo": "/repo", "name": "feature", "ahead": 7, "landed": false
        }))
        .unwrap();
        let before = branch.clone();
        let error = refresh_branch(&shell, &mut branch).unwrap_err();
        assert!(error.to_string().contains("repository is unavailable"));
        assert_eq!(branch, before);
    }
}

/// A recorded handoff needs the saved final reply and the terminal launch evidence. Without
/// them the native `done` was only accepted, so the lifecycle derives `finishing`.
#[test]
fn a_handoff_is_recorded_only_with_its_reply_and_terminal_evidence() {
    let ledger = ledger();
    let mut mark = mark_at();
    mark.sealed = Some(0);
    put(&ledger, mark);
    // The turn ended and the mark is sealed, but no final reply was saved yet.
    let mut agents = vec![agent("idle")];
    observe(&ledger, &mut agents).unwrap();
    assert!(agents[0].done, "the native done was accepted");
    assert_eq!(agents[0].handoff.as_deref(), Some("accepted"));
    assert!(agents[0].finishing);
    assert_eq!(
        crate::lifecycle::of_agent(&agents[0], crate::lifecycle::Host::Up).state,
        crate::lifecycle::State::Finishing
    );
    // The final reply is saved, and no unit launch holds the handoff back.
    let mut mark = list(&ledger).unwrap().remove(0);
    mark.reply = Some(crate::items::Reply {
        seq: 0,
        result_id: None,
        text: "the final reply".into(),
        captured_ms: 2,
        reported_ms: None,
        done: true,
    });
    put(&ledger, mark);
    let mut agents = vec![agent("idle")];
    observe(&ledger, &mut agents).unwrap();
    assert_eq!(agents[0].handoff.as_deref(), Some("recorded"));
    assert!(!agents[0].finishing);
    assert_eq!(
        crate::lifecycle::of_agent(&agents[0], crate::lifecycle::Host::Up).state,
        crate::lifecycle::State::Done
    );
}

/// The mark the child host keeps carries the native `done` provenance once its handoff
/// saves the final reply. Only that provenance proves a handoff later, when the pane is
/// gone.
#[test]
fn the_mark_records_the_native_done_provenance_with_its_reply() {
    let ledger = ledger();
    let mut mark = mark_at();
    mark.sealed = Some(0);
    put(&ledger, mark);
    // The native done path saves the reply on the mark. The mark is the durable record.
    let mut mark = list(&ledger).unwrap().remove(0);
    mark.reply = Some(crate::items::Reply {
        seq: 0,
        result_id: None,
        text: "the final reply".into(),
        captured_ms: 2,
        reported_ms: None,
        done: true,
    });
    mark.native_done = true;
    put(&ledger, mark);
    assert!(list(&ledger).unwrap()[0].native_done);
    // A mark from before the provenance existed has none, and it never proves a handoff.
    let mut legacy = list(&ledger).unwrap().remove(0);
    legacy.native_done = false;
    put(&ledger, legacy);
    assert!(!list(&ledger).unwrap()[0].native_done);
}

#[test]
fn restored_terminal_without_counters_seals_the_same_session() {
    let ledger = ledger();
    put(&ledger, mark_at());
    let mut restored = agent("idle");
    restored.terminal_id = Some("new".into());
    restored.state_change_seq = None;
    assert!(
        finished(&ledger, &[restored.clone()])
            .unwrap()
            .contains("w2:p1")
    );
    assert_eq!(list(&ledger).unwrap()[0].sealed, Some(0));
    restored.state = "working".into();
    assert!(finished(&ledger, &[restored.clone()]).unwrap().is_empty());
    assert_eq!(list(&ledger).unwrap()[0].sealed, Some(0));
    restored.state = "idle".into();
    restored.agent_session = Some("other".into());
    assert!(finished(&ledger, &[restored]).unwrap().is_empty());
}

#[test]
fn idle_without_done_and_orchestrators_stay_open() {
    let ledger = ledger();
    assert!(finished(&ledger, &[agent("idle")]).unwrap().is_empty());
    put(&ledger, mark_at());
    crate::items::record(
        &ledger,
        crate::items::Item {
            id: "child".into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "w3:p1".into(),
            owner_pane: "w2:p1".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(finished(&ledger, &[agent("idle")]).unwrap().is_empty());
}

#[test]
fn inbox_cancels_only_during_the_done_turn_and_never_after_it() {
    let ledger = ledger();
    put(&ledger, mark_at());
    input(
        &ledger,
        &agent("working"),
        Input::Put { from: None },
        || Ok(((), true, Vec::new())),
    )
    .unwrap();
    assert_eq!(list(&ledger).unwrap(), []);
    put(&ledger, mark_at());
    let refused = input(
        &ledger,
        &agent("idle"),
        Input::Put { from: None },
        || -> Result<((), bool, Vec<String>)> { panic!("must not deliver") },
    );
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("worker finished; start a new child for more work")
    );
    assert!(
        input(
            &ledger,
            &agent("working"),
            Input::Put { from: None },
            || Ok(((), true, Vec::new()))
        )
        .is_err()
    );
    assert_eq!(list(&ledger).unwrap().len(), 1);
}

#[test]
fn an_overlapping_branch_refresh_cannot_erase_a_terminal_seal() {
    let ledger = ledger();
    let older = mark_at();
    put(&ledger, older.clone());
    finished(&ledger, &[agent("idle")]).unwrap();
    save(&ledger, &older).unwrap();
    assert_eq!(list(&ledger).unwrap()[0].sealed, Some(0));
    assert!(
        input(
            &ledger,
            &agent("working"),
            Input::Put { from: None },
            || Ok(((), true, Vec::new()))
        )
        .is_err()
    );
}

#[test]
fn done_refuses_every_nonworking_state_without_recording() {
    for state in ["idle", "done", "blocked", "unknown"] {
        let ledger = ledger();
        let shell = Fake::new();
        shell.on(
            "herdr agent list",
            &json!({"result":{"agents":[{
                "pane_id":"w2:p1","agent":"pi","agent_status":state,
                "agent_session":{"kind":"path","value":"session"}
            }]}})
            .to_string(),
        );
        assert!(
            mark(&ledger, &shell, "w2:p1", 1)
                .unwrap_err()
                .to_string()
                .contains("with end_turn kind done")
        );
        assert_eq!(crate::host_store::marks(&ledger).unwrap(), BTreeMap::new());
    }
}

#[test]
fn done_refuses_open_children_and_pending_or_admitting_tickets() {
    for queued in [None, Some("pending"), Some("admitting")] {
        let ledger = ledger();
        let shell = Fake::new();
        shell.on("herdr agent list", r#"{"result":{"agents":[{"pane_id":"w2:p1","agent":"pi","agent_status":"working","agent_session":{"kind":"path","value":"session"}}]}}"#);
        if let Some(state) = queued {
            crate::store::put_tickets(&ledger, &json!([{
                "id":"q","state":state,"created_ms":1,"waiting":false,"waiting_until_ms":null,"notified":false,"result":null,"error":null,
                "request":{"id":"q","action":{"type":"place"},"host":null,"branch":null,"base":null,"cwd":"/tmp","repository":null,"workspace":null,"workspace_name":null,"owner":"w2:p1"}
            }])).unwrap();
        } else {
            crate::items::record(
                &ledger,
                crate::items::Item {
                    id: "child".into(),
                    owner_pane: "w2:p1".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        assert!(
            mark(&ledger, &shell, "w2:p1", 1)
                .unwrap_err()
                .to_string()
                .contains("still owns open work")
        );
        assert_eq!(crate::host_store::marks(&ledger).unwrap(), BTreeMap::new());
    }
}

#[test]
fn done_refuses_closed_children_with_branches_that_are_not_merged() {
    let ledger = ledger();
    let shell = Fake::new();
    shell.on("herdr agent list", r#"{"result":{"agents":[{"pane_id":"w2:p1","agent":"pi","agent_status":"working","agent_session":{"kind":"path","value":"session"}}]}}"#);
    let branch = |name: &str, landed: bool, gone: Option<u64>| Branch {
        repo: "/repo".into(),
        name: name.into(),
        ahead: 2,
        landed,
        gone,
    };
    for (id, branch, dropped) in [
        ("open", branch("feature", false, None), None),
        ("merged", branch("merged", true, None), None),
        ("gone", branch("gone", false, Some(5)), None),
        ("dropped", branch("dropped", false, None), Some(5)),
    ] {
        crate::items::record(
            &ledger,
            crate::items::Item {
                id: id.into(),
                owner_pane: "w2:p1".into(),
                closed_ms: Some(1),
                dropped_ms: dropped,
                branch: Some(branch),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let error = mark(&ledger, &shell, "w2:p1", 1).unwrap_err().to_string();
    assert!(
        error.contains(
            "not merged: feature (+2, id open). Merge each one, or run `dogsled drop <id>`"
        ),
        "{error}"
    );
    assert!(
        !error.contains("gone (") && !error.contains("dropped ("),
        "{error}"
    );
    assert_eq!(crate::host_store::marks(&ledger).unwrap(), BTreeMap::new());
}

/// A turn signal and a done call that never sealed keep no handoff. Once their pane is gone
/// and their child settled without them, retention removes them, unless an open branch or a
/// live item still needs them.
#[test]
fn superseded_signal_and_unsealed_done_marks_expire_with_their_pane() {
    let ledger = ledger();
    let keep = crate::jobs::RECORD_KEEP_MS;
    let signal = Signal {
        kind: crate::lifecycle::Signal::Ask,
        text: "which one?".into(),
        event_id: "sig".into(),
        turn: Turn::of_agent(&agent("working")),
        session: "session".into(),
        recorded_ms: 1,
        cleared_ms: Some(2),
    };
    let marks = [
        ("w2:p1", None, Some(signal.clone()), None),
        ("w2:p2", Some("expired-item"), None, None),
        ("w2:p3", None, Some(signal), None),
        (
            "w2:p4",
            None,
            None,
            Some(Branch {
                repo: "/repo".into(),
                name: "feat/open".into(),
                ahead: 1,
                landed: false,
                gone: None,
            }),
        ),
    ];
    let mut saved = Marks::new();
    for (pane, item, signal, branch) in marks {
        let mut mark = mark_at();
        mark.pane = pane.into();
        mark.item = item.map(str::to_owned);
        mark.done_turn = signal.is_none().then(|| Turn::of_agent(&agent("working")));
        mark.signal = signal;
        mark.branch = branch;
        saved.insert(key(&mark), mark);
    }
    crate::host_store::put_marks(&ledger, &saved).unwrap();
    let live = [crate::probe::Pane {
        pane_id: "w2:p3".into(),
        ..crate::probe::Pane::default()
    }];
    expire_with(&ledger, &live, keep).unwrap();
    assert_eq!(
        list(&ledger).unwrap().len(),
        4,
        "retention keeps a recent mark"
    );
    expire_with(&ledger, &live, keep + 2).unwrap();
    let mut left: Vec<_> = list(&ledger).unwrap().into_iter().map(|m| m.pane).collect();
    left.sort();
    assert_eq!(left, ["w2:p3", "w2:p4"]);
}

/// A sealed handoff whose child another close settled never reaches `close_mark`, and a mark
/// whose branch was dropped is skipped by every pass. Once their panes are gone, the pass
/// records the missing closure instead of reporting an unproven handoff, and retention
/// expires both, with or without an item. A handoff that can still add something stays.
#[test]
fn handoffs_settled_by_another_close_close_and_expire() {
    let ledger = ledger();
    let shell = Fake::new();
    shell.on("herdr agent list", r#"{"result":{"agents":[]}}"#);
    shell.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
    let reply = crate::items::Reply {
        seq: 11,
        result_id: None,
        text: "Done.".into(),
        captured_ms: 1,
        reported_ms: None,
        done: true,
    };
    for (id, pane, closed_ms, reply) in [
        ("closed", "w2:p1", Some(1), Some(reply.clone())),
        ("open", "w2:p4", None, Some(reply.clone())),
        ("silent", "w2:p5", Some(1), None),
    ] {
        crate::items::record(
            &ledger,
            crate::items::Item {
                id: id.into(),
                kind: "agent".into(),
                host: crate::hosts::LOCAL.into(),
                pane: pane.into(),
                closed_ms,
                reply,
                native_done: true,
                ..Default::default()
            },
        )
        .unwrap();
    }
    let open = Branch {
        repo: "/repo".into(),
        name: "feat/open".into(),
        ahead: 1,
        landed: false,
        gone: None,
    };
    let mut saved = Marks::new();
    for (pane, item, branch) in [
        ("w2:p1", Some("closed"), None),
        ("w2:p2", None, None),
        ("w2:p3", Some("on-the-owners-host"), None),
        ("w2:p4", Some("open"), None),
        ("w2:p5", Some("silent"), None),
        ("w2:p6", None, Some(open)),
    ] {
        let mut mark = mark_at();
        mark.pane = pane.into();
        mark.item = item.map(str::to_owned);
        mark.done_turn = Some(Turn::of_agent(&agent("working")));
        mark.sealed = Some(11);
        mark.native_done = true;
        mark.reply = Some(reply.clone());
        mark.branch = branch;
        saved.insert(key(&mark), mark);
    }
    let mut dropped = mark_at();
    dropped.pane = "w2:p7".into();
    dropped.item = None;
    dropped.marked_ms = 5;
    dropped.dropped_ms = Some(5);
    saved.insert(key(&dropped), dropped);
    crate::host_store::put_marks(&ledger, &saved).unwrap();

    handoff(&ledger, &shell, 5).unwrap();
    let closed = |ledger: &Ledger| {
        let mut panes: Vec<_> = list(ledger)
            .unwrap()
            .into_iter()
            .filter(|mark| mark.closed_ms.is_some())
            .map(|mark| mark.pane)
            .collect();
        panes.sort();
        panes
    };
    assert_eq!(closed(&ledger), ["w2:p1", "w2:p2", "w2:p3"]);
    handoff(&ledger, &shell, 6).unwrap();
    assert!(
        list(&ledger)
            .unwrap()
            .iter()
            .all(|m| m.closed_ms.is_none_or(|at| at == 5))
    );

    let keep = crate::jobs::RECORD_KEEP_MS;
    expire_with(&ledger, &[], 5 + keep).unwrap();
    assert_eq!(
        list(&ledger).unwrap().len(),
        7,
        "retention keeps a recent mark"
    );
    expire_with(&ledger, &[], 6 + keep).unwrap();
    let mut left: Vec<_> = list(&ledger).unwrap().into_iter().map(|m| m.pane).collect();
    left.sort();
    // The closed local item keeps its mark until the item itself expires.
    assert_eq!(left, ["w2:p1", "w2:p4", "w2:p5", "w2:p6"]);
}
