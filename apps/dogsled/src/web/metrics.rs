//! Guarded read-only metrics, with independently reported peer failures.
use axum::Router;
use axum::extract::{Query, State};
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;
use dogsled_contract::metrics::{HostCoverage, MetricsReport};

use super::AppState;
use super::agents::PeerOperation;
use crate::error::{Error, Result};
use crate::metrics::Options;
use crate::observation::{ipc, read};

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/api/metrics", get(metrics))
}

async fn metrics(State(state): State<AppState>, Query(options): Query<Options>) -> Response {
    match tokio::task::spawn_blocking(move || fleet(&state, &options)).await {
        Ok(Ok(report)) => ([("cache-control", "no-store")], axum::Json(report)).into_response(),
        Ok(Err(error)) => super::observation_error(&error.to_string()),
        Err(error) => super::observation_error(&format!("metrics task: {error}")),
    }
}

fn fleet(state: &AppState, options: &Options) -> Result<MetricsReport> {
    let mut report = crate::metrics::local(&state.web, options)?;
    let client = ipc::Client::at(&state.web.dir);
    let published = client.current(&ipc::Select::views(["hosts"]))?;
    let hosts: Vec<crate::hosts::HostReport> = read::view(&published, "hosts")?;
    let replies = std::thread::scope(|scope| {
        let handles: Vec<_> = hosts
            .iter()
            .filter(|report| !report.host.is_local())
            .map(|report| {
                let host = &report.host;
                let client = &client;
                (host, scope.spawn(move || peer(client, &host.id, options)))
            })
            .collect();
        handles
            .into_iter()
            .map(|(host, handle)| {
                let result = handle
                    .join()
                    .unwrap_or_else(|_| Err(Error::Invalid("peer metrics task panicked".into())));
                // Coverage and the host group name the label the owner configured.
                (host.label.clone(), result)
            })
            .collect::<Vec<_>>()
    });
    for (host, result) in replies {
        let result =
            result.and_then(|peer| crate::metrics::report::merge(&mut report, peer, &host));
        if let Err(error) = result {
            report.hosts.push(HostCoverage {
                host,
                transcripts: 0,
                indexed_ms: None,
                error: Some(error.to_string()),
            });
        }
    }
    Ok(report)
}

fn peer(client: &ipc::Client, host: &str, options: &Options) -> Result<MetricsReport> {
    let reply = client.peer_read(host, "", PeerOperation::Metrics(options.clone()))?;
    if reply.status != 200 {
        return Err(Error::Invalid(
            reply.body["error"]
                .as_str()
                .unwrap_or("peer metrics unavailable")
                .into(),
        ));
    }
    Ok(serde_json::from_value(reply.body)?)
}
