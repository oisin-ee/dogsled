//! The selected host's answer for a lead that this origin routed there.
//!
//! A routed lead lives on the host that this origin selected, and that host owns it. The
//! origin keeps only the lead's validity, so that a replay of the id is refused. The validity
//! is settled when the selected host gives a definite answer:
//! - The host holds the lead (`held`).
//! - The host never started it and now refuses its delivery (`not_started`).
//!
//! A start receipt that is ready already gives the first answer. A lead that `dogsled lead`
//! started records its answer when the host replies. Otherwise each pass of the children
//! sweep asks the host with `dogsled host lead-status`. The pass does not ask about a
//! delivery that is still in progress.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::hosts::{Fleet, HostReport};
use crate::jobs::Validity;
use crate::ledger::{Ledger, now_ms};
use crate::{rows, store};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS lead_deliveries (
    id TEXT PRIMARY KEY CHECK (length(id) > 0 AND id NOT GLOB '*[^A-Za-z0-9-]*'),
    host TEXT NOT NULL CHECK (length(host) > 0),
    state TEXT NOT NULL CHECK (state IN ('held', 'not_started')),
    confirmed_ms INTEGER NOT NULL CHECK (confirmed_ms >= 0)
) STRICT;
";

/// The lock that a delivery holds from the time it records the lead until its answer is
/// saved. The status pass never asks a host about a lead whose delivery holds this lock.
const LOCKS: &str = "lead-deliveries";

/// The lock that a host holds while it receives a lead delivery: see `routing::peer`.
pub(super) const INGRESS: &str = "lead-ingress";

/// A selected host's answer for one routed lead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    /// The host holds the lead and owns it.
    Held,
    /// The lead never started on the host, and the host refuses its delivery from now on.
    NotStarted,
}

/// The question that an origin sends to the host that it selected for a lead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Query {
    pub version: u32,
    pub id: String,
    pub validity: Validity,
}

impl Query {
    pub(crate) const VERSION: u32 = 1;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Answer {
    pub id: String,
    pub state: State,
}

/// Hold the delivery lock of a lead before its delivery is recorded.
pub(super) fn hold(ledger: &Ledger, id: &str) -> Result<crate::ledger::Held> {
    crate::jobs::validate_id(id)?;
    ledger.child(LOCKS).wait_lock(id)
}

/// Save a host's answer. The first answer stays: a host answers each lead only once.
pub(crate) fn put(ledger: &Ledger, id: &str, host: &str, state: State) -> Result<()> {
    crate::jobs::validate_id(id)?;
    store::write(ledger, |tx| {
        tx.execute(
            "INSERT INTO lead_deliveries (id, host, state, confirmed_ms) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (id) DO NOTHING",
            params![id, host, rows::name(&state)?, rows::integer(now_ms())?],
        )?;
        Ok(())
    })
}

/// The routed leads whose selected host has answered.
pub(crate) fn answered_in(tx: &Transaction<'_>) -> Result<BTreeSet<String>> {
    let mut statement = tx.prepare_cached("SELECT id FROM lead_deliveries")?;
    statement
        .query_map([], |row| row.get(0))?
        .map(|row| row.map_err(Error::from))
        .collect()
}

#[cfg(test)]
pub(crate) fn state(ledger: &Ledger, id: &str) -> Result<Option<State>> {
    store::read(ledger, |tx| {
        tx.query_row(
            "SELECT state FROM lead_deliveries WHERE id = ?1",
            [id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(rows::variant)
        .transpose()
    })
}

/// Remove an answer whose validity retention removed.
pub(crate) fn expire_in(tx: &Transaction<'_>, id: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM lead_deliveries WHERE id = ?1
         AND NOT EXISTS (SELECT 1 FROM job_validity WHERE id = ?1)",
        [id],
    )?;
    Ok(())
}

/// Answer an origin for a lead that it routed here. This runs under the lock that every
/// delivery of the lead holds here, so no delivery is in progress.
/// - A lead record with the same validity: the lead is held here.
/// - No lead record: nothing started, because a lead saves its record before its first
///   effect. The validity is saved and marked as released without a start. A later delivery
///   of the lead finds the validity and is refused.
pub(crate) fn status(ledger: &Ledger, query: &Query) -> Result<Answer> {
    crate::jobs::validate_id(&query.id)?;
    if query.version != Query::VERSION {
        return Err(Error::Invalid("unsupported lead status query".into()));
    }
    let _ingress = ledger
        .child(INGRESS)
        .try_lock(&query.id)?
        .ok_or_else(|| Error::Invalid("lead delivery is in progress on this host".into()))?;
    let changed = || Error::Invalid("lead validity does not match this host's record".into());
    if let Some(record) = crate::lead_store::get(ledger, &query.id)? {
        if record.validity != query.validity {
            return Err(changed());
        }
        return Ok(Answer {
            id: query.id.clone(),
            state: State::Held,
        });
    }
    crate::jobs::receive_request_validity(ledger, &query.id, Some(query.validity))?;
    let mut finished = None;
    crate::jobs::finish_once(ledger, &mut finished, Some(query.validity.created_ms))?;
    let finished = finished.ok_or_else(|| Error::Invalid("lead release time missing".into()))?;
    crate::job_store::finish_ownerless_unstarted(ledger, &query.id, finished)?;
    // An owned validity is not a lead's: the host bound it to another request.
    crate::job_store::ownerless_unstarted(ledger, &query.id, query.validity)?
        .ok_or_else(changed)?;
    Ok(Answer {
        id: query.id.clone(),
        state: State::NotStarted,
    })
}

/// A routed lead that waits for its host's answer.
struct Unanswered {
    id: String,
    host: String,
    validity: Validity,
}

/// Each routed lead validity of this origin that no answer settles yet. A lead that has a
/// start receipt in progress, or a ready receipt, is not one.
fn unanswered(ledger: &Ledger) -> Result<Vec<Unanswered>> {
    let validities = crate::job_store::owned_validities(ledger)?;
    let selections = crate::job_store::selections(ledger)?;
    store::read(ledger, |tx| {
        let answered = answered_in(tx)?;
        let mut receipts = tx.prepare_cached("SELECT state FROM lead_requests WHERE id = ?1")?;
        let mut waiting = Vec::new();
        for saved in validities {
            let Some(host) = selections.get(&saved.id) else {
                continue;
            };
            if saved.owner.is_some()
                || saved.unstarted_finished.is_some()
                || host == crate::hosts::LOCAL
                || answered.contains(&saved.id)
                || crate::lead_store::exists_in(tx, &saved.id)?
            {
                continue;
            }
            let receipt: Option<String> = receipts
                .query_row([&saved.id], |row| row.get(0))
                .optional()?;
            if matches!(
                receipt.as_deref(),
                Some("accepted" | "dispatching" | "ready")
            ) {
                continue;
            }
            waiting.push(Unanswered {
                id: saved.id,
                host: host.clone(),
                validity: saved.validity,
            });
        }
        Ok(waiting)
    })
}

/// Ask the selected host of each unanswered routed lead, and save its answer. A host that
/// is not reachable is not asked. After a host fails once, the pass asks it nothing more.
pub(crate) fn pass(fleet: &Fleet<'_>, reports: &[HostReport]) -> Result<()> {
    let mut failed = BTreeMap::new();
    for lead in unanswered(fleet.ledger)? {
        if failed.contains_key(&lead.host) {
            continue;
        }
        let asked = crate::hosts::command_host(fleet, &lead.host).and_then(|host| {
            if reports
                .iter()
                .any(|report| report.host.id == host.id && report.reachable)
            {
                ask(fleet, &host, &lead)
            } else {
                Ok(())
            }
        });
        if let Err(error) = asked {
            failed.insert(lead.host.clone(), format!("{}: {error}", lead.id));
        }
    }
    log(&failed);
    Ok(())
}

fn ask(fleet: &Fleet<'_>, host: &crate::hosts::Host, lead: &Unanswered) -> Result<()> {
    // A delivery in progress holds this lock until it saves its answer.
    let Some(_delivery) = fleet.ledger.child(LOCKS).try_lock(&lead.id)? else {
        return Ok(());
    };
    if store::read(fleet.ledger, answered_in)?.contains(&lead.id) {
        return Ok(());
    }
    let query = Query {
        version: Query::VERSION,
        id: lead.id.clone(),
        validity: lead.validity,
    };
    let answer = if host.is_local() {
        status(fleet.ledger, &query)?
    } else {
        fleet.remote(
            host,
            &[
                "lead-status".into(),
                "--input".into(),
                serde_json::to_string(&query)?,
            ],
        )?
    };
    if answer.id != lead.id {
        return Err(Error::Invalid(
            "lead status answer names another lead".into(),
        ));
    }
    put(fleet.ledger, &lead.id, &lead.host, answer.state)
}

/// Log each host's failure once, until it changes.
fn log(failed: &BTreeMap<String, String>) {
    static PREVIOUS: std::sync::Mutex<BTreeMap<String, String>> =
        std::sync::Mutex::new(BTreeMap::new());
    let Ok(mut previous) = PREVIOUS.lock() else {
        return;
    };
    for (host, error) in failed {
        if previous.get(host) != Some(error) {
            eprintln!("dogsled sweep: ask {host} about routed leads: {error}");
        }
    }
    previous.clone_from(failed);
}
