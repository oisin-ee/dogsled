//! Temporary portal servers for one ask, interview, or plan review.

use std::io::Write as _;
use std::process::ExitCode;
use std::time::Duration;

use dogsled_contract::questions::AskBody;
use dogsled_contract::reviews::{DecisionEvent, SubmitBody};
use tokio::sync::watch;

use crate::cli::Command;
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::shell::Shell;

use super::{AppState, reviews, store::Poll};

/// Run a one-shot server with the same router and stores as the portal.
pub fn command(shell: &dyn Shell, ledger: &Ledger, command: Command) -> Result<ExitCode> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(run(shell, ledger, command, |url| eprintln!("{url}")))
}

async fn run(
    shell: &dyn Shell,
    ledger: &Ledger,
    command: Command,
    report_url: impl FnOnce(String),
) -> Result<ExitCode> {
    let (sender, receiver) = watch::channel(super::PortalState::default());
    let (listener, mut state) = super::listen(ledger, 0, receiver).await?;
    state.standalone_interactive = true;
    let _reader = super::spawn_reader(ledger.clone(), sender, state.stop.clone());
    let server_state = state.clone();
    let mut server = tokio::spawn(async move {
        super::serve_until(listener, server_state, std::future::pending()).await
    });
    let work = async {
        match command {
            Command::Ask {
                document,
                questions,
                ..
            } => {
                let questions = questions.as_deref().map(crate::questions_arg).transpose()?;
                let input = crate::asks::Input::exactly_one(document.as_deref(), questions)?;
                ask(&state, shell, input, report_url).await
            }
            Command::Interview {
                file,
                pane,
                session,
                cwd,
                timeout,
            } => {
                let body = AskBody {
                    questions: serde_json::from_slice(&std::fs::read(file)?)?,
                    pane,
                    session,
                    cwd: match cwd {
                        Some(cwd) => cwd,
                        None => std::env::current_dir()?.to_string_lossy().into_owned(),
                    },
                };
                if let Some(answers) = interview(
                    &state,
                    report_url,
                    body,
                    (timeout != 0).then(|| Duration::from_secs(timeout)),
                )
                .await?
                {
                    print_json(&answers)?;
                    Ok(ExitCode::SUCCESS)
                } else {
                    eprintln!("the interview timed out or was withdrawn");
                    Ok(ExitCode::from(2))
                }
            }
            Command::Review {
                file,
                pane,
                session,
                cwd,
            } => {
                let file = if file.is_absolute() {
                    file
                } else {
                    std::path::Path::new(&cwd).join(file)
                };
                let body = SubmitBody {
                    path: file.to_string_lossy().into_owned(),
                    content: std::fs::read_to_string(file)?,
                    pane,
                    session,
                    cwd,
                };
                let event = review(&state, shell, body, report_url).await?;
                // Flush before acknowledging: a failed stdout write must leave the decision pending.
                print_json(&event)?;
                reviews::acknowledge(&state.web, event.review_id).await?;
                Ok(ExitCode::SUCCESS)
            }
            _ => Err(Error::Invalid(
                "expected ask, interview, or review".to_owned(),
            )),
        }
    };
    let result = tokio::select! {
        result = work => result,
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

/// Create and wait through the question store used by the HTTP routes.
async fn interview(
    state: &AppState,
    report_url: impl FnOnce(String),
    body: AskBody,
    timeout: Option<Duration>,
) -> Result<Option<serde_json::Value>> {
    let pane = query_value(&body.pane);
    let Some(id) = state.questions.create_interactive(body).await? else {
        return Ok(Some(serde_json::json!({ "released": true })));
    };
    let url = format!(
        "http://127.0.0.1:{}/?question={id}&pane={pane}&host=local",
        state.port
    );
    report_url(url);
    let wait = async {
        loop {
            // A zero CLI timeout leaves the interview open until it has an answer.
            let limit = timeout.unwrap_or(Duration::from_secs(60));
            let answer = state.questions.wait(&id, limit).await?;
            if timeout.is_some() || answer != Poll::Timeout {
                return Ok::<_, Error>(answer);
            }
        }
    };
    let answer = tokio::select! {
        answer = wait => answer?,
        () = super::shutdown() => Poll::Gone,
    };
    match answer {
        Poll::Answered(answers) => Ok(Some(serde_json::to_value(answers)?)),
        Poll::Released => Ok(Some(serde_json::json!({ "id": id, "released": true }))),
        Poll::Dismissed => Ok(Some(serde_json::to_value(
            dogsled_contract::questions::Dismissed {
                id,
                dismissed: true,
            },
        )?)),
        Poll::Timeout | Poll::Gone => {
            state.questions.withdraw(&id).await?;
            Ok(None)
        }
    }
}

/// Submit and wait through the review store used by the HTTP routes.
async fn review(
    state: &AppState,
    shell: &dyn Shell,
    body: SubmitBody,
    report_url: impl FnOnce(String),
) -> Result<DecisionEvent> {
    let session = body.session.clone();
    let pane = query_value(&body.pane);
    let submitted = reviews::submit_plan(&state.web, shell, &body)?;
    let url = format!(
        "http://127.0.0.1:{}/?review={}&pane={pane}&host=local",
        state.port, submitted.id
    );
    report_url(url);
    tokio::select! {
        event = reviews::wait_for_decision(&state.web, session, &submitted.id) => event,
        () = super::shutdown() => Err(Error::Invalid("the review was aborted".to_owned())),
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
    use crate::shell::System;
    use std::io::Read as _;
    use tokio::sync::mpsc;

    fn links() -> (impl FnOnce(String), tokio::sync::oneshot::Receiver<String>) {
        let (send, receive) = tokio::sync::oneshot::channel();
        (|url| send.send(url).expect("report the CLI link"), receive)
    }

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

    fn ask() -> Result<AskBody> {
        Ok(serde_json::from_value(serde_json::json!({
            "questions": {"questions": [{"id": "q1", "type": "text", "question": "Which?"}]},
            "pane": "pane & name", "session": "session", "cwd": "/repo"
        }))?)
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
        let file = ledger.dir.join("interview.json");
        std::fs::write(&file, serde_json::to_vec(&ask()?.questions)?)?;
        let command = Command::Interview {
            file,
            pane: "pane".into(),
            session: "session".into(),
            cwd: Some("/repo".into()),
            timeout: 30,
        };
        let (report_url, link) = links();
        let (events, mut snapshots) = mpsc::unbounded_channel();
        let verify = async {
            let url = link.await.expect("temporary portal URL");
            let port: u16 = url
                .split("127.0.0.1:")
                .nth(1)
                .expect("URL host")
                .split('/')
                .next()
                .expect("URL port")
                .parse()
                .expect("port number");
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
            assert_eq!(second.inbox.as_ref().expect("published inbox").count, 1);
            assert_eq!(Some(second), stamped(changed.snapshot));
            let pending = super::super::store::pending(&ledger)?;
            let response = post(
                port,
                format!("/api/questions/{}/answer", pending[0].id),
                r#"{"responses":[]}"#,
                port,
            )
            .await?;
            assert!(response.starts_with("HTTP/1.1 200"), "{response}");
            Ok::<_, Error>(client)
        };
        let shell = System::default();
        let (outcome, client) = tokio::join!(run(&shell, &ledger, command, report_url), verify);
        assert_eq!(outcome?, ExitCode::SUCCESS);
        client?.await.expect("temporary portal closes its stream");
        drop(ipc);
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn interview_returns_the_answer_posted_to_the_random_port() -> Result<()> {
        let (ledger, listener, state) = fixture().await?;
        let app = super::super::router(state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        let (report_url, link) = links();
        let work = interview(
            &state,
            report_url,
            ask()?,
            Some(crate::test_support::WAIT_DEADLINE),
        );
        let answer = async {
            let url = link.await.expect("interview URL");
            assert!(url.ends_with("&pane=pane%20%26%20name&host=local"));
            let pending = state.questions.list().await?;
            let question = pending
                .first()
                .ok_or_else(|| Error::Invalid("no question".to_owned()))?;
            let path = format!("/api/questions/{}/answer", question.id);
            // The actual listener port is the only origin allowed to answer.
            let refused = post(state.port, path.clone(), r#"{"responses":[]}"#, 0).await?;
            assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
            let response = post(
                state.port,
                path,
                r#"{"responses":[{"id":"q1","value":"B"}]}"#,
                state.port,
            )
            .await?;
            assert!(response.starts_with("HTTP/1.1 200"), "{response}");
            Ok::<(), Error>(())
        };
        let (answers, posted) = tokio::join!(work, answer);
        server.abort();
        let _ = server.await;
        posted?;
        let answers = answers?.ok_or_else(|| Error::Invalid("no answer".to_owned()))?;
        assert_eq!(answers["responses"][0]["value"], "B");
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn refused_post_with_a_large_body_returns_403_without_a_reset() -> Result<()> {
        let (ledger, listener, state) = fixture().await?;
        let app = super::super::router(state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        let id = state.questions.create(ask()?).await?;
        // Exceed one TCP segment and Hyper's initial read buffer, but stay below the body limit.
        let body = format!(
            r#"{{"responses":[],"padding":"{}"}}"#,
            "x".repeat(128 * 1024)
        );
        let response = post(state.port, format!("/api/questions/{id}/answer"), &body, 0).await;
        server.abort();
        let _ = server.await;
        let response = response?;
        assert!(response.starts_with("HTTP/1.1 403"), "{response}");
        assert_eq!(state.questions.list().await?.len(), 1);
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn interview_timeout_withdraws_the_question() -> Result<()> {
        let (ledger, _listener, state) = fixture().await?;
        assert!(
            interview(&state, |_| {}, ask()?, Some(Duration::ZERO))
                .await?
                .is_none()
        );
        assert_eq!(state.questions.list().await?, []);
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn review_returns_and_acknowledges_the_decision_posted_to_the_router() -> Result<()> {
        let (ledger, listener, state) = fixture().await?;
        let app = super::super::router(state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        let (report_url, link) = links();
        let body = SubmitBody {
            path: "/repo/plan.md".to_owned(),
            content: "# Plan".to_owned(),
            pane: "pane".to_owned(),
            session: "session".to_owned(),
            cwd: "/repo".to_owned(),
        };
        let shell = System::default();
        let work = review(&state, &shell, body, report_url);
        let decide = async {
            let url = link.await.expect("review URL");
            let (_, query) = url
                .split_once("?review=")
                .ok_or_else(|| Error::Invalid("no review link".to_owned()))?;
            let id = query
                .split('&')
                .next()
                .ok_or_else(|| Error::Invalid("no review id".into()))?;
            assert!(url.ends_with("&pane=pane&host=local"));
            let response = post(
                state.port,
                format!("/api/reviews/{id}/approve"),
                r#"{"notes":"Proceed."}"#,
                state.port,
            )
            .await?;
            assert!(response.starts_with("HTTP/1.1 200"), "{response}");
            Ok::<(), Error>(())
        };
        let (decision, posted) = tokio::join!(work, decide);
        server.abort();
        let _ = server.await;
        posted?;
        let decision = decision?;
        assert_eq!(decision.message, "Proceed.");
        assert_eq!(decision.plan_content, "# Plan");
        assert_eq!(serde_json::to_value(&decision)?["decision"], "approved");
        assert_eq!(
            reviews::acknowledge(&state.web, decision.review_id).await?,
            Some(true)
        );
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }
}
