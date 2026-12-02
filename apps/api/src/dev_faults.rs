//! One-shot faults for development and test only. Production has no fault route or middleware.
use std::{collections::HashMap, sync::Arc};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
};
use dogsled_contract::{CommonError as WireError, errors};
use loco_rs::{app::AppContext, controller::middleware::MiddlewareLayer, environment::Environment};
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::reply::CommonError;

type Faults = Arc<Mutex<HashMap<String, WireError>>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArmFault {
    path: String,
    error: Fault,
}

#[derive(Deserialize)]
enum Fault {
    Unauthorized,
    Forbidden,
    NotFound,
    BadInput,
    TooManyRequests,
    ServiceUnavailable,
}

impl From<Fault> for WireError {
    fn from(fault: Fault) -> Self {
        let message = "Development fault.".to_owned();
        match fault {
            Fault::Unauthorized => Self::Unauthorized(errors::Unauthorized::new(message)),
            Fault::Forbidden => Self::Forbidden(errors::Forbidden::new(message)),
            Fault::NotFound => Self::NotFound(errors::NotFound::new()),
            Fault::BadInput => Self::BadInput(errors::BadInput::new(message)),
            Fault::TooManyRequests => Self::TooManyRequests(errors::TooManyRequests::new(message)),
            Fault::ServiceUnavailable => {
                Self::ServiceUnavailable(errors::ServiceUnavailable::new(message))
            }
        }
    }
}

async fn arm(
    State(faults): State<Faults>,
    Json(fault): Json<ArmFault>,
) -> Result<StatusCode, CommonError> {
    if !fault.path.starts_with("/api/") || fault.path.contains(['?', '#']) {
        return Err(CommonError::bad_input(
            "Use an API path without a query or fragment.",
        ));
    }
    faults.lock().await.insert(fault.path, fault.error.into());
    Ok(StatusCode::NO_CONTENT)
}

async fn inject(State(faults): State<Faults>, request: Request, next: Next) -> Response {
    let fault = faults.lock().await.remove(request.uri().path());
    match fault {
        Some(error) => CommonError(error).into_response(),
        None => next.run(request).await,
    }
}

/// The fault middleware of the Loco stack, in development and test only.
///
/// It is a Loco middleware, so the stack's outer layers, such as CORS, also
/// wrap a fault response. CORS answers a preflight request itself, so the
/// preflight does not consume the armed fault.
pub struct DevFaults(Faults);

pub fn middleware(environment: &Environment) -> Option<DevFaults> {
    matches!(environment, Environment::Development | Environment::Test)
        .then(|| DevFaults(Faults::default()))
}

impl MiddlewareLayer for DevFaults {
    fn name(&self) -> &'static str {
        "dev_faults"
    }

    fn config(&self) -> serde_json::Result<serde_json::Value> {
        Ok(serde_json::Value::Null)
    }

    fn apply(&self, app: Router<AppContext>) -> loco_rs::Result<Router<AppContext>> {
        Ok(install(app, self.0.clone()))
    }
}

fn install<S: Clone + Send + Sync + 'static>(router: Router<S>, faults: Faults) -> Router<S> {
    router
        .layer(middleware::from_fn_with_state(faults.clone(), inject))
        .merge(
            Router::new()
                .route("/_dev/faults", post(arm))
                .with_state(faults),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use axum_test::TestServer;
    use dogsled_contract::{Failure, NoError};

    #[tokio::test]
    async fn faults_exist_only_in_development_and_test() {
        for (environment, enabled) in [
            (Environment::Development, true),
            (Environment::Test, true),
            (Environment::Production, false),
            (Environment::Any("staging".into()), false),
        ] {
            let router = Router::new().route("/api/example", get(|| async { "ok" }));
            let router = match middleware(&environment) {
                Some(DevFaults(faults)) => install(router, faults),
                None => router,
            };
            let server = TestServer::new(router).unwrap();
            let armed = server
                .post("/_dev/faults")
                .json(&serde_json::json!({"path": "/api/example", "error": "ServiceUnavailable"}))
                .await;
            if enabled {
                armed.assert_status(StatusCode::NO_CONTENT);
                let failure = server.get("/api/example").await;
                failure.assert_status(StatusCode::SERVICE_UNAVAILABLE);
                assert!(matches!(
                    Failure::<NoError>::decode(503, Some(failure.as_bytes())),
                    Ok(Failure::Common(WireError::ServiceUnavailable(_)))
                ));
            } else {
                armed.assert_status_not_found();
            }
            server.get("/api/example").await.assert_status_ok();
        }
    }
}
