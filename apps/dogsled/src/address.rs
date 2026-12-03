//! Resolve durable request and ticket addresses on the issuing host.

use crate::{error::Result, launch, ledger::Ledger, store, tables};

pub(crate) fn request_id(ledger: &Ledger, target: &str) -> Result<Option<String>> {
    let id = store::read(ledger, |tx| {
        if tables::item(tx, target)?.is_some() || tables::queued_request(tx, target)? {
            return Ok(Some(target.to_owned()));
        }
        Ok(tables::ticket(tx, target)?.map(|ticket| ticket.request.id))
    })?;
    if id.is_some() {
        return Ok(id);
    }
    Ok(launch::retained_job(ledger, target)?.map(|job| job.id))
}
