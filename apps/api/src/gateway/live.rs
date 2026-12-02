//! `GET /api/live`: the gateway ends the browser socket itself. It admits an
//! owner from the first frame, then relays text frames to and from one
//! upstream socket that carries the portal token. No `Authenticate` frame and
//! no session token ever goes upstream: after admission, only a frame that
//! decodes as `Open` does.
//!
//! The browser socket closes with `CLOSE_UNAUTHENTICATED` when the token is
//! missing, invalid, of another user or expired, and with `CLOSE_FORBIDDEN`
//! when the verified identity is not an owner. Every other end has a close
//! frame without a code.

use super::Gateway;
use crate::{
    auth::{Owner, Verified},
    reply::{CommonError, Upgrade},
};
use axum::{
    extract::{
        State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::header::AUTHORIZATION,
};
use dogsled_contract::live::{CLOSE_FORBIDDEN, CLOSE_UNAUTHENTICATED, ClientFrame};
use futures_util::{SinkExt, StreamExt};
use loco_rs::app::AppContext;
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{net::TcpStream, sync::OwnedSemaphorePermit, time::Instant};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{self, client::IntoClientRequest},
};

/// The longest wait for the first frame, and for its verification.
const ADMISSION: Duration = Duration::from_secs(10);
/// The most sockets that wait for their first frame at one time. A socket
/// holds no upstream connection while it waits, so a small number is enough
/// for the owners' browsers. One more upgrade gets 503 before the upgrade.
pub(super) const PENDING_ADMISSIONS: usize = 32;
/// A client frame of the browser: large enough for a session token.
const CLIENT_FRAME_LIMIT: usize = 16 * 1024;
/// The largest client frame that `dogsled web` accepts, so the largest relayed.
const UPSTREAM_FRAME_LIMIT: usize = 1024;
/// The longest wait for a close frame to leave.
const CLOSING: Duration = Duration::from_secs(1);

type Upstream = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(super) async fn upgrade(
    State(ctx): State<AppContext>,
    ws: WebSocketUpgrade,
) -> Result<Upgrade, CommonError> {
    let gateway = ctx
        .shared_store
        .get::<Arc<Gateway>>()
        .ok_or_else(CommonError::unavailable)?;
    let admission = Arc::clone(&gateway.admissions)
        .try_acquire_owned()
        .map_err(|_| CommonError::unavailable())?;
    let ws = ws
        .max_message_size(CLIENT_FRAME_LIMIT)
        .max_frame_size(CLIENT_FRAME_LIMIT);
    Ok(Upgrade::new(ws, move |socket| {
        serve(socket, ctx, gateway, admission)
    }))
}

/// How a session ended, and so how the gateway closes the two sockets.
enum End {
    /// Either side ended or failed, or Auth did not answer: a close frame
    /// without a code to the browser, and a close to the upstream.
    Closed,
    /// The token or the identity was refused: a close frame with this code to
    /// the browser, and a close to the upstream.
    Refused(u16),
    /// The token expired. Both sockets are dropped without a close
    /// handshake, so nothing queued upstream or to the browser is flushed.
    /// When no frame to the browser was cut off, its buffer is empty, and a
    /// close frame with `CLOSE_UNAUTHENTICATED` goes first.
    Expired { cut: bool },
}

async fn serve(
    mut client: WebSocket,
    ctx: AppContext,
    gateway: Arc<Gateway>,
    admission: OwnedSemaphorePermit,
) {
    let admitted = admit(&mut client, &ctx).await;
    drop(admission);
    let (owner, expires) = match admitted {
        Ok(admitted) => admitted,
        Err(code) => return close_client(&mut client, code).await,
    };
    let mut upstream = match before(expires, connect(&gateway)).await {
        Some(Ok(upstream)) => upstream,
        Some(Err(_)) => return close_client(&mut client, None).await,
        None => return close_client(&mut client, Some(CLOSE_UNAUTHENTICATED)).await,
    };
    match relay(&mut client, &mut upstream, &ctx, &owner, expires).await {
        End::Closed => close_both(&mut client, &mut upstream, None).await,
        End::Refused(code) => close_both(&mut client, &mut upstream, Some(code)).await,
        End::Expired { cut } => {
            drop(upstream);
            if !cut {
                close_client(&mut client, Some(CLOSE_UNAUTHENTICATED)).await;
            }
        }
    }
}

/// The first frame: one `Authenticate` text frame of an owner, within
/// [`ADMISSION`]. A refusal carries the close code of the browser socket.
async fn admit(
    client: &mut WebSocket,
    ctx: &AppContext,
) -> Result<(Verified, Instant), Option<u16>> {
    let until = Instant::now() + ADMISSION;
    let Some(Some(Ok(Message::Text(text)))) = before(until, client.recv()).await else {
        return Err(Some(CLOSE_UNAUTHENTICATED));
    };
    let Ok(ClientFrame::Authenticate { token }) = serde_json::from_str(&text) else {
        return Err(Some(CLOSE_UNAUTHENTICATED));
    };
    let owner = match before(until, Owner::admit(ctx, &token)).await {
        Some(Ok(Owner(owner))) => owner,
        Some(Err(error)) => return Err(refusal(&error)),
        None => return Err(None),
    };
    let expires = deadline(&owner).ok_or(Some(CLOSE_UNAUTHENTICATED))?;
    Ok((owner, expires))
}

/// The close code of a refused token: an invalid token is unauthenticated,
/// a verified non-owner is forbidden. An unreachable Auth refused nothing.
const fn refusal(error: &CommonError) -> Option<u16> {
    match error.0 {
        dogsled_contract::CommonError::Unauthorized(_) => Some(CLOSE_UNAUTHENTICATED),
        dogsled_contract::CommonError::Forbidden(_) => Some(CLOSE_FORBIDDEN),
        _ => None,
    }
}

async fn connect(gateway: &Gateway) -> Result<Upstream, tungstenite::Error> {
    let mut request = gateway.entrance.live().into_client_request()?;
    request
        .headers_mut()
        .insert(AUTHORIZATION, gateway.bearer.clone());
    let (upstream, _) = tokio_tungstenite::connect_async(request).await?;
    Ok(upstream)
}

/// The instant of the token's `exp`, if it is still ahead.
fn deadline(user: &Verified) -> Option<Instant> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let remaining = Duration::from_secs(user.exp).checked_sub(now)?;
    if remaining.is_zero() {
        return None;
    }
    Instant::now().checked_add(remaining)
}

/// `operation`, unless `deadline` passes first. The deadline is polled
/// first, so an operation that is ready at the deadline does not win.
async fn before<F: Future>(deadline: Instant, operation: F) -> Option<F::Output> {
    tokio::select! {
        biased;
        () = tokio::time::sleep_until(deadline) => None,
        output = operation => Some(output),
    }
}

/// What the relay heard next.
enum Heard {
    Client(Option<Result<Message, axum::Error>>),
    Upstream(Option<Result<tungstenite::Message, tungstenite::Error>>),
}

/// Relay text frames both ways until the token expires, a renewal fails, or
/// either side ends. One frame is in flight at a time: a slow side holds the
/// other back, and nothing queues. The expiry comes before every wait.
async fn relay(
    client: &mut WebSocket,
    upstream: &mut Upstream,
    ctx: &AppContext,
    owner: &Verified,
    mut expires: Instant,
) -> End {
    loop {
        let heard = tokio::select! {
            biased;
            () = tokio::time::sleep_until(expires) => return End::Expired { cut: false },
            message = client.recv() => Heard::Client(message),
            message = upstream.next() => Heard::Upstream(message),
        };
        match heard {
            Heard::Client(Some(Ok(Message::Text(text)))) => {
                match serde_json::from_str::<ClientFrame>(&text) {
                    Ok(ClientFrame::Authenticate { token }) => {
                        match renew(ctx, owner, &token, expires).await {
                            Ok(renewed) => expires = renewed,
                            Err(end) => return end,
                        }
                    }
                    Ok(ClientFrame::Open { .. }) if text.len() <= UPSTREAM_FRAME_LIMIT => {
                        let frame = tungstenite::Message::Text(text.as_str().into());
                        if let Err(end) = sent(before(expires, upstream.send(frame)).await, false) {
                            return end;
                        }
                    }
                    // Not a frame that `dogsled web` reads, or too large for it:
                    // nothing of it goes upstream.
                    _ => return End::Closed,
                }
            }
            Heard::Client(Some(Ok(Message::Ping(data)))) => {
                let pong = client.send(Message::Pong(data));
                if let Err(end) = sent(before(expires, pong).await, true) {
                    return end;
                }
            }
            Heard::Client(Some(Ok(Message::Pong(_))))
            | Heard::Upstream(Some(Ok(tungstenite::Message::Pong(_)))) => {}
            Heard::Upstream(Some(Ok(tungstenite::Message::Text(text)))) => {
                let frame = client.send(Message::Text(text.as_str().into()));
                if let Err(end) = sent(before(expires, frame).await, true) {
                    return end;
                }
            }
            Heard::Upstream(Some(Ok(tungstenite::Message::Ping(data)))) => {
                let pong = upstream.send(tungstenite::Message::Pong(data));
                if let Err(end) = sent(before(expires, pong).await, false) {
                    return end;
                }
            }
            Heard::Client(_) | Heard::Upstream(_) => return End::Closed,
        }
    }
}

/// The end of a send that the expiry may have cut off. `to_client` marks a
/// send to the browser, whose buffer then holds part of a frame.
fn sent<E>(result: Option<Result<(), E>>, to_client: bool) -> Result<(), End> {
    match result {
        Some(Ok(())) => Ok(()),
        Some(Err(_)) => Err(End::Closed),
        None => Err(End::Expired { cut: to_client }),
    }
}

/// A renewal: a token of the same user and an owner, whose `exp` becomes the
/// new deadline. It is verified before the current deadline.
async fn renew(
    ctx: &AppContext,
    owner: &Verified,
    token: &str,
    expires: Instant,
) -> Result<Instant, End> {
    let renewed = match before(expires, Owner::admit(ctx, token)).await {
        None => return Err(End::Expired { cut: false }),
        Some(Ok(Owner(renewed))) => renewed,
        Some(Err(error)) => return Err(refusal(&error).map_or(End::Closed, End::Refused)),
    };
    if renewed.sub != owner.sub {
        return Err(End::Refused(CLOSE_UNAUTHENTICATED));
    }
    deadline(&renewed).ok_or(End::Refused(CLOSE_UNAUTHENTICATED))
}

async fn close_client(client: &mut WebSocket, code: Option<u16>) {
    let frame = code.map(|code| CloseFrame {
        code,
        reason: "".into(),
    });
    let _ = tokio::time::timeout(CLOSING, client.send(Message::Close(frame))).await;
}

async fn close_both(client: &mut WebSocket, upstream: &mut Upstream, code: Option<u16>) {
    close_client(client, code).await;
    let _ = tokio::time::timeout(CLOSING, upstream.close(None)).await;
}
