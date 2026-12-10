//! Accept errors are listener faults, not reasons to terminate the server.

use super::wake;
use crate::error::{Error, Result};
use std::future::{Future, IntoFuture};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

fn retry_delay(error: &io::Error) -> Duration {
    match error.kind() {
        io::ErrorKind::ConnectionAborted
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::Interrupted => Duration::from_millis(10),
        _ => Duration::from_secs(1),
    }
}

#[derive(Debug, Default, Clone)]
pub(super) struct Counts {
    pub active: usize,
    accepted: u64,
    refused: u64,
    pub errors: u64,
    pub last_error: Option<String>,
    pub failing: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Meter {
    pub name: &'static str,
    limit: usize,
    counts: Arc<Mutex<Counts>>,
    closed: Arc<Notify>,
    dirty: Option<wake::Dirty>,
}

impl Meter {
    pub(crate) fn new(name: &'static str, limit: usize, dirty: Option<wake::Dirty>) -> Self {
        Self {
            name,
            limit,
            counts: Arc::default(),
            closed: Arc::default(),
            dirty,
        }
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, Counts> {
        self.counts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn counts(&self) -> Counts {
        self.locked().clone()
    }

    pub(crate) fn timing(&self) -> String {
        let counts = self.locked();
        format!(
            "{} active={}/{} accepted={} refused={} accept_errors={}",
            self.name, counts.active, self.limit, counts.accepted, counts.refused, counts.errors,
        )
    }

    async fn wait_for_room(&self) {
        // Only one accept loop waits on this meter. notify_one stores a permit if a
        // connection closes between this check and registering the waiter.
        while self.locked().active >= self.limit {
            self.closed.notified().await;
        }
    }

    pub(crate) fn refused(&self) {
        let mut counts = self.locked();
        counts.refused = counts.refused.saturating_add(1);
    }

    fn failed(&self, error: &io::Error) {
        let mut counts = self.locked();
        counts.errors = counts.errors.saturating_add(1);
        if counts.failing {
            return;
        }
        counts.failing = true;
        let message = format!(
            "accept failed: {error} ({} of {} connections active)",
            counts.active, self.limit
        );
        counts.last_error = Some(message.clone());
        drop(counts);
        self.changed(&message);
    }

    fn accepted(&self) -> Connection {
        let mut counts = self.locked();
        counts.accepted = counts.accepted.saturating_add(1);
        counts.active += 1;
        let recovered = std::mem::take(&mut counts.failing);
        drop(counts);
        if recovered {
            self.changed("accept recovered");
        }
        Connection(self.clone())
    }

    fn changed(&self, message: &str) {
        if let Some(dirty) = &self.dirty {
            dirty.mark(wake::LEDGER);
        } else {
            eprintln!("dogsled {}: {message}", self.name);
        }
    }
}

#[derive(Debug)]
pub(crate) struct Connection(Meter);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.locked().active -= 1;
        self.0.closed.notify_one();
    }
}

#[derive(Debug)]
pub(crate) struct Acceptor {
    meter: Meter,
    retry_at: Option<Instant>,
}

impl Acceptor {
    pub(crate) const fn new(meter: Meter) -> Self {
        Self {
            meter,
            retry_at: None,
        }
    }

    pub(crate) async fn accept<T, F>(&mut self, accept: impl Fn() -> F) -> (T, Connection)
    where
        F: Future<Output = io::Result<T>>,
    {
        loop {
            // Preserve the backoff when a select branch cancels a pending accept.
            if let Some(at) = self.retry_at {
                tokio::time::sleep_until(at).await;
                self.retry_at = None;
            }
            match accept().await {
                Ok(socket) => return (socket, self.meter.accepted()),
                Err(error) => {
                    self.meter.failed(&error);
                    self.retry_at = Some(Instant::now() + retry_delay(&error));
                }
            }
        }
    }
}

/// Axum's built-in listeners retry internally. Use the same retry path as IPC and reserve
/// capacity before accepting; the count follows the socket, including protocol upgrades.
#[derive(Debug)]
pub(crate) struct Capped<L> {
    listener: L,
    accept: Acceptor,
}

impl<L> Capped<L> {
    pub(crate) fn new(listener: L, meter: Meter) -> Self {
        Self {
            listener,
            accept: Acceptor::new(meter),
        }
    }
}

macro_rules! listener {
    ($listener:ty, $stream:ty, $address:ty) => {
        impl axum::serve::Listener for Capped<$listener> {
            type Io = Tracked<$stream>;
            type Addr = $address;

            async fn accept(&mut self) -> (Self::Io, Self::Addr) {
                self.accept.meter.wait_for_room().await;
                let ((socket, address), connection) =
                    self.accept.accept(|| self.listener.accept()).await;
                (
                    Tracked {
                        socket,
                        _connection: connection,
                    },
                    address,
                )
            }

            fn local_addr(&self) -> io::Result<Self::Addr> {
                self.listener.local_addr()
            }
        }
    };
}

listener!(
    tokio::net::UnixListener,
    tokio::net::UnixStream,
    tokio::net::unix::SocketAddr
);
listener!(
    tokio::net::TcpListener,
    tokio::net::TcpStream,
    std::net::SocketAddr
);

#[derive(Debug)]
pub(crate) struct Tracked<T> {
    socket: T,
    _connection: Connection,
}

impl<T: AsyncRead + Unpin> AsyncRead for Tracked<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_read(cx, buf)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Tracked<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.socket).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}

pub(crate) async fn supervise(
    name: &str,
    stop: &CancellationToken,
    serving: impl IntoFuture<Output = io::Result<()>>,
) -> Result<()> {
    serving
        .await
        .map_err(|error| Error::Invalid(format!("{name} server: {error}")))?;
    if stop.is_cancelled() {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "{name} server stopped without a stop request"
        )))
    }
}
