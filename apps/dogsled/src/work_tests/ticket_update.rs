use super::*;

#[test]
fn update_ticket_noop_leaves_store_total_changes_unchanged() -> Result<()> {
    let ledger = Ledger::temporary();
    let validity = jobs::origin_validity(&ledger)?;
    let request = Request {
        id: "target".into(),
        validity: Some(validity),
        action: Action::Place,
        host: None,
        branch: None,
        base: None,
        cwd: "/".into(),
        repository: None,
        workspace: None,
        workspace_name: None,
        owner: "owner".into(),
        owner_host: None,
    };
    let unrelated = Request {
        id: "unrelated".into(),
        ..request.clone()
    };
    for id in [&request.id, &unrelated.id] {
        jobs::record_request_validity(&ledger, id, Some(validity))?;
    }
    let id = enqueue(&ledger, request, false, validity.created_ms)?;
    enqueue(&ledger, unrelated, false, validity.created_ms)?;
    crate::store::write(&ledger, |tx| {
        tx.execute(
            "UPDATE tickets SET retry_attempts = -1 WHERE request_id = 'unrelated'",
            [],
        )?;
        Ok(())
    })?;
    // The clock is already recorded, so this measures the normal path, not clock bootstrap.
    let total_changes = || crate::store::read(&ledger, |tx| Ok(tx.total_changes()));
    let before = total_changes()?;
    let ticket = update_ticket(&ledger, &id, |_| {})?;
    assert_eq!(ticket.id, id);
    assert_eq!(total_changes()?, before);
    Ok(())
}
