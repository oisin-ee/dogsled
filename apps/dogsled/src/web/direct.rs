//! The paired-device entrance has its own bind lifetime and admits paired devices only.
//! It listens on the tailnet address, or on loopback for the development stack.

use std::collections::HashMap;
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use dogsled_contract::live::CLOSE_UNAUTHENTICATED;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, Semaphore, watch};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

use super::{AppState, Entrance};
use crate::config::Web;
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::pairing;
use crate::shell::Shell;

pub(super) async fn listen(
    state: AppState,
    shell: Arc<dyn Shell>,
    web: &Web,
    limit: usize,
) -> Result<()> {
    if web.direct_port.is_some() {
        tokio::select! {
            biased;
            () = state.stop.cancelled() => {},
            () = async {
                loop {
                    if let Err(error) = attempt(&state, shell.clone(), web.clone(), limit).await {
                        eprintln!("dogsled web: direct access unavailable: {}", error.to_string().lines().collect::<Vec<_>>().join(" "));
                    }
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
            } => {},
        }
    }
    Ok(())
}

async fn attempt(state: &AppState, shell: Arc<dyn Shell>, web: Web, limit: usize) -> Result<()> {
    let addresses: Vec<SocketAddrV4> =
        tokio::task::spawn_blocking(move || pairing::direct_addresses(shell.as_ref(), &web))
            .await
            .map_err(|error| Error::Invalid(error.to_string()))??
            .into_iter()
            .map(|(_, address)| address)
            .collect();
    let Some(&address) = addresses.first() else {
        return Err(Error::Invalid("no direct address".into()));
    };
    let listener = TcpListener::bind(address)
        .await
        .map_err(|error| Error::Invalid(format!("bind direct listener {address}: {error}")))?;
    serve(listener, state.clone(), addresses, limit).await
}

async fn serve(
    listener: TcpListener,
    mut state: AppState,
    addresses: Vec<SocketAddrV4>,
    limit: usize,
) -> Result<()> {
    let address = listener.local_addr()?;
    let direct = Arc::new(Direct::new(addresses));
    state.entrance = Entrance::Direct(direct.clone());
    state.port = address.port();
    let ledger = state.web.clone();
    let stop = state.stop.clone();
    println!("dogsled web direct on http://{address} (paired device required)");
    tokio::select! {
        result = super::serve_capped(listener, state, stop.cancelled_owned(), "direct", limit) => result,
        never = direct.watch_devices(&ledger) => never,
    }
}

#[derive(Debug)]
pub(super) struct Direct {
    /// Each `Host` that reaches the listener, with the only `Origin` it admits.
    authorities: Vec<(String, String)>,
    pub(super) pending: Arc<Semaphore>,
    pub(super) stop: CancellationToken,
    devices: Mutex<HashMap<String, watch::Sender<u16>>>,
}

impl Direct {
    pub(super) fn new(addresses: Vec<SocketAddrV4>) -> Self {
        Self {
            authorities: addresses
                .into_iter()
                .map(|address| (address.to_string(), format!("http://{address}")))
                .collect(),
            pending: Arc::new(Semaphore::new(32)),
            stop: CancellationToken::new(),
            devices: Mutex::default(),
        }
    }

    pub(super) async fn refusal(
        &self,
        ledger: &Ledger,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
    ) -> Option<Response> {
        let mut hosts = headers.get_all(header::HOST).iter();
        let origin = match (hosts.next(), hosts.next()) {
            (Some(host), None) => self
                .authorities
                .iter()
                .find(|(authority, _)| authority.as_bytes() == host.as_bytes())
                .map(|(_, origin)| origin),
            _ => None,
        };
        let Some(origin) = origin else {
            return Some(StatusCode::FORBIDDEN.into_response());
        };
        let live = path == "/api/live" && *method == Method::GET;
        if (live || !method.is_safe())
            && headers.contains_key(header::ORIGIN)
            && !headers
                .get_all(header::ORIGIN)
                .iter()
                .map(axum::http::HeaderValue::as_bytes)
                .eq([origin.as_bytes()])
        {
            return Some(StatusCode::FORBIDDEN.into_response());
        }
        if live || !path.starts_with("/api/") {
            return None;
        }
        let token = (headers.get_all(header::AUTHORIZATION).iter().count() == 1)
            .then(|| super::guard::bearer(headers))
            .flatten();
        let verdict = match token {
            Some(token) => verify(ledger, token.to_owned()).await,
            None => Ok(None),
        };
        let status = match verdict {
            Ok(None) => StatusCode::UNAUTHORIZED,
            Err(_) => StatusCode::SERVICE_UNAVAILABLE,
            Ok(Some(_)) => return None,
        };
        Some((status, [(header::CACHE_CONTROL, "no-store")]).into_response())
    }

    /// One sender per device. Dropping it wakes every socket of that device.
    pub(super) async fn admitted(&self, id: String) -> watch::Receiver<u16> {
        self.devices
            .lock()
            .await
            .entry(id)
            .or_insert_with(|| watch::channel(CLOSE_UNAUTHENTICATED).0)
            .subscribe()
    }

    async fn watch_devices(&self, ledger: &Ledger) -> ! {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let mut devices = self.devices.lock().await;
            devices.retain(|_, sender| !sender.is_closed());
            if devices.is_empty() {
                continue;
            }
            let ledger = ledger.clone();
            // Serialize new registrations with the snapshot so an older read cannot evict a new device.
            if let Ok(Ok(valid)) =
                tokio::task::spawn_blocking(move || pairing::valid_ids(&ledger)).await
            {
                devices.retain(|id, _| valid.contains(id));
            } else {
                for sender in devices.values() {
                    sender.send_replace(1011);
                }
                devices.clear();
            }
        }
    }
}

/// Axum serves HEAD with GET unless the matched owner row refuses it.
pub(super) async fn exact_method(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if *request.method() == Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    next.run(request).await
}

pub(super) async fn verify(ledger: &Ledger, token: String) -> Result<Option<String>> {
    let ledger = ledger.clone();
    tokio::task::spawn_blocking(move || pairing::verify(&ledger, &token))
        .await
        .map_err(|error| Error::Invalid(error.to_string()))?
}
