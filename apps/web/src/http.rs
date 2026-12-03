//! The shell side of the core's HTTP effect.
use crux_http::{
    HttpError,
    protocol::{HttpHeader, HttpRequest, HttpResponse, HttpResult},
};
use reqwest::Method;

/// Sends the request. A completed exchange is `Ok` whatever its status; only
/// a transport failure is an error.
pub async fn send(client: &reqwest::Client, request: &HttpRequest) -> HttpResult {
    match exchange(client, request).await {
        Ok(response) => HttpResult::Ok(response),
        Err(error) => HttpResult::Err(error),
    }
}

async fn exchange(
    client: &reqwest::Client,
    request: &HttpRequest,
) -> Result<HttpResponse, HttpError> {
    let method = Method::from_bytes(request.method.as_bytes())
        .map_err(|error| HttpError::Io(error.to_string()))?;
    let mut builder = client.request(method, &request.url);
    for HttpHeader { name, value } in &request.headers {
        builder = builder.header(name, value);
    }
    if !request.body.is_empty() {
        builder = builder.body(request.body.clone());
    }
    let response = builder.send().await.map_err(transport)?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| HttpHeader {
            name: name.as_str().to_owned(),
            value: String::from_utf8_lossy(value.as_bytes()).into_owned(),
        })
        .collect();
    let body = response.bytes().await.map_err(transport)?.to_vec();
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

fn transport(error: reqwest::Error) -> HttpError {
    if error.is_builder() {
        HttpError::Url(error.to_string())
    } else if error.is_timeout() {
        HttpError::Timeout
    } else {
        HttpError::Io(error.to_string())
    }
}
