//! Provider release survives snapshot persistence and retries of the original transitions.
use crate::provider_tests::{context, input, pending, request, returned};
use crate::*;

fn claimed(id: &str) -> ClaimChange {
    let list = pending();
    let claim_input = input(&list, id);
    claim(list, &claim_input, "session").unwrap()
}

fn stopped(binding: TaskBinding) -> Settlement {
    Settlement::Bound {
        version: 1,
        event_id: "stopped-1".to_owned(),
        binding,
        result: BoundResult::Stopped {
            evidence: None,
            reason: "worker stopped".to_owned(),
        },
    }
}

fn marker(binding: &TaskBinding, disposition: ReleaseDisposition) -> ReleaseMarker {
    ReleaseMarker {
        unit: binding.contract.clone(),
        execution: binding.execution.clone(),
        binding: binding.clone(),
        disposition,
        acknowledged: false,
    }
}

#[test]
fn bound_settlement_records_exactly_one_release() {
    let returned: fn(TaskBinding) -> Settlement = returned;
    let events = [
        (returned, ReleaseDisposition::Returned),
        (stopped, ReleaseDisposition::Stopped),
    ];
    for (event, disposition) in events {
        let ClaimChange { list, value, .. } = claimed("first");
        let event = event(value.binding.clone());
        let change = settle(list, &event, "session").unwrap();
        assert!(change.persist);
        assert!(
            change.list.tasks[0]
                .unit
                .as_ref()
                .unwrap()
                .binding
                .is_none()
        );
        assert_eq!(
            releasable(&change.list),
            [marker(&value.binding, disposition)]
        );
        let replay = settle(change.list.clone(), &event, "session").unwrap();
        assert!(!replay.persist);
        assert_eq!(replay.list, change.list);
    }
}

#[test]
fn explicit_close_records_exactly_one_release() {
    for (op, disposition) in [
        (Operation::Done, ReleaseDisposition::Done),
        (Operation::Drop, ReleaseDisposition::Dropped),
    ] {
        let ClaimChange { list, value, .. } = claimed("first");
        let close = Request {
            evidence: matches!(op, Operation::Done).then(|| "reviewed".to_owned()),
            ..request(op, &value.binding.contract.unit_id)
        };
        let change = apply(list, close.clone(), &context()).unwrap();
        assert!(change.persist);
        assert!(
            change.list.tasks[0]
                .unit
                .as_ref()
                .unwrap()
                .binding
                .is_none()
        );
        assert_eq!(
            releasable(&change.list),
            [marker(&value.binding, disposition)]
        );
        let replay = apply(change.list.clone(), close, &context()).unwrap();
        assert_eq!(replay.list, change.list);
    }
}

fn reopen(list: &TodoList) -> TodoList {
    serde_json::from_str(&serde_json::to_string(list).unwrap()).unwrap()
}

#[test]
fn release_survives_new_revision_snapshot_and_exact_acknowledgement() {
    let ClaimChange { list, value, .. } = claimed("first");
    let first = value.binding;
    let list = settle(list, &stopped(first.clone()), "session")
        .unwrap()
        .list;
    let mut update = request(Operation::Update, &first.contract.unit_id);
    update.contract = list.tasks[0].unit.as_ref().map(|unit| unit.draft.clone());
    let mut list = apply(list, update, &context()).unwrap().list;
    list.tasks[0]
        .unit
        .as_mut()
        .unwrap()
        .reference
        .contract_entry_id = "later-entry".to_owned();
    let claim_input = input(&list, "second");
    let ClaimChange { list, value, .. } = claim(list, &claim_input, "session").unwrap();
    let second = value.binding;
    let list = settle(list, &returned(second.clone()), "session")
        .unwrap()
        .list;
    let mut restored = reopen(&list);
    assert_eq!(
        releasable(&restored),
        [
            marker(&first, ReleaseDisposition::Stopped),
            marker(&second, ReleaseDisposition::Returned)
        ]
    );

    let mut changed = first.clone();
    changed.export_digest.push('!');
    assert_eq!(
        acknowledge_release(&mut restored, &first.execution, &changed).unwrap_err(),
        TodoError::Contract("BINDING_MISMATCH: recorded release binding differs".to_owned())
    );
    assert_eq!(
        acknowledge_release(&mut restored, &second.execution, &first).unwrap_err(),
        TodoError::Contract("BINDING_MISMATCH: release execution differs".to_owned())
    );
    assert_eq!(restored, list, "refusals preserve the snapshot");
    assert!(acknowledge_release(&mut restored, &first.execution, &first).unwrap());
    let mut reopened = reopen(&restored);
    assert_eq!(
        releasable(&reopened),
        [marker(&second, ReleaseDisposition::Returned)]
    );
    assert!(!acknowledge_release(&mut reopened, &first.execution, &first).unwrap());
    assert_eq!(reopened, restored);
}

#[test]
fn old_snapshot_without_release_markers_loads_without_inventing_one() {
    let ClaimChange { list, value, .. } = claimed("first");
    let list = settle(list, &returned(value.binding), "session")
        .unwrap()
        .list;
    let mut old = serde_json::to_value(list).unwrap();
    old["tasks"][0]["unit"]
        .as_object_mut()
        .unwrap()
        .remove("releaseMarkers")
        .unwrap();
    let old: TodoList = serde_json::from_value(old).unwrap();
    assert_eq!(releasable(&old), []);
}

#[test]
fn a_binding_the_old_provider_gave_up_is_adopted_once() {
    // An old snapshot: the binding was cleared before markers existed.
    let ClaimChange { list, value, .. } = claimed("first");
    let binding = value.binding;
    let held = list.clone();
    let list = settle(list, &returned(binding.clone()), "session")
        .unwrap()
        .list;
    let mut old = serde_json::to_value(list).unwrap();
    old["tasks"][0]["unit"]
        .as_object_mut()
        .unwrap()
        .remove("releaseMarkers")
        .unwrap();
    let mut old: TodoList = serde_json::from_value(old).unwrap();
    assert!(adopt_release(&mut old, &binding).unwrap());
    assert_eq!(
        releasable(&old),
        [marker(&binding, ReleaseDisposition::Returned)]
    );
    // A replay records nothing.
    let adopted = old.clone();
    assert!(!adopt_release(&mut old, &binding).unwrap());
    assert_eq!(old, adopted);

    // The unit still holds the binding: the provider has not given it up.
    let mut still = held;
    assert!(!adopt_release(&mut still, &binding).unwrap());
    assert_eq!(releasable(&still), []);

    // A unit the list does not hold proves nothing.
    let mut other = binding.clone();
    other.contract.unit_id = "missing".to_owned();
    assert!(adopt_release(&mut old, &other).is_err());
    assert_eq!(old, adopted);
}

#[test]
fn an_adopted_release_takes_the_disposition_of_the_closed_unit() {
    for (op, disposition) in [
        (Operation::Done, ReleaseDisposition::Done),
        (Operation::Drop, ReleaseDisposition::Dropped),
    ] {
        let ClaimChange { list, value, .. } = claimed("first");
        let close = Request {
            evidence: matches!(op, Operation::Done).then(|| "reviewed".to_owned()),
            ..request(op, &value.binding.contract.unit_id)
        };
        let mut list = apply(list, close, &context()).unwrap().list;
        list.tasks[0].unit.as_mut().unwrap().release_markers.clear();
        assert!(adopt_release(&mut list, &value.binding).unwrap());
        assert_eq!(releasable(&list), [marker(&value.binding, disposition)]);
    }
}
