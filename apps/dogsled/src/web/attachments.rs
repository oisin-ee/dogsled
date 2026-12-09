//! Owner-uploaded images, agent images saved for the portal, and the line diff of a
//! document's revisions. Raw image artifacts remain agent-readable files.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use axum::body::Body;
use axum::extract::{Path as RoutePath, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use dogsled_contract::documents::{Attachment, ChangeKind, DiffView, LineChange};
use serde_json::json;
use similar::{ChangeTag, DiffOp, TextDiff};

use crate::error::{Error, Result};
use crate::ledger::{self, Ledger};
use crate::web::AppState;
use crate::web_store::attachments as records;

/// The biggest image the portal accepts.
const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
/// The digits of a hex number.
const HEX: &[u8; 16] = b"0123456789abcdef";

/// The owner's image routes.
pub(super) fn owner_routes() -> Router<AppState> {
    Router::new()
        .route("/api/lead-attachments", post(stage_lead_attachment))
        .route("/api/attachments", post(attachment))
        .route("/api/attachments/{name}", get(attachment_file))
}

/// The file an image source names on this host, or `None` for a URL the browser loads.
pub(crate) fn local_path(src: &str, cwd: &str) -> Option<std::path::PathBuf> {
    let lower = src.to_ascii_lowercase();
    if src.is_empty()
        || ["http:", "https:", "data:"]
            .iter()
            .any(|s| lower.starts_with(s))
    {
        return None;
    }
    let path = match src.strip_prefix("~/") {
        Some(rest) => std::path::PathBuf::from(std::env::var_os("HOME")?).join(rest),
        None => std::path::PathBuf::from(src),
    };
    Some(std::path::Path::new(cwd).join(path))
}

/// Raw images are outside-process artifacts read by agents, not database records.
pub(crate) fn attachments(ledger: &Ledger) -> PathBuf {
    ledger.dir.join("web").join("attachments")
}

/// The result of work that reads or writes the portal's own files.
///
/// The files live on disk, so the work runs on a blocking thread and never
/// holds a runtime thread while it waits for the disk.
async fn blocking<T: Send + 'static, E: Into<Error> + Send + 'static>(
    work: impl FnOnce() -> std::result::Result<T, E> + Send + 'static,
) -> Result<T> {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error.into()),
        Err(error) => Err(Error::Invalid(format!(
            "the portal's own work failed: {error}"
        ))),
    }
}

/// An image the owner added to an annotation. The body is the image itself.
pub(super) async fn attachment(State(state): State<AppState>, body: Body) -> Response {
    store_upload(&state.web, body, |name| {
        Json(Attachment {
            path: attachments(&state.web).join(name).display().to_string(),
        })
        .into_response()
    })
    .await
}

/// The draft retains the origin name, not a path on a prospective execution host.
async fn stage_lead_attachment(State(state): State<AppState>, body: Body) -> Response {
    store_upload(&state.web, body, |name| {
        Json(dogsled_contract::endpoints::DraftAttachmentPath { name }).into_response()
    })
    .await
}

async fn store_upload(
    web: &Ledger,
    body: Body,
    saved: impl FnOnce(String) -> Response,
) -> Response {
    let Ok(bytes) = axum::body::to_bytes(body, MAX_ATTACHMENT_BYTES + 1).await else {
        return too_large();
    };
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return too_large();
    }
    let Some(extension) = image_extension(&bytes) else {
        return not_an_image();
    };
    let name = format!("{}.{extension}", random_id());
    let web = web.clone();
    match blocking(move || {
        write_attachment(&web, &name, &bytes)?;
        Ok::<_, Error>(name)
    })
    .await
    {
        Ok(name) => saved(name),
        Err(error) => failed(&error),
    }
}

/// An image the owner added to an annotation.
pub(super) async fn attachment_file(
    State(state): State<AppState>,
    RoutePath(name): RoutePath<String>,
) -> Response {
    if !valid_attachment_name(&name) {
        return not_found(&name);
    }
    let owned = name.clone();
    let web = state.web.clone();
    let bytes = blocking(move || {
        let attachment = crate::store::read(&web, |tx| records::attachment(tx, &owned))?;
        let Some(attachment) = attachment else {
            return Err(Error::Io(std::io::Error::from(
                std::io::ErrorKind::NotFound,
            )));
        };
        fs::read(&attachment.path).map_err(Error::from)
    })
    .await;
    match bytes {
        Ok(bytes) => ([(header::CONTENT_TYPE, image_type(&name))], bytes).into_response(),
        Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => not_found(&name),
        Err(error) => failed(&error),
    }
}

/// The new line numbers of an annotated range whose quoted text did not change.
///
/// The quote is the text the comment is about, so it decides whether the
/// comment still fits the new plan. The lines of the quote must all be in the
/// new plan, at the place the diff gives.
pub(crate) fn moved_quote(
    old: &str,
    new: &str,
    start: usize,
    end: usize,
    quote: &str,
) -> Option<(usize, usize)> {
    if start == 0 || end < start {
        return None;
    }
    let map = line_map(old, new);
    // Every line of the range must be unchanged.
    let mut first = None;
    let mut last = None;
    for line in start..=end {
        let moved = *map.get(&line)?;
        first.get_or_insert(moved);
        last = Some(moved);
    }
    let (first, last) = (first?, last?);
    let quoted = quote.trim_end_matches('\n');
    if quoted.is_empty() {
        // Without a quote the range must still be one block of lines.
        for line in start..=end {
            if map[&line] != first + (line - start) {
                return None;
            }
        }
        return Some((first, last));
    }
    // The quoted text must be the text of the new range.
    let lines: Vec<&str> = new.lines().collect();
    if last > lines.len() {
        return None;
    }
    let text = lines[first - 1..last].join("\n");
    if text.trim_end_matches('\n') != quoted {
        return None;
    }
    Some((first, last))
}

/// The new line number of every line that did not change.
fn line_map(old: &str, new: &str) -> HashMap<usize, usize> {
    let mut map = HashMap::new();
    for op in TextDiff::from_lines(old, new).ops() {
        if let DiffOp::Equal {
            old_index,
            new_index,
            len,
        } = *op
        {
            for offset in 0..len {
                map.insert(old_index + offset + 1, new_index + offset + 1);
            }
        }
    }
    map
}

/// The line diff between two revisions of a document.
pub(crate) fn line_diff(old: &str, new: &str, from: u32, to: u32) -> DiffView {
    let mut changes = Vec::new();
    for change in TextDiff::from_lines(old, new).iter_all_changes() {
        let kind = match change.tag() {
            ChangeTag::Equal => ChangeKind::Same,
            ChangeTag::Delete => ChangeKind::Removed,
            ChangeTag::Insert => ChangeKind::Added,
        };
        changes.push(LineChange {
            kind,
            old: change.old_index().map(|index| index + 1),
            new: change.new_index().map(|index| index + 1),
            text: change
                .value()
                .trim_end_matches('\n')
                .trim_end_matches('\r')
                .to_owned(),
        });
    }
    DiffView { from, to, changes }
}

/// Write an image, readable by its owner only.
fn write_attachment(web: &Ledger, name: &str, bytes: &[u8]) -> Result<()> {
    crate::store::write(web, |tx| put_attachment(tx, web, name, bytes))
}

/// Write an image and its row in the caller's transaction.
fn put_attachment(
    tx: &rusqlite::Transaction<'_>,
    web: &Ledger,
    name: &str,
    bytes: &[u8],
) -> Result<()> {
    let dir = attachments(web);
    fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let mut file = options.open(&path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    records::put_attachment(
        tx,
        &records::Attachment {
            name: name.into(),
            path: path.display().to_string(),
            media_type: image_type(name).into(),
            size: bytes.len() as u64,
            created_ms: ledger::now_ms(),
        },
    )
}

/// An image an agent names by its path on this host, read and checked before anything is
/// saved.
#[derive(Debug, Clone)]
pub(crate) struct LocalImage {
    bytes: Vec<u8>,
    extension: &'static str,
}

/// Read the image at `path`. Refuse a file that is missing, too large, or not an image.
pub(crate) fn local_image(path: &std::path::Path) -> Result<LocalImage> {
    let bytes = fs::read(path).map_err(|error| {
        Error::Invalid(format!("cannot read the image {}: {error}", path.display()))
    })?;
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(Error::Invalid(format!(
            "the image {} is larger than 10 MiB",
            path.display()
        )));
    }
    let Some(extension) = image_extension(&bytes) else {
        return Err(Error::Invalid(format!(
            "{} is not a PNG, JPEG or WebP image",
            path.display()
        )));
    };
    Ok(LocalImage { bytes, extension })
}

/// Save a checked image in the caller's transaction. Return the URL the portal serves it
/// from.
pub(crate) fn save_image(
    tx: &rusqlite::Transaction<'_>,
    web: &Ledger,
    image: &LocalImage,
) -> Result<String> {
    let name = format!("{}.{}", random_id(), image.extension);
    put_attachment(tx, web, &name, &image.bytes)?;
    Ok(format!("/api/attachments/{name}"))
}

/// The extension of an image, from its first bytes.
///
/// The bytes decide the type, not the name the caller gave.
pub(crate) fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("jpg");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

/// The type the browser reads an image with.
pub(super) fn image_type(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("jpg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "image/png",
    }
}

/// Whether an attachment name is one this server made.
pub(crate) fn valid_attachment_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// A random name for an image.
fn random_id() -> String {
    let mut bytes = [0_u8; 16];
    match getrandom::fill(&mut bytes) {
        Ok(()) => hex(&bytes),
        Err(_) => ledger::new_id(),
    }
}

/// The bytes as hex.
fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    text
}

/// A number from the query string.
pub(super) fn number(query: Option<&str>, key: &str) -> std::result::Result<Option<u32>, String> {
    let Some(value) = value_of(query, key) else {
        return Ok(None);
    };
    value
        .parse::<u32>()
        .map(Some)
        .map_err(|_| format!("{key} must be a revision number"))
}

/// A value from the query string.
fn value_of(query: Option<&str>, key: &str) -> Option<String> {
    let query = query?;
    for pair in query.split('&') {
        let mut parts = pair.splitn(2, '=');
        let name = parts.next().unwrap_or_default();
        let value = parts.next().unwrap_or_default();
        if name == key {
            return Some(decode(value));
        }
    }
    None
}

/// The text of a query value.
fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or_default();
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    index += 3;
                } else {
                    out.push(bytes[index]);
                    index += 1;
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The image is not there.
fn not_found(name: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": format!("no image {name}") })),
    )
        .into_response()
}

/// The image is bigger than the portal accepts.
fn too_large() -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        Json(json!({ "error": "the image is bigger than 10 MiB" })),
    )
        .into_response()
}

/// The body is not an image.
fn not_an_image() -> Response {
    (
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        Json(json!({ "error": "the body is not a PNG, JPEG or WebP image" })),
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
    use crate::web::guard;
    use axum::extract::Request;
    use axum::http::Method;
    use axum::middleware::Next;
    use tower::ServiceExt;

    /// The port the tests ask for.
    const PORT: u16 = 7465;

    /// The portal's token, in the state the tests share.
    const TOKEN: &str = "secret";

    /// A state over a fresh directory. Every test has its own, so the tests
    /// run side by side.
    fn fresh_state() -> AppState {
        let (_sender, receiver) = tokio::sync::watch::channel(crate::web::PortalState::default());
        let web = Ledger::temporary();
        AppState::new(
            receiver,
            PORT,
            None,
            guard::Token::new(TOKEN.to_owned()),
            web,
        )
    }

    /// The same guard the server uses.
    async fn test_guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
        let method = request.method().clone();
        let headers = request.headers().clone();
        if let Some(response) = guard::check(&method, &headers, state.port, &state.token) {
            return response;
        }
        next.run(request).await
    }

    /// One request against the image routes.
    async fn call(state: &AppState, request: Request<Body>) -> Response {
        let app = Router::new()
            .merge(owner_routes())
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                test_guard,
            ))
            .with_state(state.clone());
        app.oneshot(request).await.expect("the router answers")
    }

    /// A request with the given method, path and JSON body.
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

    /// The body of a response, as JSON.
    async fn json_body(response: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("the body");
        serde_json::from_slice(&bytes).expect("the payload")
    }

    /// The first events of an event stream.
    ///
    /// The stream of a decision never ends, so the test reads the frames that
    /// arrive and stops.
    /// The bytes of a small PNG.
    fn png() -> Vec<u8> {
        // A one-pixel grayscale PNG.
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00\x3a\x7e\x9b\x55\
          \x00\x00\x00\x0aIDAT\x78\x9c\x63\x68\x00\x00\x00\x82\x00\x81\x77\xcd\x72\xb6\
          \x00\x00\x00\x00IEND\xae\x42\x60\x82"
            .to_vec()
    }

    #[tokio::test]
    async fn an_attachment_that_is_not_an_image_is_refused() {
        let state = fresh_state();
        let response = call(
            &state,
            Request::builder()
                .method(Method::POST)
                .uri("/api/attachments")
                .header(header::HOST, format!("127.0.0.1:{PORT}"))
                .header(header::ORIGIN, format!("http://127.0.0.1:{PORT}"))
                .body(Body::from("this is not an image"))
                .expect("the request"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[tokio::test]
    async fn an_attachment_is_written_for_its_owner_only() {
        let state = fresh_state();
        let response = call(
            &state,
            Request::builder()
                .method(Method::POST)
                .uri("/api/attachments")
                .header(header::HOST, format!("127.0.0.1:{PORT}"))
                .header(header::ORIGIN, format!("http://127.0.0.1:{PORT}"))
                .body(Body::from(png()))
                .expect("the request"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = json_body(response).await;
        let path = body["path"].as_str().expect("the path");
        assert!(
            std::path::Path::new(path)
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("png")),
            "{path}"
        );
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(path).expect("the image").permissions(),
        );
        assert_eq!(mode & 0o777, 0o600);
    }

    #[tokio::test]
    async fn a_staged_lead_image_can_be_read_by_its_name() {
        let state = fresh_state();
        let response = call(
            &state,
            Request::builder()
                .method(Method::POST)
                .uri("/api/lead-attachments")
                .header(header::HOST, format!("127.0.0.1:{PORT}"))
                .header(header::ORIGIN, format!("http://127.0.0.1:{PORT}"))
                .body(Body::from(png()))
                .expect("the request"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let staged: dogsled_contract::endpoints::DraftAttachmentPath =
            serde_json::from_value(json_body(response).await).expect("an image name, not a path");
        let name = staged.name;
        let response = call(
            &state,
            request(Method::GET, &format!("/api/attachments/{name}"), None),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("image/png")
        );
        let bytes = axum::body::to_bytes(response.into_body(), MAX_ATTACHMENT_BYTES)
            .await
            .expect("the preview");
        assert_eq!(bytes.as_ref(), png().as_slice());
    }

    #[tokio::test]
    async fn an_attachment_name_that_is_not_one_of_ours_is_refused() {
        let state = fresh_state();
        let response = call(
            &state,
            request(Method::GET, "/api/attachments/..%2Ftoken", None),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
