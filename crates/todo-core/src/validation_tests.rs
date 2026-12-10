//! Validation of tasks and operation requests.
use crate::{
    ContractDraft, MutationContext, Status, Task, TodoList, Unit, apply, validate, validate_task,
};
use serde_json::json;

fn task() -> Task {
    Task {
        content: "Build".to_owned(),
        description: Some("Recorded detail".to_owned()),
        status: Status::Pending,
        subtasks: vec![],
        unit: Some(Unit::new(
            &MutationContext {
                session_id: "session".to_owned(),
                mutation_id: "task-validation".to_owned(),
                repository_id: None,
            },
            0,
            ContractDraft::default(),
        )),
    }
}

#[test]
fn task_validation_defers_dependencies_and_identity_uniqueness() {
    let mut task = task();
    task.unit.as_mut().unwrap().draft.depends_on = vec!["another-task".to_owned()];
    validate_task(&task).unwrap();
    assert!(
        validate(&TodoList {
            tasks: vec![task.clone()]
        })
        .unwrap_err()
        .to_string()
        .contains("UNIT_NOT_FOUND")
    );
    task.unit.as_mut().unwrap().draft.depends_on.clear();
    validate_task(&task).unwrap();
    assert!(
        validate(&TodoList {
            tasks: vec![
                task.clone(),
                Task {
                    content: "Other".to_owned(),
                    ..task
                }
            ]
        })
        .unwrap_err()
        .to_string()
        .contains("INVALID_IDENTITY")
    );
}

#[test]
fn task_validation_checks_labels_identity_scope_and_activation() {
    let original = task();
    for malformed in 0..4 {
        let mut changed = original.clone();
        match malformed {
            0 => changed.content.clear(),
            1 => changed.unit.as_mut().unwrap().reference.revision = 0,
            2 => changed.unit.as_mut().unwrap().draft.deliverable = Some(String::new()),
            _ => changed.unit.as_mut().unwrap().local_session_id = Some("session".to_owned()),
        }
        assert!(validate_task(&changed).is_err(), "case {malformed}");
        assert!(
            validate(&TodoList {
                tasks: vec![changed]
            })
            .is_err()
        );
    }
    validate_task(&original).unwrap();
}

#[test]
fn invalid_scope_names_the_path_and_examples() {
    let mut task = task();
    task.unit.as_mut().unwrap().draft.scope = Some(crate::Scope {
        repository_id: "org/repo".to_owned(),
        owns: vec![".".to_owned()],
        reads: vec![],
        generates: vec![],
    });
    assert_eq!(
        validate_task(&task).unwrap_err().to_string(),
        "INVALID_SCOPE: rejected \".\". Use a repository-relative path like src/ or pi/index.ts."
    );
}

#[test]
fn task_validation_rejects_a_binding_without_its_frozen_export() {
    let mut task = task();
    let unit = task.unit.as_mut().unwrap();
    unit.binding = Some(crate::TaskBinding {
        contract: unit.reference.clone(),
        execution: crate::ExecutionRef {
            executor: "dogsled".to_owned(),
            owner_id: "owner".to_owned(),
            request_id: "request".to_owned(),
        },
        export_digest: "digest".to_owned(),
    });
    assert!(
        validate_task(&task)
            .unwrap_err()
            .to_string()
            .contains("BINDING_MISMATCH: missing frozen export")
    );
}

#[test]
fn invalid_operation_arguments_name_the_refused_field() {
    let context = MutationContext {
        session_id: "session".to_owned(),
        mutation_id: "request-validation".to_owned(),
        repository_id: None,
    };
    for (request, expected) in [
        (
            json!({"op": "append", "items": ["Build"], "description": "Detail"}),
            "Top-level description and contract are accepted only by update",
        ),
        (
            json!({"op": "start", "task": "Build", "contract": {}}),
            "Top-level description and contract are accepted only by update",
        ),
        (
            json!({"op": "drop", "task": "Build", "evidence": "Passed"}),
            "evidence is accepted only by done",
        ),
        (
            json!({"op": "start", "task": "Build", "items": ["Test"]}),
            "items are accepted only by init and append",
        ),
        (
            json!({"op": "init", "task": "Build", "items": ["Test"]}),
            "task is accepted only by start, update, done, and drop",
        ),
        (
            json!({"op": "view", "parent": "Ship"}),
            "parent is accepted only by append, start, update, done, and drop",
        ),
        (
            json!({"op": "start", "task": "Build", "start": "Test"}),
            "The start field is accepted only by init, append, and update",
        ),
        (json!({"op": "start"}), "start and update require task"),
        (
            json!({"op": "done", "parent": "Ship"}),
            "done and drop require task when parent is set",
        ),
    ] {
        let error = apply(
            TodoList::default(),
            serde_json::from_value(request.clone()).unwrap(),
            &context,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), expected, "{request}");
    }
}

#[test]
fn appending_an_outcome_under_a_parent_reports_the_children_refusal() {
    let context = MutationContext {
        session_id: "session".to_owned(),
        mutation_id: "nested-outcome".to_owned(),
        repository_id: None,
    };
    let list = apply(
        TodoList::default(),
        serde_json::from_value(json!({"op": "init", "items": ["Ship"]})).unwrap(),
        &context,
    )
    .unwrap()
    .list;
    let ship = &list.tasks[0].unit.as_ref().unwrap().reference.unit_id;
    let request = json!({"op": "append", "parent": ship, "items": [
        {"content": "Build", "subtasks": ["Test"]}
    ]});
    let error = apply(list, serde_json::from_value(request).unwrap(), &context).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Invalid arguments for todo operation; children accept string items only"
    );
}

#[test]
fn deserialization_checks_status_description_and_shape() {
    for value in [
        serde_json::json!({"content":"Build", "status":"lost"}),
        serde_json::json!({"content":"Build", "status":"pending", "description":17}),
        serde_json::json!({"content":"Build", "status":"pending", "unknown":true}),
    ] {
        serde_json::from_value::<Task>(value).unwrap_err();
    }
}
