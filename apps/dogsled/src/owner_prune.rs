//! The owner's close of a vanished owner pane releases the tasks that the pane dispatched.
//!
//! Only a task's owner pane is its provider, and only the provider releases the task's
//! references on its host. A session that is not a lead, or a lead closed without its prune,
//! leaves its tasks with no provider once its pane is gone. `dogsled close PANE` from a
//! terminal that runs no agent accepts such a pane: the pane is gone, no open lead or child
//! names it, and it still owns queued launches or unsettled tasks. The close records the
//! prune and cancels the pane's queued launches. Each pass of the children sweep then
//! releases and settles each task that the pane dispatched before the close, as its provider
//! would, once the task's host has terminal evidence. A task that a later session in a reused pane ID
//! dispatches is not touched. A pane that disappears without a close releases nothing.

use serde::Serialize;

use crate::error::Result;
use crate::hosts::Fleet;
use crate::ledger::{Ledger, now_ms};
use crate::rows::{integer, text};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS owner_prunes (
    pane TEXT PRIMARY KEY,
    requested_ms INTEGER NOT NULL CHECK (requested_ms >= 0),
    detail TEXT,
    finished_ms INTEGER CHECK (finished_ms >= 0)
) STRICT;
";

/// What the owner's close of a vanished pane did at once. The children sweep releases the
/// rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Released {
    pub owner: String,
    /// Queued launches whose admission is now prohibited.
    pub cancelled: Vec<String>,
    /// Launched tasks that the sweep releases and settles once their hosts have terminal
    /// evidence.
    pub tasks: usize,
}

impl Released {
    /// The summary for a close line, such as `releasing the tasks of owner w1:p1: 2 tasks,
    /// 1 queued launch cancelled`.
    pub fn summary(&self) -> String {
        let count =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        format!(
            "releasing the tasks of owner {}: {}, {} cancelled",
            self.owner,
            count(self.tasks, "task", "tasks"),
            count(self.cancelled.len(), "queued launch", "queued launches"),
        )
    }
}

/// One recorded prune, with what it last left.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    pane: String,
    requested_ms: u64,
    detail: Option<String>,
}

/// Whether `pane` still owns a queued launch or a launched task that it made up to `until`
/// and that is not released and settled.
pub(crate) fn owns(ledger: &Ledger, pane: &str, until: u64) -> Result<bool> {
    Ok(!queued(ledger, pane, until)?.is_empty()
        || crate::unit_request::unsettled_count(ledger, pane, until)? > 0)
}

/// The owner's close of the vanished `pane`: record the prune, cancel the pane's queued
/// launches, and wake the sweep, which releases its tasks.
pub(crate) fn close(ledger: &Ledger, pane: &str) -> Result<Released> {
    let now = now_ms();
    request(ledger, pane, now)?;
    let (cancelled, _) = cancel(ledger, pane, now)?;
    let released = Released {
        owner: pane.to_owned(),
        cancelled,
        tasks: crate::unit_request::unsettled_count(ledger, pane, now)?,
    };
    if let Err(error) = crate::sweep::wake(ledger) {
        eprintln!(
            "dogsled: the service will release the tasks of owner {pane} on its next pass: {error}"
        );
    }
    Ok(released)
}

/// Record the owner's prune. A repeated close also covers the tasks dispatched since the
/// first, and runs the prune again.
fn request(ledger: &Ledger, pane: &str, now: u64) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "INSERT INTO owner_prunes (pane, requested_ms) VALUES (?1, ?2)
             ON CONFLICT (pane) DO UPDATE SET
                 requested_ms = max(requested_ms, excluded.requested_ms),
                 detail = NULL, finished_ms = NULL",
            rusqlite::params![pane, integer(now)?],
        )?;
        Ok(())
    })
}

fn pending(ledger: &Ledger) -> Result<Vec<Pending>> {
    prunes(ledger, false)
}

fn prunes(ledger: &Ledger, finished: bool) -> Result<Vec<Pending>> {
    crate::store::read(ledger, |tx| {
        let mut query = tx.prepare_cached(if finished {
            "SELECT pane, requested_ms, detail FROM owner_prunes WHERE finished_ms IS NOT NULL ORDER BY requested_ms, pane"
        } else {
            "SELECT pane, requested_ms, detail FROM owner_prunes WHERE finished_ms IS NULL ORDER BY requested_ms, pane"
        })?;
        let mut rows = query.query([])?;
        let mut prunes = Vec::new();
        while let Some(row) = rows.next()? {
            let requested: i64 = row.get("requested_ms")?;
            prunes.push(Pending {
                pane: row.get("pane")?,
                requested_ms: u64::try_from(requested).unwrap_or_default(),
                detail: text(row, "detail")?,
            });
        }
        Ok(prunes)
    })
}

/// Save what a finished prune's tasks still wait for. The prune stays finished.
fn tasks_left(ledger: &Ledger, prune: &Pending, detail: Option<&str>) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "UPDATE owner_prunes SET detail = ?3
             WHERE pane = ?1 AND requested_ms = ?2 AND finished_ms IS NOT NULL",
            rusqlite::params![prune.pane, integer(prune.requested_ms)?, detail],
        )?;
        Ok(())
    })
}

/// Save this pass's outcome. A close that came during the pass keeps its prune pending.
fn settled(ledger: &Ledger, prune: &Pending, detail: Option<&str>, now: u64) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "UPDATE owner_prunes SET detail = ?3, finished_ms = ?4
             WHERE pane = ?1 AND requested_ms = ?2",
            rusqlite::params![
                prune.pane,
                integer(prune.requested_ms)?,
                detail,
                detail.is_none().then(|| integer(now)).transpose()?
            ],
        )?;
        Ok(())
    })
}

/// The recorded prune of an owner pane: whether it finished, and what is left.
#[cfg(test)]
pub(crate) fn state(ledger: &Ledger, pane: &str) -> Result<Option<(bool, Option<String>)>> {
    use rusqlite::OptionalExtension as _;
    crate::store::read(ledger, |tx| {
        Ok(tx
            .query_row(
                "SELECT finished_ms IS NOT NULL, detail FROM owner_prunes WHERE pane = ?1",
                [pane],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    })
}

/// Release the tasks of each owner pane that the owner closed. A prune finishes when nothing
/// is left.
pub(crate) fn pass(fleet: &Fleet<'_>, now: u64) -> Result<()> {
    for prune in pending(fleet.ledger)? {
        let (_, mut left) = cancel(fleet.ledger, &prune.pane, prune.requested_ms)?;
        left.extend(crate::unit_request::release_closed_owner(
            fleet,
            &prune.pane,
            0,
            prune.requested_ms,
        )?);
        let detail = (!left.is_empty()).then(|| left.join("; "));
        if detail.is_some() && detail != prune.detail {
            eprintln!(
                "dogsled sweep: release the tasks of owner {}: {}",
                prune.pane,
                detail.as_deref().unwrap_or_default()
            );
        }
        settled(fleet.ledger, &prune, detail.as_deref(), now)?;
    }
    settle_finished(fleet)
}

/// A finished prune can still leave a task unsettled: an older service that ran on the same
/// store after an update counted only unreleased tasks. Each pass releases and settles such
/// a task. The rest of the prune stays finished.
fn settle_finished(fleet: &Fleet<'_>) -> Result<()> {
    let unsettled = crate::admissions::unsettled_unit_owners(fleet.ledger)?;
    if unsettled.is_empty() {
        return Ok(());
    }
    for prune in prunes(fleet.ledger, true)? {
        if !unsettled.contains(&prune.pane) {
            continue;
        }
        let left =
            crate::unit_request::release_closed_owner(fleet, &prune.pane, 0, prune.requested_ms)?;
        let detail = (!left.is_empty()).then(|| left.join("; "));
        if detail != prune.detail {
            if let Some(detail) = &detail {
                eprintln!(
                    "dogsled sweep: release the tasks of owner {}: {detail}",
                    prune.pane
                );
            }
            tasks_left(fleet.ledger, &prune, detail.as_deref())?;
        }
    }
    Ok(())
}

/// The queued launches that `pane` made up to `until`.
fn queued(ledger: &Ledger, pane: &str, until: u64) -> Result<Vec<String>> {
    Ok(crate::work::queue(ledger)?
        .into_iter()
        .filter(|ticket| {
            matches!(ticket.state.as_str(), "pending" | "admitting")
                && ticket.request.owner == pane
                && ticket.created_ms <= until
        })
        .map(|ticket| ticket.id)
        .collect())
}

/// Prohibit the admission of each queued launch that `pane` made up to `until`. Returns the
/// cancelled tickets and the reasons for tickets still queued.
fn cancel(ledger: &Ledger, pane: &str, until: u64) -> Result<(Vec<String>, Vec<String>)> {
    let mut cancelled = Vec::new();
    let mut left = Vec::new();
    for id in queued(ledger, pane, until)? {
        match crate::work::cancel(ledger, &id) {
            Ok(_) => cancelled.push(id),
            Err(error) => left.push(format!("queued {id}: {error}")),
        }
    }
    Ok((cancelled, left))
}
