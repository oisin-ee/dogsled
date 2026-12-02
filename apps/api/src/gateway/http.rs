//! The streaming HTTP forwarder: one admitted request, one upstream request.
//! No buffering, no JSON decode and no retry.

use super::Gateway;
use crate::reply::{CommonError, Forwarded};
use axum::{
    body::{Body, HttpBody},
    extract::Request,
    http::{
        HeaderMap, HeaderName, Uri,
        header::{
            AUTHORIZATION, CONNECTION, COOKIE, EXPECT, FORWARDED, HOST, PROXY_AUTHENTICATE,
            PROXY_AUTHORIZATION, SET_COOKIE, TE, TRAILER, TRANSFER_ENCODING, UPGRADE, VIA,
        },
    },
};

/// Hop-by-hop fields (RFC 9110 section 7.6.1), besides those that `Connection` names.
const HOP_BY_HOP: &[&str] = &["keep-alive", "proxy-connection"];
/// Client fields that name the client's own hop, address or credentials.
const CLIENT_ONLY: &[&str] = &["x-real-ip"];

/// Send `request` to the entrance with the portal token and return the reply
/// as it comes. A failure before the reply headers is unavailable; a failure
/// in the reply body ends the stream.
pub(crate) async fn forward(gateway: &Gateway, request: Request) -> Result<Forwarded, CommonError> {
    let (parts, body) = request.into_parts();
    let url = upstream(gateway, &parts.uri).ok_or_else(CommonError::not_found)?;
    let mut headers = end_to_end(&parts.headers);
    for name in [AUTHORIZATION, COOKIE, HOST, FORWARDED, VIA, EXPECT] {
        headers.remove(name);
    }
    let client_only: Vec<HeaderName> = headers
        .keys()
        .filter(|name| {
            let name = name.as_str();
            name.starts_with("x-forwarded-")
                || name.starts_with("sec-websocket-")
                || CLIENT_ONLY.contains(&name)
        })
        .cloned()
        .collect();
    for name in client_only {
        headers.remove(name);
    }
    headers.insert(AUTHORIZATION, gateway.bearer.clone());
    let mut upstream = gateway.client.request(parts.method, url).headers(headers);
    if body.size_hint().exact() != Some(0) {
        upstream = upstream.body(reqwest::Body::wrap_stream(body.into_data_stream()));
    }
    let response = upstream.send().await.map_err(|error| {
        tracing::warn!(error = %error.without_url(), "the entrance did not answer");
        CommonError::unavailable()
    })?;
    let status = response.status();
    let mut headers = end_to_end(response.headers());
    headers.remove(SET_COOKIE);
    Ok(Forwarded {
        status,
        headers,
        body: Body::from_stream(response.bytes_stream()),
    })
}

/// The entrance's URL for the admitted path and raw query. The URL parser
/// normalizes dot segments and some characters; when its result differs from
/// the admitted request, the request is refused, so the upstream never sees
/// a path that the route table did not classify.
fn upstream(gateway: &Gateway, uri: &Uri) -> Option<reqwest::Url> {
    let path = uri.path();
    if !path.starts_with('/') {
        return None;
    }
    let mut text = format!("http://{}{path}", gateway.entrance);
    if let Some(query) = uri.query() {
        text.push('?');
        text.push_str(query);
    }
    let url = reqwest::Url::parse(&text).ok()?;
    (url.path() == path && url.query() == uri.query() && url.fragment().is_none()).then_some(url)
}

/// The headers without every hop-by-hop field, including each field that a
/// `Connection` value names.
fn end_to_end(headers: &HeaderMap) -> HeaderMap {
    let named: Vec<String> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    let mut kept = headers.clone();
    for name in [
        CONNECTION,
        TE,
        TRAILER,
        TRANSFER_ENCODING,
        UPGRADE,
        PROXY_AUTHORIZATION,
        PROXY_AUTHENTICATE,
    ] {
        kept.remove(name);
    }
    for name in HOP_BY_HOP
        .iter()
        .copied()
        .chain(named.iter().map(String::as_str))
    {
        kept.remove(name);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::response::IntoResponse;
    use futures_util::StreamExt;
    use std::time::Duration;

    include!("../../tests/common/dogsled.rs");

    #[test]
    fn connection_names_and_hop_fields_are_dropped() {
        let mut headers = HeaderMap::new();
        headers.append(CONNECTION, "close, X-Private".parse().unwrap());
        headers.append(CONNECTION, "x-other".parse().unwrap());
        headers.insert("x-private", "1".parse().unwrap());
        headers.insert("x-other", "1".parse().unwrap());
        headers.insert("keep-alive", "timeout=5".parse().unwrap());
        headers.insert(TRANSFER_ENCODING, "chunked".parse().unwrap());
        headers.insert("content-type", "text/plain".parse().unwrap());
        let kept = end_to_end(&headers);
        assert_eq!(
            kept.keys().map(HeaderName::as_str).collect::<Vec<_>>(),
            ["content-type"]
        );
    }

    /// The forwarder holds a real upstream event stream open across two
    /// chunks. Through the public router this URL is a producer route and is
    /// refused (see `gateway_refuses_producer_and_unknown_routes`).
    #[tokio::test]
    async fn gateway_forward_streams_one_open_sse_reply() {
        let dogsled = Dogsled::start();
        let gateway = Gateway::load(Some(&serde_json::json!({
            "gateway": {
                "owners": ["owner@example.test"],
                "entrance": dogsled.entrance(),
                "token_path": dogsled.token_path(),
            }
        })))
        .unwrap();
        dogsled.decide("session-sse", "first").await;
        let request = Request::get("/api/sessions/session-sse/decisions")
            .body(Body::empty())
            .unwrap();
        let response = forward(&gateway, request).await.unwrap().into_response();
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers()["content-type"].to_str().unwrap(),
            "text/event-stream"
        );
        let mut body = response.into_body().into_data_stream();
        let mut next = async || {
            let mut text = String::new();
            // One SSE event ends with an empty line.
            while !text.contains("\n\n") {
                let chunk = tokio::time::timeout(Duration::from_secs(10), body.next())
                    .await
                    .expect("a chunk before the deadline")
                    .expect("the stream stays open")
                    .unwrap();
                text.push_str(std::str::from_utf8(&chunk).unwrap());
            }
            text
        };
        let first = next().await;
        assert!(first.contains("first"), "{first}");
        // The second decision is made while the reply is open.
        dogsled.decide("session-sse", "second").await;
        let second = next().await;
        assert!(second.contains("second"), "{second}");
    }
}
