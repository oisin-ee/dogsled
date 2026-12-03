//! `GET /api/live`: the gateway ends the browser socket itself. It admits an
//! owner from the first frame, then relays frames to and from one upstream
//! socket that carries the portal token. No `Authenticate` frame and no
//! session token ever goes upstream. After admission the gateway decodes each
//! browser frame: an `Open` frame goes upstream as the gateway serializes it
//! from the decoded value, so only the fields of the schema cross.
//!
//! The browser socket closes with `CLOSE_UNAUTHENTICATED` when the token is
//! missing, invalid, of another user or expired, and with `CLOSE_FORBIDDEN`
//! when the verified identity is not an owner. When Auth cannot answer, and
//! at every other end, the close frame has no code.
//!
//! Each of these auth verdicts stops every application write at once, on one
//! path ([`End::Refused`]): the upstream is reset, and a browser socket with a
//! frame not yet flushed is dropped without a close frame, so nothing queued
//! to it reaches the browser after the verdict.
//!
//! The token's expiry is a fence. A timer only wakes the relay. Before the
//! relay polls a sink or sends a frame, it compares the monotonic clock with
//! the deadline, and at or past it drops both sockets. A renewal commits only
//! when the clock reading taken at the end of its verification is before the
//! deadline, and its new deadline comes from that same reading.
//!
//! Both sockets have a bounded write buffer. A browser that does not read
//! fills it, the next write fails, and the relay drops both sockets.
//!
//! The relay serves both directions in turn, so a steady stream one way does
//! not stop the other. It reads the browser at all times, also during the
//! owner check, the upstream connect and a blocked write: a browser that goes
//! away releases the upstream at once.
//!
//! At an auth verdict, and when the browser goes away, the upstream is reset,
//! not closed: the reset also discards what waits in its socket's send buffer, so
//! no queued frame reaches `dogsled web` after the end.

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
use dogsled_contract::{
    agents::AgentAddress,
    live::{CLOSE_FORBIDDEN, CLOSE_UNAUTHENTICATED, ClientFrame},
};
use futures_util::{FutureExt, Sink, SinkExt, Stream, StreamExt, future::BoxFuture};
use loco_rs::app::AppContext;
use std::{
    future::poll_fn,
    pin::{Pin, pin},
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::OwnedSemaphorePermit,
    time::{Instant, Sleep},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{self, client::IntoClientRequest, protocol::WebSocketConfig},
};

/// The longest wait for the first frame, and for its verification.
const ADMISSION: Duration = Duration::from_secs(10);
/// The most sockets that wait for their first frame at one time. A socket
/// holds no upstream connection while it waits, so a small number is enough
/// for the owners' browsers. One more upgrade gets 503 before the upgrade.
pub(super) const PENDING_ADMISSIONS: usize = 32;
/// A client frame of the browser: large enough for a session token.
const CLIENT_FRAME_LIMIT: usize = 16 * 1024;
/// The largest client frame that `dogsled web` accepts, so the largest sent.
const UPSTREAM_FRAME_LIMIT: usize = 1024;
/// The largest publication read from `dogsled web`, so the largest frame
/// written to the browser. It is tungstenite's default, named here.
const PUBLICATION_LIMIT: usize = 64 << 20;
/// Room in a write buffer beside one application frame: its header, and the
/// control frames (pongs and a close) that the socket writes itself.
const CONTROL_ROOM: usize = 4 * 1024;
/// The bytes that the browser socket collects before it writes them.
const BROWSER_WRITE_BUFFER: usize = 128 * 1024;
/// The most bytes that wait to go to the browser: one publication, as the
/// relay starts the next one only after a flush, and the control frames. A
/// write past it fails, and the relay ends.
const BROWSER_WRITE_LIMIT: usize = PUBLICATION_LIMIT + CONTROL_ROOM;
/// The most bytes that wait to go upstream: one `Open` frame and the control
/// frames. The upstream socket writes each frame at once.
const UPSTREAM_WRITE_LIMIT: usize = UPSTREAM_FRAME_LIMIT + CONTROL_ROOM;
/// The longest wait for a close frame to leave.
const CLOSING: Duration = Duration::from_secs(1);
/// The most rounds of the relay in one poll, before it yields to other tasks.
const ROUNDS: usize = 64;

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
    let config = browser_config();
    let ws = ws
        .max_message_size(CLIENT_FRAME_LIMIT)
        .max_frame_size(CLIENT_FRAME_LIMIT)
        .write_buffer_size(config.write_buffer_size)
        .max_write_buffer_size(config.max_write_buffer_size);
    Ok(Upgrade::new(ws, move |socket| {
        serve(socket, ctx, gateway, admission)
    }))
}

/// The monotonic clock of the expiry fence. Tests put it at an exact instant.
trait Clock {
    fn now(&self) -> Instant;
}

struct Monotonic;

impl Clock for Monotonic {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// How a session ended, and so how the gateway closes the two sockets.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// The browser closed or went away: the upstream is reset at once.
    Left,
    /// The upstream ended or failed, the browser broke the protocol, or Auth
    /// did not answer: a close frame without a code to the browser, and a
    /// close to the upstream.
    Closed,
    /// An auth verdict: the token expired or was refused (`code` is
    /// `CLOSE_UNAUTHENTICATED`), or the identity is not an owner
    /// (`CLOSE_FORBIDDEN`). Both sockets are dropped without a close
    /// handshake and the upstream is reset, so nothing queued upstream or to
    /// the browser is flushed. When no frame to the browser was cut off
    /// (`cut`), its buffer is empty, and a close frame with `code` goes first.
    Refused { code: u16, cut: bool },
}

impl End {
    /// The token is missing, invalid or expired, before any frame to the
    /// browser.
    const fn unauthenticated() -> Self {
        Self::Refused {
            code: CLOSE_UNAUTHENTICATED,
            cut: false,
        }
    }
}

/// A verified token's life on the monotonic clock: `verified` is the one
/// reading taken when its verification finished, and `expires` is that
/// reading plus the token's remaining life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lease {
    verified: Instant,
    expires: Instant,
}

impl Lease {
    /// The lease of `owner`'s token, read now; refused once it has expired.
    fn of(owner: &Verified, clock: &impl Clock) -> Result<Self, End> {
        let remaining = owner.remaining().ok_or_else(End::unauthenticated)?;
        let verified = clock.now();
        let expires = verified
            .checked_add(remaining)
            .ok_or_else(End::unauthenticated)?;
        Ok(Self { verified, expires })
    }
}

/// The verdict of a renewal: the new lease, or the end of the session.
type Renewal = BoxFuture<'static, Result<Lease, End>>;

async fn serve(
    client: WebSocket,
    ctx: AppContext,
    gateway: Arc<Gateway>,
    admission: OwnedSemaphorePermit,
) {
    let mut browser = Browser::new(client);
    let admitted = admit(&mut browser, &ctx).await;
    drop(admission);
    let (owner, Lease { expires, .. }) = match admitted {
        Ok(admitted) => admitted,
        Err(end) => return finish(browser, None, end).await,
    };
    let mut upstream = match browser.during(&Monotonic, expires, connect(&gateway)).await {
        Ok(Ok(upstream)) => upstream,
        Ok(Err(_)) => return finish(browser, None, End::Closed).await,
        Err(end) => return finish(browser, None, end).await,
    };
    let subject = owner.sub;
    let renew = move |token: String| -> Renewal {
        let ctx = ctx.clone();
        let subject = subject.clone();
        async move { renewal(&ctx, &token, &subject).await }.boxed()
    };
    let end = Relay::new(&mut browser, &mut upstream, &Monotonic, renew, expires)
        .run()
        .await;
    finish(browser, Some(upstream), end).await;
}

/// The first frame: one `Authenticate` text frame of an owner, within
/// [`ADMISSION`]. The result is the owner and the lease of its token.
async fn admit(
    browser: &mut Browser<WebSocket>,
    ctx: &AppContext,
) -> Result<(Verified, Lease), End> {
    let until = Monotonic.now() + ADMISSION;
    let Ok(Some(Ok(Message::Text(text)))) =
        tokio::time::timeout_at(until, browser.socket.next()).await
    else {
        return Err(End::unauthenticated());
    };
    let Ok(ClientFrame::Authenticate { token }) = serde_json::from_str(&text) else {
        return Err(End::unauthenticated());
    };
    let owner = match browser
        .during(&Monotonic, until, Owner::admit(ctx, &token, None))
        .await
    {
        Ok(Ok(Owner(owner))) => owner,
        Ok(Err(error)) => return Err(refused(&error)),
        // `during` refuses only at its deadline: Auth did not answer within
        // the admission, so it refused nothing.
        Err(End::Refused { .. }) => return Err(End::Closed),
        Err(end) => return Err(end),
    };
    let lease = Lease::of(&owner, &Monotonic)?;
    Ok((owner, lease))
}

/// A renewal: a token of the same subject and an owner. The result is its
/// lease; the relay commits it only when it was read before the deadline.
async fn renewal(ctx: &AppContext, token: &str, subject: &str) -> Result<Lease, End> {
    match Owner::admit(ctx, token, Some(subject)).await {
        Ok(Owner(renewed)) => Lease::of(&renewed, &Monotonic),
        Err(error) => Err(refused(&error)),
    }
}

/// The end for a refused token: an invalid, expired or foreign token is
/// unauthenticated, a verified non-owner is forbidden. An unreachable Auth
/// refused nothing.
const fn refused(error: &CommonError) -> End {
    let code = match error.0 {
        dogsled_contract::CommonError::Unauthorized(_) => CLOSE_UNAUTHENTICATED,
        dogsled_contract::CommonError::Forbidden(_) => CLOSE_FORBIDDEN,
        _ => return End::Closed,
    };
    End::Refused { code, cut: false }
}

/// The browser socket's write buffer: [`BROWSER_WRITE_BUFFER`] collected
/// before a write, and at most [`BROWSER_WRITE_LIMIT`].
fn browser_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .write_buffer_size(BROWSER_WRITE_BUFFER)
        .max_write_buffer_size(BROWSER_WRITE_LIMIT)
}

/// The upstream socket's limits: reads up to [`PUBLICATION_LIMIT`], and a
/// write buffer of [`UPSTREAM_WRITE_LIMIT`].
fn upstream_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(PUBLICATION_LIMIT))
        .write_buffer_size(0)
        .max_write_buffer_size(UPSTREAM_WRITE_LIMIT)
}

async fn connect(gateway: &Gateway) -> Result<Upstream, tungstenite::Error> {
    let mut request = gateway.entrance.live().into_client_request()?;
    request
        .headers_mut()
        .insert(AUTHORIZATION, gateway.bearer.clone());
    let (upstream, _) =
        tokio_tungstenite::connect_async_with_config(request, Some(upstream_config()), false)
            .await?;
    Ok(upstream)
}

/// The browser socket, and the frames read from it that wait for their turn.
struct Browser<C> {
    socket: C,
    /// The newest `Open` frame not yet sent upstream, as the gateway
    /// serialized it. A newer valid `Open` replaces it: each one replaces the
    /// browser's subscription, so only the newest one matters. Each `Open` is
    /// checked when it arrives, so an invalid one ends the session before a
    /// newer one can hide it.
    open: Option<String>,
    /// The token of the newest `Authenticate` frame that waits for its
    /// verification. One token is verified at a time: a newer token replaces
    /// only the waiting one, never the one in verification.
    token: Option<String>,
}

impl<C, E> Browser<C>
where
    C: Stream<Item = Result<Message, E>> + Unpin,
{
    const fn new(socket: C) -> Self {
        Self {
            socket,
            open: None,
            token: None,
        }
    }

    /// Read one frame. `Ready(Ok)` when a frame was taken in.
    fn poll_frame(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), End>> {
        let Poll::Ready(message) = self.socket.poll_next_unpin(cx) else {
            return Poll::Pending;
        };
        Poll::Ready(match message {
            Some(Ok(Message::Text(text))) => self.take(&text),
            // The socket answers a ping itself.
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => Ok(()),
            Some(Ok(Message::Binary(_))) => Err(End::Closed),
            Some(Ok(Message::Close(_)) | Err(_)) | None => Err(End::Left),
        })
    }

    /// Keep a renewal's token or an `Open` frame. An `Open` frame is
    /// serialized again from its decoded value, so a field outside the
    /// schema never goes upstream. Any other frame, an `Open` frame with an
    /// address that `dogsled web` refuses, and an `Open` frame over the
    /// entrance's limit end the session with [`End::Closed`]: `dogsled web`
    /// answers each of them with a close frame without a code.
    fn take(&mut self, text: &str) -> Result<(), End> {
        match serde_json::from_str::<ClientFrame>(text) {
            Ok(ClientFrame::Authenticate { token }) => self.token = Some(token),
            Ok(ClientFrame::Open {
                id,
                address,
                conversation,
            }) => {
                if address.as_ref().is_some_and(|address| !valid(address)) {
                    return Err(End::Closed);
                }
                let open = serde_json::to_string(&ClientFrame::Open {
                    id,
                    address,
                    conversation,
                })
                .map_err(|_| End::Closed)?;
                if open.len() > UPSTREAM_FRAME_LIMIT {
                    return Err(End::Closed);
                }
                self.open = Some(open);
            }
            Err(_) => return Err(End::Closed),
        }
        Ok(())
    }

    /// `operation`, while the browser is read: a browser that goes away or
    /// breaks the protocol ends the wait at once, and `deadline` ends it with
    /// [`End::unauthenticated`].
    async fn during<F: Future>(
        &mut self,
        clock: &impl Clock,
        deadline: Instant,
        operation: F,
    ) -> Result<F::Output, End> {
        let mut operation = pin!(operation);
        let mut timer = pin!(tokio::time::sleep_until(deadline));
        poll_fn(|cx| {
            let expired = || clock.now() >= deadline;
            if expired() {
                return Poll::Ready(Err(End::unauthenticated()));
            }
            // The timer only wakes this task.
            let _ = timer.as_mut().poll(cx);
            if let Poll::Ready(output) = operation.as_mut().poll(cx) {
                if expired() {
                    return Poll::Ready(Err(End::unauthenticated()));
                }
                return Poll::Ready(Ok(output));
            }
            for _ in 0..ROUNDS {
                match self.poll_frame(cx) {
                    Poll::Ready(Ok(())) => {}
                    Poll::Ready(Err(end)) => return Poll::Ready(Err(end)),
                    Poll::Pending => return Poll::Pending,
                }
            }
            cx.waker().wake_by_ref();
            Poll::Pending
        })
        .await
    }
}

/// The address checks of `dogsled web` (`apps/dogsled/src/web/live.rs`): a
/// host of 1 to 255 bytes and a pane of 1 to 128 bytes, neither with a
/// control character.
fn valid(address: &AgentAddress) -> bool {
    let bounded = |value: &str, max: usize| {
        !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
    };
    bounded(&address.host, 255) && bounded(&address.pane, 128)
}

/// The relay of one admitted session, until the token expires, a renewal
/// fails, or either side ends.
struct Relay<'a, C, U, K, R> {
    browser: &'a mut Browser<C>,
    upstream: &'a mut U,
    clock: &'a K,
    renew: R,
    expires: Instant,
    timer: Pin<Box<Sleep>>,
    renewal: Option<Renewal>,
    /// A frame to the upstream was started and is not yet flushed.
    sending_up: bool,
    /// The next frame to the browser. The upstream is not read while it waits.
    down: Option<tungstenite::Utf8Bytes>,
    /// A frame to the browser was started and is not yet flushed.
    sending_down: bool,
}

impl<'a, C, CE, U, UE, K, R> Relay<'a, C, U, K, R>
where
    C: Stream<Item = Result<Message, CE>> + Sink<Message> + Unpin,
    U: Stream<Item = Result<tungstenite::Message, UE>> + Sink<tungstenite::Message> + Unpin,
    K: Clock,
    R: FnMut(String) -> Renewal,
{
    fn new(
        browser: &'a mut Browser<C>,
        upstream: &'a mut U,
        clock: &'a K,
        renew: R,
        expires: Instant,
    ) -> Self {
        Self {
            browser,
            upstream,
            clock,
            renew,
            expires,
            timer: Box::pin(tokio::time::sleep_until(expires)),
            renewal: None,
            sending_up: false,
            down: None,
            sending_down: false,
        }
    }

    async fn run(mut self) -> End {
        poll_fn(|cx| self.poll_end(cx)).await
    }

    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<End> {
        for _ in 0..ROUNDS {
            match self.round(cx) {
                Ok(true) => {}
                Ok(false) => return Poll::Pending,
                Err(end) => return Poll::Ready(end),
            }
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    }

    /// At or past the deadline the session is over.
    fn fence(&self) -> Result<(), End> {
        if self.clock.now() >= self.expires {
            return Err(self.refuse(CLOSE_UNAUTHENTICATED));
        }
        Ok(())
    }

    /// The end of an auth verdict with `code`: a frame to the browser that is
    /// not yet flushed is cut off.
    const fn refuse(&self, code: u16) -> End {
        End::Refused {
            code,
            cut: self.sending_down,
        }
    }

    /// One turn of each step. `Ok(true)` when a step made progress.
    fn round(&mut self, cx: &mut Context<'_>) -> Result<bool, End> {
        let mut progress = false;
        self.fence()?;
        // The timer only wakes this task; the fence decides.
        if self.timer.as_mut().poll(cx).is_ready() {
            self.fence()?;
            let expires = self.expires;
            self.timer.as_mut().reset(expires);
            let _ = self.timer.as_mut().poll(cx);
        }
        if let Some(renewal) = self.renewal.as_mut()
            && let Poll::Ready(verdict) = renewal.as_mut().poll(cx)
        {
            self.renewal = None;
            let lease = match verdict {
                Ok(lease) => lease,
                Err(End::Refused { code, .. }) => return Err(self.refuse(code)),
                Err(end) => return Err(end),
            };
            // A verification that ended at or past the deadline extends
            // nothing. Its own clock reading decides, not a later one.
            if lease.verified >= self.expires {
                return Err(self.refuse(CLOSE_UNAUTHENTICATED));
            }
            self.expires = lease.expires;
            let expires = self.expires;
            self.timer.as_mut().reset(expires);
            progress = true;
        }
        self.fence()?;
        match self.browser.poll_frame(cx) {
            Poll::Ready(Ok(())) => progress = true,
            Poll::Ready(Err(end)) => return Err(end),
            Poll::Pending => {}
        }
        // The relay acts on the verdicts in the order of the tokens: the
        // waiting token is verified only after the verdict on the one before.
        if self.renewal.is_none()
            && let Some(token) = self.browser.token.take()
        {
            self.renewal = Some((self.renew)(token));
            progress = true;
        }
        progress |= self.up(cx)?;
        progress |= self.down(cx)?;
        Ok(progress)
    }

    /// Send the waiting `Open` frame upstream.
    fn up(&mut self, cx: &mut Context<'_>) -> Result<bool, End> {
        let mut progress = false;
        if !self.sending_up && self.browser.open.is_some() {
            self.fence()?;
            match self.upstream.poll_ready_unpin(cx) {
                Poll::Ready(Ok(())) => {
                    self.fence()?;
                    let open = self.browser.open.take().unwrap_or_default();
                    self.upstream
                        .start_send_unpin(tungstenite::Message::Text(open.into()))
                        .map_err(|_| End::Closed)?;
                    self.sending_up = true;
                    progress = true;
                }
                Poll::Ready(Err(_)) => return Err(End::Closed),
                Poll::Pending => {}
            }
        }
        if self.sending_up {
            self.fence()?;
            match self.upstream.poll_flush_unpin(cx) {
                Poll::Ready(Ok(())) => {
                    self.sending_up = false;
                    progress = true;
                }
                Poll::Ready(Err(_)) => return Err(End::Closed),
                Poll::Pending => {}
            }
        }
        Ok(progress)
    }

    /// Read one upstream frame when the browser can take it, and send it.
    fn down(&mut self, cx: &mut Context<'_>) -> Result<bool, End> {
        let mut progress = false;
        if self.down.is_none() {
            self.fence()?;
            match self.upstream.poll_next_unpin(cx) {
                Poll::Ready(Some(Ok(tungstenite::Message::Text(text)))) => {
                    self.down = Some(text);
                    progress = true;
                }
                // The socket answers a ping itself.
                Poll::Ready(Some(Ok(
                    tungstenite::Message::Ping(_) | tungstenite::Message::Pong(_),
                ))) => progress = true,
                Poll::Ready(_) => return Err(End::Closed),
                Poll::Pending => {}
            }
        }
        if !self.sending_down && self.down.is_some() {
            self.fence()?;
            match self.browser.socket.poll_ready_unpin(cx) {
                Poll::Ready(Ok(())) => {
                    self.fence()?;
                    let text = self.down.take().unwrap_or_default();
                    self.browser
                        .socket
                        .start_send_unpin(Message::Text(text.as_str().into()))
                        .map_err(|_| End::Left)?;
                    self.sending_down = true;
                    progress = true;
                }
                Poll::Ready(Err(_)) => return Err(End::Left),
                Poll::Pending => {}
            }
        }
        if self.sending_down {
            self.fence()?;
            match self.browser.socket.poll_flush_unpin(cx) {
                Poll::Ready(Ok(())) => {
                    self.sending_down = false;
                    progress = true;
                }
                Poll::Ready(Err(_)) => return Err(End::Left),
                Poll::Pending => {}
            }
        }
        Ok(progress)
    }
}

/// Close the two sockets as `end` says.
async fn finish<C: Sink<Message> + Unpin>(
    mut browser: Browser<C>,
    upstream: Option<Upstream>,
    end: End,
) {
    match end {
        End::Left => {
            reset(upstream);
            close_client(&mut browser.socket, None).await;
        }
        // Every auth verdict: no application write after it.
        End::Refused { code, cut } => {
            reset(upstream);
            if !cut {
                close_client(&mut browser.socket, Some(code)).await;
            }
        }
        End::Closed => {
            close_client(&mut browser.socket, None).await;
            if let Some(mut upstream) = upstream {
                let _ = tokio::time::timeout(CLOSING, upstream.close(None)).await;
            }
        }
    }
}

/// Drop the upstream with a TCP reset. A plain close would leave the socket's
/// unsent bytes queued in the kernel, with the end behind them.
fn reset(upstream: Option<Upstream>) {
    if let Some(upstream) = upstream {
        if let MaybeTlsStream::Plain(stream) = upstream.get_ref() {
            // A failure leaves the ordinary close of the drop.
            let _ = stream.set_zero_linger();
        }
        drop(upstream);
    }
}

async fn close_client<C: Sink<Message> + Unpin>(client: &mut C, code: Option<u16>) {
    let frame = code.map(|code| CloseFrame {
        code,
        reason: "".into(),
    });
    let _ = tokio::time::timeout(CLOSING, client.send(Message::Close(frame))).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{collections::VecDeque, sync::Mutex};

    /// A transport whose frames are ready at once and whose sink is always
    /// ready. It counts every poll of its sink.
    struct Ready<M> {
        incoming: VecDeque<M>,
        sent: Vec<M>,
        sink_polls: usize,
    }

    impl<M> Ready<M> {
        fn new(incoming: impl IntoIterator<Item = M>) -> Self {
            Self {
                incoming: incoming.into_iter().collect(),
                sent: Vec::new(),
                sink_polls: 0,
            }
        }
    }

    impl<M: Unpin> Stream for Ready<M> {
        type Item = Result<M, ()>;

        fn poll_next(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            self.get_mut()
                .incoming
                .pop_front()
                .map_or(Poll::Pending, |message| Poll::Ready(Some(Ok(message))))
        }
    }

    impl<M: Unpin> Sink<M> for Ready<M> {
        type Error = ();

        fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
            self.get_mut().sink_polls += 1;
            Poll::Ready(Ok(()))
        }

        fn start_send(self: Pin<&mut Self>, message: M) -> Result<(), ()> {
            self.get_mut().sent.push(message);
            Ok(())
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
            self.get_mut().sink_polls += 1;
            Poll::Ready(Ok(()))
        }

        fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
            Poll::Ready(Ok(()))
        }
    }

    /// A clock that stands still at the instant a test sets.
    #[derive(Clone)]
    struct Still(Arc<Mutex<Instant>>);

    impl Clock for Still {
        fn now(&self) -> Instant {
            *self.0.lock().unwrap()
        }
    }

    fn open() -> Message {
        Message::Text(r#"{"type":"open","id":1,"address":null}"#.into())
    }

    /// The relay polled until it ends or has nothing more to do.
    fn relay(
        browser: &mut Browser<Ready<Message>>,
        upstream: &mut Ready<tungstenite::Message>,
        clock: &Still,
        renew: impl FnMut(String) -> Renewal,
        expires: Instant,
    ) -> Option<End> {
        Relay::new(browser, upstream, clock, renew, expires)
            .run()
            .now_or_never()
    }

    fn no_renewal(_: String) -> Renewal {
        panic!("no renewal was sent")
    }

    #[tokio::test]
    async fn an_operation_ready_at_the_deadline_does_not_run() {
        // The timer is an hour away; only the fence can stop the relay.
        let expires = Instant::now() + Duration::from_secs(3600);
        let clock = Still(Arc::new(Mutex::new(expires - Duration::from_nanos(1))));
        // One instant before the deadline, the ready `Open` frame goes upstream.
        let mut browser = Browser::new(Ready::new([open()]));
        let mut upstream = Ready::new([]);
        assert_eq!(
            relay(&mut browser, &mut upstream, &clock, no_renewal, expires),
            None
        );
        assert_eq!(upstream.sent.len(), 1);
        // At the deadline, the same ready frame is not sent, and no sink is polled.
        *clock.0.lock().unwrap() = expires;
        let mut browser = Browser::new(Ready::new([open()]));
        let mut upstream = Ready::new([tungstenite::Message::text("publication")]);
        assert_eq!(
            relay(&mut browser, &mut upstream, &clock, no_renewal, expires),
            Some(End::unauthenticated())
        );
        assert!(upstream.sent.is_empty());
        assert_eq!(upstream.sink_polls, 0);
        assert_eq!(browser.socket.sink_polls, 0);
    }

    fn open_at(id: u64, host: &str) -> Message {
        Message::Text(
            json!({"type": "open", "id": id, "address": {"host": host, "pane": "%1"}})
                .to_string()
                .into(),
        )
    }

    #[tokio::test]
    async fn an_invalid_open_ends_the_relay_before_a_newer_one() {
        let expires = Instant::now() + Duration::from_secs(3600);
        let clock = Still(Arc::new(Mutex::new(expires - Duration::from_secs(60))));
        // `dogsled web` refuses an empty host. The valid `Open` after it must
        // not replace it.
        let mut browser = Browser::new(Ready::new([open_at(1, ""), open_at(2, "local")]));
        let mut upstream = Ready::new([]);
        assert_eq!(
            relay(&mut browser, &mut upstream, &clock, no_renewal, expires),
            Some(End::Closed)
        );
        assert!(upstream.sent.is_empty(), "{:?}", upstream.sent);
    }

    fn authenticate(token: &str) -> Message {
        Message::Text(format!(r#"{{"type":"authenticate","token":"{token}"}}"#).into())
    }

    /// A lease read once from `clock`, for `life`.
    fn lease(clock: &Still, life: Duration) -> Lease {
        let verified = clock.now();
        Lease {
            verified,
            expires: verified + life,
        }
    }

    /// What reached a browser transport, and what waits in its sink.
    #[derive(Default)]
    struct Wire {
        /// The browser reads: a flush delivers what waits.
        reading: bool,
        queued: Vec<Message>,
        delivered: Vec<Message>,
        waker: Option<std::task::Waker>,
    }

    impl Wire {
        fn read(wire: &Mutex<Self>) {
            let mut wire = wire.lock().unwrap();
            wire.reading = true;
            if let Some(waker) = wire.waker.take() {
                waker.wake();
            }
        }
    }

    /// A browser transport whose sink keeps every frame until the browser
    /// reads.
    struct Gated {
        incoming: VecDeque<Message>,
        wire: Arc<Mutex<Wire>>,
    }

    impl Stream for Gated {
        type Item = Result<Message, ()>;

        fn poll_next(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            self.get_mut()
                .incoming
                .pop_front()
                .map_or(Poll::Pending, |message| Poll::Ready(Some(Ok(message))))
        }
    }

    impl Sink<Message> for Gated {
        type Error = ();

        fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), ()>> {
            Poll::Ready(Ok(()))
        }

        fn start_send(self: Pin<&mut Self>, message: Message) -> Result<(), ()> {
            self.wire.lock().unwrap().queued.push(message);
            Ok(())
        }

        fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), ()>> {
            let mut wire = self.wire.lock().unwrap();
            if !wire.reading {
                wire.waker = Some(cx.waker().clone());
                return Poll::Pending;
            }
            let queued = std::mem::take(&mut wire.queued);
            wire.delivered.extend(queued);
            Poll::Ready(Ok(()))
        }

        fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), ()>> {
            self.poll_flush(cx)
        }
    }

    #[tokio::test]
    async fn an_auth_verdict_writes_nothing_more_to_the_browser() {
        let expires = Instant::now() + Duration::from_secs(3600);
        let clock = Still(Arc::new(Mutex::new(expires - Duration::from_secs(60))));
        let forbidden =
            |_: String| -> Renewal { async { Err(refused(&CommonError::forbidden())) }.boxed() };
        // A publication waits in the sink of a browser that does not read
        // when the renewal is refused.
        let wire = Arc::new(Mutex::new(Wire::default()));
        let mut browser = Browser::new(Gated {
            incoming: [authenticate("t")].into(),
            wire: Arc::clone(&wire),
        });
        let mut upstream = Ready::new([tungstenite::Message::text("publication")]);
        let end = Relay::new(&mut browser, &mut upstream, &clock, forbidden, expires)
            .run()
            .now_or_never()
            .expect("the verdict ends the relay");
        assert_eq!(wire.lock().unwrap().queued.len(), 1);
        // The browser reads again while the gateway closes the sockets.
        let reads = async {
            tokio::task::yield_now().await;
            Wire::read(&wire);
        };
        tokio::join!(finish(browser, None, end), reads);
        {
            let dirty = wire.lock().unwrap();
            assert!(dirty.delivered.is_empty(), "{:?}", dirty.delivered);
            assert!(
                !dirty
                    .queued
                    .iter()
                    .any(|message| matches!(message, Message::Close(_))),
                "{:?}",
                dirty.queued
            );
        }
        // A clean sink gets the code.
        let wire = Arc::new(Mutex::new(Wire {
            reading: true,
            ..Wire::default()
        }));
        let mut browser = Browser::new(Gated {
            incoming: [authenticate("t")].into(),
            wire: Arc::clone(&wire),
        });
        let mut upstream = Ready::new([]);
        let end = Relay::new(&mut browser, &mut upstream, &clock, forbidden, expires)
            .run()
            .now_or_never()
            .expect("the verdict ends the relay");
        finish(browser, None, end).await;
        assert_eq!(
            wire.lock().unwrap().delivered,
            [Message::Close(Some(CloseFrame {
                code: CLOSE_FORBIDDEN,
                reason: "".into(),
            }))]
        );
    }

    #[tokio::test]
    async fn a_renewal_commits_the_deadline_of_its_own_clock_reading() {
        let expires = Instant::now() + Duration::from_secs(3600);
        let life = Duration::from_secs(3600);
        let tick = expires - Duration::from_nanos(1);
        // A verification that ends at the deadline extends nothing. One that
        // ends a tick before it sets the deadline it read, also when the
        // relay sees the verdict only at the old deadline.
        for (finished, extended) in [(expires, None), (tick, Some(tick + life))] {
            let clock = Still(Arc::new(Mutex::new(expires - Duration::from_secs(1))));
            let mut browser = Browser::new(Ready::new([authenticate("t")]));
            let mut upstream = Ready::new([]);
            let verifier = clock.clone();
            let renew = move |_: String| -> Renewal {
                let clock = verifier.clone();
                async move {
                    *clock.0.lock().unwrap() = finished;
                    let lease = lease(&clock, life);
                    *clock.0.lock().unwrap() = expires;
                    Ok(lease)
                }
                .boxed()
            };
            let mut relay = Relay::new(&mut browser, &mut upstream, &clock, renew, expires);
            let end = poll_fn(|cx| relay.poll_end(cx)).now_or_never();
            match extended {
                None => assert_eq!(end, Some(End::unauthenticated())),
                Some(deadline) => {
                    assert_eq!(end, None);
                    assert_eq!(relay.expires, deadline);
                }
            }
        }
    }

    #[tokio::test]
    async fn a_refused_renewal_ends_the_relay_before_a_newer_token() {
        let expires = Instant::now() + Duration::from_secs(3600);
        let clock = Still(Arc::new(Mutex::new(expires - Duration::from_secs(60))));
        let mut browser =
            Browser::new(Ready::new([authenticate("refused"), authenticate("valid")]));
        let mut upstream = Ready::new([]);
        let verified = Arc::new(Mutex::new(Vec::new()));
        let (tokens, verifier) = (Arc::clone(&verified), clock.clone());
        let renew = move |token: String| -> Renewal {
            tokens.lock().unwrap().push(token.clone());
            let clock = verifier.clone();
            async move {
                // The verification takes a turn: the next token arrives.
                let mut first = true;
                poll_fn(|cx| {
                    if std::mem::take(&mut first) {
                        cx.waker().wake_by_ref();
                        return Poll::Pending;
                    }
                    Poll::Ready(())
                })
                .await;
                if token == "refused" {
                    return Err(refused(&CommonError::unauthorized()));
                }
                Ok(lease(&clock, Duration::from_secs(3600)))
            }
            .boxed()
        };
        assert_eq!(
            relay(&mut browser, &mut upstream, &clock, renew, expires),
            Some(End::unauthenticated())
        );
        assert_eq!(*verified.lock().unwrap(), ["refused"]);
    }

    /// A peer that does not read fills a socket's write buffer up to its
    /// limit, and the next write fails. The browser's limit holds one
    /// publication of the largest size.
    #[tokio::test]
    async fn the_write_buffers_are_bounded() {
        use tokio_tungstenite::tungstenite::{Error, protocol::Role};
        for (config, role, limit, frame) in [
            (
                browser_config(),
                Role::Server,
                BROWSER_WRITE_LIMIT,
                PUBLICATION_LIMIT,
            ),
            (
                upstream_config(),
                Role::Client,
                UPSTREAM_WRITE_LIMIT,
                UPSTREAM_FRAME_LIMIT,
            ),
        ] {
            let (near, _far) = tokio::io::duplex(64);
            let mut socket = WebSocketStream::from_raw_socket(near, role, Some(config)).await;
            let text = tungstenite::Utf8Bytes::from("x".repeat(frame));
            let mut sent = 0;
            let error = loop {
                match socket.start_send_unpin(tungstenite::Message::Text(text.clone())) {
                    Ok(()) => sent += 1,
                    Err(error) => break error,
                }
                assert!(sent <= limit / frame, "{sent} frames of {frame} bytes");
            };
            assert!(matches!(error, Error::WriteBufferFull(_)), "{error}");
            assert!(sent >= 1, "no frame of {frame} bytes fits");
        }
    }
}
