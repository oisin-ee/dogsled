//! Per-host transactional storage: the connection, the schema version, and transactions.
//! Each table's typed rows belong to its module.

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior};

use crate::error::{Error, Result};
use crate::ledger::Ledger;

/// `user_version`: the layout that every release of this version can use. Versions 6 and
/// later upgrade in place. Earlier versions retain their reset policy. Raise it only for a
/// change that an older release of this version cannot use: a dropped or renamed table or
/// column, a new column that is `NOT NULL` with no default, or a changed meaning. A raise
/// locks every older release out of the store, so it must be greater than `REVISION`.
const VERSION: i64 = 19;
/// The largest WAL file kept after a checkpoint resets the log.
const WAL_KEEP_BYTES: i64 = 64 * 1024 * 1024;
/// Base for the additive revisions of schema version 10.
const BASE_REVISION: i64 = 10;

/// Additive revisions leave `user_version` alone. Before version 19, a store with
/// no recorded revision starts at `BASE_REVISION`. Never lower a newer revision.
const REVISION: i64 = 33;
const CLOSE_STAGE_TIMES: &str = "CREATE TABLE IF NOT EXISTS close_stage_times (
    operation TEXT NOT NULL REFERENCES host_operations_entries(row_key) ON DELETE CASCADE,
    stage TEXT NOT NULL,
    started_ms INTEGER NOT NULL CHECK (started_ms >= 0),
    PRIMARY KEY (operation, stage)
) STRICT;";

/// The store's additive revision. It is not in `user_version`, which older releases check.
pub(crate) const REVISION_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS store_revision (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    revision INTEGER NOT NULL CHECK (revision >= 0)
) STRICT;
";

/// The whole `state.db` schema.
pub(crate) fn schema() -> String {
    [
        crate::tables::SCHEMA,
        crate::tables::SERVICE_LANES_SCHEMA,
        crate::admissions::SCHEMA,
        crate::launch_store::SCHEMA,
        crate::lead_store::SCHEMA,
        crate::lead_history::SCHEMA,
        crate::lead_receipts::SCHEMA,
        crate::leads::requests::SCHEMA,
        crate::autonomy::SCHEMA,
        crate::web_store::SCHEMA,
        crate::web_store::asks::SCHEMA,
        crate::pairing::SCHEMA,
        crate::web::REPLY_RECEIPTS_SCHEMA,
        crate::job_store::SCHEMA,
        crate::job_store::PROCESSES_SCHEMA,
        crate::preparation_store::SCHEMA,
        crate::host_store::SCHEMA,
        crate::host_store::PEER_SCHEMA,
        crate::host_store::BRANCH_PROBE_SCHEMA,
        CLOSE_STAGE_TIMES,
        crate::tables::CLOSE_REQUESTS_SCHEMA,
        crate::node::SAMPLES_SCHEMA,
        crate::lead_prune::SCHEMA,
        crate::owner_prune::SCHEMA,
        crate::leads::deliveries::SCHEMA,
        crate::restart::SCHEMA,
        crate::restart::WATCH_SCHEMA,
        REVISION_SCHEMA,
    ]
    .concat()
}

/// The script that creates a fresh store: the schema, then its revision and version.
pub(crate) fn creation() -> String {
    format!(
        "{}INSERT INTO store_revision (id, revision) VALUES (1, {REVISION});\nPRAGMA user_version = {VERSION};",
        schema()
    )
}

fn create(connection: &Connection) -> Result<()> {
    connection.execute_batch(&creation())?;
    Ok(())
}

fn version(connection: &Connection) -> Result<i64> {
    let version = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > VERSION {
        return Err(Error::Invalid(format!(
            "state.db schema version {version} is newer than supported version {VERSION}"
        )));
    }
    Ok(version)
}

fn revision(connection: &Connection) -> Result<i64> {
    // SQLite resolves every table when it prepares a statement, so test for it first.
    let recorded: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'store_revision')",
        [],
        |row| row.get(0),
    )?;
    if !recorded {
        return Ok(BASE_REVISION);
    }
    let revision = connection
        .query_row(
            "SELECT revision FROM store_revision WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(revision.unwrap_or(BASE_REVISION))
}

/// Apply the additive revisions above `from` in the same transaction.
fn revise(tx: &Transaction<'_>, from: i64) -> Result<()> {
    if from < 11 {
        tx.execute_batch(crate::lead_history::SCHEMA)?;
    }
    if from < 12 {
        tx.execute_batch(
            "ALTER TABLE items ADD COLUMN branch_gone INTEGER CHECK (branch_gone >= 0);
             ALTER TABLE host_marks_entries ADD COLUMN branch_gone INTEGER CHECK (branch_gone >= 0);
             ALTER TABLE host_peer_handoffs ADD COLUMN branch_gone INTEGER CHECK (branch_gone >= 0);
             ALTER TABLE items ADD COLUMN branch_retired TEXT;",
        )?;
        tx.execute_batch(crate::host_store::BRANCH_PROBE_SCHEMA)?;
    }
    if from < 11 {
        // Backfill uses the current item reader, including the revision 12 column.
        crate::lead_history::backfill(tx, crate::ledger::now_ms())?;
    }
    if from < 13 {
        tx.execute_batch(crate::lead_receipts::SCHEMA)?;
    }
    if from < 14 {
        tx.execute_batch(
            "ALTER TABLE host_snapshot_probe_agent_panes ADD COLUMN session_said TEXT;
             UPDATE host_snapshot_probe_agent_panes SET transcript_modified=NULL WHERE transcript IS NOT NULL;",
        )?;
    }
    if from < 15 {
        tx.execute_batch(crate::web_store::QUESTION_ASKS)?;
        // Read each transcript again, so its pinned `end_turn` kind is recorded.
        tx.execute_batch(
            "ALTER TABLE host_snapshot_probe_agent_panes ADD COLUMN session_ended TEXT;
             UPDATE host_snapshot_probe_agent_panes SET transcript_modified=NULL WHERE transcript IS NOT NULL;",
        )?;
    }
    if from < 16 {
        tx.execute_batch(CLOSE_STAGE_TIMES)?;
    }
    if from < 17 {
        tx.execute_batch(crate::tables::CLOSE_REQUESTS_SCHEMA)?;
    }
    if from < 18 {
        tx.execute_batch(crate::pairing::SCHEMA)?;
    }
    if from < 20 {
        tx.execute_batch(crate::lead_prune::SCHEMA)?;
    }
    if from < 21 {
        tx.execute_batch(crate::web_store::asks::SCHEMA)?;
    }
    if from < 22 {
        crate::web_store::legacy::migrate(tx, crate::ledger::now_ms())?;
    }
    if from < 23 {
        tx.execute_batch(crate::web::REPLY_RECEIPTS_SCHEMA)?;
        let branch_column: i64 = tx.query_row("SELECT count(*) FROM pragma_table_info('host_snapshot_probe_agent_panes') WHERE name='current_branch'", [], |row| row.get(0))?;
        if branch_column == 0 {
            tx.execute_batch(
                "ALTER TABLE host_snapshot_probe_agent_panes ADD COLUMN current_branch TEXT;",
            )?;
        }
    }
    revise_since_24(tx, from)?;
    tx.execute_batch(REVISION_SCHEMA)?;
    tx.execute(
        "INSERT INTO store_revision (id, revision) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET revision = excluded.revision",
        [REVISION],
    )?;
    Ok(())
}

/// The additive revisions from 24, in order.
fn revise_since_24(tx: &Transaction<'_>, from: i64) -> Result<()> {
    if from < 24 {
        tx.execute_batch(crate::job_store::PROCESSES_SCHEMA)?;
    }
    if from < 25 {
        tx.execute_batch(crate::restart::SCHEMA)?;
        tx.execute_batch(crate::restart::WATCH_SCHEMA)?;
    }
    if from < 26 {
        let failed_column: i64 = tx.query_row("SELECT count(*) FROM pragma_table_info('notification_failures') WHERE name='failed_ms'", [], |row| row.get(0))?;
        if failed_column == 0 {
            tx.execute_batch(
                "ALTER TABLE notification_failures ADD COLUMN failed_ms INTEGER CHECK(failed_ms >= 0);",
            )?;
        }
    }
    if from < 27 {
        // A prune now also releases the closed lead's tasks. Each finished prune runs once
        // more, and finishes again when nothing is left.
        tx.execute_batch("UPDATE lead_prunes SET finished_ms = NULL, detail = NULL;")?;
    }
    if from < 28 {
        // A ticket cancelled before any admission never started, but its cancellation saved
        // `unknown`. No admission can follow a cancellation, so the saved record still holds
        // the proof. The service then releases each request as unstarted.
        tx.execute_batch(
            "UPDATE cancellations SET outcome = 'not_started'
             WHERE outcome = 'unknown' AND attempt_message IS NULL
               AND ticket_result_message IS NULL AND intent_message IS NULL
               AND NOT EXISTS (SELECT 1 FROM admissions WHERE admissions.id = cancellations.id)
               AND NOT EXISTS (SELECT 1 FROM launch_receipts WHERE launch_receipts.id = cancellations.id)
               AND NOT EXISTS (SELECT 1 FROM launch_progress WHERE launch_progress.id = cancellations.id);",
        )?;
    }
    if from < 29 {
        tx.execute_batch(crate::owner_prune::SCHEMA)?;
    }
    if from < 30 {
        tx.execute_batch(crate::leads::deliveries::SCHEMA)?;
    }
    if from < 31 {
        // A prune now also acknowledges the terminal event of each task that it released.
        // Each finished prune runs once more, and finishes again when nothing is left.
        tx.execute_batch(
            "UPDATE lead_prunes SET finished_ms = NULL, detail = NULL;
             UPDATE owner_prunes SET finished_ms = NULL, detail = NULL;",
        )?;
    }
    if from < 32 {
        // A retirement intent keeps the host that holds its disposition.
        let host_column: i64 = tx.query_row("SELECT count(*) FROM pragma_table_info('preparation_retirements') WHERE name='host_id'", [], |row| row.get(0))?;
        if host_column == 0 {
            tx.execute_batch(
                "ALTER TABLE preparation_retirements ADD COLUMN host_id TEXT;
                 ALTER TABLE preparation_retirements ADD COLUMN host_label TEXT;
                 ALTER TABLE preparation_retirements ADD COLUMN host_target TEXT;",
            )?;
        }
    }
    if from < 33 {
        // A lead keeps the session last seen in its terminal. An ask from that terminal
        // already names it, so a lead that Herdr restored before this revision is found too.
        let session_column: i64 = tx.query_row(
            "SELECT count(*) FROM pragma_table_info('leads') WHERE name='session'",
            [],
            |row| row.get(0),
        )?;
        if session_column == 0 {
            tx.execute_batch("ALTER TABLE leads ADD COLUMN session TEXT;")?;
        }
        tx.execute_batch(
            "UPDATE leads SET session = (
                 SELECT session FROM web_asks
                 WHERE web_asks.pane = leads.pane AND web_asks.terminal = leads.terminal
                 ORDER BY latest_ms DESC, web_asks.id DESC LIMIT 1
             ) WHERE closed_ms IS NULL;",
        )?;
    }
    Ok(())
}

/// The database path, refused when SQLite could not open its WAL file there.
fn database(ledger: &Ledger) -> Result<std::path::PathBuf> {
    let directory = std::path::absolute(&ledger.dir)?;
    let wal_length = directory.join("state.db-wal").as_os_str().len();
    if wal_length >= 512 {
        return Err(Error::Invalid(format!(
            "state directory {} is {} bytes; state.db-wal path is {wal_length} bytes and must be shorter than SQLite's 512-byte limit",
            directory.display(),
            directory.as_os_str().len()
        )));
    }
    Ok(directory.join("state.db"))
}

fn open(ledger: &Ledger) -> Result<Connection> {
    let path = database(ledger)?;
    std::fs::create_dir_all(&ledger.dir)?;
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(ledger.budget.remaining("state.db")?)?;
    // Refuse a newer schema before changing persistent connection settings.
    let current = version(&connection)?;
    // SQLite reuses a WAL file after a checkpoint without shrinking it, so one burst
    // that starved checkpoints would keep its disk space. Normal use stays far below
    // the limit.
    connection.execute_batch(&format!(
        "PRAGMA synchronous=FULL; PRAGMA journal_size_limit={WAL_KEEP_BYTES};"
    ))?;
    if current < VERSION || revision(&connection)? < REVISION {
        // Two fresh openers deadlock upgrading SHARED to EXCLUSIVE for WAL; SQLite returns BUSY without calling the busy handler.
        ledger.with_lock("state-db", || {
            let current = version(&connection)?;
            connection.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
            if (6..VERSION).contains(&current) {
                // Rebuild the question table without cascading into its answers.
                // This setting must change before the transaction begins.
                connection.pragma_update(None, "foreign_keys", false)?;
                let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                if current == 6 {
                    tx.execute_batch(
                        "ALTER TABLE host_snapshot_probe_agent_panes ADD COLUMN session_reply_id TEXT;
                         UPDATE host_snapshot_probe_agent_panes SET transcript_modified=NULL WHERE transcript IS NOT NULL;",
                    )?;
                }
                if current < 8 {
                    tx.execute_batch("ALTER TABLE host_marks_entries ADD COLUMN end_turn_message TEXT;")?;
                }
                if current < 9 {
                    tx.execute_batch(crate::autonomy::SCHEMA)?;
                }
                if current < 10 {
                    tx.execute_batch(crate::leads::requests::SCHEMA)?;
                }
                tx.execute_batch(crate::web_store::DISMISSALS_UPGRADE)?;
                let from = revision(&tx)?;
                if from < REVISION {
                    revise(&tx, from)?;
                }
                tx.pragma_update(None, "user_version", VERSION)?;
                tx.commit()?;
                connection.pragma_update(None, "foreign_keys", true)?;
            } else if current < VERSION {
                // An older store starts again empty. Nothing reads or converts it.
                let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let tables: Vec<String> = tx
                    .prepare(
                        "SELECT name FROM sqlite_schema
                         WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
                    )?
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                for table in tables {
                    tx.execute_batch(&format!("DROP TABLE \"{table}\""))?;
                }
                create(&tx)?;
                tx.commit()?;
            }
            let from = revision(&connection)?;
            if from < REVISION {
                let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                revise(&tx, from)?;
                tx.commit()?;
            }
            Ok(())
        })?;
    } else {
        connection.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
    }
    connection.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(connection)
}

fn classify(error: Error) -> Error {
    if let Error::Sqlite(rusqlite::Error::SqliteFailure(code, _)) = &error
        && matches!(
            code.code,
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
        )
    {
        return Error::Deadline("state.db busy".into());
    }
    error
}

pub(crate) fn read<T>(ledger: &Ledger, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
    transact(ledger, TransactionBehavior::Deferred, f)
}

pub(crate) fn write<T>(
    ledger: &Ledger,
    f: impl FnOnce(&Transaction<'_>) -> Result<T>,
) -> Result<T> {
    let (result, changed) = transact(ledger, TransactionBehavior::Immediate, |tx| {
        let before = tx.total_changes();
        let result = f(tx)?;
        Ok((result, tx.total_changes() != before))
    })?;
    // `transact` has committed and released its transaction before notifying. Collector
    // output is not an input change, and must not feed back into another collection.
    if changed && !OBSERVING.get() {
        crate::service::wake::notify(ledger);
    }
    Ok(result)
}

thread_local! {
    #[cfg(debug_assertions)]
    static READ_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static OBSERVING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn open_read_only(ledger: &Ledger) -> Result<Connection> {
    let connection = Connection::open_with_flags(
        database(ledger)?,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    connection.busy_timeout(ledger.budget.remaining("state.db")?)?;
    let current = version(&connection)?;
    if current != VERSION {
        return Err(Error::Invalid(format!(
            "read-only state.db schema version {current} does not match {VERSION}"
        )));
    }
    let revised = revision(&connection)?;
    if revised < REVISION {
        return Err(Error::Invalid(format!(
            "read-only state.db revision {revised} is older than {REVISION}"
        )));
    }
    connection.execute_batch("PRAGMA query_only=ON;")?;
    Ok(connection)
}

/// Read retained history without initializing, upgrading or writing to the store.
pub(crate) fn history<T>(
    ledger: &Ledger,
    f: impl FnOnce(&Transaction<'_>) -> Result<T>,
) -> Result<T> {
    let mut connection = open_read_only(ledger)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let result = f(&tx);
    tx.rollback()?;
    result
}

/// Visit decoded rows until the page is full. Look ahead without decoding the later row.
pub(crate) fn history_rows<T>(
    mut rows: rusqlite::Rows<'_>,
    decode: impl Fn(&rusqlite::Row<'_>) -> Result<T>,
    mut visit: impl FnMut(T, bool) -> Result<bool>,
) -> Result<()> {
    let mut row = rows.next()?;
    while let Some(current) = row {
        let value = decode(current)?;
        row = rows.next()?;
        if !visit(value, row.is_some())? {
            break;
        }
    }
    Ok(())
}

/// The debug fixture projector cannot initialize, repair or modify a store.
#[cfg(debug_assertions)]
pub(crate) fn read_only<T>(ledger: &Ledger, f: impl FnOnce() -> Result<T>) -> Result<T> {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            READ_ONLY.set(self.0);
        }
    }
    let _connection = open_read_only(ledger)?;
    let _reset = Reset(READ_ONLY.replace(true));
    f()
}

/// Producer writes on this thread do not invalidate their own inputs.
pub(crate) fn observing<T>(f: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            OBSERVING.set(self.0);
        }
    }
    let _reset = Reset(OBSERVING.replace(true));
    f()
}

/// The file a cached connection opened. A replaced or removed `state.db` has a new identity.
type Identity = (u64, u64);

thread_local! {
    /// Open connections, reused by later transactions on this thread. A connection is taken
    /// out for one transaction, so a nested transaction opens its own.
    static CONNECTIONS: std::cell::RefCell<std::collections::HashMap<std::path::PathBuf, (Identity, Connection)>> =
        std::cell::RefCell::default();
    /// The empty schema that a read sees when the host has no store yet.
    static EMPTY: std::cell::RefCell<Option<Connection>> = const { std::cell::RefCell::new(None) };
    /// Stores with a write transaction open on this thread. SQLite has one writer, so a
    /// second write from inside the first could only wait for itself.
    static WRITING: std::cell::RefCell<std::collections::HashSet<std::path::PathBuf>> =
        std::cell::RefCell::default();
}

/// Marks a store as written by this thread until dropped, including on unwind.
struct Writing(std::path::PathBuf);

impl Writing {
    fn enter(path: &std::path::Path) -> Result<Self> {
        if !WRITING.with_borrow_mut(|open| open.insert(path.to_path_buf())) {
            return Err(Error::Invalid(format!(
                "{} write started inside another write on the same thread",
                path.display()
            )));
        }
        Ok(Self(path.to_path_buf()))
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        WRITING.with_borrow_mut(|open| open.remove(&self.0));
    }
}

/// Close this thread's cached connections.
#[cfg(test)]
pub(crate) fn release() {
    CONNECTIONS.with_borrow_mut(std::collections::HashMap::clear);
}

fn identity(path: &std::path::Path) -> Result<Option<Identity>> {
    use std::os::unix::fs::MetadataExt as _;
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(Some((metadata.dev(), metadata.ino()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// A connection to this ledger's store: the cached one when it still opens the same file,
/// otherwise a new one. [`transact`] checks the schema version inside its transaction.
fn connection(ledger: &Ledger, path: &std::path::Path) -> Result<(Identity, Connection)> {
    if let Some((cached, connection)) = CONNECTIONS.with_borrow_mut(|open| open.remove(path))
        && identity(path)? == Some(cached)
    {
        return Ok((cached, connection));
    }
    opened(ledger, path)
}

fn opened(ledger: &Ledger, path: &std::path::Path) -> Result<(Identity, Connection)> {
    let connection = open(ledger)?;
    let opened =
        identity(path)?.ok_or_else(|| Error::Invalid(format!("{} disappeared", path.display())))?;
    Ok((opened, connection))
}

/// The schema version, read in the caller's transaction so that it takes no lock of its own.
fn schema_version(tx: &Transaction<'_>) -> Result<i64> {
    Ok(tx
        .prepare_cached("PRAGMA user_version")?
        .query_row([], |row| row.get(0))?)
}

#[cfg(test)]
thread_local! {
    static TRANSACTIONS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

#[cfg(test)]
pub(crate) fn transaction_counts() -> (usize, usize) {
    TRANSACTIONS.get()
}

fn transact<T>(
    ledger: &Ledger,
    behavior: TransactionBehavior,
    f: impl FnOnce(&Transaction<'_>) -> Result<T>,
) -> Result<T> {
    #[cfg(test)]
    {
        let (reads, writes) = TRANSACTIONS.get();
        TRANSACTIONS.set(if matches!(behavior, TransactionBehavior::Deferred) {
            (reads + 1, writes)
        } else {
            (reads, writes + 1)
        });
    }
    (|| {
        #[cfg(debug_assertions)]
        if READ_ONLY.get() {
            let mut connection = open_read_only(ledger)?;
            let tx = connection.transaction_with_behavior(behavior)?;
            let result = f(&tx);
            tx.rollback()?;
            return result;
        }
        let path = database(ledger)?;
        if matches!(behavior, TransactionBehavior::Deferred) && identity(&path)?.is_none() {
            // A read never creates the store: a host without one has empty tables. The
            // read is rolled back, so the shared empty schema stays empty.
            let mut connection = if let Some(connection) = EMPTY.take() {
                connection
            } else {
                let connection = Connection::open_in_memory()?;
                create(&connection)?;
                connection
            };
            let result = (|| {
                let tx = connection.transaction_with_behavior(behavior)?;
                f(&tx)
            })();
            EMPTY.set(Some(connection));
            return result;
        }
        let _writing = match behavior {
            TransactionBehavior::Deferred => None,
            _ => Some(Writing::enter(&path)?),
        };
        let (mut opened, mut connection) = connection(ledger, &path)?;
        connection.busy_timeout(ledger.budget.remaining("state.db")?)?;
        let mut tx = connection.transaction_with_behavior(behavior)?;
        if schema_version(&tx)? != VERSION {
            // Another release changed the schema. Opening the store again upgrades or refuses it.
            tx.rollback()?;
            (opened, connection) = self::opened(ledger, &path)?;
            tx = connection.transaction_with_behavior(behavior)?;
        }
        let result = f(&tx)?;
        tx.commit()?;
        CONNECTIONS.with_borrow_mut(|open| open.insert(path, (opened, connection)));
        Ok(result)
    })()
    .map_err(classify)
}

#[cfg(test)]
pub(crate) fn put_items(ledger: &Ledger, records: &impl serde::Serialize) -> Result<()> {
    let items: Vec<crate::items::Item> = serde_json::from_value(serde_json::to_value(records)?)?;
    write(ledger, |tx| {
        tx.execute("DELETE FROM items", [])?;
        crate::tables::sync_items(tx, &items)
    })
}

#[cfg(test)]
pub(crate) fn put_tickets(ledger: &Ledger, records: &impl serde::Serialize) -> Result<()> {
    let tickets: Vec<crate::work::Ticket> = serde_json::from_value(serde_json::to_value(records)?)?;
    write(ledger, |tx| {
        tx.execute("DELETE FROM tickets", [])?;
        crate::tables::sync_tickets(tx, &tickets)
    })
}

#[cfg(test)]
pub(crate) fn items(ledger: &Ledger) -> Result<serde_json::Value> {
    read(ledger, |tx| {
        Ok(serde_json::to_value(crate::tables::items(tx)?)?)
    })
}

/// The ask tables that store revision 21 adds, removed again, so that a test can emulate the
/// store of release 0.53.0.
#[cfg(test)]
pub(crate) const REVISION_21_LAYOUT_REMOVAL: &str = "DROP TABLE inbox_ask_refs;
     DROP TABLE web_ask_revisions;
     DROP TABLE web_asks;";

/// The table and column that store revision 15 adds, removed again for older-store tests.
#[cfg(test)]
pub(crate) const REVISION_15_LAYOUT_REMOVAL: &str = "DROP TABLE web_question_asks;
     ALTER TABLE host_snapshot_probe_agent_panes DROP COLUMN session_ended;";

/// The column that store revision 14 adds, removed again for older-store tests.
#[cfg(test)]
pub(crate) const REVISION_14_LAYOUT_REMOVAL: &str =
    "ALTER TABLE host_snapshot_probe_agent_panes DROP COLUMN session_said;";

/// The table that store revision 13 adds, removed again, so that a test can emulate a store
/// written before it.
#[cfg(test)]
pub(crate) const REVISION_13_LAYOUT_REMOVAL: &str = "DROP TABLE lead_receipts;";

/// The tables and columns that store revision 12 adds, removed again. A store before revision
/// 12 also lacks every later revision: remove those first.
#[cfg(test)]
pub(crate) const REVISION_12_LAYOUT_REMOVAL: &str = "ALTER TABLE items DROP COLUMN branch_retired;
     ALTER TABLE items DROP COLUMN branch_gone;
     ALTER TABLE host_marks_entries DROP COLUMN branch_gone;
     ALTER TABLE host_peer_handoffs DROP COLUMN branch_gone;
     DROP TABLE retained_branch_probes;";

#[cfg(test)]
pub(crate) const DISMISSALS_LAYOUT_REMOVAL: &str = "DROP TABLE owner_dismissals;
     DROP INDEX web_reviews_open;
     ALTER TABLE web_reviews DROP COLUMN dismissed_ms;
     CREATE INDEX web_reviews_open ON web_reviews(session, path, latest_ms) WHERE decision IS NULL;
     PRAGMA user_version=10;";

#[cfg(test)]
pub(crate) fn remove_revision_12(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(DISMISSALS_LAYOUT_REMOVAL)?;
    conn.execute_batch(REVISION_15_LAYOUT_REMOVAL)?;
    conn.execute_batch(REVISION_14_LAYOUT_REMOVAL)?;
    conn.execute_batch(REVISION_13_LAYOUT_REMOVAL)?;
    conn.execute_batch(REVISION_12_LAYOUT_REMOVAL)?;
    conn.execute_batch("UPDATE store_revision SET revision = 11;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::Item;
    use crate::tables::{sync_items, sync_tickets};
    use serde_json::json;
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    fn ledger() -> Ledger {
        Ledger::temporary()
    }

    fn item(id: &str) -> Item {
        Item {
            id: id.into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: id.into(),
            owner_pane: "w1:p1".into(),
            ..Item::default()
        }
    }

    fn stored(ledger: &Ledger) -> Vec<(i64, Option<i64>)> {
        read(ledger, |tx| {
            Ok(tx
                .prepare("SELECT seq, closed_ms FROM items ORDER BY seq")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?)
        })
        .unwrap()
    }

    #[test]
    fn a_cached_statement_is_not_compiled_again_for_new_bindings() {
        let ledger = ledger();
        write(&ledger, |tx| sync_items(tx, &[item("a")])).unwrap();
        for id in ["a", "b", "c"] {
            let recompiled = read(&ledger, |tx| {
                let mut statement = tx.prepare_cached(
                    "SELECT oid FROM item_recovery_predecessors WHERE item = ?1 ORDER BY position",
                )?;
                statement
                    .query_map([id], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(statement.get_status(rusqlite::StatementStatus::RePrepare))
            })
            .unwrap();
            assert_eq!(recompiled, 0, "{id}");
        }
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn commit_wake_is_after_commit_and_ignores_rollback_noop_and_producer_writes() {
        use std::os::unix::net::UnixDatagram;
        let ledger = ledger();
        std::fs::create_dir_all(&ledger.dir).unwrap();
        let listener = UnixDatagram::bind(ledger.dir.join("observation-wake.sock")).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut bytes = [0; 16];
        let empty = |bytes: &mut [u8]| {
            assert_eq!(
                listener.recv(bytes).unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        };
        write(&ledger, |tx| {
            sync_items(tx, &[item("committed")])?;
            empty(&mut bytes);
            Ok(())
        })
        .unwrap();
        assert_eq!(listener.recv(&mut bytes).unwrap(), 6);
        assert_eq!(items(&ledger).unwrap()[0]["id"], "committed");
        assert!(
            write(&ledger, |tx| {
                sync_items(tx, &[item("rolled-back")])?;
                Err::<(), _>(Error::Invalid("rollback".into()))
            })
            .is_err()
        );
        empty(&mut bytes);
        write(&ledger, |tx| sync_items(tx, &[item("committed")])).unwrap();
        empty(&mut bytes);
        observing(|| write(&ledger, |tx| sync_items(tx, &[item("producer")]))).unwrap();
        empty(&mut bytes);
        write(&ledger, |tx| sync_items(tx, &[item("next-input")])).unwrap();
        assert_eq!(listener.recv(&mut bytes).unwrap(), 6);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    #[cfg(debug_assertions)]
    fn read_only_fixture_refuses_writes_and_mismatched_versions_without_touching_the_store() {
        let ledger = ledger();
        write(&ledger, |tx| sync_items(tx, &[item("saved")])).unwrap();
        release();
        let path = ledger.dir.join("state.db");
        let before = std::fs::read(&path).unwrap();
        let error = read_only(&ledger, || {
            write(&ledger, |tx| sync_items(tx, &[item("forbidden")]))
        })
        .unwrap_err();
        assert!(error.to_string().contains("readonly"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .pragma_update(None, "user_version", VERSION - 1)
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let error = read_only(&ledger, || Ok(())).unwrap_err();
        assert!(error.to_string().contains("does not match"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn sync_updates_only_changed_rows_and_keeps_order() {
        let ledger = ledger();
        let mut records = vec![item("first"), item("second"), item("third")];
        write(&ledger, |tx| {
            tx.execute_batch("CREATE TABLE updates (id TEXT); CREATE TRIGGER item_updates AFTER UPDATE ON items BEGIN INSERT INTO updates VALUES (new.id); END;")?;
            sync_items(tx, &records)
        }).unwrap();
        let before = stored(&ledger);
        records[1].closed_ms = Some(100);
        write(&ledger, |tx| sync_items(tx, &records)).unwrap();
        let after = stored(&ledger);
        assert_eq!(before[0], after[0]);
        assert_eq!(before[2], after[2]);
        assert_eq!(before[1].0, after[1].0);
        assert_eq!(after[1].1, Some(100));
        assert_eq!(items(&ledger).unwrap(), json!(records));
        write(&ledger, |tx| sync_items(tx, &records)).unwrap();
        let updates: Vec<String> = read(&ledger, |tx| {
            Ok(tx
                .prepare("SELECT id FROM updates")?
                .query_map([], |row| row.get(0))?
                .collect::<std::result::Result<_, _>>()?)
        })
        .unwrap();
        assert_eq!(updates, ["second"]);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn sync_appends_new_ids_and_deletes_missing_ids() {
        let ledger = ledger();
        put_items(&ledger, &vec![item("first"), item("second")]).unwrap();
        let before = stored(&ledger);
        write(&ledger, |tx| {
            sync_items(tx, &[item("second"), item("third")])
        })
        .unwrap();
        let after = stored(&ledger);
        assert_eq!(before[1], after[0]);
        assert!(after[1].0 > after[0].0);
        assert_eq!(
            items(&ledger).unwrap(),
            json!([item("second"), item("third")])
        );
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn every_item_field_survives_a_round_trip() {
        let ledger = ledger();
        let mut full = item("full");
        full.owner_session = Some("session".into());
        full.name = Some("worker".into());
        full.closed_ms = Some(9);
        full.reply = Some(crate::items::Reply {
            seq: 3,
            result_id: Some("result".into()),
            text: "FINAL".into(),
            captured_ms: 4,
            reported_ms: Some(5),
            done: true,
        });
        full.signal = Some(crate::items::ItemSignal {
            kind: crate::lifecycle::Signal::Ask,
            text: "why?".into(),
            event_id: "event".into(),
            recorded_ms: 6,
            session: None,
            reported_ms: None,
        });
        full.native_done = true;
        full.branch = Some(crate::done::Branch {
            repo: "/repo".into(),
            name: "feat/x".into(),
            ahead: 2,
            landed: false,
            gone: None,
        });
        full.recovery = Some(crate::preservation::Recovery {
            host: "local".into(),
            repository: "/repo".into(),
            id: "recovery".into(),
            pinned_oid: "0".repeat(40),
            predecessors: vec!["1".repeat(40), "2".repeat(40)],
            operation: "close".into(),
            item: Some("full".into()),
        });
        put_items(&ledger, &vec![full.clone()]).unwrap();
        assert_eq!(items(&ledger).unwrap(), json!([full]));
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn newer_version_refuses_reads_and_writes_without_changing_database() {
        let ledger = ledger();
        // This thread's cached connection must notice the newer schema too.
        write(&ledger, |_| Ok(())).unwrap();
        let path = ledger.dir.join("state.db");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(&format!("PRAGMA user_version={};", VERSION + 1))
            .unwrap();
        connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        drop(connection);
        let before = std::fs::read(&path).unwrap();
        for error in [
            read(&ledger, |_| Ok(())).unwrap_err(),
            write(&ledger, |_| Ok(())).unwrap_err(),
            crate::lead_store::list(&ledger).unwrap_err(),
        ] {
            assert!(matches!(error, Error::Invalid(_)), "{error}");
            assert!(error.to_string().contains(&format!(
                "schema version {} is newer than supported version {VERSION}",
                VERSION + 1
            )));
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn unread_reply_upgrade_preserves_existing_items() {
        let ledger = ledger();
        write(&ledger, |tx| sync_items(tx, &[item("keep")])).unwrap();
        release();
        let conn = Connection::open(ledger.dir.join("state.db")).unwrap();
        remove_revision_12(&conn).unwrap();
        conn.execute_batch("ALTER TABLE host_snapshot_probe_agent_panes DROP COLUMN session_reply_id; ALTER TABLE host_marks_entries DROP COLUMN end_turn_message; DROP TABLE autonomy_fleet; DROP TABLE autonomy_agents; DROP TABLE autonomy_decisions; DROP TABLE lead_requests; DROP TABLE lead_members; DROP TABLE store_revision; PRAGMA user_version=6;").unwrap();
        drop(conn);
        assert_eq!(items(&ledger).unwrap(), json!([item("keep")]));
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn lead_request_upgrade_preserves_existing_rows() {
        let ledger = ledger();
        write(&ledger, |tx| sync_items(tx, &[item("keep")])).unwrap();
        release();
        let conn = Connection::open(ledger.dir.join("state.db")).unwrap();
        remove_revision_12(&conn).unwrap();
        conn.execute_batch(
            "DROP TABLE lead_requests; DROP TABLE lead_members; DROP TABLE store_revision; PRAGMA user_version=9;",
        )
        .unwrap();
        drop(conn);
        assert_eq!(items(&ledger).unwrap(), json!([item("keep")]));
        read(&ledger, |tx| {
            assert_eq!(
                tx.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?,
                VERSION
            );
            assert_eq!(
                tx.query_row("SELECT COUNT(*) FROM lead_requests", [], |row| row
                    .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
        .unwrap();
    }

    /// The store as the previous release (version 10, no revision record) left it.
    fn previous_release(ledger: &Ledger) {
        write(ledger, |tx| sync_items(tx, &[item("keep")])).unwrap();
        release();
        let conn = Connection::open(ledger.dir.join("state.db")).unwrap();
        remove_revision_12(&conn).unwrap();
        conn.execute_batch("DROP TABLE lead_members; DROP TABLE store_revision;")
            .unwrap();
    }

    #[test]
    fn an_upgrade_with_no_revision_record_backfills_lead_members() {
        let ledger = ledger();
        previous_release(&ledger);
        assert_eq!(items(&ledger).unwrap(), json!([item("keep")]));
        read(&ledger, |tx| {
            assert_eq!(version(tx)?, VERSION);
            assert_eq!(revision(tx)?, REVISION);
            assert_eq!(
                tx.query_row("SELECT item_id FROM lead_members", [], |row| row
                    .get::<_, String>(0))?,
                "keep"
            );
            Ok(())
        })
        .unwrap();
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn branch_retention_upgrades_revision_11_in_place() {
        let ledger = ledger();
        write(&ledger, |tx| sync_items(tx, &[item("keep")])).unwrap();
        release();
        let conn = Connection::open(ledger.dir.join("state.db")).unwrap();
        remove_revision_12(&conn).unwrap();
        assert_eq!(version(&conn).unwrap(), 10);
        drop(conn);

        assert_eq!(items(&ledger).unwrap(), json!([item("keep")]));
        assert!(
            crate::host_store::reserve_branch_probe(&ledger, "/repo/.git", "feature", 1, 3600)
                .unwrap()
        );
        read(&ledger, |tx| {
            assert_eq!(version(tx)?, VERSION);
            assert_eq!(revision(tx)?, REVISION);
            assert!(crate::tables::items(tx)?[0].branch_retired.is_none());
            Ok(())
        })
        .unwrap();
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn receipt_revision_upgrades_in_place() -> Result<()> {
        let ledger = Ledger::temporary();
        write(&ledger, |tx| sync_items(tx, &[item("keep")]))?;
        release();
        let connection = Connection::open(ledger.dir.join("state.db"))?;
        connection.execute_batch(DISMISSALS_LAYOUT_REMOVAL)?;
        connection.execute_batch(REVISION_15_LAYOUT_REMOVAL)?;
        connection.execute_batch(REVISION_14_LAYOUT_REMOVAL)?;
        connection.execute_batch(REVISION_13_LAYOUT_REMOVAL)?;
        connection.execute_batch("UPDATE store_revision SET revision = 12;")?;
        drop(connection);
        assert_eq!(items(&ledger)?, json!([item("keep")]));
        read(&ledger, |tx| {
            assert_eq!(version(tx)?, VERSION);
            assert_eq!(revision(tx)?, REVISION);
            assert_eq!(
                tx.query_row("SELECT count(*) FROM lead_receipts", [], |row| row
                    .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
    }

    #[test]
    fn session_said_upgrades_revision_13_in_place() -> Result<()> {
        let ledger = Ledger::temporary();
        write(&ledger, |tx| sync_items(tx, &[item("keep")]))?;
        let mut snapshot = serde_json::from_value::<crate::node::Snapshot>(json!({
            "sampled_ms": 7,
            "probe": {
                "host":"local", "label":"local", "load1":0, "cores":4,
                "memory":{"used_bytes":0,"total_bytes":0}, "disk_free_percent":50,
                "agents":{"total":2,"by_status":{}}, "reservations":[], "panes":[],
                "agent_panes":[
                    {"pane":"with-transcript","state":"idle","transcript":"session.jsonl",
                     "transcript_modified":7,"session":{"activity":"Checking"}},
                    {"pane":"without-transcript","state":"idle","transcript_modified":7}
                ]
            }
        }))?;
        crate::host_store::put_snapshot(&ledger, &snapshot)?;
        release();
        let connection = Connection::open(ledger.dir.join("state.db"))?;
        connection.execute_batch(REVISION_15_LAYOUT_REMOVAL)?;
        connection.execute_batch(REVISION_14_LAYOUT_REMOVAL)?;
        connection.execute_batch(DISMISSALS_LAYOUT_REMOVAL)?;
        connection.execute_batch("UPDATE store_revision SET revision = 13;")?;
        drop(connection);

        assert_eq!(items(&ledger)?, json!([item("keep")]));
        snapshot.probe.agent_panes[0].transcript_modified = None;
        assert_eq!(
            crate::host_store::snapshot(&ledger)?,
            Some(snapshot.clone())
        );
        read(&ledger, |tx| {
            assert_eq!(version(tx)?, VERSION);
            assert_eq!(revision(tx)?, REVISION);
            Ok(())
        })?;
        snapshot.probe.agent_panes[0].session.said = Some("Checks passed.".into());
        crate::host_store::put_snapshot(&ledger, &snapshot)?;
        assert_eq!(crate::host_store::snapshot(&ledger)?, Some(snapshot));
        Ok(())
    }

    #[test]
    fn a_newer_revision_is_used_and_never_lowered() {
        let ledger = ledger();
        write(&ledger, |tx| sync_items(tx, &[item("keep")])).unwrap();
        release();
        let conn = Connection::open(ledger.dir.join("state.db")).unwrap();
        conn.execute_batch(&format!(
            "CREATE TABLE later (value TEXT); UPDATE store_revision SET revision = {};",
            REVISION + 1
        ))
        .unwrap();
        drop(conn);
        write(&ledger, |tx| sync_items(tx, &[item("keep"), item("next")])).unwrap();
        assert_eq!(items(&ledger).unwrap(), json!([item("keep"), item("next")]));
        read(&ledger, |tx| {
            assert_eq!(version(tx)?, VERSION);
            assert_eq!(revision(tx)?, REVISION + 1);
            Ok(())
        })
        .unwrap();
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn an_older_store_starts_again_empty() {
        let ledger = ledger();
        std::fs::create_dir_all(&ledger.dir).unwrap();
        let connection = Connection::open(ledger.dir.join("state.db")).unwrap();
        connection
            .execute_batch(&format!(
                "CREATE TABLE items (seq INTEGER PRIMARY KEY, record TEXT);
                 INSERT INTO items (record) VALUES ('{{}}');
                 PRAGMA user_version={};",
                5
            ))
            .unwrap();
        drop(connection);
        assert_eq!(items(&ledger).unwrap(), json!([]));
        write(&ledger, |tx| sync_items(tx, &[item("new")])).unwrap();
        assert_eq!(items(&ledger).unwrap(), json!([item("new")]));
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn concurrent_connections_both_commit_on_a_new_database() {
        let ledger = ledger();
        let barrier = Arc::new(Barrier::new(2));
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..2)
                .map(|thread| {
                    let ledger = &ledger;
                    let barrier = Arc::clone(&barrier);
                    scope.spawn(move || {
                        barrier.wait();
                        for index in 0..10 {
                            write(ledger, |tx| {
                                let mut records = crate::tables::items(tx)?;
                                records.push(item(&format!("{thread}-{index}")));
                                sync_items(tx, &records)
                            })
                            .unwrap();
                        }
                    })
                })
                .collect();
            for handle in handles {
                handle.join().unwrap();
            }
        });
        let records = items(&ledger).unwrap();
        assert_eq!(records.as_array().unwrap().len(), 20);
        for thread in 0..2 {
            for index in 0..10 {
                assert!(
                    records
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|record| record["id"] == format!("{thread}-{index}"))
                );
            }
        }
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn lead_schema_is_created_at_the_supported_version() {
        let ledger = ledger();
        write(&ledger, |tx| {
            let version: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            assert_eq!(version, VERSION);
            assert_eq!(revision(tx)?, REVISION);
            assert!(!crate::lead_store::exists_in(tx, "absent")?);
            let columns: Vec<String> = tx
                .prepare("PRAGMA table_info(leads)")?
                .query_map([], |row| row.get(1))?
                .collect::<rusqlite::Result<_>>()?;
            assert!(columns.iter().any(|column| column == "terminal"));
            assert!(columns.iter().any(|column| column == "close_requested_ms"));
            assert!(!columns.iter().any(|column| column == "owner_pane"));
            Ok(())
        })
        .unwrap();
        assert!(crate::lead_store::list(&ledger).unwrap().is_empty());
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn reading_an_absent_store_creates_nothing() {
        let ledger = ledger();
        assert_eq!(items(&ledger).unwrap(), json!([]));
        assert!(read(&ledger, crate::tables::tickets).unwrap().is_empty());
        assert!(crate::lead_store::list(&ledger).unwrap().is_empty());
        assert!(crate::lead_store::get(&ledger, "absent").unwrap().is_none());
        assert!(!read(&ledger, |tx| crate::lead_store::exists_in(tx, "absent")).unwrap());
        assert!(!ledger.dir.exists());
    }

    #[test]
    fn failed_write_rolls_back_both_collections() {
        let ledger = ledger();
        let request = crate::admissions::fixtures::request("request", "w1:p1", None);
        let ticket: crate::work::Ticket = serde_json::from_value(json!({
            "id":"ticket","request":request,"created_ms":1,"state":"pending","waiting":false,
            "waiting_until_ms":null,"notified":false,"result":null,"error":null
        }))
        .unwrap();
        let error = write(&ledger, |tx| {
            sync_items(tx, &[item("item")])?;
            sync_tickets(tx, &[ticket])?;
            Err::<(), _>(Error::Invalid("abort".into()))
        })
        .unwrap_err();
        assert!(matches!(error, Error::Invalid(_)));
        assert_eq!(items(&ledger).unwrap(), json!([]));
        assert!(read(&ledger, crate::tables::tickets).unwrap().is_empty());
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }

    #[test]
    fn overlong_state_directory_refuses_before_opening_database() {
        let root = ledger();
        let prefix = std::path::absolute(&root.dir)
            .unwrap()
            .join("a".repeat(200));
        let padding = 512 - prefix.join("state.db-wal").as_os_str().len() - 1;
        let ledger = Ledger::new(prefix.join("b".repeat(padding)));
        assert_eq!(ledger.dir.join("state.db-wal").as_os_str().len(), 512);
        for error in [
            read(&ledger, |_| Ok(())).unwrap_err(),
            write(&ledger, |_| Ok(())).unwrap_err(),
        ] {
            assert!(matches!(error, Error::Invalid(_)), "{error}");
            let message = error.to_string();
            assert!(message.contains(ledger.dir.to_str().unwrap()), "{message}");
            assert!(
                message.contains(&ledger.dir.as_os_str().len().to_string()),
                "{message}"
            );
            assert!(message.contains("512-byte limit"), "{message}");
        }
        assert!(!root.dir.exists());
    }

    #[test]
    fn busy_database_uses_the_command_deadline() {
        let mut ledger = ledger();
        let mut connection = open(&ledger).unwrap();
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        // Give setup a generous command budget. Verify the timeout the store installs,
        // then refuse a genuine lock conflict immediately, without racing that deadline.
        ledger.budget =
            crate::budget::Budget::until(crate::budget::Moment::now() + Duration::from_secs(10));
        let error = read(&ledger, |contender| {
            let timeout: i64 = contender.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;
            assert!(
                (1..=10_000).contains(&timeout),
                "SQLite timeout {timeout} exceeds the command budget"
            );
            contender.execute_batch(
                "PRAGMA busy_timeout=0; CREATE TABLE deadline_contender (id INTEGER)",
            )?;
            Ok(())
        })
        .unwrap_err();
        assert!(
            matches!(error, Error::Deadline(ref detail) if detail == "state.db busy"),
            "{error}"
        );
        drop(tx);
        drop(connection);
        std::fs::remove_dir_all(ledger.dir).unwrap();
    }
}
