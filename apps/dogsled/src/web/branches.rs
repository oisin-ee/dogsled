//! Explicit branch drops from repository decisions.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use dogsled_contract::lead_work::{DropBranchBody, DropBranchReply};
use serde_json::json;

use super::AppState;
use crate::drop::{Dropped, RecordedDropError, drop_from_ledger};
use crate::error::{Error, Refusal};
use crate::hosts::{ActionFleet, Fleet, Host, LOCAL};

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/api/branches/drop", post(drop_branch))
}

async fn drop_branch(State(state): State<AppState>, Json(body): Json<DropBranchBody>) -> Response {
    match tokio::task::spawn_blocking(move || apply(&state, &body)).await {
        Ok(Ok(reply)) => Json(reply).into_response(),
        Ok(Err((status, detail))) => failure(status, &detail),
        Err(error) => failure(StatusCode::BAD_GATEWAY, &error.to_string()),
    }
}

fn apply(state: &AppState, body: &DropBranchBody) -> Result<DropBranchReply, (StatusCode, String)> {
    let launch = state.leads.as_ref().ok_or_else(|| {
        (
            StatusCode::BAD_GATEWAY,
            "branch drop is unavailable on this server".into(),
        )
    })?;
    let policy = crate::config::load(&launch.config_path).map_err(|error| drop_error(&error))?;
    let dropped: Dropped = if body.host == LOCAL {
        let fleet = Fleet::cold(
            launch.shell.as_ref(),
            &state.web,
            &policy,
            launch.home.clone(),
            vec![Host::local()],
        );
        drop_from_ledger(&fleet, &body.item, &body.branch).map_err(|error| {
            let status = match error {
                RecordedDropError::UnknownItem(_) => StatusCode::NOT_FOUND,
                RecordedDropError::BranchMismatch { .. }
                | RecordedDropError::Resolve(Error::UnknownMachine(_))
                | RecordedDropError::Drop(
                    Error::Invalid(_)
                    | Error::Refused {
                        code: Refusal::DropHeld,
                        ..
                    },
                ) => StatusCode::CONFLICT,
                _ => StatusCode::BAD_GATEWAY,
            };
            (status, error.to_string())
        })?
    } else {
        let fleet = ActionFleet::current(
            launch.shell.as_ref(),
            &state.web,
            &policy,
            launch.home.clone(),
        )
        .map_err(|error| (StatusCode::BAD_GATEWAY, error.to_string()))?;
        let target = fleet
            .find(&body.host)
            .map_err(|error| (StatusCode::CONFLICT, error.to_string()))?;
        fleet
            .remote(
                target,
                &[
                    "drop-recorded".into(),
                    "--item".into(),
                    body.item.clone(),
                    "--branch".into(),
                    body.branch.clone(),
                ],
            )
            .map_err(|error| remote_drop_error(&error))?
    };
    Ok(DropBranchReply {
        branch: dropped.branch,
        discarded: dropped.discarded,
    })
}

fn remote_drop_error(error: &Error) -> (StatusCode, String) {
    if let Error::Ssh {
        target,
        refusal:
            Some(
                code @ (Refusal::DropStale
                | Refusal::DropHeld
                | Refusal::DropRefused
                | Refusal::DropUnsupported),
            ),
        ..
    } = error.root()
    {
        return (
            StatusCode::CONFLICT,
            format!("{target}: {}", code.message()),
        );
    }
    (StatusCode::BAD_GATEWAY, error.to_string())
}

fn drop_error(error: &Error) -> (StatusCode, String) {
    let status = if matches!(error, Error::Invalid(_)) {
        StatusCode::CONFLICT
    } else {
        StatusCode::BAD_GATEWAY
    };
    (status, error.to_string())
}

fn failure(status: StatusCode, detail: &str) -> Response {
    (status, Json(json!({"error": detail}))).into_response()
}

#[cfg(test)]
mod tests;
