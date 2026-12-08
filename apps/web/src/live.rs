//! The live executor: the core's `Open`, `Write`, `Reconnect` and `Close` on browser
//! WebSockets ("The shell's duties" in `dogsled_core::live`). It moves opaque text; the
//! core parses frames, authenticates and decides every retry.
//!
//! Socket callbacks only post a [`Job`]; the shell's task handles it. A job for a socket
//! that is no longer the stream's current one does nothing, so a retired socket's late
//! events are ignored.
use std::{cell::RefCell, collections::HashMap, collections::VecDeque, rc::Rc};

use crux_core::Request;
use dioxus::core::spawn_forever;
use web_sys::{
    BinaryType, CloseEvent, Event, MessageEvent, WebSocket,
    wasm_bindgen::{JsCast, JsValue, closure::Closure},
};

use dogsled_core::live::{LiveOperation, LiveResult, RETRY_MS};

use crate::shell::{Job as ShellJob, Mailbox, Shell, deadline, until};

/// The bound of a dial, from the constructor to `open` (live duty 4).
const DIAL_MS: u64 = 10_000;
/// The bound from `open` to the socket's first text (live duty 4).
const FIRST_TEXT_MS: u64 = 10_000;
/// How long a socket whose `send()` failed may take to report its `close` (live duty 5).
const CLOSE_WAIT_MS: u64 = 2_000;

/// What a socket's callback or a bound posts.
pub enum Job {
    Opened {
        stream: u64,
        socket: u64,
    },
    Message {
        stream: u64,
        socket: u64,
        text: Option<String>,
    },
    Closed {
        stream: u64,
        socket: u64,
        code: u16,
    },
    /// A bound of the socket passed.
    Bound {
        stream: u64,
        socket: u64,
        bound: Bound,
    },
    /// The retry timer of the stream fired.
    Retry {
        stream: u64,
        timer: u64,
    },
    /// The constructor refused the dial: no `open` event follows.
    Refused {
        stream: u64,
        socket: u64,
    },
    Unsupported {
        stream: u64,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    Dial,
    FirstText,
    Close,
}

type Handler<T> = Closure<dyn FnMut(T)>;

/// One physical attempt.
struct Socket {
    number: u64,
    ws: WebSocket,
    opened: bool,
    texted: bool,
    /// `send()` failed: nothing more goes out, and the close bound runs.
    failing: bool,
    /// The FIFO of this socket's writes, in the order the core emitted them.
    queue: VecDeque<String>,
    _open: Handler<Event>,
    _message: Handler<MessageEvent>,
    _close: Handler<CloseEvent>,
}

impl Socket {
    /// Stops its callbacks and closes it. `close()` does not take back bytes that `send()`
    /// accepted.
    fn retire(self) {
        self.ws.set_onopen(None);
        self.ws.set_onmessage(None);
        self.ws.set_onclose(None);
        if matches!(
            self.ws.ready_state(),
            WebSocket::CONNECTING | WebSocket::OPEN
        ) {
            let _ = self.ws.close();
        }
    }
}

/// One logical stream: the core's `Open` request, kept until its `Close`.
struct Stream {
    request: Request<LiveOperation>,
    url: String,
    socket: Option<Socket>,
    /// The armed retry timer; a timer whose number differs does nothing.
    timer: u64,
}

pub struct Live {
    jobs: Rc<Mailbox<ShellJob>>,
    streams: RefCell<HashMap<u64, Stream>>,
    /// The last socket number. Every dial of every stream takes a higher one.
    sockets: std::cell::Cell<u64>,
}

impl Live {
    pub fn new(jobs: Rc<Mailbox<ShellJob>>) -> Self {
        Self {
            jobs,
            streams: RefCell::new(HashMap::new()),
            sockets: std::cell::Cell::new(0),
        }
    }

    /// Runs one live effect of the core.
    pub fn perform(&self, shell: &Shell, mut request: Request<LiveOperation>) {
        match request.operation.clone() {
            LiveOperation::Open { id, url } => {
                tracing::debug!("live: open stream {id}");
                self.streams.borrow_mut().insert(
                    id,
                    Stream {
                        request,
                        url,
                        socket: None,
                        timer: 0,
                    },
                );
                if supported() {
                    self.dial(id);
                } else {
                    self.jobs
                        .push(ShellJob::Live(Job::Unsupported { stream: id }));
                }
            }
            LiveOperation::Write { id, socket, frames } => {
                self.write(id, socket, frames);
                shell.resolve(&mut request, LiveResult::Sent);
            }
            LiveOperation::Reconnect { id, socket } => {
                tracing::debug!("live: reconnect stream {id} after socket {socket}");
                let retired = {
                    let mut streams = self.streams.borrow_mut();
                    streams.get_mut(&id).map(|stream| {
                        stream.timer += 1;
                        let current = stream.socket.as_ref().map(|current| current.number);
                        let retired = if current == Some(socket) {
                            stream.socket.take()
                        } else {
                            None
                        };
                        (retired, stream.timer)
                    })
                };
                if let Some((retired, timer)) = retired {
                    if let Some(retired) = retired {
                        retired.retire();
                    }
                    let jobs = self.jobs.clone();
                    let at = deadline(RETRY_MS);
                    spawn_forever(async move {
                        until(at).await;
                        jobs.push(ShellJob::Live(Job::Retry { stream: id, timer }));
                    });
                }
                shell.resolve(&mut request, LiveResult::Sent);
            }
            LiveOperation::Close { id } => {
                tracing::debug!("live: close stream {id}");
                // Dropping the stream drops its `Open` request: nothing more is delivered,
                // and its timer and bounds find no stream.
                let stream = self.streams.borrow_mut().remove(&id);
                if let Some(socket) = stream.and_then(|stream| stream.socket) {
                    socket.retire();
                }
                shell.resolve(&mut request, LiveResult::Closed);
            }
        }
    }

    /// Handles a socket event, a bound or the timer.
    pub fn handle(&self, shell: &Shell, job: Job) {
        match job {
            Job::Opened { stream, socket } => {
                let opened = self.with_socket(stream, socket, |current| {
                    current.opened = true;
                });
                if opened.is_some() {
                    self.bound(stream, socket, Bound::FirstText, FIRST_TEXT_MS);
                    self.deliver(shell, stream, LiveResult::Opened { socket });
                }
            }
            Job::Message {
                stream,
                socket,
                text,
            } => {
                let current = self.with_socket(stream, socket, |current| {
                    if text.is_some() {
                        current.texted = true;
                    }
                    current.opened
                });
                if current == Some(true) {
                    let result = match text {
                        Some(text) => LiveResult::Text { socket, text },
                        None => LiveResult::InvalidReply { socket },
                    };
                    self.deliver(shell, stream, result);
                }
            }
            Job::Closed {
                stream,
                socket,
                code,
            } => {
                if self.take_socket(stream, socket) {
                    tracing::debug!("live: socket {socket} closed with {code}");
                    // 1005, 1006 and 1015 mean that the peer sent no code.
                    let code = (!matches!(code, 1005 | 1006 | 1015)).then_some(code);
                    self.deliver(shell, stream, LiveResult::Disconnected { socket, code });
                }
            }
            Job::Bound {
                stream,
                socket,
                bound,
            } => {
                let passed = self.with_socket(stream, socket, |current| match bound {
                    Bound::Dial => !current.opened,
                    Bound::FirstText => !current.texted,
                    Bound::Close => current.failing,
                });
                if passed == Some(true) && self.take_socket(stream, socket) {
                    tracing::debug!("live: socket {socket} passed a bound");
                    self.deliver(
                        shell,
                        stream,
                        LiveResult::Disconnected { socket, code: None },
                    );
                }
            }
            Job::Retry { stream, timer } => {
                let armed = self
                    .streams
                    .borrow()
                    .get(&stream)
                    .is_some_and(|current| current.timer == timer);
                if armed {
                    self.dial(stream);
                }
            }
            Job::Refused { stream, socket } => {
                self.deliver(
                    shell,
                    stream,
                    LiveResult::Disconnected { socket, code: None },
                );
            }
            Job::Unsupported { stream } => {
                self.deliver(shell, stream, LiveResult::Unsupported);
            }
        }
    }

    /// Connects the stream under a new socket number (live duty 1).
    fn dial(&self, stream: u64) {
        let number = self.sockets.get() + 1;
        self.sockets.set(number);
        let Some(url) = self
            .streams
            .borrow()
            .get(&stream)
            .map(|current| current.url.clone())
        else {
            return;
        };
        let Ok(ws) = WebSocket::new(&url) else {
            self.jobs.push(ShellJob::Live(Job::Refused {
                stream,
                socket: number,
            }));
            return;
        };
        ws.set_binary_type(BinaryType::Arraybuffer);
        let post = |jobs: Rc<Mailbox<ShellJob>>, job: Job| jobs.push(ShellJob::Live(job));
        let jobs = self.jobs.clone();
        let open = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            post(
                jobs.clone(),
                Job::Opened {
                    stream,
                    socket: number,
                },
            );
        });
        let jobs = self.jobs.clone();
        let message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            post(
                jobs.clone(),
                Job::Message {
                    stream,
                    socket: number,
                    text: event.data().as_string(),
                },
            );
        });
        let jobs = self.jobs.clone();
        let close = Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
            post(
                jobs.clone(),
                Job::Closed {
                    stream,
                    socket: number,
                    code: event.code(),
                },
            );
        });
        // No `error` handler: `close` follows it and carries the code (live duty 3).
        ws.set_onopen(Some(open.as_ref().unchecked_ref()));
        ws.set_onmessage(Some(message.as_ref().unchecked_ref()));
        ws.set_onclose(Some(close.as_ref().unchecked_ref()));
        let socket = Socket {
            number,
            ws,
            opened: false,
            texted: false,
            failing: false,
            queue: VecDeque::new(),
            _open: open,
            _message: message,
            _close: close,
        };
        let previous = {
            let mut streams = self.streams.borrow_mut();
            let Some(current) = streams.get_mut(&stream) else {
                drop(streams);
                socket.retire();
                return;
            };
            current.socket.replace(socket)
        };
        // A stray older socket is retired without a report: the core retires it on
        // `Opened` of the newer one.
        if let Some(previous) = previous {
            previous.retire();
        }
        tracing::debug!("live: dial socket {number} of stream {stream}");
        self.bound(stream, number, Bound::Dial, DIAL_MS);
    }

    /// Queues the frames on the socket and sends them in order (live duty 5).
    fn write(&self, stream: u64, socket: u64, frames: Vec<String>) {
        let failed = self.with_socket(stream, socket, |current| {
            if current.failing {
                return false;
            }
            current.queue.extend(frames);
            while let Some(frame) = current.queue.pop_front() {
                let sent = current.ws.ready_state() == WebSocket::OPEN
                    && current.ws.send_with_str(&frame).is_ok();
                if !sent {
                    current.failing = true;
                    current.queue.clear();
                    return true;
                }
            }
            false
        });
        if failed == Some(true) {
            tracing::debug!("live: a write on socket {socket} failed");
            self.bound(stream, socket, Bound::Close, CLOSE_WAIT_MS);
        }
    }

    /// Posts `bound` for the socket at the first chance after `ms`.
    fn bound(&self, stream: u64, socket: u64, bound: Bound, ms: u64) {
        let jobs = self.jobs.clone();
        let at = deadline(ms);
        spawn_forever(async move {
            until(at).await;
            jobs.push(ShellJob::Live(Job::Bound {
                stream,
                socket,
                bound,
            }));
        });
    }

    /// Runs `f` on the stream's current socket if it is `socket`.
    fn with_socket<T>(
        &self,
        stream: u64,
        socket: u64,
        f: impl FnOnce(&mut Socket) -> T,
    ) -> Option<T> {
        let mut streams = self.streams.borrow_mut();
        let current = streams.get_mut(&stream)?.socket.as_mut()?;
        (current.number == socket).then(|| f(current))
    }

    /// Retires the stream's current socket if it is `socket`. Its later events are ignored.
    fn take_socket(&self, stream: u64, socket: u64) -> bool {
        let taken = {
            let mut streams = self.streams.borrow_mut();
            streams
                .get_mut(&stream)
                .and_then(|current| current.socket.take_if(|current| current.number == socket))
        };
        taken.map(Socket::retire).is_some()
    }

    /// Delivers a result on the stream's `Open` request, right after the clock (Home
    /// duty 1), then runs the effects that follow, after the borrow ends.
    fn deliver(&self, shell: &Shell, stream: u64, result: LiveResult) {
        if !self.streams.borrow().contains_key(&stream) {
            return;
        }
        shell.clock();
        let effects = {
            let mut streams = self.streams.borrow_mut();
            let Some(current) = streams.get_mut(&stream) else {
                return;
            };
            shell.resolve_only(&mut current.request, result)
        };
        shell.run(effects);
    }
}

/// The page can open a WebSocket.
fn supported() -> bool {
    web_sys::window().is_some_and(|window| {
        js_sys::Reflect::has(&window, &JsValue::from_str("WebSocket")).unwrap_or(false)
    })
}
