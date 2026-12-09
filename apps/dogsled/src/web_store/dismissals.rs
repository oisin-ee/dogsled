//! Durable acknowledgements of derived Needs you occurrences on the owner’s serve.

use std::collections::BTreeSet;

use dogsled_contract::inbox::{InboxItem, InboxKind, NeedDismissal};

use crate::error::{Error, Result};
use crate::ledger::Ledger;

/// An acknowledgement outlives any occurrence it can match; older rows are pruned.
const RETAIN_MS: u64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug)]
pub(crate) struct Dismissals(BTreeSet<(String, String, String, String)>);

impl Dismissals {
    pub(crate) fn contains(&self, item: &InboxItem) -> bool {
        let (Some(kind), Some(occurrence)) = (kind(item.kind), &item.occurrence) else {
            return false;
        };
        self.0.contains(&(
            kind.into(),
            item.host.clone(),
            item.id.clone(),
            occurrence.clone(),
        ))
    }
}

fn kind(kind: InboxKind) -> Option<&'static str> {
    match kind {
        InboxKind::Blocked => Some("blocked"),
        InboxKind::UnseenWorker => Some("unseen_worker"),
        InboxKind::Ask | InboxKind::Prompt | InboxKind::Question | InboxKind::Review => None,
    }
}

pub(crate) fn dismissible(body: &NeedDismissal) -> bool {
    kind(body.kind).is_some()
        && !body.host.trim().is_empty()
        && !body.id.trim().is_empty()
        && !body.occurrence.trim().is_empty()
}

pub(crate) fn acknowledge(ledger: &Ledger, body: &NeedDismissal) -> Result<()> {
    let kind = kind(body.kind).ok_or_else(|| Error::Invalid("not a derived item".into()))?;
    let now = crate::ledger::now_ms();
    crate::store::write(ledger, |tx| {
        tx.execute(
            "DELETE FROM owner_dismissals WHERE dismissed_ms < ?1",
            [crate::rows::integer(now.saturating_sub(RETAIN_MS))?],
        )?;
        tx.execute(
            "INSERT INTO owner_dismissals(kind, host, key, occurrence, dismissed_ms)
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO NOTHING",
            rusqlite::params![
                kind,
                body.host,
                body.id,
                body.occurrence,
                crate::rows::integer(now)?
            ],
        )?;
        Ok(())
    })
}

pub(crate) fn load(ledger: &Ledger) -> Result<Dismissals> {
    crate::store::read(ledger, |tx| {
        let mut statement =
            tx.prepare("SELECT kind, host, key, occurrence FROM owner_dismissals")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        Ok(Dismissals(rows.collect::<rusqlite::Result<_>>()?))
    })
}
