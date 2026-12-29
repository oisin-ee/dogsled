//! Host-local asks, their turn identity, revisions, and drafts.

use dogsled_contract::asks::{Ask, AskRevision, AskSummary};
use rusqlite::{Row, Transaction, params};

use crate::done::Turn;
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::rows::{self, Columns, decoded, number, required, text};

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS web_asks (
    id TEXT PRIMARY KEY NOT NULL, pane TEXT NOT NULL, session TEXT NOT NULL,
    cwd TEXT NOT NULL, path TEXT, title TEXT NOT NULL, description TEXT,
    terminal TEXT NOT NULL, turn_seq INTEGER, turn_since_ms INTEGER, source TEXT NOT NULL,
    latest_ms INTEGER NOT NULL, general TEXT NOT NULL,
    notes BLOB NOT NULL, answers BLOB NOT NULL, outcome BLOB,
    withdrawn_ms INTEGER, dismissed_ms INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS web_asks_open ON web_asks(latest_ms, id)
    WHERE outcome IS NULL AND withdrawn_ms IS NULL AND dismissed_ms IS NULL;
CREATE INDEX IF NOT EXISTS web_asks_pane ON web_asks(pane, latest_ms, id);
CREATE INDEX IF NOT EXISTS web_asks_path ON web_asks(session, path, latest_ms, id)
    WHERE outcome IS NULL AND dismissed_ms IS NULL;
CREATE TABLE IF NOT EXISTS web_ask_revisions (
    ask TEXT NOT NULL REFERENCES web_asks(id) ON DELETE CASCADE,
    n INTEGER NOT NULL CHECK(n BETWEEN 1 AND 4294967295),
    content TEXT NOT NULL, blocks BLOB NOT NULL, submitted_ms INTEGER NOT NULL,
    PRIMARY KEY (ask, n)
) STRICT;
CREATE TABLE IF NOT EXISTS inbox_ask_refs (
    record TEXT PRIMARY KEY NOT NULL REFERENCES inbox_records(id) ON DELETE CASCADE,
    reference BLOB NOT NULL
) STRICT;
";

const OPEN: &str = "outcome IS NULL AND withdrawn_ms IS NULL AND dismissed_ms IS NULL";

#[derive(Debug, serde::Deserialize)]
pub(crate) struct Entry {
    pub ask: Ask,
    pub terminal: String,
    pub turn: Turn,
    /// A retry must name the same input, even after local media URLs have been rewritten.
    pub source: String,
}

fn decode_required<T: serde::de::DeserializeOwned>(row: &Row<'_>, column: &str) -> Result<T> {
    decoded(row, column)?.ok_or_else(|| Error::Invalid(format!("ask has no {column}")))
}

fn turn(row: &Row<'_>) -> Result<Turn> {
    Ok(Turn {
        state_change_seq: number(row, "turn_seq")?,
        state_since_ms: number(row, "turn_since_ms")?,
    })
}

fn load(tx: &Transaction<'_>, row: &Row<'_>, history: bool) -> Result<Entry> {
    let id = required(row, "id")?;
    let query = if history {
        "SELECT * FROM web_ask_revisions WHERE ask = ?1 ORDER BY n"
    } else {
        "SELECT * FROM web_ask_revisions WHERE ask = ?1 ORDER BY n DESC LIMIT 1"
    };
    let mut statement = tx.prepare_cached(query)?;
    let mut rows = statement.query([&id])?;
    let mut revisions = Vec::new();
    while let Some(row) = rows.next()? {
        revisions.push(AskRevision {
            n: row.get("n")?,
            content: required(row, "content")?,
            blocks: decode_required(row, "blocks")?,
            submitted_ms: rows::unsigned(row.get("submitted_ms")?)?,
        });
    }
    Ok(Entry {
        ask: Ask {
            id,
            pane: required(row, "pane")?,
            session: required(row, "session")?,
            cwd: required(row, "cwd")?,
            path: text(row, "path")?,
            title: required(row, "title")?,
            description: text(row, "description")?,
            revisions,
            notes: decode_required(row, "notes")?,
            answers: decode_required(row, "answers")?,
            general: required(row, "general")?,
            outcome: decoded(row, "outcome")?,
            withdrawn_ms: number(row, "withdrawn_ms")?,
            dismissed_ms: number(row, "dismissed_ms")?,
        },
        terminal: required(row, "terminal")?,
        turn: turn(row)?,
        source: required(row, "source")?,
    })
}

pub(crate) fn get(tx: &Transaction<'_>, id: &str) -> Result<Option<Entry>> {
    let mut statement = tx.prepare_cached("SELECT * FROM web_asks WHERE id = ?1")?;
    let mut rows = statement.query([id])?;
    rows.next()?.map(|row| load(tx, row, true)).transpose()
}

pub(crate) fn continuation(
    tx: &Transaction<'_>,
    session: &str,
    path: &str,
) -> Result<Option<Entry>> {
    let mut statement = tx.prepare_cached(
        "SELECT * FROM web_asks WHERE session = ?1 AND path = ?2
         AND outcome IS NULL AND dismissed_ms IS NULL ORDER BY latest_ms DESC, id DESC LIMIT 1",
    )?;
    let mut rows = statement.query(params![session, path])?;
    rows.next()?.map(|row| load(tx, row, true)).transpose()
}

pub(crate) fn retry(
    tx: &Transaction<'_>,
    entry: &Entry,
    autonomous: bool,
) -> Result<Option<Entry>> {
    let mut statement = tx.prepare_cached(
        "SELECT * FROM web_asks WHERE pane = ?1 AND session = ?2 AND terminal = ?3 AND source = ?4
         AND withdrawn_ms IS NULL AND dismissed_ms IS NULL
         AND (turn_seq = ?5 OR turn_since_ms = ?6) ORDER BY latest_ms DESC, id DESC",
    )?;
    let mut rows = statement.query(params![
        entry.ask.pane,
        entry.ask.session,
        entry.terminal,
        entry.source,
        entry.turn.state_change_seq.map(rows::integer).transpose()?,
        entry.turn.state_since_ms.map(rows::integer).transpose()?,
    ])?;
    while let Some(row) = rows.next()? {
        if turn(row)?.same_as(&entry.turn) {
            let saved = load(tx, row, true)?;
            if saved.ask.outcome.as_ref().map(|outcome| outcome.autonomous)
                == autonomous.then_some(true)
            {
                return Ok(Some(saved));
            }
        }
    }
    Ok(None)
}

pub(crate) fn pending(ledger: &Ledger) -> Result<Vec<AskSummary>> {
    crate::store::read(ledger, |tx| {
        let mut statement = tx.prepare_cached(&format!(
            "SELECT * FROM web_asks WHERE {OPEN} ORDER BY latest_ms, id"
        ))?;
        let mut rows = statement.query([])?;
        let mut pending = Vec::new();
        while let Some(row) = rows.next()? {
            pending.push(load(tx, row, false)?.ask.summary(crate::hosts::LOCAL));
        }
        Ok(pending)
    })
}

pub(crate) fn put(tx: &Transaction<'_>, entry: &Entry) -> Result<()> {
    let ask = &entry.ask;
    let latest = ask
        .latest()
        .ok_or_else(|| Error::Invalid("ask has no revision".into()))?;
    let mut columns = Columns::default();
    columns.text("id", Some(&ask.id));
    columns.text("pane", Some(&ask.pane));
    columns.text("session", Some(&ask.session));
    columns.text("cwd", Some(&ask.cwd));
    columns.text("path", ask.path.as_deref());
    columns.text("title", Some(&ask.title));
    columns.text("description", ask.description.as_deref());
    columns.text("terminal", Some(&entry.terminal));
    columns.text("source", Some(&entry.source));
    columns.number("turn_seq", entry.turn.state_change_seq)?;
    columns.number("turn_since_ms", entry.turn.state_since_ms)?;
    columns.number("latest_ms", Some(latest.submitted_ms))?;
    columns.text("general", Some(&ask.general));
    columns.message("notes", Some(&ask.notes))?;
    columns.message("answers", Some(&ask.answers))?;
    columns.message("outcome", ask.outcome.as_ref())?;
    columns.number("withdrawn_ms", ask.withdrawn_ms)?;
    columns.number("dismissed_ms", ask.dismissed_ms)?;
    columns.upsert(tx, "web_asks", "id")
}

pub(crate) fn append(tx: &Transaction<'_>, entry: &Entry) -> Result<()> {
    put(tx, entry)?;
    let latest = entry
        .ask
        .latest()
        .ok_or_else(|| Error::Invalid("ask has no revision".into()))?;
    tx.execute(
        "INSERT INTO web_ask_revisions (ask, n, content, blocks, submitted_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![entry.ask.id, latest.n, latest.content, rows::message(&latest.blocks)?, rows::integer(latest.submitted_ms)?],
    )?;
    Ok(())
}

pub(crate) fn withdraw_others(tx: &Transaction<'_>, entry: &Entry, now: u64) -> Result<()> {
    tx.execute(
        &format!("UPDATE web_asks SET withdrawn_ms = ?3 WHERE pane = ?1 AND id <> ?2 AND {OPEN}"),
        params![entry.ask.pane, entry.ask.id, rows::integer(now)?],
    )?;
    Ok(())
}

/// Herdr gives a restored pane a new terminal, and Pi resumes its session in it. The agent's
/// open ask follows that session, so its outcome goes to the inbox that the agent reads.
/// Herdr also counts the agent's turns again, so the ask takes the restored agent's count.
pub(crate) fn follow_session(tx: &Transaction<'_>, agent: &crate::probe::Agent) -> Result<()> {
    let Some((session, terminal)) = agent.identity() else {
        return Ok(());
    };
    tx.prepare_cached(&format!(
        "UPDATE web_asks SET terminal = ?3, turn_seq = ?4, turn_since_ms = ?5
         WHERE pane = ?1 AND session = ?2 AND terminal <> ?3 AND {OPEN}"
    ))?
    .execute(params![
        agent.pane,
        session,
        terminal,
        agent.state_change_seq.map(rows::integer).transpose()?,
        agent.state_since_ms.map(rows::integer).transpose()?,
    ])?;
    Ok(())
}

/// Withdraw the open ask of an agent that works in a later turn. A turn in a restored
/// terminal is always later than an ask from the terminal before it.
pub(crate) fn withdraw_earlier(
    tx: &Transaction<'_>,
    agent: &crate::probe::Agent,
    now: u64,
) -> Result<()> {
    let Some((session, terminal)) = agent.identity() else {
        return Ok(());
    };
    if agent.state != "working" {
        return Ok(());
    }
    tx.prepare_cached(&format!(
        "UPDATE web_asks SET withdrawn_ms = ?4 WHERE pane = ?1 AND session = ?2
          AND {OPEN} AND (terminal <> ?3 OR turn_seq < ?5 OR turn_since_ms < ?6)"
    ))?
    .execute(params![
        agent.pane,
        session,
        terminal,
        rows::integer(now)?,
        agent.state_change_seq.map(rows::integer).transpose()?,
        agent.state_since_ms.map(rows::integer).transpose()?,
    ])?;
    Ok(())
}

/// Open asks for tests, saved as `end_turn` saves them.
#[cfg(test)]
pub(crate) mod fixture {
    use dogsled_contract::asks::{Ask, AskRevision};
    use serde_json::json;

    use super::Entry;
    use crate::error::{Error, Result};
    use crate::ledger::Ledger;

    /// The terminal whose inbox gets the outcome.
    pub(crate) const TERMINAL: &str = "term_a";

    /// An open ask `id` from `pane`: a plan when `path` is given, else one question.
    /// The question recommends "A" when `recommended` is set.
    pub(crate) fn open(
        ledger: &Ledger,
        id: &str,
        pane: &str,
        path: Option<&str>,
        recommended: bool,
    ) -> Result<Entry> {
        let mut question = json!({"id": "q", "type": "single", "question": "Which?",
            "options": ["A", "B"]});
        if recommended {
            question["recommended"] = json!("A");
        }
        let invalid = |error: dogsled_contract::asks::AskError| Error::Invalid(error.to_string());
        let (content, blocks) = if path.is_some() {
            let content = "# Plan\nShip it.\n".to_owned();
            let blocks = dogsled_contract::asks::document_blocks(&content).map_err(invalid)?;
            (content, blocks)
        } else {
            let form = serde_json::from_value(json!({"questions": [question]}))?;
            (
                String::new(),
                dogsled_contract::asks::form_blocks(&form).map_err(invalid)?,
            )
        };
        let entry = Entry {
            ask: Ask {
                id: id.into(),
                pane: pane.into(),
                session: "session".into(),
                cwd: "/repo".into(),
                path: path.map(Into::into),
                title: id.into(),
                description: None,
                revisions: vec![AskRevision {
                    n: 1,
                    content,
                    blocks,
                    submitted_ms: 1,
                }],
                notes: Vec::new(),
                answers: Vec::new(),
                general: String::new(),
                outcome: None,
                withdrawn_ms: None,
                dismissed_ms: None,
            },
            terminal: TERMINAL.into(),
            turn: crate::done::Turn {
                state_change_seq: Some(1),
                state_since_ms: None,
            },
            source: id.into(),
        };
        crate::store::write(ledger, |tx| super::append(tx, &entry))?;
        Ok(entry)
    }
}
