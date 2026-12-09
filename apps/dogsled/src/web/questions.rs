//! The portal's questions API: the forms an agent asks, and the answers the
//! owner sends back.
//!
//! The contract is the one the Pi extension uses: the agent posts a form and
//! gets an id, the owner answers it in the portal, and the agent long-polls
//! for the answers. The answers stay in the store until the question is
//! withdrawn, so a poll that never reaches the agent costs one more poll and
//! never an answer.

use std::time::Duration;

use axum::extract::{Path as RoutePath, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use dogsled_contract::questions::{
    AnswerBody, AskBody, Dismissed, PendingId, PendingList, Rejection,
};
use serde_json::json;

use crate::error::Error;
use crate::web::store::{Answered, Poll};
use crate::web::{AppState, Entrance};

/// The time a long poll waits for the answers.
const POLL_LIMIT: Duration = Duration::from_secs(60);

/// The owner side of the questions API.
pub(super) fn owner_routes() -> Router<AppState> {
    Router::new()
        .route("/api/questions", get(list))
        .route("/api/questions/{id}/answer", axum::routing::post(answer))
        .route("/api/questions/{id}/reject", axum::routing::post(reject))
        .route("/api/questions/{id}/dismiss", axum::routing::post(dismiss))
}

pub(super) fn producer_routes() -> Router<AppState> {
    Router::new()
        .route("/api/questions", axum::routing::post(create))
        .route("/api/questions/autonomy", get(autonomy_status))
        .route("/api/questions/{id}/answer", get(answer_wait))
        .route("/api/questions/{id}", axum::routing::delete(withdraw))
}

/// A new question. The agent that asks it gets the id it waits on.
async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AskBody>,
) -> Response {
    if !state.private_producer && !crate::web::guard::bearer_allowed(&headers, &state.token) {
        return refused("the request needs the portal token");
    }
    match state.questions.create_interactive(body).await {
        Ok(Some(id)) => Json(PendingId { id }).into_response(),
        Ok(None) => (StatusCode::CONFLICT, Json(json!({ "code": "autonomous" }))).into_response(),
        Err(error) => failed(&error),
    }
}

#[derive(serde::Deserialize)]
struct AutonomyQuery {
    #[serde(default)]
    pane: String,
}

/// Check before uploading attachments for a form. Create checks again before saving.
async fn autonomy_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AutonomyQuery>,
) -> Response {
    if !state.private_producer && !crate::web::guard::bearer_allowed(&headers, &state.token) {
        return refused("the request needs the portal token");
    }
    match tokio::task::spawn_blocking(move || crate::autonomy::cause_of(&state.web, &query.pane))
        .await
    {
        Ok(Ok(cause)) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({ "autonomous": cause.is_some() })),
        )
            .into_response(),
        Ok(Err(error)) => failed(&error),
        Err(error) => failed(&Error::Invalid(error.to_string())),
    }
}

/// The questions that wait for an answer, oldest first.
pub(super) async fn list(State(state): State<AppState>) -> Response {
    match state.questions.list().await {
        Ok(pending) => Json(PendingList {
            pending,
            gaps: Vec::new(),
        })
        .into_response(),
        Err(error) => failed(&error),
    }
}

/// The answers of a question, when the owner gave them.
///
/// The request waits for the answers, up to the poll limit. It answers 204
/// when the time ends, 200 with the answers when they come, and 410 when the
/// question was withdrawn.
async fn answer_wait(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    if !state.private_producer && !crate::web::guard::bearer_allowed(&headers, &state.token) {
        return refused("the request needs the portal token");
    }
    let limit = match poll_limit(query.as_deref()) {
        Ok(limit) => limit,
        Err(detail) => return bad_request(&detail),
    };
    tokio::select! {
        () = state.stop.cancelled() => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        result = state.questions.wait(&id, limit) => match result {
            Ok(Poll::Answered(responses)) => Json(responses).into_response(),
            Ok(Poll::Released) => Json(json!({ "id": id, "released": true })).into_response(),
            Ok(Poll::Dismissed) => Json(Dismissed { id, dismissed: true }).into_response(),
            Ok(Poll::Timeout) => StatusCode::NO_CONTENT.into_response(),
            Ok(Poll::Gone) => gone(),
            Err(error) => failed(&error),
        },
    }
}

/// The owner's answers of a question.
pub(super) async fn answer(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    Json(body): Json<AnswerBody>,
) -> Response {
    if !owner_origin_allowed(&state, &headers) {
        return refused("the request needs the portal origin");
    }
    match state.questions.answer(&id, body.responses).await {
        Ok(Answered::Saved) => Json(json!({ "id": id, "answered": true })).into_response(),
        Ok(Answered::Already) => conflict("the question is already answered"),
        Ok(Answered::Gone) => gone(),
        Err(error) => failed(&error),
    }
}

/// Reject an interview without submitting any draft answers.
pub(super) async fn reject(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
    Json(body): Json<Rejection>,
) -> Response {
    if !owner_origin_allowed(&state, &headers) {
        return refused("the request needs the portal origin");
    }
    match state.questions.reject(&id, body).await {
        Ok(Answered::Saved) => Json(json!({ "id": id, "rejected": true })).into_response(),
        Ok(Answered::Already) => conflict("the interview is already resolved"),
        Ok(Answered::Gone) => gone(),
        Err(error) => failed(&error),
    }
}

/// Close a question without sending its agent an answer.
pub(super) async fn dismiss(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Response {
    if !owner_origin_allowed(&state, &headers) {
        return refused("the request needs the portal origin");
    }
    if !state.private_producer && !state.standalone_interactive {
        return super::producer::owner(
            state,
            crate::hosts::LOCAL.into(),
            super::producer::Interactive::DismissQuestion { id },
        )
        .await;
    }
    dismiss_local(state, id).await
}

pub(super) async fn dismiss_local(state: AppState, id: String) -> Response {
    match state.questions.dismiss(&id).await {
        Ok(Answered::Saved) => Json(Dismissed {
            id,
            dismissed: true,
        })
        .into_response(),
        Ok(Answered::Already) => conflict("the interview is already resolved"),
        Ok(Answered::Gone) => gone(),
        Err(error) => failed(&error),
    }
}

/// Withdraw a pending question. Never delete a racing answer or rejection.
async fn withdraw(
    State(state): State<AppState>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Response {
    if !state.private_producer && !crate::web::guard::bearer_allowed(&headers, &state.token) {
        return refused("the request needs the portal token");
    }
    match state.questions.withdraw_pending(&id).await {
        Ok(Answered::Saved) => Json(json!({ "id": id, "withdrawn": true })).into_response(),
        Ok(Answered::Already) => conflict("the interview is already resolved"),
        Ok(Answered::Gone) => gone(),
        Err(error) => failed(&error),
    }
}

/// Loopback question answers need the portal page origin. Other entrances admit the owner before routing.
fn owner_origin_allowed(state: &AppState, headers: &HeaderMap) -> bool {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    state.private_producer
        || !matches!(state.entrance, Entrance::Loopback)
        || crate::web::guard::origin_allowed(&axum::http::Method::POST, origin, state.port)
}

/// The time the long poll waits, from the `wait` query. It never waits longer
/// than the poll limit.
fn poll_limit(query: Option<&str>) -> std::result::Result<Duration, String> {
    let Some(query) = query else {
        return Ok(POLL_LIMIT);
    };
    for part in query.split('&') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        if key != "wait" {
            continue;
        }
        let seconds: u64 = value
            .parse()
            .map_err(|_| "the wait must be a number of seconds".to_owned())?;
        return Ok(Duration::from_secs(seconds.min(POLL_LIMIT.as_secs())));
    }
    Ok(POLL_LIMIT)
}

/// The request was refused.
fn refused(detail: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": detail }))).into_response()
}

/// The request was not understood.
fn bad_request(detail: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": detail }))).into_response()
}

/// The question already holds answers.
fn conflict(detail: &str) -> Response {
    (StatusCode::CONFLICT, Json(json!({ "error": detail }))).into_response()
}

/// The question is not there.
fn gone() -> Response {
    (
        StatusCode::GONE,
        Json(json!({ "error": "the question is not there" })),
    )
        .into_response()
}

/// The portal could not read or write its own state.
fn failed(error: &Error) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({ "error": error.to_string() })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::Method;
    use axum::middleware::Next;
    use tower::ServiceExt;

    /// The port the tests ask for.
    const PORT: u16 = 7465;

    /// The portal's token.
    const TOKEN: &str = "secret";

    /// A state over a fresh directory.
    fn fresh_state() -> AppState {
        let (_sender, receiver) = tokio::sync::watch::channel(crate::web::PortalState::default());
        AppState::new(
            receiver,
            PORT,
            None,
            crate::web::guard::Token::new(TOKEN.to_owned()),
            crate::ledger::Ledger::temporary(),
        )
    }

    /// The same guard the server uses.
    async fn test_guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
        let method = request.method().clone();
        let headers = request.headers().clone();
        if let Some(response) =
            crate::web::guard::check(&method, &headers, state.port, &state.token)
        {
            return response;
        }
        next.run(request).await
    }

    /// One request against the questions API.
    async fn call(state: &AppState, request: Request<Body>) -> Response {
        let app = Router::new()
            .merge(owner_routes())
            .merge(producer_routes())
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                test_guard,
            ))
            .with_state(state.clone());
        app.oneshot(request).await.expect("the router answers")
    }

    /// A request with the portal's origin.
    fn request(method: Method, path: &str, body: Option<&str>) -> Request<Body> {
        let builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, format!("127.0.0.1:{PORT}"))
            .header(header::ORIGIN, format!("http://127.0.0.1:{PORT}"));
        let builder = match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_owned())),
            None => builder.body(Body::empty()),
        };
        builder.expect("the request")
    }

    /// A request with the portal's token.
    fn token_request(method: Method, path: &str, body: Option<&str>) -> Request<Body> {
        let request = request(method, path, body);
        let (mut parts, body) = request.into_parts();
        parts.headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {TOKEN}").parse().expect("a header"),
        );
        Request::from_parts(parts, body)
    }

    /// The body of a response, as JSON.
    async fn json_body(response: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("the body");
        serde_json::from_slice(&bytes).expect("the payload")
    }

    /// The form a test asks.
    fn ask_body() -> String {
        json!({
            "questions": {"title": "Choice", "questions": [
                {"id": "q1", "type": "single", "question": "Which one?", "options": ["A", "B"]}
            ]},
            "pane": "%1",
            "session": "session-1",
            "cwd": "/tmp/work",
        })
        .to_string()
    }

    /// Post a question and return its id.
    async fn ask(state: &AppState) -> String {
        let response = call(
            state,
            token_request(Method::POST, "/api/questions", Some(&ask_body())),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        json_body(response).await["id"]
            .as_str()
            .expect("the question id")
            .to_owned()
    }

    /// Save a question as `end_turn` ask does, and return its id.
    fn ask_with_end_turn(state: &AppState) -> String {
        let body: AskBody = serde_json::from_str(&ask_body()).expect("the form");
        let form = crate::web::store::Form::read(body).expect("a form");
        let asked = crate::web::store::Asked {
            terminal: "term-1".into(),
            turn: crate::done::Turn {
                state_change_seq: Some(4),
                state_since_ms: None,
            },
        };
        crate::store::write(&state.web, |tx| form.save(tx, &state.web, asked, 1))
            .expect("the question")
    }

    /// The inbox records of the terminal that asked.
    fn answers(state: &AppState) -> Vec<crate::inbox::Record> {
        crate::store::read(&state.web, |tx| {
            crate::web_store::inbox::records(tx, "term-1")
        })
        .expect("the inbox")
    }

    #[tokio::test]
    async fn an_answer_or_a_rejection_goes_once_to_the_inbox_that_asked() {
        for (path, body, expected) in [
            (
                "answer",
                r#"{"responses":[{"id":"q1","value":"B"}]}"#,
                "User completed the interview form.\n\nAnswered responses:\n- Which one?: B",
            ),
            (
                "reject",
                r#"{"reason":"Neither."}"#,
                "User rejected the interview. Do not treat this as approval.\n\nReason: Neither.",
            ),
        ] {
            let state = fresh_state();
            let id = ask_with_end_turn(&state);
            // An interview question has no inbox record: its tool waits for the answer.
            let interview = ask(&state).await;
            for question in [&id, &interview] {
                let uri = format!("/api/questions/{question}/{path}");
                let response = call(&state, request(Method::POST, &uri, Some(body))).await;
                assert_eq!(response.status(), StatusCode::OK);
            }
            let uri = format!("/api/questions/{id}/{path}");
            let again = call(&state, request(Method::POST, &uri, Some(body))).await;
            assert_eq!(again.status(), StatusCode::CONFLICT);
            let records = answers(&state);
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].kind, "answer");
            assert_eq!(records[0].pane, "%1");
            assert_eq!(records[0].id, format!("answer-{id}"));
            assert!(records[0].text.starts_with(expected), "{}", records[0].text);
        }
    }

    #[tokio::test]
    async fn autonomy_refuses_question_creation_without_storing_a_form() {
        let state = fresh_state();
        let _server = crate::autonomy::test_publication(&state.web, "%1");
        let response = call(
            &state,
            token_request(Method::POST, "/api/questions", Some(&ask_body())),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert_eq!(json_body(response).await, json!({ "code": "autonomous" }));
        let count = crate::store::read(&state.web, |tx| {
            Ok(
                tx.query_row("SELECT count(*) FROM web_questions", [], |row| {
                    row.get::<_, u32>(0)
                })?,
            )
        })
        .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn autonomy_preflight_requires_bearer_and_reports_the_requested_pane() {
        let state = fresh_state();
        let _server = crate::autonomy::test_publication(&state.web, "%1");
        for (pane, autonomous) in [("%251", true), ("other", false), ("", false)] {
            let path = format!("/api/questions/autonomy?pane={pane}");
            let response = call(&state, token_request(Method::GET, &path, None)).await;
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(
                json_body(response).await,
                json!({ "autonomous": autonomous })
            );
        }
        let missing = call(
            &state,
            request(Method::GET, "/api/questions/autonomy?pane=%251", None),
        )
        .await;
        assert_eq!(missing.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn autonomy_release_wakes_the_long_poll_and_hides_the_question() {
        let state = fresh_state();
        let id = ask(&state).await;
        let path = format!("/api/questions/{id}/answer?wait=60");
        let waiting = call(&state, token_request(Method::GET, &path, None));
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut waiting)
                .await
                .is_err()
        );
        assert!(
            state
                .questions
                .release(&id, crate::ledger::now_ms())
                .unwrap()
        );
        let response = tokio::time::timeout(Duration::from_secs(2), waiting)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            json_body(response).await,
            json!({ "id": id, "released": true })
        );
        assert_eq!(state.questions.list().await.unwrap(), []);
    }

    #[tokio::test]
    async fn a_question_asked_with_the_token_is_answered_through_the_origin() {
        let state = fresh_state();
        let id = ask(&state).await;
        // The pending question is listed for the portal.
        let response = call(&state, request(Method::GET, "/api/questions", None)).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = json_body(response).await;
        assert_eq!(body["pending"].as_array().expect("the list").len(), 1);
        assert_eq!(body["pending"][0]["id"], serde_json::json!(id));
        // The long poll waits for the answers.
        let waiting = call(
            &state,
            token_request(
                Method::GET,
                &format!("/api/questions/{id}/answer?wait=2"),
                None,
            ),
        );
        // The owner answers.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let response = call(
            &state,
            request(
                Method::POST,
                &format!("/api/questions/{id}/answer"),
                Some(r#"{"responses":[{"id":"q1","value":"B"}]}"#),
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        // The long poll gets the answers.
        let response = waiting.await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = json_body(response).await;
        assert_eq!(body["id"], serde_json::json!(id));
        assert_eq!(body["responses"][0]["value"], serde_json::json!("B"));
    }

    #[tokio::test]
    async fn rejection_is_persisted_delivered_and_removed_from_the_inbox() {
        let state = fresh_state();
        let id = ask(&state).await;
        let rejected = call(
            &state,
            request(
                Method::POST,
                &format!("/api/questions/{id}/reject"),
                Some(r#"{"reason":"Neither option. Use Dioxus."}"#),
            ),
        )
        .await;
        assert_eq!(rejected.status(), StatusCode::OK);
        let pending =
            json_body(call(&state, request(Method::GET, "/api/questions", None)).await).await;
        assert_eq!(pending["pending"], json!([]));
        let saved = json_body(
            call(
                &state,
                token_request(
                    Method::GET,
                    &format!("/api/questions/{id}/answer?wait=0"),
                    None,
                ),
            )
            .await,
        )
        .await;
        assert_eq!(saved["rejection"]["reason"], "Neither option. Use Dioxus.");
        assert_eq!(saved["responses"], json!([]));
        let reopened = crate::web::store::Store::new(state.web.clone());
        let crate::web::store::Poll::Answered(outcome) = reopened
            .wait(&id, Duration::ZERO)
            .await
            .expect("saved outcome")
        else {
            panic!("rejection was not persisted");
        };
        assert_eq!(serde_json::to_value(outcome).expect("outcome"), saved);
        // Cancellation and duplicate submission cannot erase a terminal outcome.
        assert_eq!(
            call(
                &state,
                token_request(Method::DELETE, &format!("/api/questions/{id}"), None)
            )
            .await
            .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            call(
                &state,
                request(
                    Method::POST,
                    &format!("/api/questions/{id}/answer"),
                    Some(r#"{"responses":[]}"#)
                )
            )
            .await
            .status(),
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn rejection_enforces_origin_shape_and_first_terminal_outcome() {
        let state = fresh_state();
        let id = ask(&state).await;
        let path = format!("/api/questions/{id}/reject");
        let mut foreign = request(Method::POST, &path, Some(r#"{"reason":"No"}"#));
        foreign.headers_mut().insert(
            header::ORIGIN,
            "https://foreign.example".parse().expect("origin"),
        );
        assert_eq!(call(&state, foreign).await.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            call(
                &state,
                request(Method::POST, &path, Some(r#"{"reason":42}"#))
            )
            .await
            .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            call(
                &state,
                request(Method::POST, "/api/questions/missing/reject", Some("{}"))
            )
            .await
            .status(),
            StatusCode::GONE
        );
        // A reason is optional, and both terminal writes share the same lock.
        let (answer, rejection) = tokio::join!(
            call(
                &state,
                request(
                    Method::POST,
                    &format!("/api/questions/{id}/answer"),
                    Some(r#"{"responses":[]}"#)
                )
            ),
            call(&state, request(Method::POST, &path, Some("{}")))
        );
        assert!(
            (answer.status() == StatusCode::OK && rejection.status() == StatusCode::CONFLICT)
                || (answer.status() == StatusCode::CONFLICT
                    && rejection.status() == StatusCode::OK)
        );
        assert_eq!(
            call(
                &state,
                token_request(Method::DELETE, &format!("/api/questions/{id}"), None)
            )
            .await
            .status(),
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn shutdown_ends_a_long_poll_but_keeps_the_pending_question() {
        let state = fresh_state();
        let id = ask(&state).await;
        let request = token_request(Method::GET, &format!("/api/questions/{id}/answer"), None);
        let waiting = call(&state, request);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut waiting)
                .await
                .is_err()
        );
        state.stop.cancel();
        let response = tokio::time::timeout(crate::test_support::WAIT_DEADLINE, waiting)
            .await
            .expect("the long poll stops");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let pending = state.questions.list().await.expect("pending questions");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, id);
        std::fs::remove_dir_all(&state.web.dir).expect("remove portal state");
    }

    #[tokio::test]
    async fn a_question_without_a_token_or_an_origin_is_refused() {
        let state = fresh_state();
        let response = call(
            &state,
            Request::builder()
                .method(Method::POST)
                .uri("/api/questions")
                .header(header::HOST, format!("127.0.0.1:{PORT}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(ask_body()))
                .expect("the request"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn a_question_waiting_for_an_answer_survives_a_restart() {
        let web = crate::ledger::Ledger::temporary();
        let id = {
            let (_sender, receiver) =
                tokio::sync::watch::channel(crate::web::PortalState::default());
            let state = AppState::new(
                receiver,
                PORT,
                None,
                crate::web::guard::Token::new(TOKEN.to_owned()),
                web.clone(),
            );
            ask(&state).await
        };
        // A new state over the same directory holds the question that waits.
        let (_sender, receiver) = tokio::sync::watch::channel(crate::web::PortalState::default());
        let state = AppState::new(
            receiver,
            PORT,
            None,
            crate::web::guard::Token::new(TOKEN.to_owned()),
            web,
        );
        let response = call(&state, request(Method::GET, "/api/questions", None)).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = json_body(response).await;
        assert_eq!(body["pending"][0]["id"], serde_json::json!(id));
    }

    #[tokio::test]
    async fn a_withdrawn_question_wakes_the_waiting_poll_with_gone() {
        let state = fresh_state();
        let id = ask(&state).await;
        let waiting = call(
            &state,
            token_request(
                Method::GET,
                &format!("/api/questions/{id}/answer?wait=5"),
                None,
            ),
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let response = call(
            &state,
            token_request(Method::DELETE, &format!("/api/questions/{id}"), None),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let response = waiting.await;
        assert_eq!(response.status(), StatusCode::GONE);
    }

    #[tokio::test]
    async fn a_long_poll_that_times_out_answers_no_content() {
        let state = fresh_state();
        let id = ask(&state).await;
        let response = call(
            &state,
            token_request(
                Method::GET,
                &format!("/api/questions/{id}/answer?wait=0"),
                None,
            ),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn an_answer_without_the_portal_origin_is_refused() {
        let state = fresh_state();
        let id = ask(&state).await;
        let response = call(
            &state,
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/questions/{id}/answer"))
                .header(header::HOST, format!("127.0.0.1:{PORT}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"responses":[]}"#))
                .expect("the request"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}
