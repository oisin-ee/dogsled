//! The `restarts` table: one row for each restart operation on this host.

use super::{Operation, Phase};
use crate::error::Result;
use crate::rows::{integer, unsigned};
use rusqlite::{OptionalExtension as _, Row, Transaction, params};

/// Store revision 25 adds this table. A pane has at most one open operation.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS restarts (
    id TEXT PRIMARY KEY,
    pane TEXT NOT NULL CHECK (length(pane) > 0),
    terminal TEXT NOT NULL CHECK (length(terminal) > 0),
    name TEXT NOT NULL CHECK (length(name) > 0),
    session_file TEXT NOT NULL CHECK (length(session_file) > 0),
    session_id TEXT NOT NULL CHECK (length(session_id) > 0),
    argv TEXT NOT NULL CHECK (json_valid(argv)),
    requester TEXT NOT NULL CHECK (json_valid(requester)),
    message TEXT,
    phase TEXT NOT NULL CHECK (phase IN ('requested', 'quitting', 'starting', 'done', 'failed', 'abandoned')),
    error TEXT,
    output TEXT,
    attempts INTEGER NOT NULL CHECK (attempts > 0),
    quit_ms INTEGER CHECK (quit_ms >= 0),
    created_ms INTEGER NOT NULL CHECK (created_ms >= 0),
    updated_ms INTEGER NOT NULL CHECK (updated_ms >= 0),
    finished_ms INTEGER CHECK (finished_ms >= 0),
    reported_ms INTEGER CHECK (reported_ms >= 0),
    report_error TEXT
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS restarts_open ON restarts (pane)
    WHERE phase IN ('requested', 'quitting', 'starting');
CREATE INDEX IF NOT EXISTS restarts_pane ON restarts (pane, created_ms);
";

const OPEN: &str = "phase IN ('requested', 'quitting', 'starting')";

fn required(row: &Row<'_>, column: &str) -> Result<String> {
    Ok(row.get(column)?)
}

fn text(row: &Row<'_>, column: &str) -> Result<Option<String>> {
    Ok(row.get(column)?)
}

fn number(row: &Row<'_>, column: &str) -> Result<Option<u64>> {
    row.get::<_, Option<i64>>(column)?.map(unsigned).transpose()
}

fn operation(row: &Row<'_>) -> Result<Operation> {
    Ok(Operation {
        id: required(row, "id")?,
        pane: required(row, "pane")?,
        terminal: required(row, "terminal")?,
        name: required(row, "name")?,
        session_file: required(row, "session_file")?,
        session_id: required(row, "session_id")?,
        argv: serde_json::from_str(&required(row, "argv")?)?,
        requester: serde_json::from_str(&required(row, "requester")?)?,
        message: text(row, "message")?,
        phase: crate::rows::variant(required(row, "phase")?)?,
        error: text(row, "error")?,
        output: text(row, "output")?,
        attempts: number(row, "attempts")?.unwrap_or(1),
        quit_ms: number(row, "quit_ms")?,
        created_ms: number(row, "created_ms")?.unwrap_or_default(),
        updated_ms: number(row, "updated_ms")?.unwrap_or_default(),
        finished_ms: number(row, "finished_ms")?,
        reported_ms: number(row, "reported_ms")?,
        report_error: text(row, "report_error")?,
    })
}

fn many(tx: &Transaction<'_>, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Operation>> {
    let mut statement = tx.prepare_cached(sql)?;
    let mut rows = statement.query(params)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(operation(row)?);
    }
    Ok(found)
}

/// Insert `op`. The caller checked that its pane has no open operation.
pub(super) fn insert(tx: &Transaction<'_>, op: &Operation) -> Result<()> {
    tx.execute(
        "INSERT INTO restarts (id, pane, terminal, name, session_file, session_id, argv,
            requester, message, phase, error, output, attempts, quit_ms, created_ms, updated_ms,
            finished_ms, reported_ms, report_error)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
            ?18, ?19)",
        params![
            op.id,
            op.pane,
            op.terminal,
            op.name,
            op.session_file,
            op.session_id,
            serde_json::to_string(&op.argv)?,
            serde_json::to_string(&op.requester)?,
            op.message,
            crate::rows::name(&op.phase)?,
            op.error,
            op.output,
            integer(op.attempts)?,
            op.quit_ms.map(integer).transpose()?,
            integer(op.created_ms)?,
            integer(op.updated_ms)?,
            op.finished_ms.map(integer).transpose()?,
            op.reported_ms.map(integer).transpose()?,
            op.report_error,
        ],
    )?;
    Ok(())
}

/// Write every mutable column of `op` when its stored phase is still `from`. Serve's worker
/// and a requester can both move one operation, so a write that lost the race changes
/// nothing and answers `false`.
pub(super) fn transition(tx: &Transaction<'_>, op: &Operation, from: Phase) -> Result<bool> {
    let changed = tx.execute(
        "UPDATE restarts SET requester = ?2, message = ?3, phase = ?4, error = ?5, output = ?6,
            attempts = ?7, quit_ms = ?8, updated_ms = ?9, finished_ms = ?10, reported_ms = ?11,
            report_error = ?12, argv = ?14
         WHERE id = ?1 AND phase = ?13",
        params![
            op.id,
            serde_json::to_string(&op.requester)?,
            op.message,
            crate::rows::name(&op.phase)?,
            op.error,
            op.output,
            integer(op.attempts)?,
            op.quit_ms.map(integer).transpose()?,
            integer(op.updated_ms)?,
            op.finished_ms.map(integer).transpose()?,
            op.reported_ms.map(integer).transpose()?,
            op.report_error,
            crate::rows::name(&from)?,
            serde_json::to_string(&op.argv)?,
        ],
    )?;
    Ok(changed == 1)
}

pub(super) fn get(tx: &Transaction<'_>, id: &str) -> Result<Option<Operation>> {
    tx.prepare_cached("SELECT * FROM restarts WHERE id = ?1")?
        .query_row([id], |row| Ok(operation(row)))
        .optional()?
        .transpose()
}

/// The open operation of `pane`.
pub(super) fn open_on(tx: &Transaction<'_>, pane: &str) -> Result<Option<Operation>> {
    Ok(many(
        tx,
        &format!("SELECT * FROM restarts WHERE pane = ?1 AND {OPEN}"),
        [pane],
    )?
    .pop())
}

/// The newest operation of `pane`.
pub(super) fn latest_on(tx: &Transaction<'_>, pane: &str) -> Result<Option<Operation>> {
    Ok(many(
        tx,
        "SELECT * FROM restarts WHERE pane = ?1 ORDER BY created_ms DESC, id DESC LIMIT 1",
        [pane],
    )?
    .pop())
}

/// The newest operation of the pane or agent name `target`, when it failed.
pub(super) fn read_failed(
    ledger: &crate::ledger::Ledger,
    target: &str,
) -> Result<Option<Operation>> {
    crate::store::read(ledger, |tx| {
        Ok(many(
            tx,
            "SELECT * FROM restarts WHERE pane = ?1 OR name = ?1
             ORDER BY created_ms DESC, id DESC LIMIT 1",
            [target],
        )?
        .pop()
        .filter(|op| op.phase == Phase::Failed))
    })
}

/// Every open operation, oldest first.
pub(super) fn open(tx: &Transaction<'_>) -> Result<Vec<Operation>> {
    many(
        tx,
        &format!("SELECT * FROM restarts WHERE {OPEN} ORDER BY created_ms, id"),
        [],
    )
}

/// Each failed operation that is still the newest of its pane.
pub(super) fn failed_latest(tx: &Transaction<'_>) -> Result<Vec<Operation>> {
    many(
        tx,
        "SELECT * FROM restarts AS old WHERE phase = 'failed'
           AND NOT EXISTS (SELECT 1 FROM restarts AS new WHERE new.pane = old.pane
               AND (new.created_ms > old.created_ms
                    OR (new.created_ms = old.created_ms AND new.id > old.id)))
         ORDER BY created_ms, id",
        [],
    )
}

/// Finished operations whose requester has not heard the result.
pub(super) fn unreported(tx: &Transaction<'_>) -> Result<Vec<Operation>> {
    many(
        tx,
        "SELECT * FROM restarts WHERE finished_ms IS NOT NULL AND reported_ms IS NULL
         ORDER BY finished_ms, id",
        [],
    )
}

/// Drop finished operations older than `before`, except each pane's newest.
pub(super) fn prune(tx: &Transaction<'_>, before: u64) -> Result<()> {
    tx.execute(
        "DELETE FROM restarts AS old
         WHERE finished_ms IS NOT NULL AND finished_ms < ?1 AND reported_ms IS NOT NULL
           AND EXISTS (SELECT 1 FROM restarts AS new
                       WHERE new.pane = old.pane AND new.created_ms > old.created_ms)",
        [integer(before)?],
    )?;
    Ok(())
}
