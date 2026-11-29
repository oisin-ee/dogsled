//! Explicit branch drops from repository decisions.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use portal_types::lead_work::{DropBranchBody, DropBranchReply};
use serde_json::json;

use super::AppState;
use crate::error::Error;
use crate::hosts::{Fleet, Host};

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
    let item = crate::store::read(&state.web, |tx| crate::tables::item(tx, &body.item))
        .map_err(|error| drop_error(&error))?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("unknown item {}", body.item)))?;
    if item.branch.as_ref().map(|branch| &branch.name) != Some(&body.branch) {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "{} no longer has branch {} on host {}",
                body.item, body.branch, body.host
            ),
        ));
    }
    let launch = state.leads.as_ref().ok_or_else(|| {
        (
            StatusCode::BAD_GATEWAY,
            "branch drop is unavailable on this server".into(),
        )
    })?;
    let policy = crate::config::load(&launch.config_path).map_err(|error| drop_error(&error))?;
    let fleet = Fleet::cold(
        launch.shell.as_ref(),
        &state.web,
        &policy,
        launch.home.clone(),
        vec![Host::local()],
    );
    // A decision row names the ledger that recorded it, and only this origin's ledger can
    // authorize a drop here. The item record names the machine that holds the branch.
    if body.host != crate::hosts::LOCAL {
        return Err((
            StatusCode::CONFLICT,
            format!(
                "{} is recorded on {}, not on this machine",
                body.item, body.host
            ),
        ));
    }
    let target = crate::hosts::command_host(&fleet, &item.host).map_err(|error| {
        // The resolver can represent unavailable observation transport as Invalid.
        let status = if matches!(error, Error::UnknownMachine(_)) {
            StatusCode::CONFLICT
        } else {
            StatusCode::BAD_GATEWAY
        };
        (status, error.to_string())
    })?;
    // Check and drop the same item record, not a second lookup by ID.
    let dropped =
        crate::drop::drop_orphan(&fleet, &item, target).map_err(|error| drop_error(&error))?;
    Ok(DropBranchReply {
        branch: dropped.branch,
        discarded: dropped.discarded,
    })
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
