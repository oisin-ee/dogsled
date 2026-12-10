//! Owner-scoped routes on both authenticated portal entrances.
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Datelike};
use dogsled_contract::{
    endpoints::BoardAndAgents,
    portal_owner::{DeviceEntrance, OwnerSession, PairedOn, ReceiptKey, ReplyReceipts},
};

use super::{AppState, Entrance};

pub(crate) const REPLY_RECEIPTS_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS portal_reply_receipts (
    num INTEGER PRIMARY KEY,
    host TEXT NOT NULL, pane TEXT NOT NULL, session TEXT NOT NULL, reply TEXT NOT NULL,
    UNIQUE (host, pane, session, reply)
) STRICT;";
const MAX_ENTRIES: i64 = 2048;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/board/refresh", get(refresh))
        .route("/api/owner-session", get(session))
        .route("/api/reply-receipts", get(receipts).post(mark))
        .layer(DefaultBodyLimit::max(16 * 1024))
}

async fn refresh(State(state): State<AppState>) -> Response {
    state.projection(|snapshot| {
        Some(BoardAndAgents {
            board: snapshot.board.clone()?,
            agents: snapshot.agents.clone()?,
        })
    })
}

fn reply(body: impl serde::Serialize) -> Response {
    ([("cache-control", "no-store")], Json(body)).into_response()
}

async fn session(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let direct = matches!(state.entrance, Entrance::Direct(_));
    let paired_on = if direct {
        let Some(token) = super::guard::bearer(&headers) else {
            return StatusCode::UNAUTHORIZED.into_response();
        };
        let token = token.to_owned();
        let ledger = state.web.clone();
        match tokio::task::spawn_blocking(move || {
            let Some(id) = crate::pairing::verify(&ledger, &token)? else {
                return Ok(None);
            };
            crate::pairing::created_ms(&ledger, &id)
        })
        .await
        {
            Ok(Ok(Some(created))) => DateTime::from_timestamp_millis(created).map(|d| PairedOn {
                day: d.day(),
                month: d.month(),
                year: d.year(),
            }),
            Ok(Ok(None)) => return StatusCode::UNAUTHORIZED.into_response(),
            _ => return super::observation_error("Pairing information unavailable"),
        }
    } else {
        None
    };
    reply(OwnerSession {
        display_name: state.owner_display_name,
        entrance: if direct {
            DeviceEntrance::Direct
        } else {
            DeviceEntrance::Local
        },
        paired_on,
    })
}

async fn receipts(State(state): State<AppState>) -> Response {
    match tokio::task::spawn_blocking(move || crate::store::read(&state.web, |tx| {
        let mut stmt = tx.prepare("SELECT host, pane, session, reply FROM portal_reply_receipts ORDER BY num DESC LIMIT ?1")?;
        let entries = stmt.query_map([MAX_ENTRIES], |row| Ok(ReceiptKey {
            host: row.get(0)?, pane: row.get(1)?, session: row.get(2)?, id: row.get(3)?,
        }))?.collect::<rusqlite::Result<_>>()?;
        Ok(ReplyReceipts { entries })
    })).await {
        Ok(Ok(entries)) => reply(entries),
        _ => super::observation_error("Read receipts unavailable"),
    }
}

async fn mark(State(state): State<AppState>, Json(key): Json<ReceiptKey>) -> Response {
    if [&key.host, &key.pane, &key.session, &key.id]
        .into_iter()
        .any(|s| s.is_empty() || s.len() > 1024)
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let published = {
        let frame = state.portal.borrow();
        let Some(agents) = frame
            .snapshot
            .as_ref()
            .filter(|_| frame.error.is_none())
            .and_then(|s| s.agents.as_ref())
        else {
            return super::observation_error("Reply observation unavailable");
        };
        agents.iter().any(|a| {
            a.host == key.host
                && a.pane == key.pane
                && a.reply
                    .as_ref()
                    .is_some_and(|r| r.session == key.session && r.id == key.id)
        })
    };
    if !published {
        return StatusCode::NOT_FOUND.into_response();
    }
    let saved = key.clone();
    match tokio::task::spawn_blocking(move || crate::store::write(&state.web, |tx| {
        let inserted = tx.execute("INSERT OR IGNORE INTO portal_reply_receipts (host, pane, session, reply) VALUES (?1, ?2, ?3, ?4)", (&saved.host, &saved.pane, &saved.session, &saved.id))?;
        if inserted != 0 {
            tx.execute("DELETE FROM portal_reply_receipts WHERE num <= (SELECT num FROM portal_reply_receipts ORDER BY num DESC LIMIT 1 OFFSET ?1)", [MAX_ENTRIES])?;
        }
        Ok(())
    })).await {
        Ok(Ok(())) => reply(key),
        _ => super::observation_error("Read receipt was not saved"),
    }
}
