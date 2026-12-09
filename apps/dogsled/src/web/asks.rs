//! Owner reads and writes for the ask stored on the agent's host.

use axum::Json;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use dogsled_contract::asks::{
    AnswersBody, Ask, AskList, Block, DismissBody, NotesBody, OutcomeBody, OutcomeKind,
    OutcomeRefusal,
};
use dogsled_contract::inbox::HostGap;
use dogsled_contract::reviews::{DiffView, GeneralBody};
use serde_json::json;

use super::producer::Interactive;
use crate::error::Result;
use crate::ledger::Ledger;
use crate::web_store::asks as records;

pub(super) async fn execute(web: Ledger, command: Command) -> Response {
    match tokio::task::spawn_blocking(move || command.run(&web)).await {
        Ok(response) => response,
        Err(error) => failure(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

/// The ask member of the existing host-routed interactive protocol.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(
    tag = "action",
    content = "body",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum Command {
    List,
    Show { id: String },
    Diff { id: String, query: Option<String> },
    Notes { id: String, body: NotesBody },
    Answers { id: String, body: AnswersBody },
    General { id: String, body: GeneralBody },
    Dismiss { id: String, body: DismissBody },
    Outcome { id: String, body: OutcomeBody },
}

impl Command {
    pub(crate) fn is_read(&self) -> bool {
        matches!(self, Self::List | Self::Show { .. } | Self::Diff { .. })
    }

    fn run(self, web: &Ledger) -> Response {
        match self {
            Self::List => reply(records::pending(web).map(|asks| {
                Ok(AskList {
                    asks,
                    gaps: Vec::new(),
                })
            })),
            Self::Show { id } => reply(load(web, &id)),
            Self::Diff { id, query } => {
                reply(load(web, &id).map(|ask| ask.and_then(|ask| diff(&ask, query.as_deref()))))
            }
            Self::Notes { id, body } => reply(mutate(web, &id, Edit::Notes(body))),
            Self::Answers { id, body } => reply(mutate(web, &id, Edit::Answers(body))),
            Self::General { id, body } => reply(mutate(web, &id, Edit::General(body))),
            Self::Dismiss { id, body } => reply(mutate(web, &id, Edit::Dismiss(body))),
            Self::Outcome { id, body } => reply(mutate(web, &id, Edit::Outcome(body))),
        }
    }
}

pub(super) fn routes(router: axum::Router<super::AppState>) -> axum::Router<super::AppState> {
    use super::producer::{json_row, row};
    use axum::routing::MethodFilter as Verb;
    router
        .route(
            "/api/hosts/{host}/asks",
            row(Verb::GET, |host, _, _| {
                Ok((host, Interactive::Ask(Command::List)))
            }),
        )
        .route(
            "/api/hosts/{host}/asks/{id}",
            row(Verb::GET, |(host, id), _, _| {
                Ok((host, Interactive::Ask(Command::Show { id })))
            }),
        )
        .route(
            "/api/hosts/{host}/asks/{id}/diff",
            row(Verb::GET, |(host, id), query, _| {
                Ok((host, Interactive::Ask(Command::Diff { id, query })))
            }),
        )
        .route(
            "/api/hosts/{host}/asks/{id}/notes",
            json_row(Verb::PUT, |id, body| {
                Interactive::Ask(Command::Notes { id, body })
            }),
        )
        .route(
            "/api/hosts/{host}/asks/{id}/answers",
            json_row(Verb::PUT, |id, body| {
                Interactive::Ask(Command::Answers { id, body })
            }),
        )
        .route(
            "/api/hosts/{host}/asks/{id}/general",
            json_row(Verb::PUT, |id, body| {
                Interactive::Ask(Command::General { id, body })
            }),
        )
        .route(
            "/api/hosts/{host}/asks/{id}/dismiss",
            json_row(Verb::POST, |id, body| {
                Interactive::Ask(Command::Dismiss { id, body })
            }),
        )
        .route(
            "/api/hosts/{host}/asks/{id}/outcome",
            json_row(Verb::POST, |id, body| {
                Interactive::Ask(Command::Outcome { id, body })
            }),
        )
}

/// The selected host is authoritative. A failed remote read is a gap, not an empty list.
pub(super) fn list_reply(host: &str, result: Result<super::agents::PeerReply>) -> Response {
    let mut list = match result {
        Ok(reply) if reply.status != 200 => return super::producer::owner_reply(reply, None),
        Ok(reply) => match serde_json::from_value::<AskList>(reply.body) {
            Ok(list) => list,
            Err(error) => return failure(StatusCode::BAD_GATEWAY, error),
        },
        Err(error) if host == crate::hosts::LOCAL => {
            return failure(StatusCode::BAD_GATEWAY, error);
        }
        Err(error) => AskList {
            asks: Vec::new(),
            gaps: vec![HostGap {
                host: host.into(),
                error: error.to_string(),
            }],
        },
    };
    for ask in &mut list.asks {
        host.clone_into(&mut ask.host);
    }
    ([(header::CACHE_CONTROL, "no-store")], Json(list)).into_response()
}

#[derive(Debug)]
enum Refusal {
    Missing,
    Gone,
    Invalid(String),
    Outcome(OutcomeRefusal),
}

type Reply<T> = Result<std::result::Result<T, Refusal>>;

fn reply<T: serde::Serialize>(result: Reply<T>) -> Response {
    match result {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(Refusal::Missing)) => failure(StatusCode::NOT_FOUND, "the ask is not there"),
        Ok(Err(Refusal::Gone)) => failure(StatusCode::GONE, "the ask is not there"),
        Ok(Err(Refusal::Invalid(detail))) => failure(StatusCode::BAD_REQUEST, detail),
        Ok(Err(Refusal::Outcome(error))) => failure(
            StatusCode::from_u16(error.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            error,
        ),
        Err(error) => failure(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

fn failure(status: StatusCode, error: impl std::fmt::Display) -> Response {
    (status, Json(json!({"error": error.to_string()}))).into_response()
}

fn load(web: &Ledger, id: &str) -> Reply<Ask> {
    Ok(crate::store::read(web, |tx| records::get(tx, id))?
        .map(|entry| entry.ask)
        .ok_or(Refusal::Missing))
}

fn diff(ask: &Ask, query: Option<&str>) -> std::result::Result<DiffView, Refusal> {
    use super::reviews::{line_diff, number};
    let latest = ask.latest().map_or(0, |revision| revision.n);
    let from = number(query, "from")
        .map_err(Refusal::Invalid)?
        .unwrap_or(1);
    let to = number(query, "to")
        .map_err(Refusal::Invalid)?
        .unwrap_or(latest);
    let revision = |n| ask.revisions.iter().find(|revision| revision.n == n);
    match (revision(from), revision(to)) {
        (Some(old), Some(new)) if ask.is_plan() => {
            Ok(line_diff(&old.content, &new.content, from, to))
        }
        _ => Err(Refusal::Invalid(format!(
            "the ask has no plan revisions {from} and {to}"
        ))),
    }
}

enum Edit {
    Notes(NotesBody),
    Answers(AnswersBody),
    General(GeneralBody),
    Dismiss(DismissBody),
    Outcome(OutcomeBody),
}

fn mutate(web: &Ledger, id: &str, change: Edit) -> Reply<Ask> {
    let sends = matches!(change, Edit::Outcome(_));
    let reply = crate::store::write(web, |tx| {
        let Some(mut entry) = records::get(tx, id)? else {
            return Ok(Err(Refusal::Gone));
        };
        let ask = &mut entry.ask;
        if ask.is_closed() {
            return Ok(if matches!(change, Edit::Dismiss(_)) {
                Ok(entry.ask)
            } else {
                Err(Refusal::Outcome(OutcomeRefusal::Closed))
            });
        }
        let now = crate::ledger::now_ms();
        match change {
            Edit::Notes(body) => {
                if let Err(refusal) = replace_notes(ask, body) {
                    return Ok(Err(refusal));
                }
            }
            Edit::Answers(body) => {
                let mut ids = std::collections::BTreeSet::new();
                if body.answers.iter().any(|answer| {
                    !ids.insert(&answer.id)
                        || !ask.questions().any(|question| question.id == answer.id)
                }) {
                    return Ok(Err(Refusal::Invalid(
                        "draft answers must name distinct questions in this revision".into(),
                    )));
                }
                ask.answers = body.answers;
            }
            Edit::General(body) => ask.general = body.general,
            Edit::Dismiss(body) => {
                if let Err(error) = ask.check_revision(body.revision) {
                    return Ok(Err(Refusal::Outcome(error)));
                }
                ask.dismissed_ms = Some(now);
            }
            Edit::Outcome(body) => {
                if let Err(error) = ask.check_outcome(body.kind, body.revision) {
                    return Ok(Err(Refusal::Outcome(error)));
                }
                if body.kind == OutcomeKind::SendAnswers {
                    let open = ask.open_questions();
                    if !open.is_empty() {
                        let ids = open
                            .into_iter()
                            .map(|question| question.id.clone())
                            .collect();
                        return Ok(Err(Refusal::Outcome(OutcomeRefusal::Unanswered(ids))));
                    }
                }
                let outcome = crate::asks::outcome(ask, body.kind, body.reason, false, now);
                if outcome.text.len() > crate::inbox::MAX_TEXT {
                    return Ok(Err(Refusal::Invalid(
                        "the outcome is too long for the inbox".into(),
                    )));
                }
                crate::asks::resolve(tx, &mut entry, outcome)?;
            }
        }
        records::put(tx, &entry)?;
        Ok(Ok(entry.ask))
    })?;
    if sends && reply.is_ok() {
        crate::inbox::signal(web);
    }
    Ok(reply)
}

fn replace_notes(ask: &mut Ask, mut body: NotesBody) -> std::result::Result<(), Refusal> {
    let latest = ask
        .latest()
        .filter(|_| ask.is_plan())
        .ok_or_else(|| Refusal::Invalid("only a plan takes notes".into()))?;
    let lines: Vec<&str> = latest.content.lines().collect();
    for note in &mut body.notes {
        if !latest.blocks.iter().any(|block| {
            matches!(block, Block::Prose { start_line, end_line, .. }
                if *start_line <= note.start_line && note.start_line <= note.end_line && note.end_line <= *end_line)
        }) {
            return Err(Refusal::Invalid("a note must name a range of prose in the latest revision".into()));
        }
        ask.check_revision(note.revision)
            .map_err(Refusal::Outcome)?;
        if note.id.is_empty() {
            note.id = crate::ledger::new_id();
        }
        note.quote = lines[note.start_line - 1..note.end_line].join("\n");
    }
    ask.notes = body.notes;
    Ok(())
}

#[cfg(test)]
mod tests;
