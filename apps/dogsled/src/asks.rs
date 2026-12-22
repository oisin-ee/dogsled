//! Submission and resolution of an ask on the agent's host.

use std::path::Path;

use dogsled_contract::asks::{self, Ask, AskRevision, Block, Outcome, OutcomeKind, SavedImage};
use dogsled_contract::autonomy::{DecideBody, DecisionSource, DecisionView};
use dogsled_contract::documents::Annotation;
use dogsled_contract::questions::{Media, QuestionSet};
use rusqlite::Transaction;

use crate::done::Turn;
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::probe::Agent;
use crate::web_store::asks::{self as records, Entry};

#[derive(Debug)]
pub(crate) enum Input<'a> {
    Document(&'a Path),
    Questions(QuestionSet),
}

impl<'a> Input<'a> {
    pub(crate) fn optional(
        document: Option<&'a Path>,
        questions: Option<QuestionSet>,
    ) -> Result<Option<Self>> {
        if document.is_none() && questions.is_none() {
            Ok(None)
        } else {
            Self::exactly_one(document, questions).map(Some)
        }
    }

    pub(crate) fn exactly_one(
        document: Option<&'a Path>,
        questions: Option<QuestionSet>,
    ) -> Result<Self> {
        match (document, questions) {
            (Some(path), None) => Ok(Self::Document(path)),
            (None, Some(form)) => Ok(Self::Questions(form)),
            _ => Err(Error::Invalid(
                "give exactly one of document and questions".into(),
            )),
        }
    }
}

fn document(cwd: &str, path: &Path) -> Result<(String, String)> {
    let name = path
        .to_str()
        .ok_or_else(|| Error::Invalid("the document path is not UTF-8".into()))?;
    if cwd.is_empty() {
        return Err(Error::Invalid(
            "Herdr reports no working directory for the document".into(),
        ));
    }
    let cwd = Path::new(cwd).canonicalize()?;
    let file = cwd
        .join(path)
        .canonicalize()
        .map_err(|error| Error::Invalid(format!("cannot open the document {name}: {error}")))?;
    if !file.starts_with(&cwd) || !file.is_file() {
        return Err(Error::Invalid(
            "the document must be a file in the agent's working directory".into(),
        ));
    }
    let content = std::fs::read_to_string(file)
        .map_err(|error| Error::Invalid(format!("cannot read the document {name}: {error}")))?;
    Ok((name.into(), content))
}

pub(crate) fn prepare(
    agent: &Agent,
    (turn, session): &(Turn, String),
    terminal: String,
    input: Input<'_>,
    now: u64,
) -> Result<Entry> {
    let cwd = agent.cwd.as_deref().unwrap_or_default();
    let (path, title, description, content, blocks) = match input {
        Input::Document(path) => {
            let (path, content) = document(cwd, path)?;
            let blocks = asks::document_blocks(&content).map_err(invalid)?;
            (
                Some(path.clone()),
                asks::document_title(&content, &path),
                None,
                content,
                blocks,
            )
        }
        Input::Questions(form) => {
            let blocks = asks::form_blocks(&form).map_err(invalid)?;
            (
                None,
                asks::form_title(&form),
                form.description,
                String::new(),
                blocks,
            )
        }
    };
    let source = crate::unit_transport::digest_hex(&crate::rows::message(&(
        &path,
        &title,
        &description,
        &content,
        &blocks,
    ))?);
    Ok(Entry {
        ask: Ask {
            id: crate::ledger::new_id(),
            pane: agent.pane.clone(),
            session: session.clone(),
            cwd: cwd.into(),
            path,
            title,
            description,
            revisions: vec![AskRevision {
                n: 1,
                content,
                blocks,
                submitted_ms: now,
            }],
            notes: Vec::new(),
            answers: Vec::new(),
            general: String::new(),
            outcome: None,
            withdrawn_ms: None,
            dismissed_ms: None,
        },
        turn: turn.clone(),
        terminal,
        source,
    })
}

fn invalid(error: impl std::fmt::Display) -> Error {
    Error::Invalid(error.to_string())
}

fn revise(tx: &Transaction<'_>, entry: &mut Entry) -> Result<()> {
    let Some(path) = &entry.ask.path else {
        return Ok(());
    };
    let Some(previous) = records::continuation(tx, &entry.ask.session, path)? else {
        return Ok(());
    };
    let mut previous = previous.ask;
    let mut incoming = entry
        .ask
        .revisions
        .pop()
        .ok_or_else(|| invalid("ask has no revision"))?;
    let old = previous
        .latest()
        .ok_or_else(|| invalid("ask has no previous revision"))?;
    incoming.n = old
        .n
        .checked_add(1)
        .ok_or_else(|| invalid("ask has too many revisions"))?;
    let notes = previous
        .notes
        .iter()
        .filter_map(|note| {
            let (start_line, end_line) = crate::web::attachments::moved_quote(
                &old.content,
                &incoming.content,
                note.start_line,
                note.end_line,
                &note.quote,
            )?;
            let on_prose = incoming.blocks.iter().any(|block| {
                matches!(block, Block::Prose { start_line: first, end_line: last, .. }
                if *first <= start_line && end_line <= *last)
            });
            on_prose.then(|| Annotation {
                revision: incoming.n,
                start_line,
                end_line,
                ..note.clone()
            })
        })
        .collect();
    previous.notes = notes;
    previous.answers.retain(|answer| {
        incoming
            .questions()
            .any(|question| question.id == answer.id)
    });
    previous.revisions.push(incoming);
    previous.withdrawn_ms = None;
    previous.pane = std::mem::take(&mut entry.ask.pane);
    previous.cwd = std::mem::take(&mut entry.ask.cwd);
    previous.title = std::mem::take(&mut entry.ask.title);
    entry.ask = previous;
    Ok(())
}

/// Recommendations must count as answers without relying on the owner's existing drafts.
fn recommend(
    ask: &mut Ask,
    ledger: &Ledger,
    agent: &Agent,
    now: u64,
) -> Result<Vec<(DecisionView, String)>> {
    ask.answers.clear();
    let mut answers = Vec::new();
    let mut decisions = Vec::new();
    for question in ask.questions() {
        let answer = ask.answer(question).ok_or_else(|| invalid(format!(
            "autonomous mode needs a recommended answer for {}; decide it yourself and record it with decide; nothing was recorded",
            question.id,
        )))?;
        let title = format!(
            "Used the recommendation for {}",
            question.id.replace(['\r', '\n'], " ")
        );
        let title = &title[..title.floor_char_boundary(dogsled_contract::autonomy::TITLE_BYTES)];
        let body = DecideBody {
            title: title.into(),
            decision: match &answer.value {
                serde_json::Value::String(value) => value.clone(),
                value => value.to_string(),
            },
            why: "Autonomous mode used the recommended answer.".into(),
            question: Some(question.question.clone()),
            alternatives: None,
        };
        decisions.push(crate::autonomy::prepare_agent_record(
            ledger,
            &body,
            DecisionSource::Question,
            None,
            now,
            agent,
        )?);
        answers.push(answer);
    }
    ask.answers = answers;
    Ok(decisions)
}

pub(crate) fn submit(
    tx: &Transaction<'_>,
    ledger: &Ledger,
    mut entry: Entry,
    autonomous: bool,
    agent: &Agent,
    now: u64,
) -> Result<Entry> {
    if let Some(retry) = records::retry(tx, &entry, autonomous)? {
        return Ok(retry);
    }
    revise(tx, &mut entry)?;
    let decisions = if autonomous {
        close(tx, ledger, &mut entry, agent, now)?
    } else {
        Vec::new()
    };
    // A plan's images name files beside the plan, as a Markdown viewer reads them.
    let plan_dir = entry.ask.path.as_ref().map(|path| {
        let plan = Path::new(&entry.ask.cwd).join(path);
        plan.parent()
            .map_or_else(|| entry.ask.cwd.clone(), |dir| dir.display().to_string())
    });
    let revision = entry
        .ask
        .revisions
        .last_mut()
        .ok_or_else(|| invalid("ask has no revision"))?;
    if let (Some(dir), Some(path)) = (&plan_dir, &entry.ask.path) {
        save_prose_images(tx, ledger, revision, dir, path)?;
    }
    let mut images = Vec::new();
    for block in &mut revision.blocks {
        if let Block::Question { question } = block
            && let Some(Media::Image { src, .. }) = &mut question.media
            && let Some(path) = crate::web::attachments::local_path(src, &entry.ask.cwd)
        {
            images.push((src, crate::web::attachments::local_image(&path)?));
        }
    }
    for (src, image) in images {
        *src = crate::web::attachments::save_image(tx, ledger, &image)?;
    }
    records::withdraw_others(tx, &entry, now)?;
    records::append(tx, &entry)?;
    for (decision, session) in decisions {
        crate::autonomy::save_record(tx, &decision, &session)?;
    }
    Ok(entry)
}

/// Save each local image of the revision's prose for the portal, once per source. A source
/// that names no readable PNG, JPEG or WebP file refuses the ask, so the owner never gets a
/// plan with a missing picture. URLs and the portal's own attachment paths stay as written.
fn save_prose_images(
    tx: &Transaction<'_>,
    ledger: &Ledger,
    revision: &mut AskRevision,
    dir: &str,
    path: &str,
) -> Result<()> {
    for block in &mut revision.blocks {
        let Block::Prose {
            start_line,
            text,
            images,
            ..
        } = block
        else {
            continue;
        };
        for image in asks::prose_images(text) {
            if image.src.starts_with("/api/") || images.iter().any(|saved| saved.src == image.src) {
                continue;
            }
            let Some(file) = crate::web::attachments::local_path(&image.src, dir) else {
                continue;
            };
            let line = *start_line + text[..image.range.start].matches('\n').count();
            let local = crate::web::attachments::local_image(&file)
                .map_err(|error| invalid(format!("the image on line {line} of {path}: {error}")))?;
            images.push(SavedImage {
                attachment: crate::web::attachments::save_image(tx, ledger, &local)?,
                src: image.src,
            });
        }
    }
    Ok(())
}

/// Close the ask as autonomous mode does: Approve a plan, or Send answers, with the
/// recommended answers. Returns the decision records to save. A question without a
/// recommendation refuses it, and nothing changes.
fn close(
    tx: &Transaction<'_>,
    ledger: &Ledger,
    entry: &mut Entry,
    agent: &Agent,
    now: u64,
) -> Result<Vec<(DecisionView, String)>> {
    let mut ask = entry.ask.clone();
    let mut decisions = recommend(&mut ask, ledger, agent, now)?;
    if let Some(path) = &ask.path {
        let title = format!("Approved its own plan: {}", path.replace(['\r', '\n'], " "));
        let title = &title[..title.floor_char_boundary(dogsled_contract::autonomy::TITLE_BYTES)];
        let body = DecideBody {
            title: title.into(),
            decision: "Approved without the owner.".into(),
            why: "Autonomous mode is on.".into(),
            question: None,
            alternatives: None,
        };
        decisions.push(crate::autonomy::prepare_agent_record(
            ledger,
            &body,
            DecisionSource::Plan,
            Some(&ask.id),
            now,
            agent,
        )?);
    }
    let kind = if ask.is_plan() {
        OutcomeKind::Approve
    } else {
        OutcomeKind::SendAnswers
    };
    let revision = ask
        .latest()
        .ok_or_else(|| invalid("ask has no revision"))?
        .n;
    ask.check_outcome(kind, revision).map_err(invalid)?;
    let outcome = outcome(&ask, kind, String::new(), true, now);
    entry.ask = ask;
    resolve(tx, entry, outcome)?;
    Ok(decisions)
}

/// Autonomous mode turned on while the agent's ask `id` was open. The ask closes with the
/// recommended answers when every question has one; otherwise a new turn withdraws it, and
/// the agent decides alone. Returns whether the ask was open.
pub(crate) fn settle_autonomously(
    ledger: &Ledger,
    id: &str,
    agent: &Agent,
    now: u64,
) -> Result<bool> {
    let settled = crate::store::write(ledger, |tx| {
        let Some(mut entry) = records::get(tx, id)? else {
            return Ok(false);
        };
        if entry.ask.is_closed() {
            return Ok(false);
        }
        let mut drafts = entry.ask.clone();
        drafts.answers.clear();
        if drafts
            .questions()
            .all(|question| drafts.answer(question).is_some())
        {
            let decisions = close(tx, ledger, &mut entry, agent, now)?;
            records::put(tx, &entry)?;
            for (decision, session) in decisions {
                crate::autonomy::save_record(tx, &decision, &session)?;
            }
        } else {
            entry.ask.withdrawn_ms = Some(now);
            records::put(tx, &entry)?;
        }
        Ok(true)
    })?;
    if settled {
        crate::inbox::signal(ledger);
    }
    Ok(settled)
}

pub(crate) fn outcome(
    ask: &Ask,
    kind: OutcomeKind,
    mut reason: String,
    autonomous: bool,
    now: u64,
) -> Outcome {
    if kind != OutcomeKind::Reject {
        reason.clear();
    }
    let mut text = ask.outcome_text(kind, &reason);
    if autonomous {
        let (head, detail) = text.split_once("\n\n").unwrap_or((&text, ""));
        let head = match kind {
            OutcomeKind::Approve => head.replacen("User approved", "Autonomous mode approved", 1),
            _ => "Autonomous mode answered the questions with the recommendations.".into(),
        };
        text = if detail.is_empty() {
            head
        } else {
            format!("{head}\n\n{detail}")
        };
    }
    Outcome {
        kind,
        reason,
        text,
        decided_ms: now,
        autonomous,
    }
}

/// Add the inbox record and stage the stored outcome in the same transaction. The caller
/// validates the outcome against the revision and persists the changed ask before commit.
pub(crate) fn resolve(tx: &Transaction<'_>, entry: &mut Entry, outcome: Outcome) -> Result<()> {
    let ask = &mut entry.ask;
    crate::inbox::put_in(
        tx,
        crate::inbox::Record {
            id: format!("ask-{}", ask.id),
            terminal: entry.terminal.clone(),
            pane: ask.pane.clone(),
            from: crate::inbox::Sender {
                name: (!outcome.autonomous).then(|| "your owner".into()),
                ..crate::inbox::Sender::dogsled()
            },
            kind: "answer".into(),
            ask: Some(ask.reference(outcome.kind)),
            text: outcome.text.clone(),
            created_ms: outcome.decided_ms,
            state: crate::inbox::State::Pending,
            lease: crate::backoff::Backoff::default(),
            reason: None,
            done_ms: None,
        },
    )?;
    ask.outcome = Some(outcome);
    Ok(())
}
