//! Provider policy through public operations, independent of a runtime executor.
use crate::*;

pub(crate) fn context() -> MutationContext {
    MutationContext {
        session_id: "session".to_owned(),
        mutation_id: "mutation".to_owned(),
        repository_id: None,
    }
}
pub(crate) fn request(op: Operation, id: &str) -> Request {
    Request {
        op,
        items: None,
        task: Some(id.to_owned()),
        parent: None,
        contract: None,
        start: None,
        evidence: None,
        description: None,
    }
}
pub(crate) fn execution(id: &str) -> ExecutionRef {
    ExecutionRef {
        executor: "dogsled".to_owned(),
        owner_id: "owner".to_owned(),
        request_id: id.to_owned(),
    }
}
pub(crate) fn pending() -> TodoList {
    let mut list = init(vec!["Build".to_owned()]).unwrap();
    let mut update = request(Operation::Update, "Build");
    update.contract = Some(ContractDraft {
        deliverable: Some("Ship code".to_owned()),
        scope: Some(Scope {
            repository_id: "repo".to_owned(),
            owns: vec!["src/".to_owned()],
            reads: vec![],
            generates: vec![],
        }),
        acceptance: Some(Acceptance::Review {
            artifact: "diff".to_owned(),
            criterion: "reviewed".to_owned(),
        }),
        depends_on: vec![],
        assignment: Some(Assignment::Worker {
            profile: "general".to_owned(),
        }),
    });
    list = apply(list, update, &context()).unwrap().list;
    list.tasks[0]
        .unit
        .as_mut()
        .unwrap()
        .reference
        .contract_entry_id = "entry".to_owned();
    list
}
pub(crate) fn input(list: &TodoList, id: &str) -> ClaimInput {
    ClaimInput {
        expected: list.tasks[0].unit.as_ref().unwrap().reference.clone(),
        execution: execution(id),
    }
}
pub(crate) fn returned(binding: TaskBinding) -> Settlement {
    Settlement::Bound {
        version: 1,
        event_id: "returned-1".to_owned(),
        result: BoundResult::Returned {
            evidence: EvidenceRef {
                execution: binding.execution.clone(),
                result_id: "result".to_owned(),
                summary: "untrusted reply".to_owned(),
            },
        },
        binding,
    }
}

#[test]
fn exact_claim_replay_and_explicit_acceptance() {
    let list = pending();
    let input = input(&list, "first");
    let claimed = claim(list, &input, "session").unwrap();
    let frozen = claimed.list.tasks[0]
        .unit
        .as_ref()
        .unwrap()
        .frozen_export_json
        .clone();
    let replay = claim(claimed.list.clone(), &input, "session").unwrap();
    assert!(!replay.persist, "claim replay does not append");
    assert_eq!(
        frozen,
        replay.list.tasks[0]
            .unit
            .as_ref()
            .unwrap()
            .frozen_export_json,
        "exact frozen bytes"
    );
    assert!(
        claim(
            claimed.list.clone(),
            &ClaimInput {
                execution: execution("other"),
                ..input.clone()
            },
            "session"
        )
        .is_err(),
        "competing execution blocked"
    );
    let mut done = request(Operation::Done, &input.expected.unit_id);
    done.evidence = Some("reviewed diff".to_owned());
    let event = returned(claimed.value.binding);
    let released = settle(claimed.list, &event, "session").unwrap();
    assert_eq!(
        released.list.tasks[0].status,
        Status::InProgress,
        "settlement is not acceptance"
    );
    assert_eq!(
        active(&released.list, "session").unwrap(),
        None,
        "delegated result never activates lead"
    );
    assert!(
        claim(released.list.clone(), &input, "session").is_err(),
        "old execution cannot relaunch"
    );
    let complete = apply(released.list, done, &context()).unwrap();
    assert_eq!(
        complete.list.tasks[0].status,
        Status::Completed,
        "normal explicit review completes"
    );
}

#[test]
fn renew_advances_an_attempted_revision_as_an_unchanged_update() {
    let list = pending();
    let input = input(&list, "first");
    let claimed = claim(list, &input, "session").unwrap();
    let list = settle(claimed.list, &returned(claimed.value.binding), "session")
        .unwrap()
        .list;
    let renewed = renew(
        list.clone(),
        &input.expected.unit_id,
        "session",
        input.expected.revision,
    )
    .unwrap();
    let mut update = request(Operation::Update, &input.expected.unit_id);
    update.contract = Some(list.tasks[0].unit.as_ref().unwrap().draft.clone());
    let updated = apply(list, update, &context()).unwrap();
    assert!(renewed.persist);
    assert_eq!(renewed.list.tasks, updated.list.tasks);
    let unit = renewed.list.tasks[0].unit.as_ref().unwrap();
    assert_eq!(unit.reference.revision, input.expected.revision + 1);
    assert_eq!(unit.reference.contract_entry_id, "");
    assert!(unit.acceptance_evidence.is_none());
}

#[test]
fn renew_refuses_held_and_closed_units() {
    let list = pending();
    let input = input(&list, "held-request");
    let unit_id = &input.expected.unit_id;
    let rev = input.expected.revision;
    let claimed = claim(list, &input, "session").unwrap();
    assert_eq!(
        renew(claimed.list.clone(), unit_id, "session", rev)
            .unwrap_err()
            .to_string(),
        "UNIT_ALREADY_BOUND: request held-request holds the contract"
    );
    for op in [Operation::Done, Operation::Drop] {
        let mut close = request(op, unit_id);
        close.evidence = matches!(op, Operation::Done).then(|| "reviewed diff".to_owned());
        let closed = apply(claimed.list.clone(), close, &context()).unwrap().list;
        assert_eq!(
            renew(closed, unit_id, "session", rev)
                .unwrap_err()
                .to_string(),
            "UNIT_FROZEN: add a follow-up unit"
        );
    }
}

#[test]
fn renew_advances_an_unclaimed_attempt_but_not_its_unused_successor() {
    let list = pending();
    let origin = input(&list, "unclaimed").expected;
    let renewed = renew(list, &origin.unit_id, "session", origin.revision).unwrap();
    assert!(renewed.persist);
    assert_eq!(
        renewed.list.tasks[0]
            .unit
            .as_ref()
            .unwrap()
            .reference
            .revision,
        origin.revision + 1
    );
    let again = renew(
        renewed.list.clone(),
        &origin.unit_id,
        "session",
        origin.revision,
    )
    .unwrap();
    assert!(!again.persist);
    assert_eq!(again.list.tasks, renewed.list.tasks);
    assert_eq!(
        renew(again.list, &origin.unit_id, "session", origin.revision + 2)
            .unwrap_err()
            .to_string(),
        "STALE_ORIGIN: invalid attempted revision"
    );
}

fn scoped_worker(content: &str, path: &str, generated: bool) -> Item {
    let mut contract = pending().tasks[0].unit.as_ref().unwrap().draft.clone();
    contract.scope = Some(Scope {
        repository_id: "repo".to_owned(),
        owns: if generated {
            vec![]
        } else {
            vec![path.to_owned()]
        },
        reads: vec![],
        generates: if generated {
            vec![path.to_owned()]
        } else {
            vec![]
        },
    });
    Item::Draft(Box::new(DraftItem {
        content: content.to_owned(),
        description: None,
        key: None,
        contract,
    }))
}

#[test]
fn held_workers_allow_equal_and_prefix_owned_and_generated_scopes() {
    for (left, right) in [
        ("src/", "src/"),
        ("src/", "src/file.rs"),
        ("src/file.rs", "src/"),
    ] {
        for (left_generated, right_generated) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let mut init = request(Operation::Init, "");
            init.task = None;
            init.items = Some(vec![
                scoped_worker("First", left, left_generated),
                scoped_worker("Second", right, right_generated),
            ]);
            let mut list = apply(TodoList::default(), init, &context()).unwrap().list;
            for task in &mut list.tasks {
                task.unit.as_mut().unwrap().reference.contract_entry_id = "entry".to_owned();
            }
            let first = claim(list.clone(), &input(&list, "first"), "session").unwrap();
            let frozen = first.list.tasks[0].unit.as_ref().unwrap().clone();
            let expected = first.list.tasks[1].unit.as_ref().unwrap().reference.clone();
            let second = claim(
                first.list,
                &ClaimInput {
                    expected,
                    execution: execution("second"),
                },
                "session",
            )
            .unwrap();
            assert!(second.persist, "overlapping claim is persisted");
            assert_eq!(second.list.tasks[0].unit.as_ref(), Some(&frozen));
            assert_eq!(
                second.list.tasks[1].unit.as_ref().unwrap().binding.as_ref(),
                Some(&second.value.binding),
                "both worker bindings remain held"
            );
            assert_eq!(active(&second.list, "session").unwrap(), None);
        }
    }
}

#[test]
fn local_work_can_overlap_a_held_worker_without_changing_its_binding() {
    let list = pending();
    let held = claim(list.clone(), &input(&list, "worker"), "session").unwrap();
    let frozen = held.list.tasks[0].unit.as_ref().unwrap().clone();
    let mut local = frozen.draft.clone();
    local.assignment = Some(Assignment::Self_);
    let mut append = request(Operation::Append, "");
    append.task = None;
    append.items = Some(vec![Item::Draft(Box::new(DraftItem {
        content: "Local".to_owned(),
        description: None,
        key: Some("local".to_owned()),
        contract: local,
    }))]);
    append.start = Some("local".to_owned());
    let started = apply(held.list, append, &context()).unwrap().list;
    assert_eq!(started.tasks[0].unit.as_ref(), Some(&frozen));
    assert_eq!(started.tasks[1].status, Status::InProgress);
    assert_eq!(
        active(&started, "session").unwrap().unwrap().r#ref,
        started.tasks[1].unit.as_ref().unwrap().reference
    );
}

#[test]
fn duplicate_event_cannot_clear_a_new_binding() {
    let list = pending();
    let first = claim(list.clone(), &input(&list, "first"), "session").unwrap();
    let event = returned(first.value.binding);
    let returned = settle(first.list, &event, "session").unwrap();
    let unit = returned.list.tasks[0].unit.as_ref().unwrap();
    let mut update = request(Operation::Update, &unit.reference.unit_id);
    update.contract = Some(unit.draft.clone());
    let mut revised = apply(returned.list, update, &context()).unwrap().list;
    revised.tasks[0]
        .unit
        .as_mut()
        .unwrap()
        .reference
        .contract_entry_id = "next-entry".to_owned();
    let next = claim(revised.clone(), &input(&revised, "next"), "session").unwrap();
    let duplicate = settle(next.list.clone(), &event, "session").unwrap();
    assert!(
        !duplicate.value.applied,
        "durable event identity deduplicates old revision"
    );
    assert_eq!(duplicate.list, next.list, "new binding untouched");
    let mut stale = event;
    if let Settlement::Bound { event_id, .. } = &mut stale {
        *event_id = "unknown-old".to_owned();
    }
    assert!(
        settle(next.list, &stale, "session").is_err(),
        "unseen stale revision rejected"
    );
}

#[test]
fn not_started_uses_origin_execution_without_digest() {
    let list = pending();
    let input = input(&list, "first");
    let event = Settlement::NotStarted {
        version: 1,
        event_id: "abandoned".to_owned(),
        origin: input.expected.clone(),
        execution: input.execution.clone(),
        result: UnstartedResult::NotStarted {
            reason: "never committed".to_owned(),
        },
    };
    assert!(
        !settle(list.clone(), &event, "session")
            .unwrap()
            .value
            .applied,
        "unclaimed origin is no-op"
    );
    let claimed = claim(list, &input, "session").unwrap();
    assert!(
        settle(claimed.list.clone(), &event, "other-session").is_err(),
        "inactive origin holds binding"
    );
    let released = settle(claimed.list, &event, "session").unwrap();
    assert_eq!(
        released.list.tasks[0].status,
        Status::Pending,
        "abandonment returns pending"
    );
    assert!(
        released.list.tasks[0]
            .unit
            .as_ref()
            .unwrap()
            .binding
            .is_none(),
        "matching hold released"
    );
    assert!(
        !settle(released.list, &event, "session")
            .unwrap()
            .value
            .applied,
        "duplicate no-op"
    );
}

#[test]
fn protected_calls_and_held_workers_cannot_be_replaced() {
    let list = pending();
    let claimed = claim(list.clone(), &input(&list, "first"), "session").unwrap();
    let id = &claimed.value.binding.contract.unit_id;
    assert!(
        apply(
            claimed.list.clone(),
            Request {
                task: None,
                ..request(Operation::Drop, id)
            },
            &context()
        )
        .is_err(),
        "untargeted drop cannot release a held unit"
    );
    let mut init = request(Operation::Init, id);
    init.task = None;
    init.items = Some(vec![Item::Text("Replacement".to_owned())]);
    assert!(
        apply(claimed.list.clone(), init, &context()).is_err(),
        "held init rejected"
    );
    assert!(
        protect(
            &claimed.list,
            &TodoList::default(),
            &[claimed.value.binding.contract]
        )
        .is_err(),
        "lease protects replacement"
    );
}

#[test]
fn shared_unicode_canonical_fixtures_are_byte_exact() {
    let fixtures: serde_json::Value =
        serde_json::from_str(include_str!("../tests/fixtures/unit-exports.json")).unwrap();
    for fixture in fixtures.as_array().unwrap() {
        let canonical = fixture["canonical"].as_str().unwrap();
        let data: ExportData = serde_json::from_str(canonical).unwrap();
        assert_eq!(
            data.canonical().unwrap(),
            canonical,
            "fixed schema order and escaping"
        );
        assert_eq!(
            export_digest(canonical).unwrap(),
            fixture["digest"].as_str().unwrap(),
            "independently verified digest"
        );
    }
}

#[test]
fn held_child_blocks_parent_cascade_and_keeps_explicit_parent_review() {
    let list = pending();
    let child = list.tasks[0].clone();
    let mut parent = init(vec!["Outcome".to_owned()]).unwrap();
    parent.tasks[0].subtasks.push(Subtask {
        content: child.content,
        description: child.description,
        status: child.status,
        unit: child.unit,
    });
    let unit = parent.tasks[0].subtasks[0].unit.as_ref().unwrap();
    let input = ClaimInput {
        expected: unit.reference.clone(),
        execution: execution("child"),
    };
    let claimed = claim(parent, &input, "session").unwrap();
    assert!(
        apply(
            claimed.list.clone(),
            Request {
                task: None,
                ..request(Operation::Drop, "Outcome")
            },
            &MutationContext {
                mutation_id: "migrate".to_owned(),
                ..context()
            }
        )
        .is_err(),
        "untargeted drop cannot cascade into a held child"
    );
    let released = settle(claimed.list, &returned(claimed.value.binding), "session").unwrap();
    let mut done = request(Operation::Done, &input.expected.unit_id);
    done.evidence = Some("reviewed child".to_owned());
    let completed = apply(
        released.list,
        done,
        &MutationContext {
            session_id: "session".to_owned(),
            mutation_id: "review".to_owned(),
            repository_id: None,
        },
    )
    .unwrap()
    .list;
    assert_eq!(
        completed.tasks[0].status,
        Status::InProgress,
        "parent needs explicit review"
    );
}

#[test]
fn strict_settlement_rejects_unknown_fields() {
    let list = pending();
    let input = input(&list, "first");
    let event = Settlement::NotStarted {
        version: 1,
        event_id: "event".to_owned(),
        origin: input.expected,
        execution: input.execution,
        result: UnstartedResult::NotStarted {
            reason: "not committed".to_owned(),
        },
    };
    let mut json = serde_json::to_value(event).unwrap();
    json["extra"] = serde_json::json!(true);
    assert!(
        parse_settlement(&json.to_string()).is_err(),
        "wire rejects unknown fields"
    );
}
