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
//! The token's expiry is a fence. A timer only wakes the relay. Before the
//! relay polls a sink, sends a frame or commits a renewal, it compares the
//! monotonic clock with the deadline, and at or past it drops both sockets.
//!
//! The relay serves both directions in turn, so a steady stream one way does
//! not stop the other. It reads the browser at all times, also during the
//! owner check, the upstream connect and a blocked write: a browser that goes
//! away releases the upstream at once.
//!
//! At the expiry, and when the browser goes away, the upstream is reset, not
//! closed: the reset also discards what waits in its socket's send buffer, so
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
use dogsled_contract::live::{CLOSE_FORBIDDEN, CLOSE_UNAUTHENTICATED, ClientFrame};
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
/// The largest client frame that `dogsled web` accepts, so the largest sent.
const UPSTREAM_FRAME_LIMIT: usize = 1024;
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
    let ws = ws
        .max_message_size(CLIENT_FRAME_LIMIT)
        .max_frame_size(CLIENT_FRAME_LIMIT);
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
    /// The token or the identity was refused: a close frame with this code to
    /// the browser, and a close to the upstream.
    Refused(u16),
    /// The token expired. Both sockets are dropped without a close
    /// handshake and the upstream is reset, so nothing queued upstream or to
    /// the browser is flushed.
    /// When no frame to the browser was cut off, its buffer is empty, and a
    /// close frame with `CLOSE_UNAUTHENTICATED` goes first.
    Expired { cut: bool },
}

/// The verdict of a renewal: the new lifetime, or the end of the session.
type Renewal = BoxFuture<'static, Result<Duration, End>>;

async fn serve(
    client: WebSocket,
    ctx: AppContext,
    gateway: Arc<Gateway>,
    admission: OwnedSemaphorePermit,
) {
    let mut browser = Browser::new(client);
    let admitted = admit(&mut browser, &ctx).await;
    drop(admission);
    let (owner, remaining) = match admitted {
        Ok(admitted) => admitted,
        Err(end) => return finish(browser, None, end).await,
    };
    let Some(expires) = Monotonic.now().checked_add(remaining) else {
        return finish(browser, None, End::Refused(CLOSE_UNAUTHENTICATED)).await;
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
/// [`ADMISSION`]. The result is the owner and the token's remaining life.
async fn admit(
    browser: &mut Browser<WebSocket>,
    ctx: &AppContext,
) -> Result<(Verified, Duration), End> {
    let until = Monotonic.now() + ADMISSION;
    let Ok(Some(Ok(Message::Text(text)))) =
        tokio::time::timeout_at(until, browser.socket.next()).await
    else {
        return Err(End::Refused(CLOSE_UNAUTHENTICATED));
    };
    let Ok(ClientFrame::Authenticate { token }) = serde_json::from_str(&text) else {
        return Err(End::Refused(CLOSE_UNAUTHENTICATED));
    };
    let owner = match browser
        .during(&Monotonic, until, Owner::admit(ctx, &token, None))
        .await
    {
        Ok(Ok(Owner(owner))) => owner,
        Ok(Err(error)) => return Err(refused(&error)),
        // Auth did not answer within the admission: it refused nothing.
        Err(End::Expired { .. }) => return Err(End::Closed),
        Err(end) => return Err(end),
    };
    let remaining = owner
        .remaining()
        .ok_or(End::Refused(CLOSE_UNAUTHENTICATED))?;
    Ok((owner, remaining))
}

/// A renewal: a token of the same subject and an owner. The result is its
/// remaining life; the relay commits it only before the current deadline.
async fn renewal(ctx: &AppContext, token: &str, subject: &str) -> Result<Duration, End> {
    match Owner::admit(ctx, token, Some(subject)).await {
        Ok(Owner(renewed)) => renewed
            .remaining()
            .ok_or(End::Refused(CLOSE_UNAUTHENTICATED)),
        Err(error) => Err(refused(&error)),
    }
}

/// The end for a refused token: an invalid, expired or foreign token is
/// unauthenticated, a verified non-owner is forbidden. An unreachable Auth
/// refused nothing.
const fn refused(error: &CommonError) -> End {
    match error.0 {
        dogsled_contract::CommonError::Unauthorized(_) => End::Refused(CLOSE_UNAUTHENTICATED),
        dogsled_contract::CommonError::Forbidden(_) => End::Refused(CLOSE_FORBIDDEN),
        _ => End::Closed,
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

/// The browser socket, and the frames read from it that wait for their turn.
struct Browser<C> {
    socket: C,
    /// The newest `Open` frame not yet sent upstream, as the gateway
    /// serialized it. A newer `Open` replaces it: each one replaces the
    /// browser's subscription, so only the newest one matters.
    open: Option<String>,
    /// The token of the newest `Authenticate` frame not yet verified.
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
    /// schema never goes upstream. Any other frame, and an `Open` frame over
    /// the entrance's limit, ends the session.
    fn take(&mut self, text: &str) -> Result<(), End> {
        match serde_json::from_str::<ClientFrame>(text) {
            Ok(ClientFrame::Authenticate { token }) => self.token = Some(token),
            Ok(ClientFrame::Open {
                id,
                address,
                conversation,
            }) => {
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
    /// [`End::Expired`].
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
                return Poll::Ready(Err(End::Expired { cut: false }));
            }
            // The timer only wakes this task.
            let _ = timer.as_mut().poll(cx);
            if let Poll::Ready(output) = operation.as_mut().poll(cx) {
                if expired() {
                    return Poll::Ready(Err(End::Expired { cut: false }));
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
            return Err(End::Expired {
                cut: self.sending_down,
            });
        }
        Ok(())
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
            // A verification that ends at or past the deadline extends nothing.
            self.fence()?;
            self.expires = self
                .clock
                .now()
                .checked_add(verdict?)
                .ok_or(End::Refused(CLOSE_UNAUTHENTICATED))?;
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
        if let Some(token) = self.browser.token.take() {
            // A newer token replaces a renewal in flight.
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
async fn finish(mut browser: Browser<WebSocket>, upstream: Option<Upstream>, end: End) {
    let code = match end {
        End::Left => {
            reset(upstream);
            return close_client(&mut browser.socket, None).await;
        }
        End::Expired { cut } => {
            reset(upstream);
            if !cut {
                close_client(&mut browser.socket, Some(CLOSE_UNAUTHENTICATED)).await;
            }
            return;
        }
        End::Closed => None,
        End::Refused(code) => Some(code),
    };
    close_client(&mut browser.socket, code).await;
    if let Some(mut upstream) = upstream {
        let _ = tokio::time::timeout(CLOSING, upstream.close(None)).await;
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

async fn close_client(client: &mut WebSocket, code: Option<u16>) {
    let frame = code.map(|code| CloseFrame {
        code,
        reason: "".into(),
    });
    let _ = tokio::time::timeout(CLOSING, client.send(Message::Close(frame))).await;
}

#[cfg(test)]
mod tests {
    use super::*;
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
            Some(End::Expired { cut: false })
        );
        assert!(upstream.sent.is_empty());
        assert_eq!(upstream.sink_polls, 0);
        assert_eq!(browser.socket.sink_polls, 0);
    }

    #[tokio::test]
    async fn a_renewal_verified_at_the_deadline_extends_nothing() {
        let expires = Instant::now() + Duration::from_secs(3600);
        let clock = Still(Arc::new(Mutex::new(expires - Duration::from_secs(1))));
        let renewal = Message::Text(r#"{"type":"authenticate","token":"t"}"#.into());
        let mut browser = Browser::new(Ready::new([renewal]));
        let mut upstream = Ready::new([]);
        // The verification ends exactly at the deadline, with a valid token.
        let verified = clock.clone();
        let renew = move |_: String| -> Renewal {
            let clock = verified.clone();
            async move {
                *clock.0.lock().unwrap() = expires;
                Ok(Duration::from_secs(3600))
            }
            .boxed()
        };
        assert_eq!(
            relay(&mut browser, &mut upstream, &clock, renew, expires),
            Some(End::Expired { cut: false })
        );
    }
}
