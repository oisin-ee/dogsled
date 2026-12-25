use super::*;
use crate::{
    app::{
        home,
        inbox::tests::{agent_event, key, one, portal, requests, select, summary},
        team, thread,
    },
    test_shell::{self, Shell, reply},
};
use dogsled_contract::{Endpoint, PortalSnapshot, endpoints::StageLeadAttachment};
use serde_json::{Value, json};
fn event(s: &mut Shell, e: Event) -> Vec<Effect> {
    s.event(AppEvent::Lead(e))
}
fn observe(s: &mut Shell, d: Demand) -> Vec<Effect> {
    event(s, Event::Observe(d))
}
fn none(e: Vec<Effect>) {
    assert!(requests(e).is_empty(), "no additional HTTP effect")
}
fn publish(s: &mut Shell, f: &mut PortalSnapshot) -> Vec<Effect> {
    f.revision += 1;
    s.text(1, test_shell::portal_snapshot(f.clone()))
}
fn open() -> (Shell, PortalSnapshot) {
    let mut s = portal(&json!([]), &json!([]));
    let mut f = test_shell::snapshot("serve", 2);
    let mut peer = f.board.as_ref().unwrap().hosts[0].clone();
    peer.label = "peer".into();
    f.board.as_mut().unwrap().hosts.push(peer);
    f.agents=Some(serde_json::from_value(json!([{"host":"local","pane":"w1","state":"idle","agent":"pi"},{"host":"peer","pane":"w1","state":"idle","agent":"pi","autonomous":"owner"}])).unwrap());
    f.repos = Some(
        serde_json::from_value(json!({"repos":[{"slug":"owner/repo","private":false}]})).unwrap(),
    );
    f.autonomy = Some(Default::default());
    none(publish(&mut s, &mut f));
    none(s.event(AppEvent::Home(home::Event::Observe {
        list_visible: true,
        detail_host: None,
    })));
    (s, f)
}
fn composer(s: &mut Shell) {
    let mut r = one(observe(
        s,
        Demand {
            composer: true,
            ..Demand::default()
        },
    ));
    assert_eq!(
        summary(&r),
        ("GET".into(), "/api/models".into(), Value::Null)
    );
    none(s.answer(&mut r, reply(200, br#"{"models":[]}"#)))
}
fn view(s: &Shell) -> View {
    s.core.view().lead.unwrap()
}
fn act(s: &Shell, intent: DraftIntent) -> Event {
    let v = view(s);
    Event::Draft {
        identity: v.identity,
        revision: v.composer.unwrap().revision,
        intent,
    }
}
fn draft(s: &mut Shell, intent: DraftIntent) -> Vec<Effect> {
    let e = act(s, intent);
    event(s, e)
}
fn start() -> DraftIntent {
    DraftIntent::Start {
        request_nonce: vec![0xab; 16],
    }
}
fn opening(s: &mut Shell, h: u64) {
    none(observe(
        s,
        Demand {
            opening: Some(h),
            ..Demand::default()
        },
    ))
}
#[test]
fn one_explicit_start_survives_back_and_unknown_delivery() {
    for response in [
        reply(202, b"{}"),
        reply(503, b"{}"),
        reply(409, b"{}"),
        crux_http::protocol::HttpResult::Err(crux_http::HttpError::Timeout),
    ] {
        let (mut s, mut f) = open();
        composer(&mut s);
        none(draft(&mut s, DraftIntent::Text("A real opening".into())));
        let intent = act(&s, start());
        let mut post = one(event(&mut s, intent.clone()));
        assert_eq!(
            summary(&post),
            (
                "POST".into(),
                "/api/leads".into(),
                json!({"repo":"owner/repo","prompt":"A real opening"})
            )
        );
        assert_eq!(
            post.operation
                .headers
                .iter()
                .filter(|h| h.name.eq_ignore_ascii_case("idempotency-key"))
                .map(|h| &h.value)
                .collect::<Vec<_>>(),
            [&"ab".repeat(16)]
        );
        none(event(&mut s, intent));
        let h = view(&s).composer.unwrap().started.unwrap();
        opening(&mut s, h);
        let v = view(&s).opening.unwrap();
        assert_eq!(
            (v.phase, v.prompt),
            (StartPhase::Saving, "A real opening".into())
        );
        none(observe(&mut s, Demand::default()));
        none(s.lost(1, None));
        none(s.opened(2));
        f.revision += 1;
        none(s.text(2, test_shell::portal_snapshot(f)));
        none(s.answer(&mut post, response));
        opening(&mut s, h);
        assert_eq!(view(&s).opening.unwrap().phase, StartPhase::NotConfirmed);
        assert!(s.core.view().selection.is_none());
        none(observe(
            &mut s,
            Demand {
                composer: true,
                ..Demand::default()
            },
        ));
        let c = view(&s).composer.unwrap();
        assert!(c.text.is_empty());
        assert!(!c.can_send);
        none(draft(
            &mut s,
            DraftIntent::Start {
                request_nonce: vec![0xcd; 16],
            },
        ));
        none(draft(&mut s, DraftIntent::Text("A different task".into())));
        assert!(view(&s).composer.unwrap().can_send);
        none(draft(&mut s, DraftIntent::Text("A real opening".into())));
        assert!(!view(&s).composer.unwrap().can_send);
    }
}
#[test]
fn failed_and_uncertain_receipts_show_only_the_bounded_service_detail() {
    let detail = "界".repeat(200);
    for (state, title) in [("failed", "Start failed"), ("uncertain", "Start uncertain")] {
        let (mut s, _) = open();
        composer(&mut s);
        none(draft(&mut s, DraftIntent::Text("Start".into())));
        let mut post = one(draft(&mut s, start()));
        let handle = view(&s).composer.unwrap().started.unwrap();
        opening(&mut s, handle);
        let receipt = json!({"id":"service","revision":1,"state":state,"created_ms":0,
            "error":format!(" \u{0}{detail}extra")});
        none(s.answer(&mut post, reply(202, receipt.to_string().as_bytes())));
        let opening = view(&s).opening.unwrap();
        let failure = match (state, opening.phase) {
            ("failed", StartPhase::Failed(failure)) => failure,
            ("uncertain", StartPhase::Uncertain(Some(failure))) => {
                assert_eq!(
                    opening.status,
                    "The lead may have started. Dogsled did not retry it."
                );
                failure
            }
            _ => panic!("expected a {state} receipt"),
        };
        let RequestError::Unavailable { view, .. } = failure else {
            panic!("expected launch failure details")
        };
        assert_eq!(view.title, title);
        assert_eq!(view.description.as_deref(), Some(detail.as_str()));
        none(observe(
            &mut s,
            Demand {
                composer: true,
                ..Demand::default()
            },
        ));
        let c = s.core.view().lead.unwrap().composer.unwrap();
        assert!(c.text.is_empty());
        assert!(!c.can_send);
        assert!(c.failure.is_none() && c.notice.is_none());
    }
}
#[test]
fn only_the_ready_address_of_a_start_can_seed_history() {
    let (mut s, mut f) = open();
    composer(&mut s);
    none(draft(&mut s, DraftIntent::Text("Land the work".into())));
    let mut post = one(draft(&mut s, start()));
    let prompt = summary(&post).2["prompt"].as_str().unwrap().to_string();
    let h = view(&s).composer.unwrap().started.unwrap();
    opening(&mut s, h);
    let receipt = |rev, state, phase: Option<&str>| json!({"id":"service","revision":rev,"state":state,"phase":phase,"created_ms":10,"address":{"host":"peer","pane":"w1"}});
    f.lead_starts = Some(
        serde_json::from_value(json!([receipt(2, "dispatching", Some("allocating"))])).unwrap(),
    );
    none(publish(&mut s, &mut f));
    assert_eq!(view(&s).opening.unwrap().phase, StartPhase::Saving);
    none(s.answer(
        &mut post,
        reply(202, receipt(2, "dispatching", None).to_string().as_bytes()),
    ));
    assert_eq!(
        view(&s).opening.unwrap().launch_phase.as_deref(),
        Some("allocating")
    );
    none(observe(&mut s, Demand::default()));
    f.lead_starts =
        Some(serde_json::from_value(json!([receipt(3, "ready", Some("ready"))])).unwrap());
    none(publish(&mut s, &mut f));
    assert!(s.core.view().selection.is_none());
    opening(&mut s, h);
    assert_eq!(view(&s).opening.unwrap().bound, Some(key("peer", "w1")));
    for (host, count) in [("local", 0), ("peer", 1), ("local", 0), ("peer", 1)] {
        let t = key(host, "w1");
        let id = select(&mut s, &t);
        none(s.text(1, agent_event(id, "w1", "native", None)));
        // The composer reads the Pi session's model and effort, and sends nothing.
        let reads = requests(s.event(AppEvent::Thread(thread::Event::Observe {
            target: Some(t),
            regions: vec![thread::Region::Composer],
        })));
        assert_eq!(reads.len(), 1, "one session settings read");
        assert_eq!(
            summary(&reads[0]),
            (
                "GET".into(),
                format!("/api/agents/{host}/w1/settings"),
                Value::Null
            )
        );
        let out = s.core.view().thread.unwrap().composer.unwrap().outbox;
        assert_eq!(out.len(), count);
        if count > 0 {
            assert_eq!(out[0].delivery, thread::Delivery::Sent);
            assert_eq!(out[0].message, prompt)
        }
    }
}
#[test]
fn only_the_accepted_service_id_can_bind_the_opening_once() {
    let (mut s, mut f) = open();
    composer(&mut s);
    none(draft(&mut s, DraftIntent::Text("Land the work".into())));
    let mut post = one(draft(&mut s, start()));
    let handle = view(&s).composer.unwrap().started.unwrap();
    let receipt = |id: &str, revision: u64, state: &str, pane: &str| json!({"id":id,"revision":revision,"state":state,"address":{"host":"peer","pane":pane},"created_ms":0});
    let show = |s: &Shell| match s.core.view().team.unwrap() {
        team::TeamView::Start(v) => v,
        _ => panic!("displayed start"),
    };
    let region = |s: &mut Shell, region| {
        none(s.event(AppEvent::Team(team::Event::Observe { region })));
    };
    region(&mut s, team::Region::Start(handle));
    // The nonce is the request key, not a receipt ID; another ID never binds.
    f.lead_starts = Some(
        serde_json::from_value(json!([
            receipt("different", 5, "ready", "lead"),
            receipt("ab".repeat(16).as_str(), 6, "ready", "lead"),
            receipt("service", 1, "ready", "wrong")
        ]))
        .unwrap(),
    );
    none(publish(&mut s, &mut f));
    none(
        s.answer(
            &mut post,
            reply(
                202,
                receipt("service", 2, "dispatching", "launch")
                    .to_string()
                    .as_bytes(),
            ),
        ),
    );
    assert_eq!(show(&s).phase, StartPhase::Dispatching);
    assert_eq!(show(&s).bound, None);
    f.lead_starts =
        Some(serde_json::from_value(json!([receipt("service", 3, "ready", "new")])).unwrap());
    none(publish(&mut s, &mut f));
    assert_eq!(show(&s).bound, Some(key("peer", "new")));
    f.lead_starts =
        Some(serde_json::from_value(json!([receipt("service", 4, "ready", "elsewhere")])).unwrap());
    none(publish(&mut s, &mut f));
    assert_eq!(show(&s).bound, Some(key("peer", "new")));
    region(&mut s, team::Region::Home);
    let Some(team::TeamView::Home { starts }) = s.core.view().team else {
        panic!()
    };
    assert_eq!(
        starts.iter().map(|p| p.handle).collect::<Vec<_>>(),
        [handle]
    );
    f.agents
        .as_mut()
        .unwrap()
        .push(serde_json::from_value(json!({"host":"peer","pane":"new","state":"idle"})).unwrap());
    none(publish(&mut s, &mut f));
    assert!(
        matches!(s.core.view().team, Some(team::TeamView::Home { starts }) if starts.is_empty())
    );
}
#[test]
fn healthy_repository_removal_blocks_send_until_the_repository_is_chosen_again() {
    let (mut s, mut f) = open();
    composer(&mut s);
    none(draft(&mut s, DraftIntent::Text("Keep me".into())));
    let list = f.repos.take().unwrap();
    f.repos = Some(Default::default());
    none(publish(&mut s, &mut f));
    none(draft(&mut s, start()));
    f.repos = Some(list);
    none(publish(&mut s, &mut f));
    none(draft(&mut s, start()));
    none(draft(&mut s, DraftIntent::Repository("owner/repo".into())));
    let post = one(draft(&mut s, start()));
    assert_eq!(summary(&post).2["prompt"], "Keep me");
}
#[test]
fn draft_images_survive_placement_changes_and_a_confirmed_refusal() {
    let (mut s, mut f) = open();
    composer(&mut s);
    let attach = || DraftIntent::Attach {
        content_type: "image/png".into(),
        bytes: b"\x89PNG\r\n\x1a\n".to_vec(),
    };
    let mut upload = one(draft(&mut s, attach()));
    assert_eq!(upload.operation.method, "POST");
    assert!(upload.operation.url.ends_with("/api/lead-attachments"));
    assert_eq!(upload.operation.body, b"\x89PNG\r\n\x1a\n");
    none(draft(&mut s, DraftIntent::Location(Some("peer".into()))));
    assert_eq!(view(&s).composer.unwrap().location.as_deref(), Some("peer"));
    none(draft(&mut s, start()));
    none(s.answer(
        &mut upload,
        reply(StageLeadAttachment::SUCCESS, br#"{"name":"one.png"}"#),
    ));
    let mut upload = one(draft(&mut s, attach()));
    none(draft(&mut s, DraftIntent::Location(None)));
    none(s.answer(
        &mut upload,
        reply(StageLeadAttachment::SUCCESS, br#"{"name":"two.png"}"#),
    ));

    let c = view(&s).composer.unwrap();
    assert_eq!(c.location, None);
    assert!(c.can_send);
    let preview = one(draft(&mut s, DraftIntent::Preview(Some(c.images[0].id))));
    assert_eq!(preview.operation.method, "GET");
    assert!(
        preview
            .operation
            .url
            .ends_with("/api/attachments/one%2Epng")
    );
    let mut post = one(draft(&mut s, start()));
    let body = json!({"repo":"owner/repo","prompt":"","attachments":["one.png","two.png"]});
    assert_eq!(summary(&post).2, body);
    none(s.answer(&mut post, reply(503, br#"{"LeadNotAccepted":{}}"#)));
    let c = view(&s).composer.unwrap();
    assert!(c.images.is_empty());
    assert!(c.failure.is_none() && !c.can_send);
    let handle = c.started.unwrap();
    opening(&mut s, handle);
    let v = view(&s);
    let refused = v.opening.unwrap();
    assert!(matches!(
        refused.failure,
        Some(team::StartFailure::NotAccepted(_))
    ));
    assert!(refused.can_restore);
    none(event(
        &mut s,
        Event::RestoreDraft {
            identity: v.identity,
            handle,
        },
    ));
    none(observe(
        &mut s,
        Demand {
            composer: true,
            ..Demand::default()
        },
    ));

    none(draft(&mut s, DraftIntent::Location(Some("peer".into()))));
    let mut post = one(draft(
        &mut s,
        DraftIntent::Start {
            request_nonce: vec![0xcd; 16],
        },
    ));
    let mut body = body;
    body["host"] = json!("peer");
    assert_eq!(summary(&post).2, body);
    none(s.answer(
        &mut post,
        reply(
            202,
            br#"{"id":"service","revision":1,"state":"accepted","created_ms":0}"#,
        ),
    ));
    none(draft(&mut s, DraftIntent::Text("Newer text".into())));
    f.lead_starts = Some(
        serde_json::from_value(
            json!([{"id":"service","revision":2,"state":"failed","created_ms":0}]),
        )
        .unwrap(),
    );
    none(publish(&mut s, &mut f));
    let c = view(&s).composer.unwrap();
    assert!(c.can_send);
    assert_eq!(c.text, "Newer text");
    assert_eq!(c.location.as_deref(), Some("peer"));
    assert!(c.images.is_empty());
    assert!(c.failure.is_none());
}
#[test]
fn consecutive_starts_keep_their_own_sidebar_row_and_ready_notice() {
    let (mut s, mut f) = open();
    composer(&mut s);
    none(draft(&mut s, DraftIntent::Text("First task".into())));
    let mut first = one(draft(&mut s, start()));
    let c = view(&s).composer.unwrap();
    assert!(c.text.is_empty() && c.notice.is_none() && !c.can_send);
    let first_handle = c.started.unwrap();
    none(draft(&mut s, DraftIntent::Text("Second task".into())));
    let mut second = one(draft(
        &mut s,
        DraftIntent::Start {
            request_nonce: vec![2; 16],
        },
    ));
    let second_handle = view(&s).composer.unwrap().started.unwrap();
    let rows = s
        .core
        .view()
        .home
        .unwrap()
        .list
        .unwrap()
        .repos
        .into_iter()
        .flat_map(|repo| repo.starts)
        .map(|row| (row.handle, row.title, row.phase))
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        [
            (second_handle, "Second task".into(), StartPhase::Saving),
            (first_handle, "First task".into(), StartPhase::Saving)
        ]
    );
    none(draft(&mut s, DraftIntent::Text("Unsent third task".into())));
    none(s.answer(
        &mut second,
        reply(
            202,
            br#"{"id":"second","revision":1,"state":"accepted","created_ms":0}"#,
        ),
    ));
    assert!(view(&s).ready.is_empty());
    none(s.answer(&mut first, reply(202, br#"{"id":"first","revision":1,"state":"ready","created_ms":0,"address":{"host":"peer","pane":"w1"}}"#)));
    // Leave the composer before the second ready publication. It shares a frame with inventory.
    none(observe(&mut s, Demand::default()));
    f.lead_starts = Some(serde_json::from_value(json!([{"id":"second","revision":2,"state":"ready","created_ms":0,"address":{"host":"local","pane":"w1"}}])).unwrap());
    none(publish(&mut s, &mut f));
    let v = view(&s);
    assert_eq!(
        v.ready,
        [
            ReadyLead {
                handle: first_handle,
                title: "First task".into()
            },
            ReadyLead {
                handle: second_handle,
                title: "Second task".into()
            }
        ]
    );
    none(event(
        &mut s,
        Event::ReadyNotified {
            identity: v.identity,
            handles: vec![first_handle, second_handle],
        },
    ));
    none(publish(&mut s, &mut f));
    assert!(s.core.view().lead.is_none());
    none(observe(
        &mut s,
        Demand {
            composer: true,
            ..Demand::default()
        },
    ));
    let c = view(&s).composer.unwrap();
    assert_eq!(c.text, "Unsent third task");
    assert!(c.can_send && c.notice.is_none());
}
#[test]
fn a_new_lead_slash_uses_the_draft_repository_and_only_edits_the_prompt() {
    let (mut shell, mut snapshot) = open();
    composer(&mut shell);
    for agent in snapshot.agents.as_mut().unwrap() {
        agent.repository = Some("github.com/owner/repo".into());
    }
    none(publish(&mut shell, &mut snapshot));
    none(draft(
        &mut shell,
        DraftIntent::Repository("owner/repo".into()),
    ));
    none(draft(
        &mut shell,
        DraftIntent::Location(Some("peer".into())),
    ));
    let mut read = one(draft(&mut shell, DraftIntent::Text("/rev".into())));
    assert_eq!(summary(&read).1, "/api/agents/peer/w1/settings");
    none(shell.answer(&mut read, reply(200, br#"{"model":null,"thinking":"off","models":[],"commands":[{"name":"review","source":"extension"}]}"#)));
    assert_eq!(
        view(&shell).composer.unwrap().commands.unwrap().choices[0].name,
        "review"
    );
    none(draft(
        &mut shell,
        DraftIntent::ChooseCommand("review".into()),
    ));
    assert_eq!(view(&shell).composer.unwrap().text, "/review ");
}

fn answer_receipts(s: &mut Shell, entries: Value) {
    let mut read = s.receipt_reads.pop().expect("host receipt read");
    let data = json!({"entries": entries}).to_string();
    none(s.answer(&mut read, reply(200, data.as_bytes())));
}

#[test]
fn home_uses_the_exact_reply_and_launch_choices_belong_only_to_the_new_draft() {
    let (mut s, mut f) = open();
    let demand = Demand {
        composer: true,
        ..Demand::default()
    };
    let mut models = one(observe(&mut s, demand.clone()));
    none(s.answer(&mut models, reply(503, b"")));
    none(publish(&mut s, &mut f));
    none(observe(&mut s, Demand::default()));
    let mut models = one(observe(&mut s, demand));
    assert_eq!(
        summary(&models),
        ("GET".into(), "/api/models".into(), Value::Null)
    );
    let catalog = json!({"models":[{"model":{"provider":"p","id":"a"},"thinking":["high"],"name":"Fast","scoped":true},{"model":{"provider":"p","id":"b"},"thinking":["low"]}]});
    none(s.answer(&mut models, reply(200, catalog.to_string().as_bytes())));
    let home = |s: &Shell| s.core.view().home.unwrap();
    let unread = |s: &Shell| {
        home(s)
            .list
            .unwrap()
            .since_you_left
            .unwrap()
            .into_iter()
            .map(|r| r.said)
            .collect::<Vec<_>>()
    };
    assert!(home(&s).list.unwrap().since_you_left.is_none());
    answer_receipts(&mut s, json!([]));
    for (i, word) in [(0, "First"), (1, "Second")] {
        let a = &mut f.agents.as_mut().unwrap()[i];
        a.said = Some(word.into());
        a.reply = Some(dogsled_contract::agents::ReplyStamp {
            session: "same".into(),
            id: "edge".into(),
        });
        none(publish(&mut s, &mut f))
    }
    assert_eq!(unread(&s), ["Second", "First"]);
    s.event(AppEvent::Home(home::Event::Clock { now_ms: 20_000 }));
    answer_receipts(
        &mut s,
        json!([{"host":"peer","pane":"w1","session":"same","id":"edge"}]),
    );
    assert_eq!(unread(&s), ["First"]);
    none(draft(
        &mut s,
        DraftIntent::BrowseModels(Some(PickerWindow {
            // Every term matches the name or the provider/id: "p" the provider, "FAST" the name.
            query: " P  FAST ".into(),
            offset: 0,
            limit: 10,
        })),
    ));
    let p = view(&s).composer.unwrap().picker;
    assert_eq!(p.total, 1);
    assert!(p.choices[0].scoped);
    none(draft(
        &mut s,
        DraftIntent::Select(Selection::Model(p.choices[0].model.clone())),
    ));
    none(draft(
        &mut s,
        DraftIntent::Select(Selection::Effort("high".into())),
    ));
    none(draft(
        &mut s,
        DraftIntent::Select(Selection::Model(ModelId {
            provider: "p".into(),
            id: "b".into(),
        })),
    ));
    let p = view(&s).composer.unwrap().picker;
    assert_eq!(p.effort, None);
    assert!(p.choices.is_empty());
    none(draft(
        &mut s,
        DraftIntent::Select(Selection::Effort("low".into())),
    ));
    none(draft(&mut s, DraftIntent::Text("Start".into())));
    none(draft(
        &mut s,
        DraftIntent::Start {
            request_nonce: vec![],
        },
    ));
    let post = one(draft(&mut s, start()));
    assert_eq!(
        summary(&post).2,
        json!({"repo":"owner/repo","prompt":"Start","model":{"provider":"p","id":"b"},"thinking":"low"})
    );
}
#[test]
fn settings_show_applied_effort_and_switches_wait_for_publication() {
    let (mut s, mut f) = open();
    let t = key("peer", "w1");
    let id = select(&mut s, &t);
    none(s.text(1, agent_event(id, "w1", "one", None)));
    let demand = Demand {
        fleet: true,
        agent: Some(t.clone()),
        ..Demand::default()
    };
    let mut old = one(observe(&mut s, demand));
    assert_eq!(
        summary(&old),
        (
            "GET".into(),
            "/api/agents/peer/w1/settings".into(),
            Value::Null
        )
    );
    let mut read = one(s.text(1, agent_event(id, "w1", "two", None)));
    none(s.answer(&mut old, reply(403, b"")));
    let settings = |level: &str| {
        json!({"model":{"provider":"p","id":"m"},"thinking":level,"models":[{"model":{"provider":"p","id":"m"},"thinking":["low","medium","high"]}]}).to_string()
    };
    none(s.answer(&mut read, reply(200, settings("low").as_bytes())));
    let v = view(&s);
    let a = v.agent_switch.unwrap();
    assert_eq!(a.label, "Autonomous · from lead");
    assert!(!a.enabled);
    none(event(
        &mut s,
        Event::Switch {
            identity: v.identity,
            generation: a.generation,
            target: Some(t.clone()),
            on: false,
        },
    ));
    let e = Event::Settings {
        identity: v.identity,
        target: t,
        generation: v.settings.unwrap().generation,
        change: Selection::Effort("high".into()),
    };
    let mut post = one(event(&mut s, e.clone()));
    assert_eq!(
        summary(&post),
        (
            "POST".into(),
            "/api/agents/peer/w1/settings".into(),
            json!({"thinking":"high"})
        )
    );
    none(event(&mut s, e));
    none(s.answer(&mut post, reply(200, settings("medium").as_bytes())));
    assert_eq!(
        view(&s).settings.unwrap().picker.unwrap().effort.as_deref(),
        Some("medium")
    );
    let e = Event::Switch {
        identity: v.identity,
        target: None,
        generation: v.fleet_switch.unwrap().generation,
        on: true,
    };
    let mut post = one(event(&mut s, e.clone()));
    assert_eq!(
        summary(&post),
        (
            "POST".into(),
            "/api/autonomy/fleet".into(),
            json!({"on":true})
        )
    );
    none(event(&mut s, e));
    none(s.answer(&mut post, reply(200, br#"{"on":true}"#)));
    let fleet = view(&s).fleet_switch.unwrap();
    assert_eq!(fleet.state, SwitchState::AwaitingPublication);
    assert_eq!(fleet.on, Some(false));
    f.autonomy.as_mut().unwrap().fleet.push("local".into());
    none(publish(&mut s, &mut f));
    assert_eq!(view(&s).fleet_switch.unwrap().on, Some(true));
    f.autonomy.as_mut().unwrap().fleet.clear();
    f.agents.as_mut().unwrap()[1].autonomous = None;
    none(publish(&mut s, &mut f));
    let switch = view(&s).agent_switch.unwrap();
    assert!(switch.enabled);
    let intent = Event::Switch {
        identity: v.identity,
        target: switch.target,
        generation: switch.generation,
        on: true,
    };
    let mut agent_post = one(event(&mut s, intent.clone()));
    assert_eq!(
        summary(&agent_post),
        (
            "POST".into(),
            "/api/agents/peer/w1/autonomy".into(),
            json!({"on":true})
        )
    );
    none(event(&mut s, intent));
    let mut read = one(s.text(1, agent_event(id, "w1", "three", None)));
    none(s.answer(&mut agent_post, reply(401, b"")));
    assert_eq!(s.core.view().entrance, Entrance::Portal);
    none(s.answer(&mut read, reply(404, br#"{"code":"settings_unavailable"}"#)));
    assert!(view(&s).settings.unwrap().error.is_none());
    let mut read = one(s.text(1, agent_event(id, "w1", "four", None)));
    none(s.answer(&mut read, reply(404, br#"{"code":"another"}"#)));
    assert!(matches!(
        view(&s).settings.unwrap().error,
        Some(Failure::Common(RequestError::NotFound { .. }))
    ));
}
#[test]
fn a_worker_switch_names_its_lead_instead_of_a_sentence() {
    let (mut s, mut f) = open();
    let t = key("peer", "w1");
    let id = select(&mut s, &t);
    none(s.text(1, agent_event(id, "w1", "one", None)));
    let demand = Demand {
        agent: Some(t),
        ..Demand::default()
    };
    let _settings = one(observe(&mut s, demand));
    let worker = &mut f.agents.as_mut().unwrap()[1];
    worker.autonomous = None;
    worker.launch = Some("confirmed".into());
    none(publish(&mut s, &mut f));
    let a = view(&s).agent_switch.unwrap();
    assert_eq!(
        (a.label.as_str(), a.on, a.enabled),
        ("Autonomous · from lead", Some(false), false)
    );
}
#[test]
fn the_picker_reads_settings_again_when_pi_publishes_them() {
    // A restarted Pi shows idle before it publishes its settings. Serve stamps the
    // publication, and only a new stamp, not a repeat of the same event, reads them again.
    let stamped = |id: u64, stamp: Option<u64>| {
        let event: dogsled_contract::agents::AgentEvent = serde_json::from_value(json!({
            "session": {"availability": "available", "key": "resumed"},
            "kind": "pane.agent_status_changed", "pane": "w1", "state": "idle",
            "settings": stamp,
        }))
        .unwrap();
        test_shell::text(&dogsled_contract::live::ServerFrame::Agent {
            id,
            event: Box::new(event),
        })
    };
    let (mut s, _) = open();
    let t = key("peer", "w1");
    let id = select(&mut s, &t);
    none(s.text(1, stamped(id, None)));
    let demand = Demand {
        agent: Some(t),
        ..Demand::default()
    };
    let mut read = one(observe(&mut s, demand));
    assert_eq!(summary(&read).1, "/api/agents/peer/w1/settings");
    none(s.answer(&mut read, reply(404, br#"{"code":"settings_unavailable"}"#)));
    let settings = view(&s).settings.unwrap();
    assert!(settings.picker.is_none() && settings.error.is_none());
    none(s.text(1, stamped(id, None)));
    let mut read = one(s.text(1, stamped(id, Some(4))));
    assert_eq!(summary(&read).1, "/api/agents/peer/w1/settings");
    let published = json!({"model":{"provider":"p","id":"m"},"thinking":"low","models":[{"model":{"provider":"p","id":"m"},"thinking":["low","high"]}]});
    none(s.answer(&mut read, reply(200, published.to_string().as_bytes())));
    let picker = view(&s).settings.unwrap().picker.unwrap();
    assert_eq!(picker.effort.as_deref(), Some("low"));
}
#[test]
fn metrics_keeps_only_the_requested_report_and_filters_without_http() {
    let (mut s, _) = open();
    let mut a = one(observe(
        &mut s,
        Demand {
            metrics: true,
            ..Demand::default()
        },
    ));
    assert_eq!(
        summary(&a),
        (
            "GET".into(),
            "/api/metrics?window=week&group=tool&run_group=profile".into(),
            Value::Null
        )
    );
    let q = Query {
        window: Window::Day,
        group: ToolGroup::Host,
        run_group: RunGroup::Harness,
    };
    let mut b = one(event(&mut s, Event::Metrics(MetricsIntent::Query(q))));
    assert_eq!(
        summary(&b),
        (
            "GET".into(),
            "/api/metrics?window=day&group=host&run_group=harness".into(),
            Value::Null
        )
    );
    let report = json!({"version":2,"window":"day","tool_group":"host","run_group":"harness","until_ms":100,"hosts":[],"tools":[{"tool":"read","group":"local","calls":2,"errors":0,"unknown_status":1,"running":1,"result_p50":null,"result_total":0,"duration":dogsled_contract::metrics::Histogram::default(),"result_sizes":dogsled_contract::metrics::CharHistogram::default()}],"injections":[],"owner_waits":[],"runs":[]});
    none(s.answer(&mut b, reply(200, report.to_string().as_bytes())));
    none(s.answer(&mut a, reply(503, b"")));
    let tables = |s: &Shell| match view(s).metrics.unwrap().report {
        ReportState::Ready(t) => t,
        _ => panic!("requested report"),
    };
    assert_eq!(tables(&s).tools[0].error_rate, None);
    assert_eq!(tables(&s).waits[0].durations.p50, None);
    none(event(
        &mut s,
        Event::Metrics(MetricsIntent::Filter(" other ".into())),
    ));
    assert!(tables(&s).tools.is_empty());
    none(event(
        &mut s,
        Event::Metrics(MetricsIntent::Filter(" RE ".into())),
    ));
    assert_eq!(tables(&s).tools.len(), 1);
    none(event(
        &mut s,
        Event::Metrics(MetricsIntent::Sort(Column::Error)),
    ));
}
