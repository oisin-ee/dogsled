//! Check a configured peer through the local serve observer.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use serde_json::json;

use super::AppState;
use crate::error::Error;
use crate::observation::ipc;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/api/hosts/{host}/retry", post(retry))
}

/// The acknowledgment is not a health result. The existing live feed reports health.
async fn retry(State(state): State<AppState>, Path(host): Path<String>, body: Bytes) -> Response {
    if !body.is_empty() {
        return failure(
            StatusCode::BAD_REQUEST,
            "The retry request must have an empty body.",
        );
    }
    let client = ipc::Client::at(&state.web.dir);
    match tokio::task::spawn_blocking(move || client.check_host(&host)).await {
        Ok(Ok(retry_token)) => (
            StatusCode::ACCEPTED,
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({"retry_token": retry_token})),
        )
            .into_response(),
        Ok(Err(Error::UnknownMachine(_))) => failure(StatusCode::NOT_FOUND, "Unknown peer host."),
        _ => failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "The peer observer is unavailable.",
        ),
    }
}

fn failure(status: StatusCode, detail: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"error": detail})),
    )
        .into_response()
}

#[cfg(test)]
mod tests;
