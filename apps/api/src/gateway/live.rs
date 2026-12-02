//! `GET /api/live`: the gateway ends the browser socket itself. It admits an
//! owner from the first frame, then relays text frames to and from one
//! upstream socket that carries the portal token. No `Authenticate` frame and
//! no session token ever goes upstream.

use super::Gateway;
use crate::{
    auth::{Owner, Verified},
    reply::{CommonError, Upgrade},
};
use axum::{
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::header::AUTHORIZATION,
};
use dogsled_contract::live::ClientFrame;
use futures_util::{SinkExt, StreamExt};
use loco_rs::app::AppContext;
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{net::TcpStream, time::Instant};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{self, client::IntoClientRequest},
};

/// The longest wait for the first frame, and for its verification.
const ADMISSION: Duration = Duration::from_secs(10);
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
    let ws = ws
        .max_message_size(CLIENT_FRAME_LIMIT)
        .max_frame_size(CLIENT_FRAME_LIMIT);
    Ok(Upgrade::new(ws, move |socket| serve(socket, ctx, gateway)))
}

async fn serve(mut client: WebSocket, ctx: AppContext, gateway: Arc<Gateway>) {
    let Some((owner, expires)) = admit(&mut client, &ctx).await else {
        close_client(&mut client).await;
        return;
    };
    let Ok(Ok(mut upstream)) = tokio::time::timeout_at(expires, connect(&gateway)).await else {
        close_client(&mut client).await;
        return;
    };
    relay(&mut client, &mut upstream, &ctx, &owner, expires).await;
    close_client(&mut client).await;
    let _ = tokio::time::timeout(CLOSING, upstream.close(None)).await;
}

/// The first frame: one `Authenticate` text frame of an owner, within
/// [`ADMISSION`].
async fn admit(client: &mut WebSocket, ctx: &AppContext) -> Option<(Verified, Instant)> {
    let until = Instant::now() + ADMISSION;
    let Ok(Some(Ok(Message::Text(text)))) = tokio::time::timeout_at(until, client.recv()).await
    else {
        return None;
    };
    let Ok(ClientFrame::Authenticate { token }) = serde_json::from_str(&text) else {
        return None;
    };
    let Ok(Ok(Owner(owner))) = tokio::time::timeout_at(until, Owner::admit(ctx, &token)).await
    else {
        return None;
    };
    let expires = deadline(&owner)?;
    Some((owner, expires))
}

async fn connect(gateway: &Gateway) -> Result<Upstream, tungstenite::Error> {
    let mut request = format!("ws://{}/api/live", gateway.entrance).into_client_request()?;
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

/// Relay text frames both ways until the token expires, a renewal fails, or
/// either side ends. One frame is in flight at a time: a slow side holds the
/// other back, and nothing queues.
async fn relay(
    client: &mut WebSocket,
    upstream: &mut Upstream,
    ctx: &AppContext,
    owner: &Verified,
    mut expires: Instant,
) {
    loop {
        tokio::select! {
            biased;
            () = tokio::time::sleep_until(expires) => return,
            message = client.recv() => match message {
                Some(Ok(Message::Text(text))) => {
                    if let Ok(ClientFrame::Authenticate { token }) = serde_json::from_str(&text) {
                        let renewed = tokio::time::timeout_at(expires, Owner::admit(ctx, &token)).await;
                        let Ok(Ok(Owner(renewed))) = renewed else { return };
                        if renewed.sub != owner.sub {
                            return;
                        }
                        let Some(renewed) = deadline(&renewed) else { return };
                        expires = renewed;
                        continue;
                    }
                    if text.len() > UPSTREAM_FRAME_LIMIT {
                        return;
                    }
                    let frame = tungstenite::Message::Text(text.as_str().into());
                    if !matches!(tokio::time::timeout_at(expires, upstream.send(frame)).await, Ok(Ok(()))) {
                        return;
                    }
                }
                Some(Ok(Message::Ping(data))) => {
                    if !matches!(tokio::time::timeout_at(expires, client.send(Message::Pong(data))).await, Ok(Ok(()))) {
                        return;
                    }
                }
                Some(Ok(Message::Pong(_))) => {}
                _ => return,
            },
            message = upstream.next() => match message {
                Some(Ok(tungstenite::Message::Text(text))) => {
                    let frame = Message::Text(text.as_str().into());
                    if !matches!(tokio::time::timeout_at(expires, client.send(frame)).await, Ok(Ok(()))) {
                        return;
                    }
                }
                Some(Ok(tungstenite::Message::Ping(data))) => {
                    let pong = tungstenite::Message::Pong(data);
                    if !matches!(tokio::time::timeout_at(expires, upstream.send(pong)).await, Ok(Ok(()))) {
                        return;
                    }
                }
                Some(Ok(tungstenite::Message::Pong(_))) => {}
                _ => return,
            },
        }
    }
}

async fn close_client(client: &mut WebSocket) {
    let _ = tokio::time::timeout(CLOSING, client.send(Message::Close(None))).await;
}
