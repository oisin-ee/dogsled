use super::*;
use serde_json::json;

fn work(index: Option<PullRequestIndex>, gaps: Vec<ObservationGap>) -> LeadWork {
    LeadWork {
        pulls: index,
        gaps,
        published_ms: 300_000,
        ..LeadWork::default()
    }
}

fn team() -> LeadTeam {
    LeadTeam {
        lead_id: "root".into(),
        host: "local".into(),
        pane: Some("pane".into()),
        address: Some(AgentAddress::local("pane")),
        members: vec![],
        receipts: vec![],
    }
}

fn pulls_root(pulls: Pulls) -> Element {
    rsx! { PullRequests { pulls, team: None } }
}

fn render<P: Clone + 'static>(component: fn(P) -> Element, props: P) -> String {
    let mut dom = VirtualDom::new_with_props(component, props);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

fn row(number: u64, title: &str, member: Option<&str>, state: &str) -> serde_json::Value {
    json!({"lead_id":"root", "member_id":member,"number":number,"title":title,
        "url": format!("https://github.com/owner/repo/pull/{number}"), "state": state,
        "checks":"success","author":"alice","head_repository":"owner/repo",
        "head_ref":"reused","head_oid":number.to_string(),"base_ref":"main"})
}

#[test]
fn pull_requests_put_the_lead_first_keep_reused_branch_history_and_link_to_github()
-> Result<(), serde_json::Error> {
    let mut unrelated = row(44, "Unrelated PR", None, "open");
    unrelated["lead_id"] = json!("other");
    let index = serde_json::from_value(
        json!({"repositories":[{"repository":"owner/repo","revision":1,
        "fetched_ms":60000,"availability":"available","pulls":[row(10,"Old member PR",Some("old"),"merged"),
        row(12,"New member PR",Some("new"),"open"), row(8,"Lead PR",None,"draft"), unrelated]}]}),
    )?;
    let pulls =
        work(Some(index), vec![]).prs(Some(&team()), Some("github.com/owner/repo"), 300_000);
    let html = render(pulls_root, pulls);
    assert!(
        ["Lead PR", "New member PR", "Old member PR"]
            .map(|title| html.find(title).expect(title))
            .is_sorted(),
        "{html}"
    );
    for expected in [
        "#8",
        "Draft",
        "Open",
        "Merged",
        "Checks pass",
        "alice",
        "https://github.com/owner/repo/pull/12",
    ] {
        assert!(html.contains(expected), "{html}");
    }
    assert!(!html.contains("Unrelated PR"));
    Ok(())
}

#[test]
fn pull_requests_distinguish_first_read_failure_with_age_unavailable_and_known_empty()
-> Result<(), serde_json::Error> {
    let index = |availability: &str, fetched: Option<u64>, error: Option<&str>, pulls: Vec<_>| {
        serde_json::from_value(
            json!({"repositories":[{"repository":"owner/repo","revision":1,"fetched_ms":fetched,
            "availability":availability,"error":error,"pulls":pulls}]}),
        )
    };
    let expected = [
        (
            Some(index("unavailable", None, None, vec![])?),
            "Reading pull requests from GitHub…",
            false,
        ),
        (
            Some(index(
                "stale",
                Some(60_000),
                Some("quota"),
                vec![row(12, "Last good row", None, "closed")],
            )?),
            "Last read 4m ago. GitHub did not answer; retrying.",
            true,
        ),
        (
            Some(index("failed", None, Some("quota"), vec![])?),
            "Pull requests unavailable",
            false,
        ),
        (None, "Pull requests unavailable: peer offline", false),
        (
            Some(index("available", Some(60_000), None, vec![])?),
            "No pull requests yet.",
            false,
        ),
    ];
    for (index, text, retained) in expected {
        let gaps = index.is_none().then(|| ObservationGap {
            domain: "pull_requests".into(),
            availability: Availability::Unavailable,
            detail: "peer offline".into(),
        });
        let pulls = work(index, gaps.into_iter().collect()).prs(
            Some(&team()),
            Some("github.com/owner/repo"),
            300_000,
        );
        let html = render(pulls_root, pulls);
        assert!(html.contains(text), "{html}");
        assert_eq!(html.contains("Last good row"), retained, "{html}");
        assert_eq!(html.contains("Closed"), retained, "{html}");
        assert_eq!(
            html.contains("No pull requests yet."),
            text == "No pull requests yet.",
            "{html}"
        );
    }
    Ok(())
}

#[test]
fn recorded_root_can_show_a_receipt_without_a_live_pane_but_never_on_a_reused_pane() {
    let mut record = team();
    record.address = None;
    let work = LeadWork {
        teams: Some(vec![record]),
        ..LeadWork::default()
    };
    let pane = AgentAddress::local("pane");
    assert_eq!(
        work.root(&pane, false).map(|team| team.lead_id.as_str()),
        Some("root")
    );
    assert!(work.root(&pane, true).is_none());
    let peer_pane = AgentAddress {
        host: "peer".into(),
        ..pane
    };
    assert!(work.root(&peer_pane, false).is_none());
}

fn receipt_root(receipt: LeadReceipt) -> Element {
    rsx! { LandingReceipt { receipt } }
}

#[test]
fn landed_receipt_reports_only_proven_branch_removal() -> Result<(), serde_json::Error> {
    let mut receipt: LeadReceipt = serde_json::from_value(
        json!({"repository":"github.com/owner/repo","number":14,
      "head_ref":"topic","merge_oid":"abc123","workers_closed":3,"jobs_closed":2,"recorded_ms":4}),
    )?;
    for (removed, label) in [
        (Some(true), "branch removed"),
        (None, "branch not yet confirmed removed"),
        (Some(false), "branch still present"),
    ] {
        receipt.branch_removed = removed;
        let html = render(receipt_root, receipt.clone());
        for expected in [
            "Landed in main",
            "Pull request #14 merged",
            label,
            "3 workers and 2 jobs closed",
            "abc123",
        ] {
            assert!(html.contains(expected), "{html}");
        }
        assert_eq!(html.contains("branch removed"), removed == Some(true));
    }
    Ok(())
}

fn decision_root(decision: RepositoryDecision) -> Element {
    rsx! { RepositoryCard { decision, on_start: |_| {} } }
}

#[test]
fn repository_decision_lists_branches_and_uses_the_lead_start_request()
-> Result<(), serde_json::Error> {
    let decision: RepositoryDecision =
        serde_json::from_value(json!({"repository":"github.com/owner/repo","branches":[
            {"host":"peer","name":"feature/web","ahead":3,"pull_request":[12,"open"]},
            {"host":"local","name":"feature/ios","ahead":1,"pull_request":[13,"closed"]}
        ]}))?;
    let body = decision_body(&decision).expect("GitHub lead request");
    assert_eq!(body.repo, "owner/repo");
    for expected in [
        "github.com/owner/repo",
        "feature/web on peer: 3 commits",
        "feature/ios on local: 1 commit",
        "drop them",
    ] {
        assert!(body.prompt.contains(expected), "{}", body.prompt);
    }
    let html = render(decision_root, decision);
    for expected in [
        "Decision · repo",
        "feature/web",
        "3 commits",
        "PR #12 Open",
        "feature/ios",
        "1 commit",
        "PR #13 Closed",
        "Have a lead land them",
    ] {
        assert!(html.contains(expected), "{html}");
    }
    assert!(!html.contains("Drop both"));
    Ok(())
}

#[test]
fn repository_decision_offers_drop_only_when_every_branch_has_an_origin_item()
-> Result<(), serde_json::Error> {
    let decision: RepositoryDecision =
        serde_json::from_value(json!({"repository":"github.com/owner/repo","branches":[
            {"host":"local","name":"feature/web","item":"web-item","ahead":3,"pull_request":null},
            {"host":"local","name":"feature/ios","item":"ios-item","ahead":1,"pull_request":null}
        ]}))?;
    let bodies = super::drop_bodies(&decision).expect("both branches have items");
    assert_eq!(
        bodies
            .iter()
            .map(|body| (body.host.as_str(), body.item.as_str(), body.branch.as_str()))
            .collect::<Vec<_>>(),
        [
            ("local", "web-item", "feature/web"),
            ("local", "ios-item", "feature/ios")
        ]
    );
    let html = render(decision_root, decision.clone());
    assert!(html.contains("Drop both"), "{html}");
    let mut partial = decision;
    partial.branches[1].item = None;
    assert!(super::drop_bodies(&partial).is_none());
    assert!(!render(decision_root, partial).contains("Drop both"));
    Ok(())
}

fn control_root((hosts, selected): (Vec<portal_types::HostView>, String)) -> Element {
    let machine = crate::board::herdr_machine(&hosts, &selected).to_owned();
    rsx! { crate::agent_view::HerdrControl { machine, disabled: false, on_focus: |_| {} } }
}

#[test]
fn herdr_control_names_the_selected_machine_or_this_mac() -> Result<(), serde_json::Error> {
    let hosts: Vec<portal_types::HostView> = serde_json::from_value(json!([
        {"label":"local","hostname":"MacBook","os":"macos","service":"up","reachable":true,"cores":1,"eligible":true},
        {"label":"peer","hostname":"Build Mac","os":"macos","service":"up","reachable":true,"cores":1,"eligible":true}
    ]))?;
    for (selected, expected) in [
        ("local", "this Mac"),
        ("peer", "Build Mac"),
        ("other", "other"),
    ] {
        let html = render(control_root, (hosts.clone(), selected.into()));
        assert!(html.contains(&format!("Herdr · {expected} ↗")), "{html}");
        assert!(!html.contains("Lead host:"));
    }
    Ok(())
}
