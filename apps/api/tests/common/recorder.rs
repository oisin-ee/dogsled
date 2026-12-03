// A TCP relay between the gateway and `dogsled web`. The gateway's entrance
// points at the recorder, which copies bytes both ways and keeps what the
// gateway sent upstream, so a test can prove where a frame went. Only the
// tests that need that proof use it. A stalled connection stops reading the
// gateway, as an upstream that does not read, and still sees the gateway
// close its side. tests/gateway.rs includes this file.

/// One relay. Each connection of the gateway is one [`Relayed`].
struct Recorder {
    address: std::net::SocketAddr,
    connections: std::sync::Arc<std::sync::Mutex<Vec<std::sync::Arc<Relayed>>>>,
}

/// One connection from the gateway to `dogsled web`.
struct Relayed {
    /// Every byte that the gateway sent upstream.
    sent: std::sync::Mutex<Vec<u8>>,
    /// The way back to the gateway, shared with [`Relayed::inject`].
    to_gateway: tokio::sync::Mutex<tokio::net::tcp::OwnedWriteHalf>,
    /// True when the gateway closed its side.
    ended: tokio::sync::watch::Sender<bool>,
    /// True when the recorder reads nothing more from the gateway.
    stalled: tokio::sync::watch::Sender<bool>,
}

impl Recorder {
    /// A recorder before `target`, a `host:port`.
    async fn start(target: String) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let connections: std::sync::Arc<std::sync::Mutex<Vec<std::sync::Arc<Relayed>>>> =
            std::sync::Arc::default();
        let list = std::sync::Arc::clone(&connections);
        tokio::spawn(async move {
            while let Ok((gateway, _)) = listener.accept().await {
                let dogsled = tokio::net::TcpStream::connect(&target).await.unwrap();
                list.lock()
                    .unwrap()
                    .push(Relayed::start(gateway, dogsled));
            }
        });
        Self {
            address,
            connections,
        }
    }

    /// The gateway's `settings.gateway.entrance`.
    fn entrance(&self) -> String {
        self.address.to_string()
    }

    /// The connections that the gateway opened so far.
    fn connections(&self) -> Vec<std::sync::Arc<Relayed>> {
        self.connections.lock().unwrap().clone()
    }

    /// The newest connection, once the gateway opened one more than `known`.
    async fn next(&self, known: usize) -> std::sync::Arc<Relayed> {
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(relayed) = self.connections().get(known) {
                return std::sync::Arc::clone(relayed);
            }
            assert!(
                tokio::time::Instant::now() < until,
                "the gateway opened no connection upstream"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

impl Relayed {
    fn start(gateway: tokio::net::TcpStream, dogsled: tokio::net::TcpStream) -> std::sync::Arc<Self> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut from_gateway, to_gateway) = gateway.into_split();
        let (mut from_dogsled, mut to_dogsled) = dogsled.into_split();
        let relayed = std::sync::Arc::new(Self {
            sent: std::sync::Mutex::default(),
            to_gateway: tokio::sync::Mutex::new(to_gateway),
            ended: tokio::sync::watch::channel(false).0,
            stalled: tokio::sync::watch::channel(false).0,
        });
        let up = std::sync::Arc::clone(&relayed);
        tokio::spawn(async move {
            let mut buffer = vec![0; 64 * 1024];
            let mut stall = up.stalled.subscribe();
            loop {
                if *stall.borrow() {
                    // Read nothing; the readiness still shows the gateway's close.
                    match from_gateway.ready(tokio::io::Interest::READABLE).await {
                        Ok(ready) if !ready.is_read_closed() && !ready.is_error() => {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                            continue;
                        }
                        _ => break,
                    }
                }
                // The stall cancels a read that waits, before it takes a byte.
                let read = tokio::select! {
                    biased;
                    _ = stall.wait_for(|stalled| *stalled) => continue,
                    read = from_gateway.read(&mut buffer) => read,
                };
                let Ok(read @ 1..) = read else {
                    break;
                };
                up.sent.lock().unwrap().extend_from_slice(&buffer[..read]);
                if to_dogsled.write_all(&buffer[..read]).await.is_err() {
                    break;
                }
            }
            up.ended.send_replace(true);
            drop(to_dogsled.shutdown().await);
        });
        let down = std::sync::Arc::clone(&relayed);
        tokio::spawn(async move {
            let mut buffer = vec![0; 64 * 1024];
            while let Ok(read @ 1..) = from_dogsled.read(&mut buffer).await {
                let mut to_gateway = down.to_gateway.lock().await;
                if to_gateway.write_all(&buffer[..read]).await.is_err() {
                    break;
                }
            }
            drop(down.to_gateway.lock().await.shutdown().await);
        });
        relayed
    }

    /// What the gateway sent upstream as text: the request head, then the
    /// payload of each WebSocket frame, unmasked.
    fn upstream(&self) -> String {
        let sent = self.sent.lock().unwrap().clone();
        let Some(head) = sent.windows(4).position(|end| end == b"\r\n\r\n") else {
            return String::from_utf8_lossy(&sent).into_owned();
        };
        let (head, mut frames) = sent.split_at(head + 4);
        let mut text = String::from_utf8_lossy(head).into_owned();
        if !text.to_ascii_lowercase().contains("upgrade: websocket") {
            text.push_str(&String::from_utf8_lossy(frames));
            return text;
        }
        while frames.len() >= 2 {
            let masked = frames[1] & 0x80 != 0;
            let (length, mut at) = match frames[1] & 0x7f {
                126 => (usize::from(u16::from_be_bytes([frames[2], frames[3]])), 4),
                127 => (
                    usize::try_from(u64::from_be_bytes(frames[2..10].try_into().unwrap()))
                        .unwrap(),
                    10,
                ),
                short => (usize::from(short), 2),
            };
            let mask = if masked {
                at += 4;
                frames[at - 4..at].to_vec()
            } else {
                vec![0; 4]
            };
            let end = (at + length).min(frames.len());
            let payload: Vec<u8> = frames[at..end]
                .iter()
                .enumerate()
                .map(|(index, byte)| byte ^ mask[index % 4])
                .collect();
            text.push_str(&String::from_utf8_lossy(&payload));
            text.push('\n');
            frames = &frames[end..];
        }
        text
    }

    /// Read nothing more from the gateway, so its writes upstream block once
    /// the socket buffers are full.
    fn stall(&self) {
        self.stalled.send_replace(true);
    }

    /// Send `bytes` to the gateway as if `dogsled web` sent them.
    async fn inject(&self, bytes: &[u8]) {
        use tokio::io::AsyncWriteExt;
        self.to_gateway.lock().await.write_all(bytes).await.unwrap();
    }

    /// The gateway closes its side within `wait`.
    async fn ends_within(&self, wait: Duration) -> bool {
        let mut ended = self.ended.subscribe();
        tokio::time::timeout(wait, ended.wait_for(|ended| *ended))
            .await
            .is_ok()
    }
}
