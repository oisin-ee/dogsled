//! One request builder and decoder for every contract endpoint.
use crux_core::{Command, command::RequestBuilder};
use dogsled_contract::{Endpoint, Method};
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    Effect, Event,
    request_failure::{MalformedCause, RequestFailure},
};

type ResultFor<E> = Result<<E as Endpoint>::Response, RequestFailure<<E as Endpoint>::Error>>;

pub(crate) fn request<E>(
    origin: &str,
    token: &str,
    path: &E::Path,
    query: &E::Query,
    body: &E::Body,
    receive: impl FnOnce(ResultFor<E>) -> Event + Send + 'static,
) -> Command<Effect, Event>
where
    E: Endpoint + 'static,
    E::Path: Serialize,
    E::Query: Serialize,
    E::Body: Serialize,
    E::Response: DeserializeOwned + Send + 'static,
    E::Error: std::fmt::Debug + Send + 'static,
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
        let mut request = crux_http::Http::<Effect, Event>::request(method, url);
        request = request.header("Authorization", format!("Bearer {token}"));
        if !serde_json::to_value(query)?.is_null() {
            request = request.query(query)?;
        }
        if !serde_json::to_value(body)?.is_null() {
            request = request.body_json(body)?;
        }
        Ok(request)
    })();
    RequestBuilder::new(move |ctx| async move {
        let mut response = built
            .map_err(RequestFailure::from)?
            .build()
            .into_future(ctx)
            .await
            .map_err(RequestFailure::from)?;
        if response.status().as_u16() != E::SUCCESS {
            return Err(RequestFailure::malformed(MalformedCause::UnexpectedStatus {
                expected: E::SUCCESS,
                actual: response.status().as_u16(),
            }));
        }
        let bytes = response
            .take_body()
            .ok_or_else(|| RequestFailure::malformed(MalformedCause::MissingBody))?;
        if bytes.is_empty() {
            serde_json::from_value(serde_json::Value::Null)
        } else {
            serde_json::from_slice(&bytes)
        }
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

fn render_path(template: &str, params: &impl Serialize) -> crux_http::Result<String> {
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
    use super::*;
    use crate::{
        Sample,
        logging::tests::{capture, records},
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
