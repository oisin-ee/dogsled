//! Store revision 22: the plan reviews and question forms of earlier releases become asks
//! with the same IDs, so their links, decisions and outcomes stay readable on the Ask page.
//!
//! The legacy tables stay in the schema, because a release of the same store version may
//! still open the store. The migration empties them.

use dogsled_contract::asks::{self, Ask, AskRevision, Block, Outcome, OutcomeKind};
use dogsled_contract::documents::Annotation;
use dogsled_contract::questions::{QuestionSet, ResponseItem};
use rusqlite::{Row, Transaction};

use super::asks::{Entry, append, put};
use crate::done::Turn;
use crate::error::{Error, Result};
use crate::rows::{self, decoded, number, required, text};

/// The notes of a review that autonomous mode approved.
const AUTONOMOUS_NOTES: &str = "Approved by autonomous mode";

/// A legacy item that no `end_turn` turn asked.
const NO_TURN: Turn = Turn {
    state_change_seq: None,
    state_since_ms: None,
};

/// The legacy rows, children first: foreign keys may be off while the store upgrades.
const CLEAR: &str = "DELETE FROM web_annotation_images;
DELETE FROM web_review_annotations;
DELETE FROM web_review_revisions;
DELETE FROM web_reviews;
DELETE FROM web_answer_attachments;
DELETE FROM web_answers;
DELETE FROM web_question_asks;
DELETE FROM web_questions;";

/// Move every recorded review and question into the ask tables, then empty the legacy
/// tables. A closed item keeps its outcome. An open item that no terminal waits for
/// (`submit_plan` and `interview`) is withdrawn at `now`: nothing could deliver its outcome.
/// An open question that `end_turn` asked stays open for its terminal and turn.
pub(crate) fn migrate(tx: &Transaction<'_>, now: u64) -> Result<()> {
    for id in ids(tx, "SELECT id FROM web_reviews ORDER BY latest_ms, id")? {
        let entry = review(tx, &id, now)?;
        save(tx, &entry)?;
    }
    for id in ids(tx, "SELECT id FROM web_questions ORDER BY created_ms, id")? {
        let entry = question(tx, &id, now)?;
        save(tx, &entry)?;
    }
    tx.execute_batch(CLEAR)?;
    Ok(())
}

fn ids(tx: &Transaction<'_>, query: &str) -> Result<Vec<String>> {
    let mut statement = tx.prepare(query)?;
    let ids = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

/// Append each revision in order, then write the ask's final state.
fn save(tx: &Transaction<'_>, entry: &Entry) -> Result<()> {
    if super::asks::get(tx, &entry.ask.id)?.is_some() {
        return Err(Error::Invalid(format!(
            "ask {} already exists; the legacy item cannot move",
            entry.ask.id
        )));
    }
    let mut partial = Entry {
        ask: Ask {
            revisions: Vec::new(),
            ..entry.ask.clone()
        },
        terminal: entry.terminal.clone(),
        turn: entry.turn.clone(),
        source: entry.source.clone(),
    };
    for revision in &entry.ask.revisions {
        partial.ask.revisions.push(revision.clone());
        append(tx, &partial)?;
    }
    put(tx, entry)
}

fn one_row<T>(
    tx: &Transaction<'_>,
    query: &str,
    id: &str,
    read: impl FnOnce(&Row<'_>) -> Result<T>,
) -> Result<T> {
    let mut statement = tx.prepare(query)?;
    let mut rows = statement.query([id])?;
    let row = rows
        .next()?
        .ok_or_else(|| Error::Invalid(format!("legacy item {id} is gone")))?;
    read(row)
}

/// The blocks of a plan revision. Text that is not a valid ask document stays one prose
/// block, so the plan stays readable.
fn plan_blocks(content: &str) -> Vec<Block> {
    asks::document_blocks(content).unwrap_or_else(|_| {
        vec![Block::Prose {
            start_line: 1,
            end_line: content.lines().count().max(1),
            text: content.to_owned(),
            images: Vec::new(),
        }]
    })
}

fn review(tx: &Transaction<'_>, id: &str, now: u64) -> Result<Entry> {
    let mut revisions = Vec::new();
    let mut statement =
        tx.prepare("SELECT * FROM web_review_revisions WHERE review = ?1 ORDER BY position")?;
    let mut rows = statement.query([id])?;
    while let Some(row) = rows.next()? {
        let content: String = required(row, "content")?;
        revisions.push(AskRevision {
            n: row.get("n")?,
            blocks: plan_blocks(&content),
            content,
            submitted_ms: rows::unsigned(row.get("submitted_ms")?)?,
        });
    }
    let mut notes = Vec::new();
    let mut statement =
        tx.prepare("SELECT * FROM web_review_annotations WHERE review = ?1 ORDER BY position")?;
    let mut rows = statement.query([id])?;
    while let Some(row) = rows.next()? {
        let key: String = required(row, "id")?;
        notes.push(Annotation {
            id: required(row, "annotation_id")?,
            revision: row.get("revision")?,
            start_line: super::index(row, "start_line")?,
            end_line: super::index(row, "end_line")?,
            quote: required(row, "quote")?,
            comment: required(row, "comment")?,
            images: rows::list(
                tx,
                "SELECT path FROM web_annotation_images WHERE annotation = ?1 ORDER BY position",
                &key,
                |row| row.get(0),
            )?,
        });
    }
    one_row(tx, "SELECT * FROM web_reviews WHERE id = ?1", id, |row| {
        let path: String = required(row, "path")?;
        let latest = revisions
            .last()
            .ok_or_else(|| Error::Invalid(format!("review {id} has no revision")))?;
        let decided = number(row, "decided_ms")?;
        let dismissed_ms = number(row, "dismissed_ms")?;
        let mut ask = Ask {
            id: id.to_owned(),
            pane: required(row, "pane")?,
            session: required(row, "session")?,
            cwd: required(row, "cwd")?,
            title: asks::document_title(&latest.content, &path),
            path: Some(path),
            description: None,
            revisions,
            notes,
            answers: Vec::new(),
            general: required(row, "general")?,
            outcome: None,
            withdrawn_ms: None,
            dismissed_ms,
        };
        let notes = text(row, "notes")?;
        ask.outcome = match (text(row, "decision")?.as_deref(), decided) {
            (Some("approved"), Some(decided_ms)) => Some(Outcome {
                kind: OutcomeKind::Approve,
                reason: String::new(),
                text: ask.outcome_text(OutcomeKind::Approve, ""),
                decided_ms,
                autonomous: notes.as_deref() == Some(AUTONOMOUS_NOTES),
            }),
            (Some("changes_requested"), Some(decided_ms)) => Some(Outcome {
                kind: OutcomeKind::RequestChanges,
                reason: String::new(),
                text: required(row, "message")?,
                decided_ms,
                autonomous: false,
            }),
            (None, _) => None,
            _ => {
                return Err(Error::Invalid(format!(
                    "review {id} has an invalid decision"
                )));
            }
        };
        if ask.outcome.is_none() && ask.dismissed_ms.is_none() {
            ask.withdrawn_ms = Some(now);
        }
        Ok(Entry {
            ask,
            terminal: String::new(),
            turn: NO_TURN,
            source: format!("review:{id}"),
        })
    })
}

/// The answers of an answered question, in form order.
fn answers(tx: &Transaction<'_>, id: &str) -> Result<Vec<ResponseItem>> {
    let mut statement =
        tx.prepare("SELECT * FROM web_answers WHERE question = ?1 ORDER BY position")?;
    let mut rows = statement.query([id])?;
    let mut answers = Vec::new();
    while let Some(row) = rows.next()? {
        let key: String = required(row, "id")?;
        answers.push(ResponseItem {
            id: required(row, "response_id")?,
            value: decoded(row, "value_message")?
                .ok_or_else(|| Error::Invalid(format!("question {id} has an empty answer")))?,
            attachments: if row.get::<_, bool>("has_attachments")? {
                Some(rows::list(
                    tx,
                    "SELECT path FROM web_answer_attachments WHERE answer = ?1 ORDER BY position",
                    &key,
                    |row| row.get(0),
                )?)
            } else {
                None
            },
        });
    }
    Ok(answers)
}

/// The terminal and turn of a question that `end_turn` ask posted.
fn asked(tx: &Transaction<'_>, id: &str) -> Result<Option<(String, Turn)>> {
    let mut statement = tx.prepare("SELECT * FROM web_question_asks WHERE question = ?1")?;
    let mut rows = statement.query([id])?;
    rows.next()?
        .map(|row| {
            Ok((
                required(row, "terminal")?,
                Turn {
                    state_change_seq: number(row, "turn_seq")?,
                    state_since_ms: number(row, "turn_since_ms")?,
                },
            ))
        })
        .transpose()
}

fn question(tx: &Transaction<'_>, id: &str, now: u64) -> Result<Entry> {
    let asked = asked(tx, id)?;
    let answers = answers(tx, id)?;
    one_row(tx, "SELECT * FROM web_questions WHERE id = ?1", id, |row| {
        let form: QuestionSet = decoded(row, "form_message")?
            .ok_or_else(|| Error::Invalid(format!("question {id} has no form")))?;
        let blocks = asks::form_blocks(&form).unwrap_or_else(|_| {
            form.questions
                .iter()
                .map(|question| Block::Question {
                    question: Box::new(question.clone()),
                })
                .collect()
        });
        let state: String = required(row, "state")?;
        let closed_ms = number(row, "answered_ms")?;
        let mut ask = Ask {
            id: id.to_owned(),
            pane: required(row, "pane")?,
            session: required(row, "session")?,
            cwd: required(row, "cwd")?,
            path: None,
            title: asks::form_title(&form),
            description: form.description.clone(),
            revisions: vec![AskRevision {
                n: 1,
                content: String::new(),
                blocks,
                submitted_ms: rows::unsigned(row.get("created_ms")?)?,
            }],
            notes: Vec::new(),
            answers,
            general: String::new(),
            outcome: None,
            withdrawn_ms: None,
            dismissed_ms: None,
        };
        let decided = |kind, reason: String, ask: &Ask| -> Result<Option<Outcome>> {
            let decided_ms = closed_ms
                .ok_or_else(|| Error::Invalid(format!("question {id} has no answer time")))?;
            Ok(Some(Outcome {
                kind,
                text: ask.outcome_text(kind, &reason),
                reason,
                decided_ms,
                autonomous: false,
            }))
        };
        match state.as_str() {
            "answered" => ask.outcome = decided(OutcomeKind::SendAnswers, String::new(), &ask)?,
            "rejected" => {
                let reason = text(row, "rejection_reason")?.unwrap_or_default();
                ask.outcome = decided(OutcomeKind::Reject, reason, &ask)?;
            }
            "dismissed" => ask.dismissed_ms = Some(closed_ms.unwrap_or(now)),
            "released" => ask.withdrawn_ms = Some(closed_ms.unwrap_or(now)),
            "pending" if asked.is_none() => ask.withdrawn_ms = Some(now),
            "pending" => {}
            _ => {
                return Err(Error::Invalid(format!(
                    "question {id} has the state {state}"
                )));
            }
        }
        let (terminal, turn) = asked.unwrap_or((String::new(), NO_TURN));
        Ok(Entry {
            ask,
            terminal,
            turn,
            source: format!("question:{id}"),
        })
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ledger::Ledger;

    /// A store at revision 20 that holds the legacy rows of an earlier release.
    fn legacy(ledger: &Ledger) {
        crate::store::write(ledger, |tx| {
            let form = |id: &str, recommended: bool| {
                let mut question = json!({"id": id, "type": "single", "question": "Which?",
                    "options": ["A", "B"]});
                if recommended {
                    question["recommended"] = json!("A");
                }
                rows::message(&json!({"title": "Pick", "questions": [question]}))
            };
            tx.execute_batch(
                "INSERT INTO web_reviews (id, pane, session, cwd, path, general, decision, notes,
                    message, decided_ms, dismissed_ms, delivered, latest_ms) VALUES
                 ('r-approved','w1:p1','s','/repo','plans/a.md','Tidy','approved',
                    'Approved by autonomous mode',NULL,30,NULL,1,20),
                 ('r-changes','w1:p1','s','/repo','plans/b.md','','changes_requested',NULL,
                    'Use the cache',31,NULL,1,21),
                 ('r-open','w1:p1','s','/repo','plans/c.md','',NULL,NULL,NULL,NULL,NULL,0,22);
                 INSERT INTO web_review_revisions (review, position, n, content, submitted_ms) VALUES
                 ('r-approved',0,1,'# Plan A\nFirst\n',10),
                 ('r-approved',1,2,'# Plan A\nSecond\n',20),
                 ('r-changes',0,1,'# Plan B\n',21),
                 ('r-open',0,1,'Plan C\n',22);
                 INSERT INTO web_review_annotations (id, review, position, annotation_id, revision,
                    start_line, end_line, quote, comment) VALUES
                 ('r-approved:0','r-approved',0,'n1',2,2,2,'Second','Why?');
                 INSERT INTO web_annotation_images (annotation, position, path) VALUES
                 ('r-approved:0',0,'/api/attachments/shot.png');",
            )?;
            for (id, state, answered, reason, recommended) in [
                ("q-answered", "answered", Some(40), None, false),
                ("q-rejected", "rejected", Some(41), Some("Not now"), false),
                ("q-asked", "pending", None, None, true),
                ("q-interview", "pending", None, None, false),
            ] {
                tx.execute(
                    "INSERT INTO web_questions (id, pane, session, cwd, created_ms, state,
                        answered_ms, rejection_reason, form_message)
                     VALUES (?1,'w1:p1','s','/repo',5,?2,?3,?4,?5)",
                    rusqlite::params![id, state, answered, reason, form("q", recommended)?],
                )?;
            }
            tx.execute_batch(
                "INSERT INTO web_answers (id, question, position, response_id, value_message,
                    has_attachments) VALUES ('q-answered:0','q-answered',0,'q',CAST('\"B\"' AS BLOB),1);
                 INSERT INTO web_answer_attachments (answer, position, path) VALUES
                 ('q-answered:0',0,'/tmp/b.png');
                 INSERT INTO web_question_asks (question, terminal, turn_seq, turn_since_ms)
                    VALUES ('q-asked','term_a',7,NULL);
                 UPDATE store_revision SET revision = 20;",
            )?;
            // Release 0.53.0 wrote revision 20, before the ask tables existed.
            tx.execute_batch(crate::store::REVISION_21_LAYOUT_REMOVAL)?;
            Ok(())
        })
        .unwrap();
        crate::store::release();
    }

    #[test]
    fn revision_22_moves_recorded_reviews_and_questions_of_release_0_53_into_asks() -> Result<()> {
        let ledger = Ledger::temporary();
        legacy(&ledger);
        crate::store::read(&ledger, |tx| {
            let ask = |id: &str| -> Result<Entry> {
                super::super::asks::get(tx, id)?.ok_or_else(|| Error::Invalid(id.into()))
            };
            let approved = ask("r-approved")?.ask;
            assert_eq!(approved.title, "Plan A");
            assert_eq!(approved.path.as_deref(), Some("plans/a.md"));
            assert_eq!(approved.revisions.len(), 2);
            assert_eq!(approved.latest().map(|latest| latest.n), Some(2));
            assert_eq!(approved.general, "Tidy");
            assert_eq!(approved.notes[0].images, ["/api/attachments/shot.png"]);
            let outcome = approved.outcome.expect("approved");
            assert_eq!(
                (outcome.kind, outcome.autonomous, outcome.decided_ms),
                (OutcomeKind::Approve, true, 30)
            );

            let changes = ask("r-changes")?.ask.outcome.expect("changes requested");
            assert_eq!(
                (changes.kind, changes.text.as_str()),
                (OutcomeKind::RequestChanges, "Use the cache")
            );

            let open = ask("r-open")?.ask;
            assert!(
                open.outcome.is_none() && open.withdrawn_ms.is_some(),
                "{open:?}"
            );

            let answered = ask("q-answered")?.ask;
            assert_eq!(answered.title, "Pick");
            assert!(!answered.is_plan());
            assert_eq!(answered.answers[0].value, json!("B"));
            assert_eq!(
                answered.answers[0].attachments.as_deref(),
                Some(&["/tmp/b.png".to_owned()][..])
            );
            assert_eq!(
                answered.outcome.map(|outcome| outcome.kind),
                Some(OutcomeKind::SendAnswers)
            );

            let rejected = ask("q-rejected")?.ask.outcome.expect("rejected");
            assert_eq!(
                (rejected.kind, rejected.reason.as_str()),
                (OutcomeKind::Reject, "Not now")
            );

            let asked = ask("q-asked")?;
            assert!(!asked.ask.is_closed(), "end_turn's question stays open");
            assert_eq!(asked.terminal, "term_a");
            assert_eq!(asked.turn.state_change_seq, Some(7));

            assert!(ask("q-interview")?.ask.withdrawn_ms.is_some());

            let left: i64 = tx.query_row(
                "SELECT (SELECT count(*) FROM web_reviews) + (SELECT count(*) FROM web_questions)
                      + (SELECT count(*) FROM web_review_revisions) + (SELECT count(*) FROM web_answers)",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(left, 0, "the legacy tables are empty");
            Ok(())
        })?;
        let open: Vec<String> = super::super::asks::pending(&ledger)?
            .into_iter()
            .map(|ask| ask.id)
            .collect();
        assert_eq!(open, ["q-asked"]);
        Ok(())
    }
}
