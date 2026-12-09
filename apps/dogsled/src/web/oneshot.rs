//! A temporary portal server for one ask.

use std::future::Future;
use std::io::Write as _;
use std::process::ExitCode;
use std::time::Duration;

use tokio::sync::watch;

use crate::cli::Command;
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::shell::Shell;

use super::AppState;

/// Run a one-shot server with the same router and stores as the portal.
pub fn command(shell: &dyn Shell, ledger: &Ledger, command: Command) -> Result<ExitCode> {
    let Command::Ask {
        document,
        questions,
        ..
    } = command
    else {
        return Err(Error::Invalid("expected ask".to_owned()));
    };
    let questions = questions.as_deref().map(crate::questions_arg).transpose()?;
    let input = crate::asks::Input::exactly_one(document.as_deref(), questions)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(run(ledger, |state| async move {
        ask(&state, shell, input, |url| eprintln!("{url}")).await
    }))
}

/// Serve the portal until `work` returns.
async fn run<Work>(ledger: &Ledger, work: impl FnOnce(AppState) -> Work) -> Result<ExitCode>
where
    Work: Future<Output = Result<ExitCode>>,
{
    let (sender, receiver) = watch::channel(super::PortalState::default());
    let (listener, mut state) = super::listen(ledger, 0, receiver).await?;
    state.standalone_interactive = true;
    let _reader = super::spawn_reader(ledger.clone(), sender, state.stop.clone());
    let server_state = state.clone();
    let mut server = tokio::spawn(async move {
        super::serve_until(listener, server_state, std::future::pending()).await
    });
    let result = tokio::select! {
        result = work(state.clone()) => result,
        result = &mut server => {
            match result {
                Ok(result) => result?,
                Err(error) => return Err(Error::Invalid(format!("the temporary portal failed: {error}"))),
            }
            return Err(Error::Invalid("the temporary portal stopped before an answer".to_owned()));
        }
    };
    server.abort();
    let _ = server.await;
    result
}

/// The temporary page uses the same ask and outcome as an ordinary `end_turn` call.
async fn ask(
    state: &AppState,
    shell: &dyn Shell,
    input: crate::asks::Input<'_>,
    report_url: impl FnOnce(String),
) -> Result<ExitCode> {
    use dogsled_contract::agents::EndTurnKind;
    let pane = crate::inbox::own_pane(None)?;
    let receipt = crate::done::end_turn(
        &state.web,
        shell,
        Ok(pane.clone()),
        EndTurnKind::Ask,
        "Asked for an outcome.",
        Some(input),
        crate::ledger::now_ms(),
    )?;
    let id = receipt
        .ask
        .ok_or_else(|| Error::Invalid("no ask was recorded".into()))?;
    let mut report_url = Some(report_url);
    let shutdown = super::shutdown();
    tokio::pin!(shutdown);
    loop {
        let web = state.web.clone();
        let looking_for = id.clone();
        let ask = tokio::task::spawn_blocking(move || {
            crate::store::read(&web, |tx| crate::web_store::asks::get(tx, &looking_for))
        })
        .await
        .map_err(|error| Error::Invalid(error.to_string()))??
        .ok_or_else(|| Error::Invalid("the ask is not there".into()))?
        .ask;
        if let Some(outcome) = ask.outcome {
            print_json(&outcome)?;
            return Ok(ExitCode::SUCCESS);
        }
        if ask.is_closed() {
            eprintln!("the ask was closed without an outcome");
            return Ok(ExitCode::from(2));
        }
        if let Some(report) = report_url.take() {
            let pane = query_value(&pane);
            let url = format!(
                "http://127.0.0.1:{}/?ask={id}&pane={pane}&host=local",
                state.port
            );
            report(url);
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(250)) => {}
            () = state.stop.cancelled() => return Err(Error::Invalid("the temporary portal stopped".into())),
            () = &mut shutdown => return Err(Error::Invalid("the ask was interrupted".into())),
        }
    }
}

fn print_json(value: &impl serde::Serialize) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    serde_json::to_writer(&mut stdout, value)?;
    writeln!(stdout)?;
    stdout.flush()?;
    Ok(())
}

/// Encode an arbitrary pane name as a query value, not URL syntax.
fn query_value(value: &str) -> String {
    use std::fmt::Write as _;
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;
    use tokio::sync::mpsc;

    async fn fixture() -> Result<(Ledger, tokio::net::TcpListener, AppState)> {
        let ledger = Ledger::temporary();
        let (_sender, receiver) = watch::channel(super::super::PortalState::default());
        let (listener, state) = super::super::listen(&ledger, 0, receiver).await?;
        assert_eq!(listener.local_addr()?.port(), state.port);
        assert_ne!(state.port, 0);
        Ok((ledger, listener, state))
    }

    /// Reach the actual listener without introducing a production HTTP client.
    async fn post(port: u16, path: String, body: &str, origin: u16) -> Result<String> {
        let body = body.to_owned();
        tokio::task::spawn_blocking(move || -> Result<String> {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
            stream.set_read_timeout(Some(crate::test_support::WAIT_DEADLINE))?;
            write!(stream, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())?;
            let mut response = String::new();
            stream.read_to_string(&mut response)?;
            Ok(response)
        }).await.map_err(|error| Error::Invalid(error.to_string()))?
    }

    /// The serving process stamps its own release on what it streams.
    fn stamped(
        snapshot: Option<dogsled_contract::PortalSnapshot>,
    ) -> Option<dogsled_contract::PortalSnapshot> {
        snapshot.map(|mut snapshot| {
            env!("CARGO_PKG_VERSION").clone_into(&mut snapshot.dogsled);
            snapshot
        })
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn temporary_portal_receives_publication_updates() -> Result<()> {
        let ledger = Ledger::temporary();
        let mut publisher = crate::observation::Publisher::new()?;
        let mut board = super::super::board::view(
            &crate::board::Board {
                hosts: vec![],
                rows: vec![],
            },
            &[],
            &[],
            7,
        );
        let agents: Vec<dogsled_contract::agents::AgentView> =
            serde_json::from_value(serde_json::json!([
                {"host": "local", "pane": "pane", "state": "idle"}
            ]))?;
        let initial = super::super::test_support::publish(
            &mut publisher,
            &ledger,
            board.clone(),
            agents.clone(),
        )?;
        let mut ipc = crate::observation::ipc::Server::new(&ledger.dir)?;
        ipc.bind(publisher.subscribe())?;
        let (report_port, port) = tokio::sync::oneshot::channel();
        let (finish, finished) = tokio::sync::oneshot::channel::<()>();
        let work = |state: AppState| async move {
            report_port.send(state.port).expect("report the port");
            finished.await.expect("the test finishes the work");
            Ok(ExitCode::SUCCESS)
        };
        let (events, mut snapshots) = mpsc::unbounded_channel();
        let verify = async {
            let port = port.await.expect("temporary portal port");
            let client = tokio::spawn(async move {
                use super::super::live::tests as live;
                use dogsled_contract::live::ServerFrame;
                let mut socket = live::connect(port, &format!("http://localhost:{port}"))
                    .await
                    .unwrap();
                while let Some(frame) = live::read(&mut socket).await {
                    if let ServerFrame::Portal {
                        event: dogsled_contract::PortalEvent::Snapshot(snapshot),
                    } = frame
                    {
                        events.send(*snapshot).expect("report publication");
                    }
                }
            });
            let first = tokio::time::timeout(crate::test_support::WAIT_DEADLINE, snapshots.recv())
                .await
                .expect("initial publication")
                .expect("stream open");
            assert_eq!(Some(first), stamped(initial.snapshot));
            board.generated_ms = 8;
            let changed =
                super::super::test_support::publish(&mut publisher, &ledger, board, agents)?;
            let second = tokio::time::timeout(crate::test_support::WAIT_DEADLINE, snapshots.recv())
                .await
                .expect("replacement publication")
                .expect("stream open");
            assert_eq!(second.revision, 2);
            assert_eq!(Some(second), stamped(changed.snapshot));
            finish.send(()).expect("the work waits");
            Ok::<_, Error>(client)
        };
        let (outcome, client) = tokio::join!(run(&ledger, work), verify);
        assert_eq!(outcome?, ExitCode::SUCCESS);
        client?.await.expect("temporary portal closes its stream");
        drop(ipc);
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn refused_post_with_a_large_body_returns_403_without_a_reset() -> Result<()> {
        let (ledger, listener, state) = fixture().await?;
        let app = super::super::router(state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        // Exceed one TCP segment and Hyper's initial read buffer, but stay below the body limit.
        let body = format!(
            r#"{{"revision":1,"kind":"approve","padding":"{}"}}"#,
            "x".repeat(128 * 1024)
        );
        let path = "/api/hosts/local/asks/missing/outcome".to_owned();
        let response = post(state.port, path, &body, 0).await;
        server.abort();
        let _ = server.await;
        let response = response?;
        assert!(response.starts_with("HTTP/1.1 403"), "{response}");
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }
}
