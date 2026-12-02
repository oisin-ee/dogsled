//! The gateway to the token-only entrance of `dogsled web`.
//!
//! One portal token authorizes two kinds of route upstream: the owner's, and
//! the producer routes that Pi uses. A browser session must reach only the
//! first kind, so the gateway forwards only the explicit method-and-path rows
//! of [`OWNER_ROUTES`]. Every other `/api/` request gets the gateway's own 404
//! or 405 and is never sent upstream.

pub(crate) mod http;
mod live;

use crate::{auth::Owner, reply::Forwarded, reply::Refusal};
use axum::{
    extract::{Request, State},
    http::{HeaderValue, Method},
    routing::{MethodFilter, MethodRouter, get},
};
use loco_rs::{app::AppContext, controller::Routes};
use std::{path::Path, sync::Arc, time::Duration};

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

/// The gateway's settings, its portal token and its upstream client.
pub struct Gateway {
    owners: Vec<String>,
    entrance: String,
    bearer: HeaderValue,
    client: reqwest::Client,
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
                    .map(str::trim)
                    .filter(|owner| !owner.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if owners.is_empty() {
            return Err(missing("owners"));
        }
        let entrance = text("entrance")?;
        if !valid_authority(entrance) {
            return Err(loco_rs::Error::Message(format!(
                "settings.gateway.entrance must be host:port, not {entrance:?}"
            )));
        }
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
        Self::new(
            owners,
            entrance.to_owned(),
            token.trim_end_matches(['\r', '\n']),
        )
    }

    /// A gateway to `entrance` that sends `token` upstream.
    pub fn new(owners: Vec<String>, entrance: String, token: &str) -> loco_rs::Result<Self> {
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
            owners,
            entrance,
            bearer,
            client,
        })
    }

    /// Exact match against the configured owners.
    pub fn is_owner(&self, email: &str) -> bool {
        self.owners.iter().any(|owner| owner == email)
    }
}

/// `host:port`, with a port and nothing else: no user, path, query or fragment.
fn valid_authority(entrance: &str) -> bool {
    let Some((host, port)) = entrance.rsplit_once(':') else {
        return false;
    };
    if host.is_empty() || port.parse::<u16>().map_or(true, |port| port == 0) {
        return false;
    }
    reqwest::Url::parse(&format!("http://{entrance}/")).is_ok_and(|url| {
        url.username().is_empty()
            && url.password().is_none()
            && url.host_str().is_some()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none()
    })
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
        |routes, (path, filter)| routes.add(path, MethodRouter::new().on(filter, owner)),
    )
}

fn gateway(ctx: &AppContext) -> Result<Arc<Gateway>, Refusal> {
    ctx.shared_store
        .get::<Arc<Gateway>>()
        .ok_or_else(|| crate::reply::CommonError::unavailable().into())
}

/// An owner row: forward with the portal token in place of the session.
async fn owner(
    State(ctx): State<AppContext>,
    _owner: Owner,
    request: Request,
) -> Result<Forwarded, Refusal> {
    // axum lets a GET route answer HEAD. HEAD is not in the table.
    if request.method() == Method::HEAD {
        return Err(Refusal::MethodNotAllowed);
    }
    let gateway = gateway(&ctx)?;
    Ok(http::forward(&gateway, request).await?)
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
    let gateway = gateway(&ctx)?;
    Ok(http::forward(&gateway, request).await?)
}
