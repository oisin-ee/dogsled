use super::*;
use crate::done::Branch;
use crate::error::Result;
use crate::items::Item;
use crate::ledger::Ledger;
use crate::shell::{Fake, Output, Shell, System};
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::watch;

const BRANCH: &str = "feat/x";
const REF: &str = "refs/heads/feat/x";

// Supply the same Herdr pane-list evidence as the CLI drop tests. Git and the store are real.
#[derive(Debug)]
struct GitShell(Fake);

impl Shell for GitShell {
    fn run(&self, program: &str, args: &[String]) -> Result<Output> {
        if program == "herdr" {
            self.0.run(program, args)
        } else {
            System::default().run(program, args)
        }
    }
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = crate::drop::git(&System::default(), repo.to_str().unwrap(), args).unwrap();
    assert!(out.ok(), "git {args:?}: {}", out.stderr);
    out.stdout
}

fn repository(ledger: &Ledger) -> std::path::PathBuf {
    let repo = ledger.dir.join("repo");
    let origin = ledger.dir.join("origin.git");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@example.test"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "commit.gpgsign", "false"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
    git(&repo, &["switch", "-q", "-c", BRANCH]);
    std::fs::write(repo.join("work"), "discarded work\n").unwrap();
    git(&repo, &["add", "work"]);
    git(&repo, &["commit", "-q", "-m", "unmerged"]);
    git(&repo, &["switch", "-q", "main"]);
    git(
        &repo,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        &repo,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&repo, &["push", "-q", "origin", "main", BRANCH]);
    git(&repo, &["remote", "set-head", "origin", "main"]);
    repo
}

fn record(ledger: &Ledger, repo: &Path) {
    crate::items::record(
        ledger,
        Item {
            id: "child".into(),
            kind: "agent".into(),
            host: "local".into(),
            pane: "w2:p1".into(),
            owner_pane: "w1:p1".into(),
            owner_session: Some("owner-session".into()),
            created_ms: 1,
            closed_ms: Some(2),
            branch: Some(Branch {
                repo: repo.display().to_string(),
                name: BRANCH.into(),
                ahead: 1,
                landed: false,
                gone: None,
            }),
            ..Item::default()
        },
    )
    .unwrap();
}

fn request(
    address: SocketAddr,
    headers: &str,
    body: &DropBranchBody,
    code: u16,
) -> serde_json::Value {
    let mut socket = TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(crate::test_support::WAIT_DEADLINE))
        .unwrap();
    let body = serde_json::to_string(body).unwrap();
    write!(
        socket,
        "POST /api/branches/drop HTTP/1.1\r\nHost: {address}\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut reply = String::new();
    socket.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with(&format!("HTTP/1.1 {code} ")), "{reply}");
    let (_, content) = reply.split_once("\r\n\r\n").unwrap();
    if content.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(content).unwrap()
    }
}

fn publish_host(
    ledger: &Ledger,
) -> (
    crate::observation::Publisher,
    crate::observation::ipc::Server,
) {
    use crate::observation::{Domains, Publication, Publisher, Sources, ipc};
    let mut publisher = Publisher::new().unwrap();
    publisher
        .replace(Publication {
            published_ms: 1,
            sources: Sources::default(),
            local: Domains::new(),
            views: Domains::from([(
                "hosts".into(),
                json!({"data": [{
                    "id": "peer-id", "label": "peer-label", "target": "peer-ssh",
                    "service": "up", "reachable": true, "jobs": [],
                }], "gaps": []}),
            )]),
            gaps: vec![],
        })
        .unwrap();
    let mut server = ipc::Server::new(&ledger.dir).unwrap();
    server.bind(publisher.subscribe()).unwrap();
    (publisher, server)
}

fn verify_refusals(address: SocketAddr, repo: &Path, body: &DropBranchBody, ledger: &Ledger) {
    let origin = format!("Origin: http://{address}\r\n");
    request(address, "", body, 403);
    request(
        address,
        "Origin: http://example.test\r\nAuthorization: Bearer wrong\r\n",
        body,
        403,
    );
    let mut stale = body.clone();
    stale.item = "unknown".into();
    assert_eq!(
        request(address, &origin, &stale, 404),
        json!({"error": "unknown item unknown"})
    );
    stale.item.clone_from(&body.item);
    stale.branch = "different".into();
    request(address, &origin, &stale, 409);
    assert_eq!(
        request(address, &origin, body, 409),
        json!({"error": "only owner w1:p1 can drop child while it holds the child"})
    );
    assert_ne!(git(repo, &["branch", "--list", BRANCH]), "");
    assert_ne!(git(repo, &["ls-remote", "origin", REF]), "");
    assert!(crate::items::list(ledger).unwrap()[0].dropped_ms.is_none());
}

fn verify_drop(address: SocketAddr, repo: &Path, body: &DropBranchBody, ledger: &Ledger) {
    let origin = format!("Origin: http://{address}\r\n");
    let mut stale = body.clone();
    stale.host = "peer-label".into();
    let error = request(address, &origin, &stale, 502);
    assert!(
        error["error"]
            .as_str()
            .is_some_and(|detail| !detail.is_empty())
    );
    let _hosts = publish_host(ledger);
    assert_eq!(
        request(address, &origin, &stale, 409),
        json!({"error": "child belongs to host local"})
    );
    assert_ne!(git(repo, &["branch", "--list", BRANCH]), "");
    assert_ne!(git(repo, &["ls-remote", "origin", REF]), "");
    assert_eq!(
        request(address, &origin, body, 200),
        json!({"branch": BRANCH, "discarded": 1})
    );
    assert_eq!(git(repo, &["branch", "--list", BRANCH]), "");
    assert_eq!(git(repo, &["ls-remote", "origin", REF]), "");
    let item = crate::items::list(ledger).unwrap().remove(0);
    let branch = item.branch.unwrap();
    assert!(item.dropped_ms.is_some());
    assert_eq!(branch.name, BRANCH);
    assert_eq!(branch.ahead, 0);
    assert!(branch.landed);
    assert_eq!(
        request(address, "Authorization: Bearer secret\r\n", body, 200),
        json!({"branch": BRANCH, "discarded": 0})
    );
    assert_eq!(
        crate::items::list(ledger).unwrap()[0].dropped_ms,
        item.dropped_ms
    );
}

#[tokio::test]
async fn portal_drops_only_a_matching_orphan_and_records_the_result() {
    let ledger = Ledger::temporary();
    let repo = repository(&ledger);
    record(&ledger, &repo);
    let shell = Arc::new(GitShell(Fake::new()));
    shell.0.on(
        "herdr pane list",
        r#"{"result":{"panes":[{"pane_id":"w1:p1"}]}}"#,
    );
    shell.0.on(
        "herdr agent list",
        r#"{"result":{"agents":[{"pane_id":"w1:p1","agent_session":{"kind":"test","value":"owner-session"}}]}}"#,
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let address = listener.local_addr().unwrap();
    let state = AppState::new(
        watch::channel(super::super::PortalState::default()).1,
        address.port(),
        None,
        super::super::guard::Token::new("secret".into()),
        ledger.clone(),
    )
    .with_leads(super::super::LeadLaunch {
        config_path: ledger.dir.join("config.toml"),
        home: ledger.dir.display().to_string(),
        shell: Arc::<GitShell>::clone(&shell),
    });
    let stop = state.stop.clone();
    let server = tokio::spawn(super::super::serve_until(
        listener,
        state,
        stop.clone().cancelled_owned(),
    ));
    let _cancel = stop.clone().drop_guard();
    tokio::task::spawn_blocking(move || {
        let body = DropBranchBody {
            host: "local".into(),
            item: "child".into(),
            branch: BRANCH.into(),
        };
        verify_refusals(address, &repo, &body, &ledger);
        shell.0.on("herdr pane list", r#"{"result":{"panes":[]}}"#);
        verify_drop(address, &repo, &body, &ledger);
    })
    .await
    .unwrap();
    stop.cancel();
    tokio::time::timeout(crate::test_support::WAIT_DEADLINE, server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
