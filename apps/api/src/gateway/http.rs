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
pub async fn forward(gateway: &Gateway, request: Request) -> Result<Forwarded, CommonError> {
    let (parts, body) = request.into_parts();
    let url = upstream(gateway, &parts.uri).ok_or_else(CommonError::not_found)?;
    let mut headers = end_to_end(&parts.headers)
        .ok_or_else(|| CommonError::bad_input("a Connection value that is not text"))?;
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
    let mut headers = end_to_end(response.headers()).ok_or_else(|| {
        tracing::warn!("the entrance answered a Connection value that is not text");
        CommonError::unavailable()
    })?;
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
    let mut text = format!("{}{path}", gateway.entrance.http());
    if let Some(query) = uri.query() {
        text.push('?');
        text.push_str(query);
    }
    let url = reqwest::Url::parse(&text).ok()?;
    (url.path() == path && url.query() == uri.query() && url.fragment().is_none()).then_some(url)
}

/// The headers without every hop-by-hop field, including each field that a
/// `Connection` value names. A `Connection` value that is not text is `None`:
/// the fields that it names cannot be known.
fn end_to_end(headers: &HeaderMap) -> Option<HeaderMap> {
    let mut named = Vec::new();
    for value in &headers.get_all(CONNECTION) {
        named.extend(
            value
                .to_str()
                .ok()?
                .split(',')
                .map(|name| name.trim().to_ascii_lowercase())
                .filter(|name| !name.is_empty()),
        );
    }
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
    Some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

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
        let kept = end_to_end(&headers).unwrap();
        assert_eq!(
            kept.keys().map(HeaderName::as_str).collect::<Vec<_>>(),
            ["content-type"]
        );
        // A nominated field beside a byte that is not text: the whole set of
        // headers is refused, not only that value.
        headers.append(
            CONNECTION,
            HeaderValue::from_bytes(b"x-private, \xff").unwrap(),
        );
        assert!(end_to_end(&headers).is_none());
    }
}
