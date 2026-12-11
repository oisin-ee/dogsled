//! Read the inbox from the same observation publication as the portal.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{
    Json, Router,
    routing::{get, post},
};
use dogsled_contract::inbox::{InboxView, NeedDismissal};

use crate::web_store::dismissals;

#[cfg(test)]
pub(crate) use crate::observation::project::inbox::view;

use super::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/inbox", get(list))
        .route("/api/inbox/dismissals", post(dismiss))
}

async fn list(State(state): State<AppState>) -> Response {
    state.projection(|snapshot| snapshot.inbox.clone())
}

async fn dismiss(State(state): State<AppState>, Json(body): Json<NeedDismissal>) -> Response {
    if !dismissals::dismissible(&body) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "dismissal needs a Blocked or Idle occurrence"})),
        )
            .into_response();
    }
    let error =
        match tokio::task::spawn_blocking(move || dismissals::acknowledge(&state.web, &body)).await
        {
            Ok(Ok(())) => return StatusCode::NO_CONTENT.into_response(),
            Ok(Err(error)) => error.to_string(),
            Err(error) => error.to_string(),
        };
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({"error": error})),
    )
        .into_response()
}

type Projection = Result<InboxView, String>;
type Sender = tokio::sync::watch::Sender<Option<Projection>>;

/// Fan out changes from the portal watch without sending duplicate inbox frames.
#[derive(Debug, Clone, Default)]
pub(super) struct LiveInbox(std::sync::Arc<std::sync::Mutex<Option<Sender>>>);

impl LiveInbox {
    pub(super) fn subscribe(
        &self,
        state: &AppState,
    ) -> tokio::sync::watch::Receiver<Option<Projection>> {
        let mut cached = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(sender) = cached.as_ref().filter(|sender| sender.receiver_count() > 0) {
            return sender.subscribe();
        }
        let (sender, receiver) = tokio::sync::watch::channel(None);
        *cached = Some(sender.clone());
        let state = state.clone();
        tokio::spawn(async move {
            let mut portal = state.portal.clone();
            loop {
                let current = portal.borrow_and_update().clone();
                let result = projected(&current);
                sender.send_if_modified(|previous| {
                    if previous.as_ref() == Some(&result) {
                        return false;
                    }
                    *previous = Some(result);
                    true
                });
                tokio::select! {
                    () = state.stop.cancelled() => break,
                    () = sender.closed() => break,
                    changed = portal.changed() => if changed.is_err() { break; },
                }
            }
        });
        receiver
    }
}

fn projected(current: &super::PortalState) -> Projection {
    if let Some(error) = &current.error {
        return Err(error.clone());
    }
    current
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.inbox.clone())
        .ok_or_else(|| "inbox unavailable".to_owned())
}

/// Select the owning serve's publication, including an explicit unavailable result.
pub(super) async fn published(
    client: crate::observation::ipc::Client,
) -> crate::error::Result<InboxView> {
    let published = tokio::task::spawn_blocking(move || {
        client.current(&crate::observation::ipc::Select::views(["portal"]))
    })
    .await
    .map_err(|error| crate::error::Error::Invalid(error.to_string()))??;
    let snapshot: dogsled_contract::PortalSnapshot =
        crate::observation::read::view(&published, "portal")?;
    let mut inbox = snapshot
        .inbox
        .ok_or_else(|| crate::error::Error::Invalid("inbox observation unavailable".into()))?;
    // Old origins still request this host's inbox through the peer operation.
    inbox.items.retain(|item| item.host == crate::hosts::LOCAL);
    inbox.gaps.retain(|gap| gap.host == crate::hosts::LOCAL);
    if !inbox.gaps.is_empty() {
        return Err(crate::error::Error::Invalid(
            "inbox observation unavailable".into(),
        ));
    }
    inbox.count = inbox.items.len();
    Ok(inbox)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Result;
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use dogsled_contract::BoardView;
    use dogsled_contract::agents::{AgentView, BlockedPrompt};
    use dogsled_contract::asks::AskSummary;
    use dogsled_contract::inbox::InboxKind;
    use serde_json::json;
    use tower::ServiceExt;

    fn board() -> Result<BoardView> {
        Ok(serde_json::from_value(json!({
            "hosts": [], "generated_ms": 1,
            "repos": [{"repository": "github.com/owner/repo", "todos": [], "rows": [{
                "group": "running", "kind": "agent", "id": "child", "name": "worker",
                "what": "pi", "host": "local", "pane": "worker-pane", "owner_pane": "owner",
                "title": "Implement inbox", "state": "idle", "activity": "", "age_ms": 10,
                "repository": "github.com/owner/repo", "unseen": true
            }]}]
        }))?)
    }

    /// An open ask from `worker-pane`: a plan with no questions, or one open question.
    fn ask(id: &str, plan: bool) -> AskSummary {
        AskSummary {
            host: "local".into(),
            id: id.into(),
            pane: "worker-pane".into(),
            session: "session".into(),
            path: plan.then(|| "plans/change.md".into()),
            title: id.into(),
            revision: 3,
            questions: usize::from(!plan),
            open: usize::from(!plan),
            notes: 0,
            outcome: None,
            withdrawn_ms: None,
            dismissed_ms: None,
            updated_ms: 5,
        }
    }

    fn agent(host: &str, pane: &str, state: &str) -> AgentView {
        AgentView {
            host: host.into(),
            pane: pane.into(),
            model: None,
            effort: None,
            branch: None,
            said: None,
            name: Some("worker".into()),
            title: None,
            agent: None,
            state: state.into(),
            cwd: None,
            repository: None,
            blocked: None,
            reply: None,
            launch: None,
            autonomous: None,
            decisions: None,
            ending: None,
            restart: None,
        }
    }

    #[test]
    fn requests_require_a_present_local_owner_not_a_retained_row_or_peer() -> Result<()> {
        let mut board = board()?;
        let row = &mut board.repos[0].rows[0];
        row.state = "closed".into();
        row.unseen = false;
        for agents in [vec![], vec![agent("peer", "worker-pane", "idle")]] {
            let inbox = view(&board, &[ask("plan", true)], &agents, 20);
            assert_eq!(inbox.count, 0);
            assert_eq!(inbox.items, []);
        }
        // Leads have no retained worker row to remove.
        board.repos.clear();
        let mut lead = ask("plan", true);
        lead.pane = "lead-pane".into();
        assert_eq!(view(&board, &[lead], &[], 20).count, 0);
        Ok(())
    }

    #[test]
    fn present_owners_keep_asks_with_their_revision_and_open_questions() -> Result<()> {
        let mut board = board()?;
        board.repos.clear();
        for state in ["idle", "stopped", "blocked", "waiting", "asking", "done"] {
            let inbox = view(
                &board,
                &[ask("plan", true), ask("form", false)],
                &[agent("local", "worker-pane", state)],
                20,
            );
            assert_eq!(inbox.count, 2, "{state}");
            let items: Vec<_> = inbox
                .items
                .iter()
                .map(|item| {
                    (
                        item.kind,
                        item.revision,
                        item.questions,
                        item.plan,
                        item.age_ms,
                    )
                })
                .collect();
            assert_eq!(
                items,
                [
                    (InboxKind::Ask, 3, 0, true, 15),
                    (InboxKind::Ask, 3, 1, false, 15)
                ]
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn live_socket_publishes_inbox_changes_and_stops_on_shutdown() -> Result<()> {
        use super::super::live::tests as live;
        let ledger = crate::ledger::Ledger::temporary();
        let mut board = board()?;
        board.repos.clear();
        let mut publisher = crate::observation::Publisher::new()?;
        let (sender, receiver) = tokio::sync::watch::channel(super::super::test_support::publish(
            &mut publisher,
            &ledger,
            board.clone(),
            vec![],
        )?);
        let state = AppState::new(
            receiver,
            7465,
            None,
            super::super::guard::Token::new("token".into()),
            ledger.clone(),
        );
        let server = live::Server::start(&state).await;
        let mut stream = server.connect().await;
        let initial = next_inbox(&mut stream).await;
        assert_eq!(initial.count, 0);
        let mut entry =
            crate::web_store::asks::fixture::open(&ledger, "form", "worker-pane", None, false)?;
        let id = entry.ask.id.clone();
        sender.send_replace(super::super::test_support::publish(
            &mut publisher,
            &ledger,
            board.clone(),
            vec![agent("local", "worker-pane", "idle")],
        )?);
        let changed = next_inbox(&mut stream).await;
        assert_eq!(changed.count, 1);
        assert_eq!(changed.items[0].id, id);
        entry.ask.dismissed_ms = Some(6);
        crate::store::write(&ledger, |tx| crate::web_store::asks::put(tx, &entry))?;
        sender.send_replace(super::super::test_support::publish(
            &mut publisher,
            &ledger,
            board,
            vec![agent("local", "worker-pane", "idle")],
        )?);
        let answered = next_inbox(&mut stream).await;
        assert_eq!(answered.count, 0);
        state.stop.cancel();
        tokio::time::timeout(crate::test_support::WAIT_DEADLINE, async {
            while live::read(&mut stream).await.is_some() {}
        })
        .await
        .expect("socket closes on shutdown");
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }

    async fn next_inbox(socket: &mut super::super::live::tests::Socket) -> InboxView {
        super::super::live::tests::next(socket, |frame| match frame {
            dogsled_contract::live::ServerFrame::Inbox { result } => {
                Some(result.expect("available inbox"))
            }
            _ => None,
        })
        .await
    }

    async fn next_snapshot(
        socket: &mut super::super::live::tests::Socket,
    ) -> dogsled_contract::PortalSnapshot {
        super::super::live::tests::next(socket, |frame| match frame {
            dogsled_contract::live::ServerFrame::Portal {
                event: dogsled_contract::PortalEvent::Snapshot(snapshot),
            } => Some(*snapshot),
            _ => None,
        })
        .await
    }

    #[tokio::test]
    async fn closed_owner_publication_removes_requests_from_get_and_open_stream() -> Result<()> {
        let ledger = crate::ledger::Ledger::temporary();
        let plan = crate::web_store::asks::fixture::open(
            &ledger,
            "plan",
            "worker-pane",
            Some("plans/change.md"),
            false,
        )?;
        let form =
            crate::web_store::asks::fixture::open(&ledger, "form", "worker-pane", None, false)?;
        let mut publisher = crate::observation::Publisher::new()?;
        let (sender, receiver) = tokio::sync::watch::channel(super::super::PortalState::default());
        let state = AppState::new(
            receiver,
            7465,
            None,
            super::super::guard::Token::new("token".into()),
            ledger.clone(),
        );
        let pending = crate::web_store::asks::pending(&ledger)?;
        let mut board = board()?;
        board.repos[0].rows[0].unseen = false;
        sender.send_replace(super::super::test_support::publish(
            &mut publisher,
            &ledger,
            board.clone(),
            vec![agent("local", "worker-pane", "stopped")],
        )?);
        let initial = served_inbox(&state).await?;
        assert_eq!(initial.count, 2);
        // Asks of the same time sort by ID.
        assert_eq!(initial.items[0].id, form.ask.id);
        assert_eq!(initial.items[1].id, plan.ask.id);
        let live_server = super::super::live::tests::Server::start(&state).await;
        let mut stream = live_server.connect().await;
        let first = next_snapshot(&mut stream).await;
        assert_eq!(first.inbox, Some(initial));

        // Keep the historical board row and a same-pane peer, but remove the local owner.
        board.repos[0].rows[0].state = "closed".into();
        sender.send_replace(super::super::test_support::publish(
            &mut publisher,
            &ledger,
            board,
            vec![agent("peer", "worker-pane", "idle")],
        )?);
        let changed = next_snapshot(&mut stream).await;
        assert_eq!(changed.epoch, first.epoch);
        assert!(changed.revision > first.revision);
        let served = served_inbox(&state).await?;
        assert_eq!(served.count, 0);
        assert_eq!(served.items, []);
        assert_eq!(changed.inbox, Some(served));
        let row = &changed.board.expect("published board").repos[0].rows[0];
        assert_eq!(row.pane.as_deref(), Some("worker-pane"));
        assert_eq!(row.state, "closed");
        assert_eq!(crate::web_store::asks::pending(&ledger)?, pending);
        state.stop.cancel();
        drop(stream);
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }

    async fn served_inbox(state: &AppState) -> Result<InboxView> {
        let response = super::super::router(state.clone())
            .oneshot(
                Request::builder()
                    .uri("/api/inbox")
                    .header(header::HOST, "localhost:7465")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 65536)
            .await
            .expect("body");
        Ok(serde_json::from_slice(&bytes)?)
    }

    #[tokio::test]
    async fn inbox_counts_every_kind_and_excludes_a_closed_ask() -> Result<()> {
        let ledger = crate::ledger::Ledger::temporary();
        let mut publisher = crate::observation::Publisher::new()?;
        let (sender, receiver) = tokio::sync::watch::channel(super::super::PortalState::default());
        let state = AppState::new(
            receiver,
            7465,
            None,
            super::super::guard::Token::new("token".into()),
            ledger.clone(),
        );
        let mut entry =
            crate::web_store::asks::fixture::open(&ledger, "form", "worker-pane", None, false)?;
        let pending = crate::web_store::asks::pending(&ledger)?;
        let blocked_agent = AgentView {
            blocked: Some(BlockedPrompt {
                question: "Allow?".into(),
                options: vec![],
            }),
            ..agent("local", "worker-pane", "blocked")
        };
        let view = view(&board()?, &pending, &[blocked_agent], 20);
        assert_eq!(view.count, 3);
        assert_eq!(
            view.items.iter().map(|item| item.kind).collect::<Vec<_>>(),
            vec![InboxKind::Ask, InboxKind::Prompt, InboxKind::UnseenWorker]
        );
        assert!(
            view.items
                .iter()
                .all(|item| item.repository.as_deref() == Some("github.com/owner/repo"))
        );
        sender.send_replace(super::super::test_support::publish(
            &mut publisher,
            &ledger,
            board()?,
            vec![agent("local", "worker-pane", "idle")],
        )?);
        let served = served_inbox(&state).await?;
        assert_eq!(served.count, 2);
        assert_eq!(served.count, served.items.len());
        entry.ask.outcome = Some(crate::asks::outcome(
            &entry.ask,
            dogsled_contract::asks::OutcomeKind::SendAnswers,
            String::new(),
            false,
            6,
        ));
        crate::store::write(&ledger, |tx| crate::web_store::asks::put(tx, &entry))?;
        sender.send_replace(super::super::test_support::publish(
            &mut publisher,
            &ledger,
            board()?,
            vec![agent("local", "worker-pane", "idle")],
        )?);
        let served = served_inbox(&state).await?;
        assert_eq!(served.count, 1);
        assert_eq!(served.items[0].kind, InboxKind::UnseenWorker);
        let response = super::super::router(state)
            .oneshot(
                Request::builder()
                    .uri("/api/inbox")
                    .header(header::HOST, "evil.example")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        std::fs::remove_dir_all(ledger.dir)?;
        Ok(())
    }
}
