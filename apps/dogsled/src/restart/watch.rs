//! An agent's watch on a restart that it asked another host for. That host keeps the
//! operation. This host asks it for the result and puts the result in the agent's inbox.

use super::View;
use crate::error::Result;
use crate::hosts::Fleet;
use crate::inbox::Sender;
use crate::ledger::Ledger;
use crate::rows::{integer, unsigned};
use rusqlite::params;

/// Store revision 25 adds this table with `restarts`.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS restart_watches (
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL CHECK (length(host) > 0),
    requester TEXT NOT NULL CHECK (json_valid(requester)),
    view TEXT NOT NULL CHECK (json_valid(view)),
    created_ms INTEGER NOT NULL CHECK (created_ms >= 0),
    checked_ms INTEGER NOT NULL CHECK (checked_ms >= 0)
) STRICT;
";

/// How often the other host is asked.
const CHECK_MS: u64 = 10_000;
/// A restart waits for its turn to end. After this long, the watch gives up.
const GIVE_UP_MS: u64 = 24 * 60 * 60 * 1000;

struct Watch {
    id: String,
    host: String,
    requester: Sender,
    view: View,
    created_ms: u64,
    checked_ms: u64,
}

/// Watch the operation `view` on `host` for `requester`. The first watch of an operation wins.
pub(super) fn record(
    ledger: &Ledger,
    host: &str,
    view: &View,
    requester: &Sender,
    now: u64,
) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "INSERT INTO restart_watches (id, host, requester, view, created_ms, checked_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5) ON CONFLICT (id) DO NOTHING",
            params![
                view.id,
                host,
                serde_json::to_string(requester)?,
                serde_json::to_string(view)?,
                integer(now)?,
            ],
        )?;
        Ok(())
    })
}

fn watches(ledger: &Ledger) -> Result<Vec<Watch>> {
    crate::store::read(ledger, |tx| {
        let mut statement = tx.prepare_cached("SELECT * FROM restart_watches ORDER BY id")?;
        let mut rows = statement.query([])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            found.push(Watch {
                id: row.get("id")?,
                host: row.get("host")?,
                requester: serde_json::from_str(&row.get::<_, String>("requester")?)?,
                view: serde_json::from_str(&row.get::<_, String>("view")?)?,
                created_ms: unsigned(row.get("created_ms")?)?,
                checked_ms: unsigned(row.get("checked_ms")?)?,
            });
        }
        Ok(found)
    })
}

fn checked(ledger: &Ledger, id: &str, now: u64) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute(
            "UPDATE restart_watches SET checked_ms = ?2 WHERE id = ?1",
            params![id, integer(now)?],
        )?;
        Ok(())
    })
}

fn forget(ledger: &Ledger, id: &str) -> Result<()> {
    crate::store::write(ledger, |tx| {
        tx.execute("DELETE FROM restart_watches WHERE id = ?1", [id])?;
        Ok(())
    })
}

/// Ask the other hosts for each watched operation that is due. Answers whether a watch is
/// still open.
pub(super) fn pass(fleet: &Fleet<'_>, now: u64) -> Result<bool> {
    let all = watches(fleet.ledger)?;
    let open = !all.is_empty();
    for watch in all {
        if now.saturating_sub(watch.checked_ms) < CHECK_MS {
            continue;
        }
        let answer = crate::hosts::command_host(fleet, &watch.host).and_then(|host| {
            fleet
                .remote::<Option<View>>(&host, &["restart-state".into(), watch.id.clone()])
                .map(|view| (host, view))
        });
        let text = match answer {
            Ok((host, Some(mut view))) if super::view_finished(&view) => {
                view.host.clone_from(&host.label);
                view.report()
            }
            Ok((host, None)) => format!(
                "The restart of {} ({} on {}) is no longer recorded on its host; its result is unknown.",
                watch.view.name, watch.view.pane, host.label
            ),
            _ if now.saturating_sub(watch.created_ms) >= GIVE_UP_MS => format!(
                "Dogsled stopped watching the restart of {} ({} on {}) after a day; its result is unknown.",
                watch.view.name, watch.view.pane, watch.view.host
            ),
            _ => {
                checked(fleet.ledger, &watch.id, now)?;
                continue;
            }
        };
        let id = format!("restarted-{}", watch.id);
        if !crate::inbox::note(fleet.ledger, fleet.shell, &watch.requester, &id, text, now)? {
            eprintln!(
                "dogsled restart: {} could not hear the result of restart {}",
                watch.requester.pane.as_deref().unwrap_or("the requester"),
                watch.id
            );
        }
        forget(fleet.ledger, &watch.id)?;
    }
    Ok(open)
}
