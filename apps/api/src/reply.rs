//! HTTP adapters for the shared endpoint contract.
use axum::{
    body::Body,
    extract::{
        FromRequest, FromRequestParts, Json, Path, Request,
        ws::{WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use dogsled_contract::{Endpoint, EndpointError};
use futures_util::future::BoxFuture;
use loco_rs::app::AppContext;
use serde::{Serialize, de::DeserializeOwned};

/// The server response adapter; the contract owns every body and variant.
#[derive(Debug)]
pub struct CommonError(pub dogsled_contract::CommonError);

impl From<dogsled_contract::CommonError> for CommonError {
    fn from(error: dogsled_contract::CommonError) -> Self {
        Self(error)
    }
}

impl IntoResponse for CommonError {
    fn into_response(self) -> Response {
        error_response(self.0.status(), self.0.body())
    }
}

#[derive(Debug)]
pub struct Success<E: Endpoint>(pub E::Response);

#[derive(Debug)]
pub enum Rejection<E: Endpoint> {
    Common(CommonError),
    Declared(E::Error),
}

impl<E: Endpoint> From<CommonError> for Rejection<E> {
    fn from(error: CommonError) -> Self {
        Self::Common(error)
    }
}

impl<E: Endpoint> From<dogsled_contract::CommonError> for Rejection<E> {
    fn from(error: dogsled_contract::CommonError) -> Self {
        Self::Common(error.into())
    }
}

pub type Reply<E> = Result<Success<E>, Rejection<E>>;

/// An upstream reply that the gateway passes on: its status, its end-to-end
/// headers and its body as a stream.
pub struct Forwarded {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Body,
}

impl IntoResponse for Forwarded {
    fn into_response(self) -> Response {
        let mut response = Response::new(self.body);
        *response.status_mut() = self.status;
        *response.headers_mut() = self.headers;
        response
    }
}

/// Why the gateway did not forward a request.
#[derive(Debug)]
pub enum Refusal {
    Common(CommonError),
    /// The path is in the route table, but not with this method.
    MethodNotAllowed,
}

impl From<CommonError> for Refusal {
    fn from(error: CommonError) -> Self {
        Self::Common(error)
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        match self {
            Self::Common(error) => error.into_response(),
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED.into_response(),
        }
    }
}

type Serve = Box<dyn FnOnce(WebSocket) -> BoxFuture<'static, ()> + Send>;

/// A WebSocket upgrade. The socket protocol follows it, not an endpoint body.
pub struct Upgrade(WebSocketUpgrade, Serve);

impl Upgrade {
    pub fn new<F, Fut>(ws: WebSocketUpgrade, serve: F) -> Self
    where
        F: FnOnce(WebSocket) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        Self(ws, Box::new(move |socket| Box::pin(serve(socket))))
    }
}

impl IntoResponse for Upgrade {
    fn into_response(self) -> Response {
        self.0.on_upgrade(self.1)
    }
}

impl<E: Endpoint> IntoResponse for Success<E>
where
    E::Response: Serialize + 'static,
{
    fn into_response(self) -> Response {
        match StatusCode::from_u16(E::SUCCESS) {
            Ok(status)
                if status == StatusCode::NO_CONTENT
                    || std::any::TypeId::of::<E::Response>() == std::any::TypeId::of::<()>() =>
            {
                status.into_response()
            }
            Ok(status) => (status, Json(self.0)).into_response(),
            Err(error) => {
                tracing::error!(?error, "invalid endpoint success status");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    }
}

impl<E: Endpoint> IntoResponse for Rejection<E> {
    fn into_response(self) -> Response {
        match self {
            Self::Common(error) => error.into_response(),
            Self::Declared(error) => error_response(error.status(), error.body()),
        }
    }
}

fn error_response(status: u16, body: Result<serde_json::Value, serde_json::Error>) -> Response {
    match (StatusCode::from_u16(status), body) {
        (Ok(status), Ok(body)) => (status, Json(body)).into_response(),
        (status, body) => {
            tracing::error!(?status, ?body, "invalid endpoint error response");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

impl CommonError {
    pub fn unauthorized() -> Self {
        Self(dogsled_contract::CommonError::Unauthorized(
            dogsled_contract::errors::Unauthorized::new("Sign in to continue.".into()),
        ))
    }

    pub fn forbidden() -> Self {
        Self(dogsled_contract::CommonError::Forbidden(
            dogsled_contract::errors::Forbidden::new("You do not have access.".into()),
        ))
    }

    pub fn not_found() -> Self {
        Self(dogsled_contract::CommonError::NotFound(
            dogsled_contract::errors::NotFound::new(),
        ))
    }

    pub fn unavailable() -> Self {
        Self(dogsled_contract::CommonError::ServiceUnavailable(
            dogsled_contract::errors::ServiceUnavailable::new("The service is unavailable.".into()),
        ))
    }

    pub fn bad_input(error: impl std::fmt::Display) -> Self {
        tracing::debug!(%error, "invalid request input");
        Self(dogsled_contract::CommonError::BadInput(
            dogsled_contract::errors::BadInput::new("Check the request input.".into()),
        ))
    }
}

#[derive(Debug)]
pub struct EndpointPath<E: Endpoint>(pub E::Path);
#[derive(Debug)]
pub struct EndpointJson<E: Endpoint>(pub E::Body);

impl<E: Endpoint> FromRequestParts<AppContext> for EndpointPath<E>
where
    E::Path: DeserializeOwned + Send,
{
    type Rejection = CommonError;

    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &AppContext,
    ) -> Result<Self, Self::Rejection> {
        Path::<E::Path>::from_request_parts(parts, ctx)
            .await
            .map(|Path(path)| Self(path))
            .map_err(CommonError::bad_input)
    }
}

impl<E: Endpoint> FromRequest<AppContext> for EndpointJson<E>
where
    E::Body: DeserializeOwned + Send,
{
    type Rejection = CommonError;

    async fn from_request(request: Request, ctx: &AppContext) -> Result<Self, Self::Rejection> {
        Json::<E::Body>::from_request(request, ctx)
            .await
            .map(|Json(body)| Self(body))
            .map_err(CommonError::bad_input)
    }
}
