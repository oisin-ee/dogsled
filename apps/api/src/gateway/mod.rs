//! The gateway to the token-only entrance of `dogsled web`.
//!
//! One portal token authorizes two kinds of route upstream: the owner's, and
//! the producer routes that Pi uses. A browser session must reach only the
//! first kind, so the gateway forwards only the explicit method-and-path rows
//! of [`OWNER_ROUTES`]. Every other `/api/` request gets the gateway's own 404
//! or 405 and is never sent upstream.
//!
//! Owners are compared by email: trimmed, and in ASCII lower case. Write an
//! owner address in `settings.gateway.owners` as the Auth service stores it,
//! in lower case. Bytes outside ASCII are compared byte for byte after the
//! trim, so a non-ASCII address matches only in the exact form that Auth keeps.
//!
//! Known limits, accepted for a service that only the owner's tailnet reaches:
//! - Silent sockets can hold all 32 places of `PENDING_ADMISSIONS` (`live.rs`)
//!   for the ten seconds of one admission at a time. An owner's upgrade then gets 503
//!   until a place is free.
//! - Anonymous replies show which method-and-path shapes exist (401 or 405
//!   against 404). They never show whether a host, a review or an owner exists.
//! - Valid `Open` frames that arrive while an upstream write is blocked
//!   collapse to the newest one, so an intermediate selection can be skipped.
//!   Each `Open` is checked when it arrives, so an invalid one is never
//!   skipped: it ends the socket.

pub mod http;
mod live;

use crate::{
    auth::{Owner, email_key},
    reply::{CommonError, Forwarded, Refusal},
};
use axum::{
    body::HttpBody,
    extract::{FromRequestParts, Request, State},
    http::{
        HeaderMap, HeaderValue, Method,
        header::{CONTENT_LENGTH, TRANSFER_ENCODING},
    },
    routing::{MethodFilter, MethodRouter, get},
};
use loco_rs::{app::AppContext, controller::Routes};
use std::{net::SocketAddr, path::Path, sync::Arc, time::Duration};
use tokio::sync::Semaphore;

/// A method of the route table. HEAD is not one: a GET row refuses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Get,
    Post,
    Put,
}

impl Verb {
    fn filter(self) -> MethodFilter {
        match self {
            Self::Get => MethodFilter::GET,
            Self::Post => MethodFilter::POST,
            Self::Put => MethodFilter::PUT,
        }
    }
}

/// The owner routes of `dogsled web`, checked against `apps/dogsled/src/web/`.
/// A new owner route upstream changes this table in the same pull request.
/// `GET /api/live` is not here: the gateway relays it (see `live.rs`).
pub const OWNER_ROUTES: &[(Verb, &str)] = &[
    // mod.rs, agents.rs, inbox.rs, metrics.rs: portal projections and catalogues.
    (Verb::Get, "/api/board"),
    (Verb::Get, "/api/agents"),
    (Verb::Get, "/api/inbox"),
    (Verb::Get, "/api/repos"),
    (Verb::Get, "/api/models"),
    (Verb::Get, "/api/metrics"),
    // agents.rs, branches.rs, autonomy.rs, hosts.rs: owner commands.
    (Verb::Post, "/api/leads"),
    (Verb::Post, "/api/lead-attachments"),
    (Verb::Post, "/api/branches/drop"),
    (Verb::Post, "/api/autonomy/fleet"),
    (Verb::Post, "/api/hosts/{host}/retry"),
    // agents.rs: one agent's details and commands.
    (Verb::Get, "/api/agents/{host}/{pane}/conversation"),
    (Verb::Get, "/api/agents/{host}/{pane}/screen"),
    (Verb::Get, "/api/agents/{host}/{pane}/files"),
    (Verb::Post, "/api/agents/{host}/{pane}/prompt"),
    (Verb::Post, "/api/agents/{host}/{pane}/keys"),
    (Verb::Post, "/api/agents/{host}/{pane}/focus"),
    (Verb::Post, "/api/agents/{host}/{pane}/close"),
    // activity.rs: the read only. PUT and `activity/producer` belong to Pi.
    (Verb::Get, "/api/agents/{host}/{pane}/activity"),
    // settings.rs: read, and ask for a change.
    (Verb::Get, "/api/agents/{host}/{pane}/settings"),
    (Verb::Post, "/api/agents/{host}/{pane}/settings"),
    // autonomy.rs: the switch, and the list of decisions.
    (Verb::Post, "/api/agents/{host}/{pane}/autonomy"),
    (Verb::Get, "/api/agents/{host}/{pane}/decisions"),
    // producer.rs `owner_command`: the finite expansion of `/api/hosts/{host}/{*resource}`.
    (Verb::Get, "/api/hosts/{host}/questions"),
    (Verb::Post, "/api/hosts/{host}/questions/{id}/answer"),
    (Verb::Post, "/api/hosts/{host}/questions/{id}/reject"),
    (Verb::Get, "/api/hosts/{host}/reviews"),
    (Verb::Get, "/api/hosts/{host}/reviews/{id}"),
    (Verb::Get, "/api/hosts/{host}/reviews/{id}/diff"),
    (Verb::Put, "/api/hosts/{host}/reviews/{id}/annotations"),
    (Verb::Put, "/api/hosts/{host}/reviews/{id}/general"),
    (Verb::Post, "/api/hosts/{host}/reviews/{id}/approve"),
    (Verb::Post, "/api/hosts/{host}/reviews/{id}/request-changes"),
    (Verb::Post, "/api/hosts/{host}/attachments"),
    (Verb::Get, "/api/hosts/{host}/attachments/{name}"),
    // questions.rs: the owner's list, answer and reject. Create, the autonomy
    // check, the answer wait and withdraw belong to Pi.
    (Verb::Get, "/api/questions"),
    (Verb::Post, "/api/questions/{id}/answer"),
    (Verb::Post, "/api/questions/{id}/reject"),
    // reviews.rs: the owner's side of a review. Submit, the session decision
    // stream and the acknowledgment belong to Pi.
    (Verb::Get, "/api/reviews"),
    (Verb::Get, "/api/reviews/{id}"),
    (Verb::Get, "/api/reviews/{id}/diff"),
    (Verb::Put, "/api/reviews/{id}/annotations"),
    (Verb::Put, "/api/reviews/{id}/general"),
    (Verb::Post, "/api/reviews/{id}/approve"),
    (Verb::Post, "/api/reviews/{id}/request-changes"),
    (Verb::Post, "/api/attachments"),
    (Verb::Get, "/api/attachments/{name}"),
];

/// Paths that are never bundle assets. The gateway answers them itself.
const RESERVED: &[&str] = &[
    "/api",
    "/auth",
    "/_readiness",
    "/_health",
    "/_ping",
    "/_dev",
];

/// The prefix of the rows that `dogsled web` serves with one wildcard,
/// `/api/hosts/{host}/{*resource}` (`apps/dogsled/src/web/producer.rs`). It
/// percent-decodes the wildcard and splits it at `/` again, so an encoded
/// separator in a captured segment would reach another row there.
const REPARSED: &str = "/api/hosts/";

/// The gateway's settings, its portal token and its upstream client.
pub struct Gateway {
    owners: Vec<String>,
    entrance: Entrance,
    bearer: HeaderValue,
    client: reqwest::Client,
    /// One permit for each live socket that waits for its first frame.
    admissions: Arc<Semaphore>,
}

/// The token-only entrance of `dogsled web`: one IP socket address, parsed
/// once. Both the HTTP and the WebSocket URL come from this value, so the two
/// transports always reach the same address.
#[derive(Debug, PartialEq, Eq)]
pub struct Entrance(SocketAddr);

impl Entrance {
    /// An IPv4 `a.b.c.d:port`, or a bracketed IPv6 address with a port. The
    /// port is not zero. A host name, a scheme, a path or any other text is
    /// refused, and so is an IPv6 zone (`%scope`): a URL cannot carry it, so
    /// the HTTP client could not dial it. The error says what is wrong.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let address = text
            .parse::<SocketAddr>()
            .ok()
            .filter(|address| address.port() != 0)
            .ok_or("must be an IP address and a port")?;
        if let SocketAddr::V6(address) = address
            && address.scope_id() != 0
        {
            return Err("must not name an IPv6 zone (scope id)");
        }
        Ok(Self(address))
    }

    /// The origin of the HTTP entrance, without a trailing slash.
    pub(crate) fn http(&self) -> String {
        format!("http://{}", self.0)
    }

    /// The URL of the entrance's live socket.
    pub(crate) fn live(&self) -> String {
        format!("ws://{}/api/live", self.0)
    }
}

impl Gateway {
    /// Read `settings.gateway` and the portal token file. A missing, empty or
    /// malformed value is an error that names the setting, never the token.
    pub fn load(settings: Option<&serde_json::Value>) -> loco_rs::Result<Self> {
        let missing = |key: &str| {
            loco_rs::Error::Message(format!("settings.gateway.{key} is missing or empty"))
        };
        let gateway = settings
            .and_then(|settings| settings.get("gateway"))
            .ok_or_else(|| loco_rs::Error::Message("settings.gateway is missing".into()))?;
        let text = |key: &str| {
            gateway
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| missing(key))
        };
        let owners: Vec<String> = gateway
            .get("owners")
            .and_then(serde_json::Value::as_array)
            .map(|owners| {
                owners
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(email_key)
                    .filter(|owner| !owner.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if owners.is_empty() {
            return Err(missing("owners"));
        }
        let entrance = text("entrance")?;
        let entrance = Entrance::parse(entrance).map_err(|reason| {
            loco_rs::Error::Message(format!(
                "settings.gateway.entrance {reason}, not {entrance:?}"
            ))
        })?;
        let token_path = Path::new(text("token_path")?);
        if !token_path.is_absolute() {
            return Err(loco_rs::Error::Message(
                "settings.gateway.token_path must be an absolute path".into(),
            ));
        }
        let token = std::fs::read_to_string(token_path).map_err(|error| {
            loco_rs::Error::Message(format!(
                "settings.gateway.token_path {}: {error}",
                token_path.display()
            ))
        })?;
        Self::new(owners, entrance, token.trim_end_matches(['\r', '\n']))
    }

    /// A gateway to `entrance` that sends `token` upstream.
    pub fn new(owners: Vec<String>, entrance: Entrance, token: &str) -> loco_rs::Result<Self> {
        let invalid = || {
            loco_rs::Error::Message(
                "the portal token in settings.gateway.token_path is empty or not a header value"
                    .into(),
            )
        };
        if token.is_empty() || token.contains(char::is_whitespace) {
            return Err(invalid());
        }
        let mut bearer = HeaderValue::try_from(format!("Bearer {token}")).map_err(|_| invalid())?;
        bearer.set_sensitive(true);
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(loco_rs::Error::wrap)?;
        Ok(Self {
            owners: owners.iter().map(|owner| email_key(owner)).collect(),
            entrance,
            bearer,
            client,
            admissions: Arc::new(Semaphore::new(live::PENDING_ADMISSIONS)),
        })
    }

    /// Match against the configured owners, both trimmed and in ASCII lower
    /// case. Other bytes are compared as they are (see the module docs).
    pub fn is_owner(&self, email: &str) -> bool {
        self.owners.contains(&email_key(email))
    }
}

/// The owner rows, one method router per path, and the live socket.
pub fn routes() -> Routes {
    let mut paths: Vec<(&str, MethodFilter)> = Vec::new();
    for &(verb, path) in OWNER_ROUTES {
        match paths.iter_mut().find(|(known, _)| *known == path) {
            Some((_, filter)) => *filter = filter.or(verb.filter()),
            None => paths.push((path, verb.filter())),
        }
    }
    paths.into_iter().fold(
        Routes::new().add("/api/live", get(live::upgrade)),
        |routes, (path, filter)| {
            let reparsed = path.starts_with(REPARSED);
            routes.add(
                path,
                MethodRouter::new().on(filter, move |state, request| {
                    owner(state, request, reparsed)
                }),
            )
        },
    )
}

fn gateway(ctx: &AppContext) -> Result<Arc<Gateway>, Refusal> {
    ctx.shared_store
        .get::<Arc<Gateway>>()
        .ok_or_else(|| crate::reply::CommonError::unavailable().into())
}

/// An owner row: forward with the portal token in place of the session.
/// `reparsed` marks a row that `dogsled web` dispatches from its decoded
/// wildcard (see [`REPARSED`]).
async fn owner(
    State(ctx): State<AppContext>,
    request: Request,
    reparsed: bool,
) -> Result<Forwarded, Refusal> {
    // axum lets a GET route answer HEAD. HEAD is not in the table, so it is
    // refused before the token is read and before Auth is asked.
    if request.method() == Method::HEAD {
        return Err(Refusal::MethodNotAllowed);
    }
    if reparsed && encoded_separator(request.uri().path()) {
        return Err(CommonError::not_found().into());
    }
    let (mut parts, body) = request.into_parts();
    Owner::from_request_parts(&mut parts, &ctx).await?;
    let gateway = gateway(&ctx)?;
    Ok(http::forward(&gateway, Request::from_parts(parts, body)).await?)
}

/// The raw path holds an encoded `/` or `\`. The literal segments of a row
/// cannot hold `%`, so such a sequence is in a captured segment.
fn encoded_separator(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains("%2f") || path.contains("%5c")
}

/// The request is not bodyless by its framing. It is bodyless when it has no
/// `Transfer-Encoding`, every `Content-Length` is a decimal number whose value
/// is zero (`0`, `00` and so on), and the server knows its body to be empty:
/// with no length, that is a request that ended at its headers.
fn has_body(headers: &HeaderMap, body: &axum::body::Body) -> bool {
    let zero = |length: &HeaderValue| {
        let digits = length.as_bytes();
        !digits.is_empty()
            && digits.iter().all(u8::is_ascii_digit)
            && length
                .to_str()
                .ok()
                .and_then(|digits| digits.parse::<u128>().ok())
                .is_some_and(|length| length == 0)
    };
    headers.contains_key(TRANSFER_ENCODING)
        || !headers.get_all(CONTENT_LENGTH).iter().all(zero)
        || body.size_hint().exact() != Some(0)
}

/// Every request that no route matched. A `GET` or `HEAD` outside the reserved
/// paths is a bundle asset: it needs no session and goes upstream with the
/// portal token. The bundle holds no owner data.
pub async fn fallback(
    State(ctx): State<AppContext>,
    request: Request,
) -> Result<Forwarded, Refusal> {
    let path = request.uri().path();
    if RESERVED
        .iter()
        .any(|reserved| path == *reserved || path.starts_with(&format!("{reserved}/")))
    {
        return Err(crate::reply::CommonError::not_found().into());
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return Err(Refusal::MethodNotAllowed);
    }
    // An asset request needs no body. It is refused before the entrance is
    // dialled, so a slow or endless upload never holds an upstream request.
    if has_body(request.headers(), request.body()) {
        return Err(CommonError::bad_input("a body on a public asset request").into());
    }
    let gateway = gateway(&ctx)?;
    Ok(http::forward(&gateway, request).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Start a gateway to `entrance`, with a portal token file named `file`.
    fn start(entrance: &str, file: &str) -> loco_rs::Result<Gateway> {
        // The app installs it at boot (`app.rs`); a started gateway needs it.
        drop(rustls::crypto::ring::default_provider().install_default());
        let token = std::env::temp_dir().join(format!("{file}-{}", std::process::id()));
        std::fs::write(&token, "test-portal-token\n").unwrap();
        let loaded = Gateway::load(Some(&serde_json::json!({
            "gateway": {
                "owners": ["owner@example.test"],
                "entrance": entrance,
                "token_path": token,
            }
        })));
        std::fs::remove_file(&token).unwrap();
        loaded
    }

    #[test]
    fn an_entrance_with_slashes_stops_the_start() {
        let Err(error) = start("//localhost:7465", "gw-entrance") else {
            panic!("the gateway started with entrance //localhost:7465");
        };
        assert!(
            error.to_string().contains("settings.gateway.entrance"),
            "{error}"
        );
    }

    /// A URL cannot carry an IPv6 zone, so the HTTP client could not dial it.
    #[test]
    fn a_scoped_entrance_stops_the_start() {
        let Err(error) = start("[fe80::1%2]:7465", "gw-scoped") else {
            panic!("the gateway started with entrance [fe80::1%2]:7465");
        };
        assert!(
            error
                .to_string()
                .contains("settings.gateway.entrance must not name an IPv6 zone"),
            "{error}"
        );
    }

    /// Only an IP socket address is an entrance, and the HTTP and WebSocket
    /// URLs both name exactly that address.
    #[test]
    fn an_entrance_is_one_ip_socket_address() {
        for (valid, http, live) in [
            (
                "127.0.0.1:7465",
                "http://127.0.0.1:7465",
                "ws://127.0.0.1:7465/api/live",
            ),
            (
                "[::1]:7465",
                "http://[::1]:7465",
                "ws://[::1]:7465/api/live",
            ),
            (
                "[0:0:0:0:0:0:0:1]:1",
                "http://[::1]:1",
                "ws://[::1]:1/api/live",
            ),
            // Zone zero is no zone.
            (
                "[fe80::1%0]:7465",
                "http://[fe80::1]:7465",
                "ws://[fe80::1]:7465/api/live",
            ),
        ] {
            let entrance =
                Entrance::parse(valid).unwrap_or_else(|error| panic!("{valid}: {error}"));
            assert_eq!(entrance.http(), http, "{valid}");
            assert_eq!(entrance.live(), live, "{valid}");
            // Both transports can dial it.
            assert!(reqwest::Url::parse(&entrance.http()).is_ok(), "{valid}");
            assert!(
                tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(
                    entrance.live()
                )
                .is_ok(),
                "{valid}"
            );
        }
        for invalid in [
            // Host names, whose HTTP and WebSocket resolution could differ.
            "localhost:7465",
            "dogsled-web:1",
            "example.test.:7465",
            "127.1:7465",
            "0x7f.0.0.1:7465",
            "2130706433:7465",
            "127.000.000.001:7465",
            // Not one address and one port.
            "//127.0.0.1:7465",
            "http://127.0.0.1:7465",
            "127.0.0.1:7465/",
            "user@127.0.0.1:7465",
            ":7465",
            "127.0.0.1",
            "127.0.0.1:",
            "127.0.0.1:0",
            "127.0.0.1:+7465",
            "127.0.0.1:70000",
            "[::1:7465",
            "::1:7465",
            "[::1]:0",
            // An IPv6 zone.
            "[fe80::1%2]:7465",
            "[::1%1]:7465",
        ] {
            assert!(Entrance::parse(invalid).is_err(), "{invalid}");
        }
    }
}
