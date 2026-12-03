//! The shell side of the core's HTTP effect. The core gets the status, the three
//! observation headers, the content type and the body bytes; it decides what they mean.
use std::future::Future;

use crux_http::{
    HttpError,
    protocol::{HttpHeader, HttpRequest, HttpResponse, HttpResult},
};
use reqwest::Method;

use crate::shell::{Either, deadline, race, until};

/// The bound of one request, the body included (session duty 6).
const REQUEST_MS: u64 = 30_000;

/// The headers that the core reads: the three that stamp a projection read
/// (`dogsled_contract::endpoints`), and the type of an attachment's bytes.
const HEADERS: [&str; 4] = [
    "x-observation-version",
    "x-observation-epoch",
    "x-observation-revision",
    "content-type",
];

/// Sends the request once. A completed exchange is `Ok` whatever its status. A blocked
/// reply, the bound and the end of its identity (`ended`) are transport failures. An
/// ended identity's request that has not gone out is never sent; dropping a running
/// one aborts its fetch.
pub async fn send(
    client: &reqwest::Client,
    request: &HttpRequest,
    ended: impl Future<Output = ()>,
) -> HttpResult {
    let stop = race(ended, until(deadline(REQUEST_MS)));
    match race(stop, exchange(client, request)).await {
        Either::Left(Either::Left(())) => HttpResult::Err(HttpError::Io("aborted".into())),
        Either::Left(Either::Right(())) => {
            tracing::warn!("http: a request timed out");
            HttpResult::Err(HttpError::Timeout)
        }
        Either::Right(Ok(response)) => HttpResult::Ok(response),
        Either::Right(Err(error)) => HttpResult::Err(error),
    }
}

async fn exchange(
    client: &reqwest::Client,
    request: &HttpRequest,
) -> Result<HttpResponse, HttpError> {
    let method = Method::from_bytes(request.method.as_bytes())
        .map_err(|_| HttpError::Url("method".into()))?;
    let mut builder = client.request(method, &request.url);
    for HttpHeader { name, value } in &request.headers {
        builder = builder.header(name, value);
    }
    if !request.body.is_empty() {
        builder = builder.body(request.body.clone());
    }
    let response = builder.send().await.map_err(transport)?;
    let status = response.status().as_u16();
    let headers = HEADERS
        .iter()
        .filter_map(|name| {
            let value = response.headers().get(*name)?;
            Some(HttpHeader {
                name: (*name).to_owned(),
                value: String::from_utf8_lossy(value.as_bytes()).into_owned(),
            })
        })
        .collect();
    let body = response.bytes().await.map_err(transport)?.to_vec();
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

/// The kind of a transport failure, without its text: it can name the address.
fn transport(error: reqwest::Error) -> HttpError {
    if error.is_builder() {
        HttpError::Url("request".into())
    } else if error.is_timeout() {
        HttpError::Timeout
    } else {
        tracing::warn!("http: transport failure");
        HttpError::Io("transport".into())
    }
}
