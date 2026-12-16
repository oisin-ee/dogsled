//! The owner's close of a lead closes and prunes all of the lead's work.
//!
//! Only the owner's close prunes: the portal's Close, the sidebar, and `dogsled close` from a
//! terminal that runs no agent. That close records the prune, closes the lead's pane first
//! so that the lead cannot start new work, and cancels the lead's queued work. Each pass of
//! the children sweep then settles the rest, on every host. It closes each child whose turn
//! has ended, saving uncommitted work as a pinned recovery, and drops each retained branch
//! locally and on origin. A child in a turn finishes that turn first. The lead can no longer
//! release the tasks it dispatched, so the sweep releases each one as its provider would,
//! once the task's host has terminal evidence. An agent's close of a lead closes only its
//! pane, and a lead that disappears without a close is never pruned.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Refusal, Result};
use crate::hosts::{Fleet, HostReport};
use crate::items::Item;
use crate::leads::Record;
use crate::ledger::{Ledger, now_ms};
use crate::rows::{integer, text};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS lead_prunes (
    lead_id TEXT PRIMARY KEY,
    requested_ms INTEGER NOT NULL CHECK (requested_ms >= 0),
    detail TEXT,
    finished_ms INTEGER CHECK (finished_ms >= 0)
) STRICT;
";

/// What the owner's close did at once. The children sweep settles the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pruning {
    pub lead: String,
    /// Queued launches whose admission is now prohibited.
    pub cancelled: Vec<String>,
    /// Open children that the sweep closes when their turns end.
    pub children: usize,
    /// Retained branches that the sweep drops.
    pub branches: usize,
}

impl Pruning {
    /// The summary for a close line, such as `pruning lead tidy: 2 open children, 1 retained
    /// branch, 1 queued launch cancelled`.
    pub fn summary(&self) -> String {
        let count =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        format!(
            "pruning lead {}: {}, {}, {} cancelled",
            self.lead,
            count(self.children, "open child", "open children"),
            count(self.branches, "retained branch", "retained branches"),
            count(self.cancelled.len(), "queued launch", "queued launches"),
        )
    }
}

/// One recorded prune, with what it last left.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    lead_id: String,
    detail: Option<String>,
}

/// Record the owner's prune. A repeated close keeps the first request.
pub(crate) fn request(ledger: &Ledger, lead_id: &str, now: u64) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "INSERT INTO lead_prunes (lead_id, requested_ms) VALUES (?1, ?2)
             ON CONFLICT (lead_id) DO NOTHING",
            rusqlite::params![lead_id, integer(now)?],
        )?;
        Ok(())
    })
}

fn pending(ledger: &Ledger) -> Result<Vec<Pending>> {
    prunes(ledger, false)
}

/// Each finished prune, with what its tasks last waited for.
fn finished(ledger: &Ledger) -> Result<Vec<Pending>> {
    prunes(ledger, true)
}

fn prunes(ledger: &Ledger, finished: bool) -> Result<Vec<Pending>> {
    crate::store::read(ledger, |tx| {
        let mut query = tx.prepare_cached(if finished {
            "SELECT lead_id, detail FROM lead_prunes WHERE finished_ms IS NOT NULL ORDER BY requested_ms, lead_id"
        } else {
            "SELECT lead_id, detail FROM lead_prunes WHERE finished_ms IS NULL ORDER BY requested_ms, lead_id"
        })?;
        let mut rows = query.query([])?;
        let mut prunes = Vec::new();
        while let Some(row) = rows.next()? {
            prunes.push(Pending {
                lead_id: row.get("lead_id")?,
                detail: text(row, "detail")?,
            });
        }
        Ok(prunes)
    })
}

/// Save what a finished prune's tasks still wait for. The prune stays finished.
fn tasks_left(ledger: &Ledger, lead_id: &str, detail: Option<&str>) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "UPDATE lead_prunes SET detail = ?2 WHERE lead_id = ?1 AND finished_ms IS NOT NULL",
            rusqlite::params![lead_id, detail],
        )?;
        Ok(())
    })
}

fn settled(ledger: &Ledger, lead_id: &str, detail: Option<&str>, now: u64) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "UPDATE lead_prunes SET detail = ?2, finished_ms = ?3 WHERE lead_id = ?1",
            rusqlite::params![
                lead_id,
                detail,
                detail.is_none().then(|| integer(now)).transpose()?
            ],
        )?;
        Ok(())
    })
}

/// The recorded prune of a lead: whether it finished, and what is left.
#[cfg(test)]
pub(crate) fn state(ledger: &Ledger, lead_id: &str) -> Result<Option<(bool, Option<String>)>> {
    use rusqlite::OptionalExtension as _;
    crate::store::read(ledger, |tx| {
        Ok(tx
            .query_row(
                "SELECT finished_ms IS NOT NULL, detail FROM lead_prunes WHERE lead_id = ?1",
                [lead_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    })
}

/// The owner's close of a lead. Only a terminal that no longer proves the lead refuses it:
/// a busy lead closes too. The pane closes before any child, so the lead cannot start new
/// work, and the children sweep settles the rest.
pub(crate) fn owner_close(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    lead: &Record,
) -> Result<(crate::close::Closed, Pruning)> {
    let closed =
        crate::close::owner_lead(shell, ledger, lead, || request(ledger, &lead.id, now_ms()))?;
    let items = crate::items::list(ledger)?;
    let members = members(ledger, &items, &lead.id)?;
    let (cancelled, _) = cancel(ledger, &owners(lead, &members))?;
    let pruning = Pruning {
        lead: lead.name.clone(),
        cancelled,
        children: members.iter().filter(|item| open(item)).count(),
        branches: members.iter().filter(|item| retained(item)).count(),
    };
    if let Err(error) = crate::sweep::wake(ledger) {
        eprintln!(
            "dogsled: the service will prune lead {} on its next pass: {error}",
            lead.name
        );
    }
    Ok((closed, pruning))
}

/// The owner's close of the lead on this pane, from the portal. `None` when the pane's
/// terminal does not run an open lead.
pub(crate) fn owner_close_pane(
    shell: &dyn crate::shell::Shell,
    ledger: &Ledger,
    pane: &str,
) -> Result<Option<crate::runtime::Closing>> {
    let Some(lead) = crate::close::lead_on(shell, ledger, pane)? else {
        return Ok(None);
    };
    let (closed, pruning) = owner_close(shell, ledger, &lead)?;
    Ok(Some(crate::runtime::Closing {
        closed,
        label: crate::hosts::LOCAL.to_owned(),
        pruning: Some(pruning),
        released: None,
    }))
}

/// Settle each lead the owner closed: cancel queued work, stop running jobs, close children
/// whose turns ended, and drop retained branches. A prune finishes when nothing is left.
pub(crate) fn pass(fleet: &Fleet<'_>, reports: &[HostReport], now: u64) -> Result<()> {
    let pending = pending(fleet.ledger)?;
    let unsettled = crate::admissions::unsettled_unit_owners(fleet.ledger)?;
    if pending.is_empty() && unsettled.is_empty() {
        return Ok(());
    }
    let leads: BTreeMap<String, Record> = crate::lead_store::list(fleet.ledger)?
        .into_iter()
        .map(|lead| (lead.id.clone(), lead))
        .collect();
    for prune in pending {
        let Some(lead) = leads.get(&prune.lead_id) else {
            settled(fleet.ledger, &prune.lead_id, None, now)?;
            continue;
        };
        // A recorded prune whose pane close never finished waits for the owner's next close.
        if lead.closed_ms.is_none() {
            continue;
        }
        let left = settle(fleet, reports, lead)?;
        let detail = (!left.is_empty()).then(|| left.join("; "));
        if detail.is_some() && detail != prune.detail {
            eprintln!(
                "dogsled sweep: prune lead {}: {}",
                lead.name,
                detail.as_deref().unwrap_or_default()
            );
        }
        settled(fleet.ledger, &lead.id, detail.as_deref(), now)?;
    }
    settle_finished(fleet, &leads, &unsettled)
}

/// A finished prune can still leave a task unsettled: an older service that ran on the same
/// store after an update counted only unreleased tasks. Each pass releases and settles such
/// a task. The rest of the prune stays finished, so nothing else runs again.
fn settle_finished(
    fleet: &Fleet<'_>,
    leads: &BTreeMap<String, Record>,
    unsettled: &std::collections::BTreeSet<String>,
) -> Result<()> {
    if unsettled.is_empty() {
        return Ok(());
    }
    for prune in finished(fleet.ledger)? {
        let Some(lead) = leads.get(&prune.lead_id) else {
            continue;
        };
        let (Some(pane), Some(closed)) = (&lead.pane, lead.closed_ms) else {
            continue;
        };
        if !unsettled.contains(pane) {
            continue;
        }
        let left = crate::unit_request::release_closed_owner(fleet, pane, lead.created_ms, closed)?;
        let detail = (!left.is_empty()).then(|| left.join("; "));
        if detail != prune.detail {
            if let Some(detail) = &detail {
                eprintln!("dogsled sweep: prune lead {}: {detail}", lead.name);
            }
            tasks_left(fleet.ledger, &lead.id, detail.as_deref())?;
        }
    }
    Ok(())
}

/// What is still left of the lead's work after this pass, as reasons.
fn settle(fleet: &Fleet<'_>, reports: &[HostReport], lead: &Record) -> Result<Vec<String>> {
    let items = crate::items::list(fleet.ledger)?;
    let members = members(fleet.ledger, &items, &lead.id)?;
    let (_, mut left) = cancel(fleet.ledger, &owners(lead, &members))?;
    for item in members {
        let name = item.name.as_deref().unwrap_or(&item.pane);
        if open(item)
            && let Some(reason) = close(fleet, reports, item)
        {
            left.push(format!("{name}: {reason}"));
            continue;
        }
        let Some(item) = crate::store::read(fleet.ledger, |tx| crate::tables::item(tx, &item.id))?
        else {
            continue;
        };
        if retained(&item)
            && let Err(error) = crate::drop::pruned(fleet, &item)
        {
            left.push(format!("{name}: {error}"));
        }
    }
    if let (Some(pane), Some(closed)) = (&lead.pane, lead.closed_ms) {
        left.extend(crate::unit_request::release_closed_owner(
            fleet,
            pane,
            lead.created_ms,
            closed,
        )?);
    }
    Ok(left)
}

/// The lead's children, attributed by owner chains and saved team records.
fn members<'a>(ledger: &Ledger, items: &'a [Item], lead_id: &str) -> Result<Vec<&'a Item>> {
    let leads = crate::lead_history::item_leads(ledger, items)?;
    Ok(items
        .iter()
        .filter(|item| {
            leads
                .get(&(item.id.clone(), item.kind.clone()))
                .is_some_and(|lead| lead == lead_id)
        })
        .collect())
}

fn open(item: &Item) -> bool {
    item.closed_ms.is_none()
}

fn retained(item: &Item) -> bool {
    item.kind == "agent"
        && item.closed_ms.is_some()
        && item.dropped_ms.is_none()
        && item.branch.as_ref().is_some_and(crate::done::Branch::open)
}

/// The panes whose queued launches belong to the lead: its own and each open child's.
fn owners(lead: &Record, members: &[&Item]) -> Vec<String> {
    lead.pane
        .iter()
        .cloned()
        .chain(
            members
                .iter()
                .filter(|item| open(item) && item.kind == "agent")
                .map(|item| item.pane.clone()),
        )
        .collect()
}

/// Prohibit the admission of each queued launch these panes own. Returns the cancelled
/// tickets and the reasons for tickets still queued.
fn cancel(ledger: &Ledger, owners: &[String]) -> Result<(Vec<String>, Vec<String>)> {
    let mut cancelled = Vec::new();
    let mut left = Vec::new();
    for ticket in crate::work::queue(ledger)? {
        if !matches!(ticket.state.as_str(), "pending" | "admitting")
            || !owners.contains(&ticket.request.owner)
        {
            continue;
        }
        match crate::work::cancel(ledger, &ticket.id) {
            Ok(_) => cancelled.push(ticket.id),
            Err(error) => left.push(format!("queued {}: {error}", ticket.id)),
        }
    }
    Ok((cancelled, left))
}

/// Close an open child whose turn has ended, as the owner's `dogsled close` does. `None`
/// when it closed; otherwise why it stays for a later pass.
fn close(fleet: &Fleet<'_>, reports: &[HostReport], item: &Item) -> Option<String> {
    if item.kind == "job" {
        return Some(match crate::runtime::stop(fleet, &item.id) {
            Ok(()) => "the job is stopping".into(),
            Err(error) => format!("cannot stop the job: {error}"),
        });
    }
    let Some(report) = reports.iter().find(|report| report.host.id == item.host) else {
        return Some(format!("host {} is not configured", item.host));
    };
    let Some(probe) = report.probe.as_ref().filter(|_| report.reachable) else {
        return Some(format!("host {} is unavailable", report.host.label));
    };
    // The same rule as the close's own refusal: the child is in a turn.
    if let Some(agent) = probe
        .agent_panes
        .iter()
        .find(|agent| agent.pane == item.pane)
        && !matches!(agent.state.as_str(), "idle" | "done")
    {
        return Some(format!(
            "the child is {}; it closes when its turn ends",
            agent.state
        ));
    }
    // A pane that vanished without a close: item reconciliation ends the item, and a later
    // pass drops its branch. A pane this sample does not show yet also waits.
    if !probe.panes.iter().any(|pane| pane.pane_id == item.pane) {
        return Some("its pane is gone; Dogsled ends it on the next pass".into());
    }
    let result = crate::hosts::request_host(fleet, &item.id, &item.host).and_then(|host| {
        crate::runtime::close_item(
            fleet,
            &item.pane,
            &host,
            &crate::close::Caller::default(),
            Some(&crate::preservation::CloseRequest::of(item)),
            false,
        )
    });
    match result {
        Ok(_) => None,
        Err(error) if busy(&error) => {
            Some("the child is in a turn; it closes when its turn ends".into())
        }
        Err(error) => Some(error.to_string()),
    }
}

fn busy(error: &Error) -> bool {
    matches!(
        error.root(),
        Error::Refused {
            code: Refusal::CloseBusy,
            ..
        } | Error::Ssh {
            refusal: Some(Refusal::CloseBusy),
            ..
        }
    )
}

#[cfg(test)]
mod tests;
