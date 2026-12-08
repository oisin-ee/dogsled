use super::*;

fn history_server(ledger: &Ledger) -> (super::super::Publisher, Server) {
    let publisher = super::super::Publisher::new().unwrap();
    let mut server = Server::new(&ledger.dir).unwrap();
    server.bind(publisher.subscribe()).unwrap();
    (publisher, server)
}

fn seed_history_tickets(ledger: &Ledger, ids: &[&str], body: &str) {
    crate::store::write(ledger, |tx| {
        for &id in ids {
            let ticket = serde_json::from_value(serde_json::json!({
                "id": id, "created_ms": 10,
                "request": {"id": format!("request-{id}"), "cwd": "/", "owner": "owner",
                            "action": {"type": "job", "cmd": ["echo", body]}},
                "state": "pending", "waiting": false, "notified": false
            }))?;
            crate::tables::put_ticket(tx, &ticket)?;
        }
        Ok(())
    })
    .unwrap();
}

fn history_ticket_page(after: Option<history::Cursor>) -> history::Query {
    history::Query::Page {
        kind: history::Kind::Ticket,
        scope: history::Scope::All,
        after,
        max_bytes: 1200,
    }
}

fn history_exact_ticket(id: &str) -> history::Query {
    history::Query::Exact {
        kind: history::Kind::Ticket,
        key: history::Key::Id(id.into()),
    }
}

#[test]
fn history_ticket_pages_match_direct_reads_before_publication() {
    let ledger = Ledger::temporary();
    seed_history_tickets(&ledger, &["c", "a", "b"], &"x".repeat(540));
    let (_publisher, _server) = history_server(&ledger);
    let client = Client::at(&ledger.dir);
    assert!(client.current(&Select::All).is_err());

    let mut after = None;
    for id in ["a", "b", "c"] {
        let query = history_ticket_page(after);
        let reply = client.history(&query).unwrap();
        assert_eq!(Ok(&reply), history::read(&ledger, &query).as_ref());
        let history::Reply::Page { rows, next } = reply else {
            panic!("expected a page")
        };
        let [row] = rows.as_slice() else {
            panic!("expected one ticket per page")
        };
        assert_eq!(row.key, history::Key::Id(id.into()));
        assert_eq!(next.is_none(), id == "c");
        after = next;
    }
}

#[test]
fn history_socket_preserves_exact_replies_and_typed_failures() {
    use history::{Failure, Kind, Query, Reply, Scope};

    let ledger = Ledger::temporary();
    seed_history_tickets(&ledger, &["a", "b"], &"x".repeat(540));
    let (_publisher, _server) = history_server(&ledger);
    let client = Client::at(&ledger.dir);
    let found = history_exact_ticket("a");
    let direct = history::read(&ledger, &found);
    assert!(matches!(direct, Ok(Reply::Found(_))));
    assert_eq!(client.history(&found), direct);
    assert_eq!(
        client.history(&history_exact_ticket("missing")),
        Ok(Reply::NotFound)
    );

    let Reply::Page {
        next: Some(after), ..
    } = client.history(&history_ticket_page(None)).unwrap()
    else {
        panic!("expected a ticket cursor")
    };
    let wrong_cursor = Query::Page {
        kind: Kind::Item,
        scope: Scope::All,
        after: Some(after),
        max_bytes: 1200,
    };
    assert_eq!(client.history(&wrong_cursor), Err(Failure::InvalidCursor));
    let unsupported_scope = Query::Page {
        kind: Kind::Ticket,
        scope: Scope::Lead("lead".into()),
        after: None,
        max_bytes: 1200,
    };
    assert_eq!(
        client.history(&unsupported_scope),
        Err(Failure::InvalidQuery)
    );
}

#[test]
fn history_socket_missing_store_is_unavailable_without_creation() {
    let ledger = Ledger::temporary();
    let (_publisher, _server) = history_server(&ledger);
    let db = ledger.dir.join("state.db");
    assert!(!db.exists());
    let query = history_ticket_page(None);
    let direct = history::read(&ledger, &query);
    assert!(matches!(direct, Err(history::Failure::Unavailable(_))));
    assert_eq!(Client::at(&ledger.dir).history(&query), direct);
    assert!(!db.exists());
}

#[test]
fn history_exact_record_arrives_whole_across_frames() {
    let ledger = Ledger::temporary();
    seed_history_tickets(&ledger, &["large"], &"x".repeat(MAX_FRAME_BYTES));
    let (_publisher, _server) = history_server(&ledger);
    let query = history_exact_ticket("large");
    let direct = history::read(&ledger, &query).unwrap();
    assert!(matches!(direct, history::Reply::Found(_)));
    assert!(serde_json::to_vec(&direct).unwrap().len() > MAX_FRAME_BYTES);
    assert_eq!(Client::at(&ledger.dir).history(&query), Ok(direct));
}

#[test]
fn history_socket_without_serve_is_unavailable() {
    let ledger = Ledger::temporary();
    assert_eq!(
        Client::at(&ledger.dir).history(&history_ticket_page(None)),
        Err(history::Failure::Unavailable(NOT_RUNNING.into()))
    );
}

#[test]
fn service_fd_supervision_fails_when_a_server_exits_or_cannot_bind() {
    let ledger = crate::ledger::Ledger::temporary();
    std::fs::create_dir_all(&ledger.dir).unwrap();
    let path = super::super::socket_path(&ledger.dir, "finite.sock").unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let error = runtime.block_on(async {
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let _client = std::os::unix::net::UnixStream::connect(path).unwrap();
        transports(
            CancellationToken::new(),
            async move {
                listener.accept().await?;
                Ok(())
            },
            std::future::pending(),
        )
        .await
        .unwrap_err()
    });
    assert_eq!(error.exit_code(), std::process::ExitCode::from(2));
    assert!(
        error
            .to_string()
            .contains("observation server stopped without a stop request")
    );

    let policy = crate::config::Policy::default();
    let shell = crate::shell::System::default();
    let node = crate::node::Node::new(&shell, &ledger, &policy, "/tmp");
    for (name, other, error) in [
        (
            "observation.sock",
            "producer.sock",
            "bind observation socket",
        ),
        ("producer.sock", "observation.sock", "bind producer socket"),
    ] {
        let path = super::super::socket_path(&ledger.dir, name).unwrap();
        std::fs::write(&path, "keep this file").unwrap();
        let failure =
            crate::service::serve(&node, &policy, Duration::from_secs(60), true).unwrap_err();
        assert_eq!(failure.exit_code(), std::process::ExitCode::from(2));
        assert!(failure.to_string().contains(error), "{failure}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep this file");
        assert!(
            !super::super::socket_path(&ledger.dir, other)
                .unwrap()
                .exists()
        );
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn foreign_agent_cannot_satisfy_local_detail_or_activity_selection() {
    let mut publication = super::super::Published {
        version: VERSION,
        epoch: "serve".into(),
        revision: 1,
        published_ms: 1,
        local_revision: 1,
        sources: super::super::Sources::default(),
        local: super::super::Domains::new(),
        views: super::super::Domains::from([(
            "portal".into(),
            serde_json::json!({"data":{"agents":[
                {"host":"netcup","pane":"w1:p1","state":"working"}
            ]}}),
        )])
        .into(),
        gaps: vec![],
    };
    assert!(selected_agent(&publication, "w1:p1").unwrap().is_none());
    publication.views.get_mut("portal").unwrap()["data"]["agents"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"host":"local","pane":"w1:p1","state":"idle"}));
    let agent = selected_agent(&publication, "w1:p1").unwrap().unwrap();
    assert_eq!(agent.host, "local");
    assert_eq!(agent.state, "idle");
}

/// A state path too long for a socket address (any macOS `$TMPDIR` test directory) with
/// no state directory reads as "not running", like a missing socket on a short path.
#[test]
fn a_long_missing_state_directory_reads_as_not_running() {
    let state = std::env::temp_dir()
        .join("x".repeat(120))
        .join(crate::ledger::new_id());
    let error = Client::at(&state)
        .current(&crate::observation::ipc::Select::All)
        .unwrap_err()
        .to_string();
    assert!(error.contains("dogsled serve is not running"), "{error}");
}

#[tokio::test]
async fn idle_detail_stream_releases_replaced_publications() {
    use crate::observation::{Domains, Publication, Publisher, Sources, Views, details::Collector};

    let collector = Collector::default();
    let mut publisher = Publisher::new().unwrap();
    publisher.details(collector.payloads.clone());
    let mut receiver = publisher.subscribe();
    let mut input = Publication {
        published_ms: 1,
        sources: Sources::default(),
        local: Domains::new(),
        views: Views::default(),
        gaps: vec![],
    };
    let opening = Arc::downgrade(&publisher.replace(input.clone()).unwrap());
    let (server, client) = tokio::net::UnixStream::pair().unwrap();
    let stream = detail_connection(
        &server,
        &mut receiver,
        collector.interests.clone(),
        None,
        "pane",
    );
    tokio::pin!(stream);
    assert!(futures_util::poll!(&mut stream).is_pending());
    input.local.insert("branches".into(), serde_json::json!([]));
    publisher.replace(input).unwrap();
    assert!(
        opening.upgrade().is_none(),
        "idle detail stream pinned a replaced publication"
    );
    assert!(futures_util::poll!(&mut stream).is_pending());
    drop(client);
    stream.await.unwrap();
}

#[test]
fn publication_shutdown_unlocks_even_with_an_inherited_descriptor() {
    let state = std::env::temp_dir().join(crate::ledger::new_id());
    let publisher = super::super::Publisher::new().unwrap();
    let mut server = Server::new(&state).unwrap();
    server.bind(publisher.subscribe()).unwrap();
    // A duplicated descriptor shares the open-file description, as an inherited fork
    // descriptor does before exec. Closing only the parent's file cannot release its lock.
    let inherited = server.lock.try_clone().unwrap();
    drop(server);
    let restarted = Server::new(&state);
    drop(inherited);
    let mut server = restarted.unwrap();
    server.bind(publisher.subscribe()).unwrap();
    drop(server);
    std::fs::remove_dir_all(state).unwrap();
}

/// A publisher may send one final publication and close before the subscriber clears its
/// read timeout. Darwin then refuses the socket option (EINVAL); the delivered publication
/// is still authoritative and the subscription reports a disconnect instead of failing.
#[test]
fn a_publication_followed_by_an_immediate_close_is_delivered() {
    let state = PathBuf::from("/tmp").join(crate::ledger::new_id());
    std::fs::create_dir_all(&state).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(state.join(SOCKET)).unwrap();
    let publisher = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(socket.try_clone().unwrap())
            .read_line(&mut request)
            .unwrap();
        let detail = super::super::details::Detail::unavailable(None, "agent unavailable");
        let mut frame = serde_json::to_vec(&serde_json::json!({
            "version": VERSION, "epoch": "e", "revision": 1, "found": false,
            "agent": null, "detail": detail,
        }))
        .unwrap();
        frame.push(b'\n');
        (&socket).write_all(&frame).unwrap();
        socket.shutdown(std::net::Shutdown::Both).unwrap();
    });
    let subscription = Client::at(&state).detail("w9:p9").unwrap();
    publisher.join().unwrap();
    assert!(!subscription.current().publication.found);
    drop(subscription);
    std::fs::remove_dir_all(state).unwrap();
}

fn activity_input() -> super::super::Publication {
    super::super::Publication {
        published_ms: 1000,
        sources: super::super::Sources {
            local: std::collections::BTreeMap::from([(
                "terminals".into(),
                crate::ledger::now_ms(),
            )]),
            peers: std::collections::BTreeMap::new(),
        },
        local: super::super::Domains::new(),
        views: super::super::Domains::from([(
            "portal".into(),
            serde_json::json!({
                "data": {"version":1,"epoch":"","revision":0,"published_ms":1000,
                    "board":null,"agents":[],"inbox":null,"gaps":[]}, "gaps":[]
            }),
        )])
        .into(),
        gaps: vec![],
    }
}

#[test]
fn activity_refusals_preserve_typed_codes_without_native_reads() {
    use dogsled_contract::agents::ActivityCode;
    let state = std::env::temp_dir().join(crate::ledger::new_id());
    let mut publisher = super::super::Publisher::new().unwrap();
    let mut server = Server::new(&state).unwrap();
    let mut activity =
        super::super::live_activity::ActivityPublisher::new(publisher.epoch().into());
    let authority = super::super::live_activity::Authority::new(publisher.epoch().into());
    server.activity(authority.commands(), activity.sender.subscribe());
    server.bind(publisher.subscribe()).unwrap();
    let client = Client::at(&state);
    publisher.replace(activity_input()).unwrap();
    activity
        .replace(
            std::collections::BTreeMap::new(),
            Some(crate::ledger::now_ms()),
            std::collections::BTreeSet::new(),
        )
        .unwrap();
    assert_eq!(
        client.activity("absent").unwrap_err().code,
        ActivityCode::AgentMissing
    );
    assert_eq!(
        client.activity_subscribe("absent").unwrap_err().code,
        ActivityCode::AgentMissing
    );
    assert_eq!(
        client.activity("").unwrap_err().code,
        ActivityCode::InvalidRequest
    );
    activity
        .replace(
            std::collections::BTreeMap::new(),
            Some(1),
            std::collections::BTreeSet::new(),
        )
        .unwrap();
    assert_eq!(
        client.activity("absent").unwrap_err().code,
        ActivityCode::UpstreamUnavailable
    );
    drop(server);
    assert_eq!(
        client.activity("absent").unwrap_err().code,
        ActivityCode::UpstreamUnavailable
    );
    std::fs::remove_dir_all(state).unwrap();
}

#[test]
fn retained_activity_never_renews_its_relative_validity_or_leaks_into_general_frames() {
    use dogsled_contract::agents::{
        ActivityDetail, ActivityProducer, ActivityView, LivePhase, LiveState,
    };
    let state = std::env::temp_dir().join(crate::ledger::new_id());
    let mut publisher = super::super::Publisher::new().unwrap();
    let mut server = Server::new(&state).unwrap();
    let mut activity =
        super::super::live_activity::ActivityPublisher::new(publisher.epoch().into());
    let authority = super::super::live_activity::Authority::new(publisher.epoch().into());
    server.activity(authority.commands(), activity.sender.subscribe());
    server.bind(publisher.subscribe()).unwrap();
    let client = Client::at(&state);
    activity
        .replace(
            std::collections::BTreeMap::from([(
                "pane".into(),
                ActivityView {
                    version: 1,
                    epoch: publisher.epoch().into(),
                    revision: 0,
                    pane: "pane".into(),
                    session: Some("native-key".into()),
                    coarse_state: Some("working".into()),
                    producer: ActivityProducer {
                        generation: 1,
                        id: Some("producer".into()),
                    },
                    detail: ActivityDetail::Available {
                        sequence: 1,
                        received_at_ms: 1000,
                        valid_for_ms: 10_000,
                        state: LiveState {
                            reasoning: None,
                            phase: LivePhase::Thinking,
                            active_tools: vec![],
                        },
                    },
                },
            )]),
            Some(crate::ledger::now_ms()),
            std::collections::BTreeSet::new(),
        )
        .unwrap();
    publisher.replace(activity_input()).unwrap();
    let frame = publisher.sender.borrow().clone().unwrap();
    let activity_frame = activity.sender.borrow().clone();
    activity
        .sender
        .send_replace(Arc::new(super::super::live_activity::ActivityFrame {
            views: activity_frame.views.clone(),
            changed: activity_frame.changed.clone(),
            bound: activity_frame.bound.clone(),
            bindings_measured_ms: activity_frame.bindings_measured_ms,
            measured: std::time::Instant::now()
                .checked_sub(Duration::from_secs(2))
                .unwrap(),
        }));
    let first = client.activity("pane").unwrap();
    assert!(matches!(
        first.detail,
        ActivityDetail::Available {
            valid_for_ms: 1..=8000,
            ..
        }
    ));
    assert!(
        !serde_json::to_string(
            &client
                .current(&crate::observation::ipc::Select::All)
                .unwrap()
        )
        .unwrap()
        .contains("active_tools")
    );
    assert!(
        !serde_json::to_string(&super::super::peers::Export::of(&frame.published))
            .unwrap()
            .contains("active_tools")
    );
    activity
        .sender
        .send_replace(Arc::new(super::super::live_activity::ActivityFrame {
            views: activity_frame.views.clone(),
            changed: activity_frame.changed.clone(),
            bound: activity_frame.bound.clone(),
            bindings_measured_ms: activity_frame.bindings_measured_ms,
            measured: std::time::Instant::now()
                .checked_sub(Duration::from_secs(10))
                .unwrap(),
        }));
    assert!(matches!(
        client.activity("pane").unwrap().detail,
        ActivityDetail::Unavailable { .. }
    ));
    drop(server);
    std::fs::remove_dir_all(state).unwrap();
}
