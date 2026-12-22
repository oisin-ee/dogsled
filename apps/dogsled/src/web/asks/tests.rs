use std::io::{Read as _, Write as _};
use std::path::Path;

use dogsled_contract::asks::{AskList, Block, OutcomeKind};
use dogsled_contract::autonomy::DecisionSource;
use dogsled_contract::documents::{ChangeKind, DiffView};
use serde_json::Value;

use super::*;
use crate::asks::Input;
use crate::done::Turn;
use crate::error::Error;
use crate::probe::Agent;
use crate::web::{AppState, PortalState};

const TERMINAL: &str = "term_ask";
const PANE: &str = "w1:p1";
const QUESTION: &str =
    r#"{"id":"format","type":"single","question":"Which format?","options":["CSV","JSON"]}"#;
const SUGGESTED: &str = r#"{"id":"format","type":"single","question":"Which format?","options":["CSV","JSON"],"recommended":"CSV"}"#;

fn document(question: &str) -> String {
    format!("# Export\n\nKeep this line.\n\n```question\n{question}\n```\n")
}

struct Fixture {
    ledger: Ledger,
    agent: Agent,
}

impl Fixture {
    fn new() -> Result<Self> {
        let ledger = Ledger::temporary();
        let agent = Agent {
            pane: PANE.into(),
            state: "working".into(),
            cwd: Some(ledger.dir.display().to_string()),
            agent_session: Some("session".into()),
            terminal_id: Some(TERMINAL.into()),
            ..Agent::default()
        };
        crate::store::write(&ledger, |tx| {
            crate::web_store::inbox::put_reader(
                tx,
                TERMINAL,
                &crate::inbox::Reader {
                    harness: "pi".into(),
                    pane: PANE.into(),
                    registered_ms: 1,
                },
            )
        })?;
        Ok(Self { ledger, agent })
    }

    fn submit(&self, input: Input<'_>, turn: u64, autonomous: bool) -> Result<Ask> {
        let mut agent = self.agent.clone();
        agent.state_change_seq = Some(turn);
        let working = (Turn::of_agent(&agent), "session".into());
        let entry = crate::asks::prepare(&agent, &working, TERMINAL.into(), input, turn)?;
        crate::store::write(&self.ledger, |tx| {
            crate::asks::submit(tx, &self.ledger, entry, autonomous, &agent, turn)
                .map(|entry| entry.ask)
        })
    }

    fn document(&self, content: &str, turn: u64, autonomous: bool) -> Result<Ask> {
        let path = Path::new("PLAN.md");
        std::fs::write(self.ledger.dir.join(path), content)?;
        self.submit(Input::Document(path), turn, autonomous)
    }

    fn form(&self, question: &str, turn: u64, autonomous: bool) -> Result<Ask> {
        let form = serde_json::from_str(&format!(r#"{{"questions":[{question}]}}"#))?;
        self.submit(Input::Questions(form), turn, autonomous)
    }

    fn records(&self) -> Result<Vec<crate::inbox::Record>> {
        crate::inbox::received(&self.ledger, TERMINAL)
    }
}

/// The TCP listener and guard used by the one-shot portal, over a real host database.
struct Portal {
    port: u16,
    server: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Drop for Portal {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Portal {
    async fn start(ledger: &Ledger) -> Result<Self> {
        let (_sender, receiver) = tokio::sync::watch::channel(PortalState::default());
        let (listener, mut state): (_, AppState) =
            super::super::listen(ledger, 0, receiver).await?;
        state.standalone_interactive = true;
        let port = state.port;
        let server = tokio::spawn(super::super::serve_until(
            listener,
            state,
            std::future::pending(),
        ));
        Ok(Self { port, server })
    }

    async fn request(
        &self,
        verb: &'static str,
        suffix: &str,
        body: Option<Value>,
        owner: bool,
    ) -> Result<(u16, String)> {
        let port = self.port;
        let path = format!("/api/hosts/local/asks{suffix}");
        let body = body.map_or_else(String::new, |value| value.to_string());
        tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
            stream.set_read_timeout(Some(crate::test_support::WAIT_DEADLINE))?;
            let origin = if owner { port } else { 1 };
            write!(stream, "{verb} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())?;
            let mut response = String::new();
            stream.read_to_string(&mut response)?;
            let status = response.split_whitespace().nth(1).and_then(|code| code.parse().ok()).expect("HTTP status");
            Ok((status, response))
        }).await.map_err(|error| Error::Invalid(error.to_string()))?
    }

    async fn ok<T: serde::de::DeserializeOwned>(
        &self,
        verb: &'static str,
        suffix: &str,
        body: Option<Value>,
    ) -> Result<T> {
        let (status, response) = self.request(verb, suffix, body, true).await?;
        assert_eq!(status, 200, "{response}");
        assert!(response.contains("cache-control: no-store"), "{response}");
        let (_, json) = response.split_once("\r\n\r\n").expect("HTTP body");
        Ok(serde_json::from_str(json)?)
    }
}

#[tokio::test]
async fn ask_saves_interleaved_blocks_and_refuses_a_bad_block() -> Result<()> {
    let fixture = Fixture::new()?;
    let portal = Portal::start(&fixture.ledger).await?;
    assert!(
        fixture
            .document("# Export\n\n```question\nnot JSON\n```", 1, false)
            .is_err()
    );
    let list: AskList = portal.ok("GET", "", None).await?;
    assert_eq!(list.asks, []);
    let plan = format!(
        "{}\nNext step.\n\n```question\n{}\n```\n\nFinal step.\n",
        document(QUESTION),
        QUESTION.replace("format", "format2")
    );
    let saved = fixture.document(&plan, 2, false)?;
    let list: AskList = portal.ok("GET", "", None).await?;
    assert_eq!(list.asks, vec![saved.summary("local")]);
    let detail: Ask = portal.ok("GET", &format!("/{}", saved.id), None).await?;
    assert!(matches!(
        detail.latest().expect("revision").blocks.as_slice(),
        [
            Block::Prose { .. },
            Block::Question { .. },
            Block::Prose { .. },
            Block::Question { .. },
            Block::Prose { .. }
        ]
    ));
    assert_eq!(detail, saved);
    Ok(())
}

#[tokio::test]
async fn ask_saves_the_plan_images_beside_the_plan_and_refuses_a_missing_one() -> Result<()> {
    let fixture = Fixture::new()?;
    let portal = Portal::start(&fixture.ledger).await?;
    let docs = fixture.ledger.dir.join("docs");
    std::fs::create_dir_all(docs.join("shots"))?;
    let png = b"\x89PNG\r\n\x1a\nscreen";
    std::fs::write(docs.join("shots/coach.png"), png)?;
    let path = Path::new("docs/PLAN.md");
    let plan = "# Coach\n\nThe coach saves.\n\n![Saved draft](shots/coach.png)\n\nAgain: ![Saved draft](shots/coach.png) and ![Remote](https://example.com/a.png).\n";
    std::fs::write(fixture.ledger.dir.join(path), plan)?;
    let saved = fixture.submit(Input::Document(path), 1, false)?;
    let revision = saved.latest().expect("revision");
    assert_eq!(
        revision.content, plan,
        "the plan text stays the file's text"
    );
    let [Block::Prose { images, .. }] = revision.blocks.as_slice() else {
        panic!("one prose block: {:?}", revision.blocks)
    };
    let [image] = images.as_slice() else {
        panic!("one saved image per local source: {images:?}")
    };
    assert_eq!(image.src, "shots/coach.png");
    let (status, response) = portal_get(&portal, &image.attachment).await?;
    assert_eq!(status, 200, "{response}");
    assert!(response.ends_with("screen"), "{response}");

    std::fs::write(
        fixture.ledger.dir.join(path),
        "# Coach\n\nIntro.\n\n![Gone](shots/gone.png)\n",
    )?;
    let refused = fixture
        .submit(Input::Document(path), 2, false)
        .expect_err("a missing image refuses the ask");
    assert!(
        refused.to_string().contains("line 5 of docs/PLAN.md"),
        "{refused}"
    );
    Ok(())
}

async fn portal_get(portal: &Portal, path: &str) -> Result<(u16, String)> {
    let port = portal.port;
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(crate::test_support::WAIT_DEADLINE))?;
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        )?;
        let mut response = Vec::new();
        stream.read_to_end(&mut response)?;
        let response = String::from_utf8_lossy(&response).into_owned();
        let status = response
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .expect("HTTP status");
        Ok((status, response))
    })
    .await
    .map_err(|error| Error::Invalid(error.to_string()))?
}

#[tokio::test]
async fn ask_revision_keeps_the_reanchored_note_and_answer() -> Result<()> {
    let fixture = Fixture::new()?;
    let portal = Portal::start(&fixture.ledger).await?;
    let plan = document(QUESTION);
    let first = fixture.document(&plan, 1, false)?;
    let path = format!("/{}", first.id);
    let notes: Ask = portal.ok("PUT", &format!("{path}/notes"), Some(json!({"notes":[{
        "id":"n1", "revision": 1, "start_line": 3, "end_line": 3, "quote":"Keep this line.", "comment":"Yes", "images":[]
    }]}))).await?;
    let answers: Ask = portal
        .ok(
            "PUT",
            &format!("{path}/answers"),
            Some(json!({"answers":[{"id":"format","value":"JSON"}]})),
        )
        .await?;
    let general: Ask = portal
        .ok(
            "PUT",
            &format!("{path}/general"),
            Some(json!({"general":"Keep the old export too."})),
        )
        .await?;
    // A worker's proven new turn withdraws the open ask without removing its drafts.
    let mut next = fixture.agent.clone();
    next.state_change_seq = Some(2);
    crate::store::write(&fixture.ledger, |tx| {
        records::withdraw_earlier(tx, &next, 2)
    })?;
    let withdrawn: Ask = portal.ok("GET", &path, None).await?;
    assert_eq!(withdrawn.withdrawn_ms, Some(2));
    let second = fixture.document(&format!("Intro.\n\n{plan}"), 2, false)?;
    assert_eq!(second.id, first.id);
    assert_eq!(second.latest().map(|revision| revision.n), Some(2));
    let note = &second.notes[0];
    assert_eq!((note.revision, note.start_line, note.end_line), (2, 5, 5));
    assert_eq!(note.comment, notes.notes[0].comment);
    assert_eq!(second.answers, answers.answers);
    assert_eq!(second.general, general.general);
    let diff: DiffView = portal
        .ok("GET", &format!("{path}/diff?from=1&to=2"), None)
        .await?;
    assert!(
        diff.changes
            .iter()
            .any(|change| change.kind == ChangeKind::Added && change.text == "Intro.")
    );
    Ok(())
}

#[tokio::test]
async fn ask_approve_refuses_unanswered_and_stale_revisions() -> Result<()> {
    let fixture = Fixture::new()?;
    let portal = Portal::start(&fixture.ledger).await?;
    let first = fixture.document(&document(QUESTION), 1, false)?;
    let second = fixture.document(&document(SUGGESTED), 2, false)?;
    assert_eq!(first.id, second.id);
    let path = format!("/{}", first.id);
    let stale = json!({"kind":"approve","revision":1});
    assert_eq!(
        portal
            .request(
                "POST",
                &format!("{path}/outcome"),
                Some(stale.clone()),
                false
            )
            .await?
            .0,
        403
    );
    assert_eq!(
        portal
            .request("POST", &format!("{path}/outcome"), Some(stale), true)
            .await?
            .0,
        412
    );
    assert_eq!(
        portal
            .request(
                "POST",
                &format!("{path}/dismiss"),
                Some(json!({"revision": 1})),
                true
            )
            .await?
            .0,
        412
    );
    assert_eq!(
        portal
            .request(
                "POST",
                "/missing/dismiss",
                Some(json!({"revision": 1})),
                true
            )
            .await?
            .0,
        410
    );
    let third = fixture.document(&document(QUESTION), 3, false)?;
    assert_eq!(
        portal
            .request(
                "POST",
                &format!("{path}/outcome"),
                Some(json!({"kind":"approve","revision":3})),
                true
            )
            .await?
            .0,
        422
    );
    let shown: Ask = portal.ok("GET", &path, None).await?;
    assert_eq!(shown, third);
    assert_eq!(fixture.records()?, []);
    let dismissed: Ask = portal
        .ok(
            "POST",
            &format!("{path}/dismiss"),
            Some(json!({"revision": 3})),
        )
        .await?;
    assert!(dismissed.dismissed_ms.is_some());
    let repeated: Ask = portal
        .ok(
            "POST",
            &format!("{path}/dismiss"),
            Some(json!({"revision": 3})),
        )
        .await?;
    assert_eq!(repeated, dismissed);
    assert_eq!(fixture.records()?, []);
    Ok(())
}

#[tokio::test]
async fn ask_outcomes_put_one_structured_record_in_the_inbox() -> Result<()> {
    let fixture = Fixture::new()?;
    let portal = Portal::start(&fixture.ledger).await?;
    for (turn, kind, is_plan, phrase) in [
        (1, OutcomeKind::Approve, true, "approved the plan"),
        (2, OutcomeKind::RequestChanges, true, "requested changes"),
        (3, OutcomeKind::SendAnswers, false, "answered the questions"),
        (
            4,
            OutcomeKind::Reject,
            false,
            "Do not treat this as approval",
        ),
    ] {
        // The form's question has no answer: only Approve needs every answer.
        let ask = if is_plan {
            fixture.document(&document(SUGGESTED), turn, false)?
        } else {
            fixture.form(QUESTION, turn, false)?
        };
        let path = format!("/{}/outcome", ask.id);
        let body = json!({"kind":kind,"reason":"Not yet","revision":1});
        let closed: Ask = portal.ok("POST", &path, Some(body.clone())).await?;
        let text = &closed.outcome.as_ref().expect("the outcome").text;
        assert!(text.contains(phrase), "{text}");
        assert_eq!(
            portal.request("POST", &path, Some(body), true).await?.0,
            409
        );
        let records = fixture.records()?;
        assert_eq!(records.len() as u64, turn);
        let record = records.first().expect("the newest inbox record");
        assert_eq!(record.pane, PANE);
        assert_eq!(record.ask, Some(ask.reference(kind)));
        assert_eq!(&record.text, text);
    }
    let reader = crate::inbox::reader(&fixture.ledger, TERMINAL)?.expect("registered reader");
    let claimed = crate::inbox::claim(&fixture.ledger, TERMINAL, &reader, 5)?;
    assert_eq!(claimed.len(), 4);
    assert!(claimed.iter().all(|record| record.ask.is_some()));
    assert_eq!(
        fixture.records()?,
        claimed.into_iter().rev().collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn ask_autonomy_uses_recommendations_and_records_each_decision() -> Result<()> {
    let fixture = Fixture::new()?;
    assert!(fixture.form(QUESTION, 1, true).is_err());
    assert_eq!(fixture.records()?, []);
    assert_eq!(crate::autonomy::decisions(&fixture.ledger, None)?, []);
    assert_eq!(records::pending(&fixture.ledger)?, []);
    let form = fixture.form(SUGGESTED, 1, true)?;
    let plan = fixture.document(&document(SUGGESTED), 2, true)?;
    let retry = fixture.document(&document(SUGGESTED), 2, true)?;
    assert_eq!(retry, plan);
    let records = fixture.records()?;
    assert_eq!(records.len(), 2);
    let plan_id = plan.id.clone();
    for (ask, kind) in [
        (form, OutcomeKind::SendAnswers),
        (plan, OutcomeKind::Approve),
    ] {
        let outcome = ask.outcome.as_ref().expect("the autonomous outcome");
        assert_eq!(outcome.kind, kind);
        assert!(outcome.autonomous);
        assert_eq!(ask.answers[0].value, "CSV");
        assert!(
            records
                .iter()
                .any(|record| record.ask == Some(ask.reference(kind)))
        );
    }
    let decisions = crate::autonomy::decisions(&fixture.ledger, Some(PANE))?;
    let (plans, answers): (Vec<_>, Vec<_>) = decisions
        .iter()
        .partition(|decision| decision.source == DecisionSource::Plan);
    assert_eq!(answers.len(), 2);
    assert!(
        answers
            .iter()
            .all(|decision| decision.decision == "CSV"
                && decision.source == DecisionSource::Question)
    );
    // The approved plan names its ask, so the team panel links to it.
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].review.as_deref(), Some(plan_id.as_str()));
    assert_eq!(records::pending(&fixture.ledger)?, []);
    Ok(())
}
