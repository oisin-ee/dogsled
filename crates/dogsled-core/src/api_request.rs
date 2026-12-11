//! One request builder and decoder for every contract endpoint.
use crux_core::{Command, command::RequestBuilder};
use crux_http::protocol::HttpRequest;
use dogsled_contract::{Endpoint, Method, NoError, PORTAL_VERSION, endpoints};
use serde::{Serialize, de::DeserializeOwned};

use crate::request_failure::{MalformedCause, RequestFailure};

type ResultFor<E> = Result<<E as Endpoint>::Response, RequestFailure<<E as Endpoint>::Error>>;

/// Send a contract request and decode its reply strictly: a failure must be a declared
/// or a common error envelope. Without a token the request has no `Authorization` header.
#[cfg(test)]
pub(crate) fn request<E, Ef, Ev>(
    origin: &str,
    token: Option<&str>,
    path: &E::Path,
    query: &E::Query,
    body: &E::Body,
    receive: impl FnOnce(ResultFor<E>) -> Ev + Send + 'static,
) -> Command<Ef, Ev>
where
    E: Endpoint + 'static,
    E::Path: Serialize,
    E::Query: Serialize,
    E::Body: Serialize,
    E::Response: DeserializeOwned + Send + 'static,
    E::Error: dogsled_contract::EndpointError + std::fmt::Debug + Send + 'static,
    Ef: Send + From<crux_core::Request<HttpRequest>> + Unpin + 'static,
    Ev: Send + Unpin + 'static,
{
    send::<E, (), Ef, Ev>(
        origin,
        token,
        path,
        query,
        Body::Json(body),
        RequestFailure::from,
        |_| Ok(()),
        move |result| receive(result.map(|(response, ())| response)),
    )
}

/// The portal HTTP effect. The transport needs the raw headers, but diagnostics must
/// not format headers, URLs or bodies. The serialized HTTP operation is unchanged.
#[derive(facet::Facet, serde::Serialize, serde::Deserialize, Clone)]
#[serde(transparent)]
#[repr(transparent)]
pub struct PortalHttp(HttpRequest);

impl std::fmt::Debug for PortalHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PortalHttp").finish_non_exhaustive()
    }
}

impl std::ops::Deref for PortalHttp {
    type Target = HttpRequest;
    fn deref(&self) -> &HttpRequest {
        &self.0
    }
}

impl crux_core::capability::Operation for PortalHttp {
    type Output = crux_http::protocol::HttpResult;
}

impl From<crux_core::Request<HttpRequest>> for crate::app::Effect {
    fn from(request: crux_core::Request<HttpRequest>) -> Self {
        let (http, handle) = request.split();
        Self::Http(crux_core::Request {
            operation: PortalHttp(http),
            handle,
        })
    }
}

/// The publication that a projection read of `dogsled web` was cut from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservationStamp {
    pub(crate) epoch: String,
    pub(crate) revision: u64,
}

/// Read a projection of `dogsled web`. Its routes answer a failure with `{"error": ...}` or an
/// empty body, not with the contract's envelope, so the status alone decides the case: 401 is
/// pairing required, 403 is denied, and any other status is unavailable. The failure body is never
/// read: it is not UI text and may echo a credential. A success decodes strictly and must
/// carry the stamp of its publication.
pub(crate) fn portal_projection<E, Ef, Ev>(
    origin: &str,
    token: Option<&str>,
    receive: impl FnOnce(Result<(E::Response, ObservationStamp), RequestFailure<NoError>>) -> Ev
    + Send
    + 'static,
) -> Command<Ef, Ev>
where
    E: Endpoint<Path = (), Query = (), Body = (), Error = NoError> + 'static,
    E::Response: DeserializeOwned + Send + 'static,
    Ef: Send + From<crux_core::Request<HttpRequest>> + Unpin + 'static,
    Ev: Send + Unpin + 'static,
{
    send::<E, ObservationStamp, Ef, Ev>(
        origin,
        token,
        &(),
        &(),
        Body::Json(&()),
        portal_failure,
        stamp,
        receive,
    )
}

/// Send an owner command to `dogsled web`. Like a projection read, its failure is decided by
/// the status alone and its body is never read; unlike one, a success carries no observation
/// stamp, so none is required. The path parameters are percent-encoded.
pub(crate) fn portal_command<E, Ef, Ev>(
    origin: &str,
    token: Option<&str>,
    path: &E::Path,
    body: &E::Body,
    receive: impl FnOnce(Result<E::Response, RequestFailure<NoError>>) -> Ev + Send + 'static,
) -> Command<Ef, Ev>
where
    E: Endpoint<Query = (), Error = NoError> + 'static,
    E::Path: Serialize,
    E::Body: Serialize,
    E::Response: DeserializeOwned + Send + 'static,
    Ef: Send + From<crux_core::Request<HttpRequest>> + Unpin + 'static,
    Ev: Send + Unpin + 'static,
{
    send::<E, (), Ef, Ev>(
        origin,
        token,
        path,
        &(),
        Body::Json(body),
        portal_failure,
        |_| Ok(()),
        move |result| receive(result.map(|(response, ())| response)),
    )
}

/// A declared failure that `dogsled web` reports by its status alone, with no envelope.
pub(crate) trait StatusDeclared: dogsled_contract::EndpointError + Sized {
    fn from_status(status: u16) -> Option<Self>;
    fn classify(status: u16, _body: Option<&[u8]>) -> Option<Self> {
        Self::from_status(status)
    }
}

impl StatusDeclared for NoError {
    fn from_status(_: u16) -> Option<Self> {
        None
    }
}

impl StatusDeclared for endpoints::BlockedNonReply {
    fn from_status(status: u16) -> Option<Self> {
        (status == 409).then_some(Self)
    }
}

impl StatusDeclared for endpoints::LeadStartError {
    fn from_status(status: u16) -> Option<Self> {
        (status == 409).then_some(Self::LeadKeyConflict(endpoints::LeadKeyConflict {}))
    }
    fn classify(status: u16, body: Option<&[u8]>) -> Option<Self> {
        if status != 503 {
            return Self::from_status(status);
        }
        let body = body.filter(|b| b.len() <= 4096)?;
        match dogsled_contract::Failure::<Self>::decode(status, Some(body)) {
            Ok(dogsled_contract::Failure::Declared(refusal @ Self::LeadNotAccepted(_))) => {
                Some(refusal)
            }
            _ => None,
        }
    }
}
impl StatusDeclared for endpoints::RecordedDropError {
    fn from_status(status: u16) -> Option<Self> {
        (status == 409).then_some(Self::BranchDropRefused(endpoints::BranchDropRefused {}))
    }
}

impl StatusDeclared for endpoints::SettingsRefusal {
    fn from_status(status: u16) -> Option<Self> {
        match status {
            409 => Some(Self::Refused),
            503 => Some(Self::Busy),
            504 => Some(Self::Timeout),
            _ => None,
        }
    }
    fn classify(status: u16, body: Option<&[u8]>) -> Option<Self> {
        if status != 404 {
            return Self::from_status(status);
        }
        #[derive(serde::Deserialize)]
        struct Code<'a> {
            code: &'a str,
        }
        let body = body.filter(|b| b.len() <= 4096)?;
        let reply: Code = serde_json::from_slice(body).ok()?;
        (reply.code == "settings_unavailable").then_some(Self::Unpublished)
    }
}
impl StatusDeclared for endpoints::RestartError {
    fn from_status(_: u16) -> Option<Self> {
        None
    }
    /// Only the refusal's body says why the agent's host refused the restart.
    fn classify(status: u16, body: Option<&[u8]>) -> Option<Self> {
        if status != 409 {
            return None;
        }
        let body = body.filter(|b| b.len() <= 4096)?;
        match dogsled_contract::Failure::<Self>::decode(status, Some(body)) {
            Ok(dogsled_contract::Failure::Declared(refused)) => Some(refused),
            _ => None,
        }
    }
}
impl StatusDeclared for endpoints::AgentSwitchError {
    fn from_status(status: u16) -> Option<Self> {
        (status == 409).then_some(Self::AgentSwitchConflict(endpoints::AgentSwitchConflict {}))
    }
}
impl StatusDeclared for endpoints::AskRefused {
    fn from_status(status: u16) -> Option<Self> {
        Self::from_status(status)
    }
}

/// Send an owner write, or an unstamped owner read, to `dogsled web`. Only a declared classifier inspects its bounded refusal body, and the status classifies it before any collapse: 401 is signed out,
/// 403 denied, a status that the endpoint declares (409 or 410 of an answer or a
/// rejection) is that case, 404 not found, any other 4xx a refusal (`BadInput`: nothing was
/// applied), and any other status unavailable. A write that ends unavailable, in transport,
/// or with an unexpected or unreadable success did not prove whether it applied. The path
/// parameters are percent-encoded.
pub(crate) fn portal_write<E, Ef, Ev>(
    origin: &str,
    token: Option<&str>,
    path: &E::Path,
    body: &E::Body,
    receive: impl FnOnce(ResultFor<E>) -> Ev + Send + 'static,
) -> Command<Ef, Ev>
where
    E: Endpoint<Query = ()> + 'static,
    E::Path: Serialize,
    E::Body: Serialize,
    E::Response: DeserializeOwned + Send + 'static,
    E::Error: StatusDeclared + std::fmt::Debug + Send + 'static,
    Ef: Send + From<crux_core::Request<HttpRequest>> + Unpin + 'static,
    Ev: Send + Unpin + 'static,
{
    portal_request::<E, Ef, Ev>(origin, token, path, &(), Body::Json(body), receive)
}

pub(crate) enum Body<'a, B> {
    Json(&'a B),
    Raw(&'a [u8]),
    /// One immutable opening message and its service idempotency key.
    Keyed(&'a B, &'a str),
}

pub(crate) fn portal_request<E, Ef, Ev>(
    origin: &str,
    token: Option<&str>,
    path: &E::Path,
    query: &E::Query,
    body: Body<'_, E::Body>,
    receive: impl FnOnce(ResultFor<E>) -> Ev + Send + 'static,
) -> Command<Ef, Ev>
where
    E: Endpoint + 'static,
    E::Path: Serialize,
    E::Query: Serialize,
    E::Body: Serialize,
    E::Response: DeserializeOwned + Send + 'static,
    E::Error: StatusDeclared + std::fmt::Debug + Send + 'static,
    Ef: Send + From<crux_core::Request<HttpRequest>> + Unpin + 'static,
    Ev: Send + Unpin + 'static,
{
    send::<E, (), Ef, Ev>(
        origin,
        token,
        path,
        query,
        body,
        write_failure::<E::Error>,
        |_| Ok(()),
        move |result| receive(result.map(|(response, ())| response)),
    )
}

fn write_failure<D: StatusDeclared>(error: crux_http::HttpError) -> RequestFailure<D> {
    let empty = String::new;
    match error.code() {
        None => RequestFailure::from(error),
        Some(401) => RequestFailure::SignedOut { message: empty() },
        Some(403) => RequestFailure::Denied { message: empty() },
        Some(code) => match D::classify(code, error.body()) {
            Some(declared) => RequestFailure::Declared(declared),
            None if code == 404 => RequestFailure::NotFound,
            None if (400..500).contains(&code) => RequestFailure::BadInput { message: empty() },
            None => RequestFailure::Unavailable { message: empty() },
        },
    }
}

fn portal_failure(error: crux_http::HttpError) -> RequestFailure<NoError> {
    match error.code() {
        None => RequestFailure::from(error),
        Some(401) => RequestFailure::SignedOut {
            message: String::new(),
        },
        Some(403) => RequestFailure::Denied {
            message: String::new(),
        },
        Some(_) => RequestFailure::Unavailable {
            message: String::new(),
        },
    }
}

/// The stamp headers of a projection reply, as `apps/dogsled/src/web/mod.rs` writes them.
fn stamp(response: &crux_http::Response<Vec<u8>>) -> Result<ObservationStamp, MalformedCause> {
    let header = |name: &'static str| {
        response
            .header(name)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
    };
    let version = header(endpoints::OBSERVATION_VERSION).and_then(|value| value.parse().ok());
    let epoch = header(endpoints::OBSERVATION_EPOCH).filter(|epoch| !epoch.is_empty());
    let revision = header(endpoints::OBSERVATION_REVISION)
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|revision| *revision != 0);
    match (version, epoch, revision) {
        (Some(PORTAL_VERSION), Some(epoch), Some(revision)) => Ok(ObservationStamp {
            epoch: epoch.to_owned(),
            revision,
        }),
        _ => Err(MalformedCause::ObservationStamp),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one private builder for every endpoint"
)]
fn send<E, S, Ef, Ev>(
    origin: &str,
    token: Option<&str>,
    path: &E::Path,
    query: &E::Query,
    body: Body<'_, E::Body>,
    rejected: fn(crux_http::HttpError) -> RequestFailure<E::Error>,
    headers: fn(&crux_http::Response<Vec<u8>>) -> Result<S, MalformedCause>,
    receive: impl FnOnce(Result<(E::Response, S), RequestFailure<E::Error>>) -> Ev + Send + 'static,
) -> Command<Ef, Ev>
where
    S: Send + 'static,
    E: Endpoint + 'static,
    E::Path: Serialize,
    E::Query: Serialize,
    E::Body: Serialize,
    E::Response: DeserializeOwned + Send + 'static,
    E::Error: dogsled_contract::EndpointError + std::fmt::Debug + Send + 'static,
    Ef: Send + From<crux_core::Request<HttpRequest>> + Unpin + 'static,
    Ev: Send + Unpin + 'static,
{
    let built = (|| -> crux_http::Result<_> {
        let path = render_path(E::PATH, path)?;
        let url = crux_http::Url::parse(&format!("{}{path}", origin.trim_end_matches('/')))?;
        let method = match E::METHOD {
            Method::Get => crux_http::Method::GET,
            Method::Post => crux_http::Method::POST,
            Method::Put => crux_http::Method::PUT,
            Method::Patch => crux_http::Method::PATCH,
            Method::Delete => crux_http::Method::DELETE,
        };
        let mut request = crux_http::Http::<Ef, Ev>::request(method, url);
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        if !serde_json::to_value(query)?.is_null() {
            request = request.query(query)?;
        }
        match body {
            Body::Keyed(body, key) => {
                request = request.header("Idempotency-Key", key).body_json(body)?;
            }
            Body::Raw(bytes) => request = request.body_bytes(bytes),
            Body::Json(body) if !serde_json::to_value(body)?.is_null() => {
                request = request.body_json(body)?
            }
            Body::Json(_) => {}
        }
        Ok(request)
    })();
    RequestBuilder::new(move |ctx| async move {
        let mut response = built
            .map_err(RequestFailure::from)?
            .build()
            .into_future(ctx)
            .await
            .map_err(rejected)?;
        if response.status().as_u16() != E::SUCCESS {
            return Err(RequestFailure::malformed(MalformedCause::UnexpectedStatus {
                expected: E::SUCCESS,
                actual: response.status().as_u16(),
            }));
        }
        let stamp = headers(&response).map_err(RequestFailure::malformed)?;
        let bytes = response
            .take_body()
            .ok_or_else(|| RequestFailure::malformed(MalformedCause::MissingBody))?;
        if bytes.is_empty() {
            serde_json::from_value(serde_json::Value::Null)
        } else {
            serde_json::from_slice(&bytes)
        }
        .map(|response| (response, stamp))
        .map_err(RequestFailure::malformed)
    })
    .then_send(move |result| {
        if let Err(cause) = &result {
            // Contract constants and structural Debug only: never URL, credentials or payload.
            log::warn!(target: "core::api_request", "{:?} {} failed: {:?}", E::METHOD, E::PATH, cause);
        }
        receive(result)
    })
}

pub(crate) fn render_path(template: &str, params: &impl Serialize) -> crux_http::Result<String> {
    let params = serde_json::to_value(params)?;
    let mut path = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        let (name, tail) = after
            .split_once('}')
            .ok_or_else(|| crux_http::HttpError::Url("Unclosed path parameter".into()))?;
        let value = params
            .get(name)
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| crux_http::HttpError::Url(format!("Missing path parameter {name}")))?;
        if matches!(value, "" | "." | "..") {
            return Err(crux_http::HttpError::Url("Invalid path segment".into()));
        }
        path.push_str(before);
        path.push_str(
            &percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC)
                .to_string(),
        );
        rest = tail;
    }
    path.push_str(rest);
    Ok(path)
}

#[cfg(test)]
mod tests {
    use crate::{
        logging::tests::{capture, records},
        sample::{Effect, Event, Sample},
    };
    use crux_core::Core;
    use crux_http::protocol::{HttpResponse, HttpResult};

    fn start(core: &Core<Sample>, origin: &str) -> Vec<Effect> {
        std::iter::once(Event::Start {
            api_url: origin.into(),
        })
        .chain(std::iter::once(Event::Session {
            token: Some("secret-token".into()),
            api_url: origin.into(),
        }))
        .flat_map(|event| core.process_event(event))
        .collect()
    }

    #[test]
    fn every_failure_crosses_one_logging_boundary_without_request_metadata() {
        let cases: &[(u16, &[u8], &str)] = &[
            (
                401,
                br#"{"Unauthorized":{"message":"sentinel-private-message"}}"#,
                "SignedOut",
            ),
            (
                403,
                br#"{"Forbidden":{"message":"sentinel-private-message"}}"#,
                "Denied",
            ),
            (
                400,
                br#"{"BadInput":{"message":"sentinel-private-message"}}"#,
                "BadInput",
            ),
            (
                429,
                br#"{"TooManyRequests":{"message":"sentinel-private-message"}}"#,
                "RateLimited",
            ),
            (
                503,
                br#"{"ServiceUnavailable":{"message":"sentinel-private-message"}}"#,
                "Unavailable",
            ),
            (404, br#"{"NotFound":{}}"#, "NotFound"),
            (
                503,
                br#"{"sentinel-private-tag":{}}"#,
                "Undeclared { status: 503 }",
            ),
            (
                503,
                br#"{"ServiceUnavailable":{"sentinel-private-field":true}}"#,
                "category: Data",
            ),
            (
                503,
                br#"{"sentinel-private-tag":{"message":"sentinel-private-message""#,
                "category: Eof",
            ),
            (503, br#"{}"#, "InvalidEnvelope { status: 503 }"),
            (503, b"", "MissingBody { status: 503 }"),
            (503, b"malformed error envelope", "category: Syntax"),
            (
                201,
                br#"{"message":"sentinel-private-message"}"#,
                "UnexpectedStatus { expected: 200, actual: 201 }",
            ),
            (200, br#""sentinel-private-value""#, "category: Data"),
            (200, b"not json", "category: Syntax"),
            (200, b"", "category: Data"),
        ];
        for &(status, body, cause) in cases {
            capture();
            let core = Core::<Sample>::new();
            let effects = start(&core, "https://example.invalid?secret-query");
            let mut request = effects
                .into_iter()
                .find_map(|effect| match effect {
                    Effect::Http(request) => Some(request),
                    _ => None,
                })
                .expect("HTTP request");
            assert!(records().is_empty());
            let effects = core
                .resolve(
                    &mut request,
                    HttpResult::Ok(HttpResponse::status(status).body(body.to_vec()).build()),
                )
                .unwrap();
            assert!(
                effects
                    .iter()
                    .all(|effect| matches!(effect, Effect::Render(_)))
            );
            let entries = records();
            assert_eq!(entries.len(), 1, "status {status}");
            assert!(entries[0].starts_with("core::api_request Get /api/greeting failed: "));
            assert!(!entries[0].contains("secret-token"));
            assert!(!entries[0].contains("secret-query"));
            assert!(!entries[0].contains("example.invalid"));
            assert!(!entries[0].contains("sentinel-private"));
            assert!(entries[0].contains(cause), "{}", entries[0]);
            if cause.starts_with("category:") {
                assert!(entries[0].contains("Malformed"));
                assert!(entries[0].contains("line:"));
                assert!(entries[0].contains("column:"));
            }
        }
    }

    #[test]
    fn build_and_transport_errors_are_logged_but_success_is_not() {
        for origin in ["invalid origin", "https://example.invalid"] {
            capture();
            let core = Core::<Sample>::new();
            let effects = start(&core, origin);
            let request = effects.into_iter().find_map(|effect| match effect {
                Effect::Http(request) => Some(request),
                _ => None,
            });
            if let Some(mut request) = request {
                core.resolve(
                    &mut request,
                    HttpResult::Err(crux_http::HttpError::Io(
                        "sentinel-private-token https://private.invalid?token=sentinel-private-token".into(),
                    )),
                )
                .unwrap();
            }
            let entries = records();
            assert_eq!(entries.len(), 1);
            assert!(entries[0].contains("Get /api/greeting failed: Transport"));
            assert!(!entries[0].contains("secret-token"));
            assert!(!entries[0].contains("sentinel-private"));
            assert!(!entries[0].contains("private.invalid"));
            assert!(entries[0].contains(if origin == "invalid origin" {
                "Url"
            } else {
                "Io"
            }));
        }
        capture();
        let core = Core::<Sample>::new();
        let effects = start(&core, "https://example.invalid");
        let mut request = effects
            .into_iter()
            .find_map(|effect| match effect {
                Effect::Http(request) => Some(request),
                _ => None,
            })
            .expect("HTTP request");
        core.resolve(
            &mut request,
            HttpResult::Ok(
                HttpResponse::status(200)
                    .body(br#"{"message":"hello"}"#.to_vec())
                    .build(),
            ),
        )
        .unwrap();
        assert!(records().is_empty());
    }
}
