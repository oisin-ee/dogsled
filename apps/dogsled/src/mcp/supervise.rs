//! Own the harness connection. Only the child that implements the tools changes on update.

use crate::shell::System;
use crate::update::{Executable, Successor};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::io::{self, BufRead, BufReader, Write};
use std::process::{ChildStdin, Stdio};
use std::sync::mpsc::{SyncSender, sync_channel};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Peer {
    Client,
    Worker(u32),
}

type Event = (Peer, Option<String>);

fn read_lines(input: impl BufRead, peer: Peer, tx: &SyncSender<Event>) {
    for line in input.lines().map_while(Result::ok) {
        if tx.send((peer, Some(line))).is_err() {
            return;
        }
    }
    let _ = tx.send((peer, None));
}

/// Keep the exact messages, including the client's capabilities and protocol version.
#[derive(Default)]
struct Handshake {
    init: Option<(Value, String)>,
    ready: Option<String>,
    accepted: bool,
}

struct Worker {
    peer: Peer,
    stdin: ChildStdin,
}

impl Worker {
    fn start(target: &Successor, events: SyncSender<Event>) -> io::Result<Self> {
        let mut child = target
            .command(std::env::args_os().skip(1).chain(Some("--worker".into())))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let peer = Peer::Worker(child.id());
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no worker stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no worker stdout"))?;
        std::thread::spawn(move || {
            read_lines(BufReader::new(stdout), peer, &events);
            let _ = child.wait();
        });
        Ok(Self { peer, stdin })
    }
}

struct Session<'a> {
    events: SyncSender<Event>,
    client: io::StdoutLock<'a>,
    shell: System,
    executable: Executable,
    worker: Option<Worker>,
    upgrade: Option<Successor>,
    handshake: Handshake,
    replay: bool,
    changed: bool,
    outstanding: HashSet<Value>,
    awaiting_client: HashSet<Value>,
    waiting: VecDeque<String>,
}

impl Session<'_> {
    fn fail(&mut self, id: &Value, message: &str) -> io::Result<()> {
        writeln!(
            self.client,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":message}})
        )
    }

    fn disconnected(&mut self, reason: &str) -> io::Result<()> {
        self.worker = None;
        if self.replay {
            // Fail the call waiting for this handshake; never retry a broken replay in a loop.
            self.replay = false;
            if let Some(line) = self.waiting.pop_front()
                && let Some(id) = parse(&line).get("id")
            {
                self.fail(id, reason)?;
            }
        } else if !self.handshake.accepted {
            self.handshake = Handshake::default();
        }
        self.awaiting_client.clear();
        for id in std::mem::take(&mut self.outstanding) {
            self.fail(&id, reason)?;
        }
        Ok(())
    }

    /// A failed pipe write might have delivered the request. Report it; do not retry it.
    fn send(&mut self, line: &str) -> io::Result<()> {
        if let Some(worker) = &mut self.worker
            && let Err(error) = writeln!(worker.stdin, "{line}")
        {
            self.disconnected(&format!("MCP worker write failed: {error}"))?;
        }
        Ok(())
    }

    fn client_line(&mut self, line: String) -> io::Result<()> {
        let msg = parse(&line);
        // A draining worker can still need a response or a cancellation to finish a call.
        if is_response(&msg) {
            self.awaiting_client.remove(&msg["id"]);
            return self.send(&line);
        }
        if self.cancel(&msg) {
            return self.send(&line);
        }
        self.waiting.push_back(line);
        Ok(())
    }

    // A cancelled request need not receive a response. Do not wait for it on handoff.
    fn cancel(&mut self, msg: &Value) -> bool {
        msg["method"] == "notifications/cancelled"
            && self.outstanding.remove(&msg["params"]["requestId"])
    }

    fn tools_changed(&mut self) -> io::Result<()> {
        if self.changed && self.worker.is_some() && self.handshake.ready.is_some() {
            writeln!(
                self.client,
                r#"{{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}}"#
            )?;
            self.changed = false;
        }
        Ok(())
    }

    fn worker_line(&mut self, line: &str) -> io::Result<()> {
        let mut msg = parse(line);
        if is_response(&msg) {
            let id = &msg["id"];
            let init = self
                .handshake
                .init
                .as_ref()
                .is_some_and(|(init, _)| init == id);
            if self.replay && init {
                if msg.get("error").is_some() {
                    return self.disconnected("MCP worker rejected the saved initialize request");
                }
                if let Some(ready) = self.handshake.ready.clone() {
                    self.send(&ready)?;
                }
                self.replay = false;
                return self.tools_changed();
            }
            self.outstanding.remove(id);
            if init && !self.handshake.accepted {
                if msg.get("result").is_some() {
                    self.handshake.accepted = true;
                    msg["result"]["capabilities"]["tools"]["listChanged"] = true.into();
                    return writeln!(self.client, "{msg}");
                }
                self.handshake = Handshake::default();
            }
        } else if let Some(id) = msg.get("id") {
            self.awaiting_client.insert(id.clone());
        } else if msg["method"] == "notifications/cancelled" {
            self.awaiting_client.remove(&msg["params"]["requestId"]);
        }
        writeln!(self.client, "{line}")
    }

    /// Forward in arrival order, except for control traffic needed to drain the old worker.
    fn forward_waiting(&mut self) -> io::Result<()> {
        while !self.replay {
            let Some(line) = self.waiting.pop_front() else {
                break;
            };
            let msg = parse(&line);
            let id = msg.get("id").filter(|_| msg.get("method").is_some());
            if id.is_some() && self.upgrade.is_none() {
                self.upgrade = self.executable.successor(&self.shell);
            }
            if self.upgrade.is_some()
                && !(self.outstanding.is_empty() && self.awaiting_client.is_empty())
            {
                self.waiting.push_front(line);
                break;
            }
            if let Some(next) = self.upgrade.take() {
                self.worker = None; // Close stdin; blocking tool work may finish in the old process.
                self.executable = next.executable();
                self.changed = self.handshake.accepted;
            }
            if self.worker.is_none() {
                let Some(id) = id else {
                    if msg["method"] == "notifications/initialized" {
                        self.handshake.ready = Some(line);
                    }
                    continue;
                };
                match Worker::start(self.executable.installation(), self.events.clone()) {
                    Ok(worker) => self.worker = Some(worker),
                    Err(error) => {
                        self.fail(id, &format!("Cannot start MCP worker: {error}"))?;
                        continue;
                    }
                }
                if let Some((_, init)) = self.handshake.init.clone() {
                    self.waiting.push_front(line);
                    self.replay = true;
                    self.send(&init)?;
                    continue;
                }
            }
            if let Some(id) = id {
                self.outstanding.insert(id.clone());
                if msg["method"] == "initialize" {
                    self.handshake = Handshake {
                        init: Some((id.clone(), line.clone())),
                        ..Handshake::default()
                    };
                }
            } else if msg["method"] == "notifications/initialized" {
                self.handshake.ready = Some(line.clone());
            } else {
                self.cancel(&msg);
            }
            self.send(&line)?;
            self.tools_changed()?;
        }
        Ok(())
    }
}

fn parse(line: &str) -> Value {
    // Only inspect fields needed for routing. Leave protocol validation to the worker.
    serde_json::from_str(line).unwrap_or_default()
}

fn is_response(msg: &Value) -> bool {
    msg.get("id").is_some() && (msg.get("result").is_some() || msg.get("error").is_some())
}

pub(crate) fn run() -> io::Result<()> {
    let (events, rx) = sync_channel(16);
    let input = events.clone();
    std::thread::spawn(move || read_lines(io::stdin().lock(), Peer::Client, &input));
    let executable = Executable::started();
    let worker = Worker::start(executable.installation(), events.clone())?;
    let mut session = Session {
        events,
        client: io::stdout().lock(),
        shell: System::default(),
        executable,
        worker: Some(worker),
        upgrade: None,
        handshake: Handshake::default(),
        replay: false,
        changed: false,
        outstanding: HashSet::new(),
        awaiting_client: HashSet::new(),
        waiting: VecDeque::new(),
    };
    for (peer, line) in rx {
        match (peer, line) {
            (Peer::Client, None) => break,
            (Peer::Client, Some(line)) => session.client_line(line)?,
            _ if !session.worker.as_ref().is_some_and(|w| w.peer == peer) => continue,
            (_, Some(line)) => session.worker_line(&line)?,
            (_, None) => session.disconnected("MCP worker closed its output")?,
        }
        session.forward_waiting()?;
    }
    Ok(())
}
