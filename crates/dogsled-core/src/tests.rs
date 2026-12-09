use crate::{
    messages,
    region::{Recovery, Refresh, Region, RegionRendering, RequestError, Submission, ViewError},
    sample::{
        AuthOperation, AuthResult, Effect, Event, GreetingRegion, Sample, SignInOutcome, ViewModel,
    },
};
use crux_core::{Core, Request};
use crux_http::protocol::{HttpRequest, HttpResponse, HttpResult};

fn common_view(error: &RequestError) -> &ViewError {
    match error {
        RequestError::SignedOut { view, .. }
        | RequestError::NotFound { view }
        | RequestError::Denied { view, .. }
        | RequestError::BadInput { view, .. }
        | RequestError::RateLimited { view, .. }
        | RequestError::Unavailable { view, .. }
        | RequestError::Offline { view }
        | RequestError::InvalidReply { view } => view,
    }
}

fn session(core: &Core<Sample>, token: Option<&str>) -> Vec<Effect> {
    core.process_event(Event::Session {
        token: token.map(str::to_owned),
        api_url: "http://localhost".into(),
    })
}
fn session_greeting(core: &Core<Sample>) {
    let mut request = http(session(core, Some("token")));
    core.resolve(&mut request, reply(200, br#"{"message":"Hello"}"#))
        .unwrap();
}
fn http(effects: Vec<Effect>) -> Request<HttpRequest> {
    effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Http(r) => Some(r),
            _ => None,
        })
        .expect("HTTP effect")
}
fn auth(effects: Vec<Effect>) -> Request<AuthOperation> {
    effects
        .into_iter()
        .find_map(|e| match e {
            Effect::Auth(r) => Some(r),
            _ => None,
        })
        .expect("Auth effect")
}
fn reply(status: u16, body: &[u8]) -> HttpResult {
    HttpResult::Ok(HttpResponse::status(status).body(body.to_vec()).build())
}
fn start(core: &Core<Sample>) -> Vec<Effect> {
    std::iter::once(Event::Start {
        api_url: "http://localhost".into(),
    })
    .chain(std::iter::once(Event::Session {
        token: Some("token".into()),
        api_url: "http://localhost".into(),
    }))
    .flat_map(|event| core.process_event(event))
    .collect()
}
fn greeting(core: &Core<Sample>) {
    let mut request = http(start(core));
    core.resolve(&mut request, reply(200, br#"{"message":"Hello"}"#))
        .unwrap();
}
fn error_of(region: &GreetingRegion) -> &ViewError {
    match region {
        GreetingRegion::Failed(e) => common_view(e),
        GreetingRegion::Ready {
            refresh: Refresh::Failed(e),
            ..
        } => common_view(e),
        _ => panic!("expected failure"),
    }
}

#[test]
fn recovery_wire_order_is_stable() {
    for (index, recovery) in [
        Recovery::Retry(Region::Greeting),
        Recovery::LoadLatest(Region::Greeting),
        Recovery::SignIn,
        Recovery::GoBack,
        Recovery::SignOut,
    ]
    .into_iter()
    .enumerate()
    {
        let bytes = bincode::serialize(&recovery).unwrap();
        assert_eq!(&bytes[..4], &(index as u32).to_le_bytes());
        assert_eq!(bincode::deserialize::<Recovery>(&bytes).unwrap(), recovery);
    }
}

#[test]
fn region_rendering_serializes_cases_and_typed_payloads() {
    let error = RequestError::Offline {
        view: messages::error(
            "Offline",
            "Try again.",
            Some(Recovery::Retry(Region::Greeting)),
        ),
    };
    let cases = [
        (RegionRendering::Loading, serde_json::json!("Loading"), 0),
        (
            RegionRendering::CommonFailure(error.clone()),
            serde_json::json!({ "CommonFailure": error }),
            1,
        ),
        (
            RegionRendering::DeclaredFailure,
            serde_json::json!("DeclaredFailure"),
            2,
        ),
        (
            RegionRendering::Ready {
                refresh: Refresh::Idle,
            },
            serde_json::json!({ "Ready": { "refresh": "Idle" } }),
            3,
        ),
        (
            RegionRendering::Ready {
                refresh: Refresh::Refreshing,
            },
            serde_json::json!({ "Ready": { "refresh": "Refreshing" } }),
            3,
        ),
        (
            RegionRendering::Ready {
                refresh: Refresh::Failed(error.clone()),
            },
            serde_json::json!({ "Ready": { "refresh": { "Failed": error } } }),
            3,
        ),
        (
            RegionRendering::NotApplicable,
            serde_json::json!("NotApplicable"),
            4,
        ),
    ];
    for (rendering, expected_json, index) in cases {
        assert_eq!(serde_json::to_value(&rendering).unwrap(), expected_json);
        let mut expected_bytes = (index as u32).to_le_bytes().to_vec();
        match &rendering {
            RegionRendering::CommonFailure(error) => {
                expected_bytes.extend(bincode::serialize(error).unwrap());
            }
            RegionRendering::Ready { refresh } => {
                expected_bytes.extend(bincode::serialize(refresh).unwrap());
            }
            _ => {}
        }
        assert_eq!(bincode::serialize(&rendering).unwrap(), expected_bytes);
    }
}

#[test]
fn sign_out_recovery_has_plain_english_copy() {
    let view = messages::error("Session ended", "", Some(Recovery::SignOut));
    assert_eq!(view.actions.len(), 1);
    assert_eq!(view.actions[0].label, "Sign out");
    assert_eq!(view.actions[0].recovery, Recovery::SignOut);
}

#[test]
fn sign_out_recovery_matches_the_sign_out_event() {
    for result in [AuthResult::Ok, AuthResult::Err("SDK unavailable".into())] {
        let direct = Core::<Sample>::new();
        let recovery = Core::<Sample>::new();
        for core in [&direct, &recovery] {
            session_greeting(core);
        }
        let mut direct_read = http(direct.process_event(Event::RefreshGreeting));
        let mut recovery_read = http(recovery.process_event(Event::RefreshGreeting));
        let direct_effects = direct.process_event(Event::SignOut);
        let recovery_effects = recovery.process_event(Event::Recover(Recovery::SignOut));
        for effects in [&direct_effects, &recovery_effects] {
            assert_eq!(effects.len(), 2);
            assert!(
                effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::Render(_)))
            );
        }
        let mut direct_auth = auth(direct_effects);
        let mut recovery_auth = auth(recovery_effects);
        assert!(matches!(direct_auth.operation, AuthOperation::SignOut));
        assert!(matches!(recovery_auth.operation, AuthOperation::SignOut));
        assert!(matches!(recovery.view().sign_out, Submission::Pending));
        assert_eq!(
            serde_json::to_value(direct.view()).unwrap(),
            serde_json::to_value(recovery.view()).unwrap()
        );
        assert!(direct.process_event(Event::SignOut).is_empty());
        assert!(
            recovery
                .process_event(Event::Recover(Recovery::SignOut))
                .is_empty()
        );
        direct.resolve(&mut direct_auth, result.clone()).unwrap();
        recovery
            .resolve(&mut recovery_auth, result.clone())
            .unwrap();
        assert_eq!(
            serde_json::to_value(direct.view()).unwrap(),
            serde_json::to_value(recovery.view()).unwrap()
        );
        direct
            .resolve(&mut direct_read, reply(200, br#"{"message":"Late"}"#))
            .unwrap();
        recovery
            .resolve(&mut recovery_read, reply(200, br#"{"message":"Late"}"#))
            .unwrap();
        assert_eq!(
            serde_json::to_value(direct.view()).unwrap(),
            serde_json::to_value(recovery.view()).unwrap()
        );
        let failed = matches!(result, AuthResult::Err(_));
        assert_eq!(recovery.view().signed_in, failed);
        assert_eq!(recovery.view().greeting.data().is_some(), failed);
    }
}

#[test]
fn greeting_success_and_session_isolation() {
    for replacement in [None, Some("other")] {
        let core = Core::<Sample>::new();
        let mut request = http(session(&core, Some("first")));
        session(&core, replacement);
        core.resolve(&mut request, reply(200, br#"{"message":"old account"}"#))
            .unwrap();
        assert_eq!(core.view().signed_in, replacement.is_some());
        assert!(core.view().greeting.data().is_none());
    }
    let core = Core::<Sample>::new();
    greeting(&core);
    assert_eq!(core.view().greeting.data().unwrap().message, "Hello");
    assert!(
        session(&core, None)
            .iter()
            .all(|e| matches!(e, Effect::Render(_)))
    );
    assert!(core.view().greeting.data().is_none());
}

#[test]
fn refresh_failure_policy_and_retry_are_shared() {
    let failures: &[(u16, &[u8], bool, &str)] = &[
        (
            401,
            br#"{"Unauthorized":{"message":"private detail"}}"#,
            true,
            "Sign in required",
        ),
        (
            403,
            br#"{"Forbidden":{"message":"private detail"}}"#,
            true,
            "No access",
        ),
        (404, br#"{"NotFound":{}}"#, true, "Not found"),
        (
            400,
            br#"{"BadInput":{"message":"private detail"}}"#,
            false,
            "Check your input",
        ),
        (
            429,
            br#"{"TooManyRequests":{"message":"private detail"}}"#,
            false,
            "Too many requests",
        ),
        (
            503,
            br#"{"ServiceUnavailable":{"message":"private detail"}}"#,
            false,
            "Temporarily unavailable",
        ),
        (503, b"malformed", false, "Unexpected response"),
        (200, b"malformed", false, "Unexpected response"),
        (
            201,
            br#"{"message":"wrong status"}"#,
            false,
            "Unexpected response",
        ),
    ];
    for &(status, body, clears, title) in failures {
        for ready in [false, true] {
            let core = Core::<Sample>::new();
            let mut request = if ready {
                greeting(&core);
                http(core.process_event(Event::RefreshGreeting))
            } else {
                http(start(&core))
            };
            let effects = core.resolve(&mut request, reply(status, body)).unwrap();
            assert!(
                effects.iter().all(|e| matches!(e, Effect::Render(_))),
                "no automatic retries"
            );
            let view = core.view();
            assert_eq!(view.greeting.data().is_some(), ready && !clears);
            let error = error_of(&view.greeting);
            assert_eq!(error.title, title);
            assert!(
                !serde_json::to_string(error)
                    .unwrap()
                    .contains("private detail")
            );
            if status == 400 {
                assert!(error.actions.is_empty());
            }
            if status == 403 {
                assert!(
                    matches!(&view.greeting, GreetingRegion::Failed(RequestError::Denied { message, .. }) if message == "private detail")
                );
            }
            if status == 404 {
                assert!(matches!(
                    view.greeting,
                    GreetingRegion::Failed(RequestError::NotFound { .. })
                ));
            }
        }
    }
    let core = Core::<Sample>::new();
    greeting(&core);
    let mut request = http(core.process_event(Event::RefreshGreeting));
    core.resolve(
        &mut request,
        HttpResult::Err(crux_http::HttpError::Io("private transport cause".into())),
    )
    .unwrap();
    let error = error_of(&core.view().greeting).clone();
    assert_eq!(error.title, "Connection failed");
    let mut retry = http(core.process_event(Event::Recover(error.actions[0].recovery.clone())));
    core.resolve(&mut retry, reply(200, br#"{"message":"Recovered"}"#))
        .unwrap();
    assert_eq!(core.view().greeting.data().unwrap().message, "Recovered");
}

#[test]
fn common_failures_retain_cases_and_messages_across_bincode() {
    let cases: &[(u16, &[u8], &str)] = &[
        (
            401,
            br#"{"Unauthorized":{"message":"server detail"}}"#,
            "SignedOut",
        ),
        (
            403,
            br#"{"Forbidden":{"message":"server detail"}}"#,
            "Denied",
        ),
        (404, br#"{"NotFound":{}}"#, "NotFound"),
        (
            400,
            br#"{"BadInput":{"message":"server detail"}}"#,
            "BadInput",
        ),
        (
            429,
            br#"{"TooManyRequests":{"message":"server detail"}}"#,
            "RateLimited",
        ),
        (
            503,
            br#"{"ServiceUnavailable":{"message":"server detail"}}"#,
            "Unavailable",
        ),
        (503, b"not a declared reply", "InvalidReply"),
    ];
    for &(status, body, expected) in cases {
        let core = Core::<Sample>::new();
        let mut request = http(start(&core));
        core.resolve(&mut request, reply(status, body)).unwrap();
        let view = core.view();
        let bytes = bincode::serialize(&view).unwrap();
        let decoded: ViewModel = bincode::deserialize(&bytes).unwrap();
        assert_eq!(decoded.greeting, view.greeting);
        let GreetingRegion::Failed(error) = decoded.greeting else {
            panic!("typed failure")
        };
        let (case, message) = match &error {
            RequestError::SignedOut { message, .. } => ("SignedOut", Some(message)),
            RequestError::Denied { message, .. } => ("Denied", Some(message)),
            RequestError::BadInput { message, .. } => ("BadInput", Some(message)),
            RequestError::RateLimited { message, .. } => ("RateLimited", Some(message)),
            RequestError::Unavailable { message, .. } => ("Unavailable", Some(message)),
            RequestError::NotFound { .. } => ("NotFound", None),
            RequestError::InvalidReply { .. } => ("InvalidReply", None),
            RequestError::Offline { .. } => ("Offline", None),
        };
        assert_eq!(case, expected);
        if let Some(message) = message {
            assert_eq!(message, "server detail");
        }
    }
    let core = Core::<Sample>::new();
    let mut request = http(start(&core));
    core.resolve(
        &mut request,
        HttpResult::Err(crux_http::HttpError::Io("diagnostic".into())),
    )
    .unwrap();
    assert!(matches!(
        core.view().greeting,
        GreetingRegion::Failed(RequestError::Offline { .. })
    ));
}

#[test]
fn initial_greeting_allows_only_one_request() {
    let core = Core::<Sample>::new();
    let effects = start(&core);
    assert_eq!(
        effects
            .iter()
            .filter(|effect| matches!(effect, Effect::Http(_)))
            .count(),
        1
    );
    let mut request = http(effects);
    assert_eq!(request.operation.url, "http://localhost/api/greeting");
    let authorization: Vec<_> = request
        .operation
        .headers
        .iter()
        .filter(|header| header.name.eq_ignore_ascii_case("Authorization"))
        .map(|header| header.value.as_str())
        .collect();
    let expected: &[&str] = &["Bearer token"];
    assert_eq!(authorization, expected);
    assert!(core.process_event(Event::RefreshGreeting).is_empty());
    core.resolve(&mut request, reply(200, br#"{"message":"Current"}"#))
        .unwrap();
    assert_eq!(core.view().greeting.data().unwrap().message, "Current");
}

#[test]
fn start_replaces_the_origin_and_ignores_obsolete_responses() {
    let core = Core::<Sample>::new();
    let mut old = http(start(&core));
    let mut current = http(core.process_event(Event::Start {
        api_url: "https://current.invalid/".into(),
    }));
    assert_eq!(
        current.operation.url,
        "https://current.invalid/api/greeting"
    );
    assert!(
        core.resolve(&mut old, reply(200, br#"{"message":"Old"}"#))
            .unwrap()
            .is_empty()
    );
    assert!(core.view().greeting.data().is_none());
    assert!(core.process_event(Event::RefreshGreeting).is_empty());
    core.resolve(&mut current, reply(200, br#"{"message":"Current"}"#))
        .unwrap();
    assert_eq!(core.view().greeting.data().unwrap().message, "Current");
    let mut restarted = http(core.process_event(Event::Start {
        api_url: "https://next.invalid".into(),
    }));
    assert!(core.view().greeting.data().is_none());
    core.resolve(&mut restarted, reply(200, br#"{"message":"Next"}"#))
        .unwrap();
    assert_eq!(core.view().greeting.data().unwrap().message, "Next");
}

#[test]
fn refresh_and_retry_keep_data_until_denial_confirms_absence() {
    let core = Core::<Sample>::new();
    greeting(&core);
    let mut refresh = http(core.process_event(Event::RefreshGreeting));
    assert_eq!(core.view().greeting.data().unwrap().message, "Hello");
    core.resolve(
        &mut refresh,
        reply(503, br#"{"ServiceUnavailable":{"message":"outage"}}"#),
    )
    .unwrap();
    let error = error_of(&core.view().greeting).clone();
    let mut retry = http(core.process_event(Event::Recover(error.actions[0].recovery.clone())));
    assert_eq!(core.view().greeting.data().unwrap().message, "Hello");
    core.resolve(
        &mut retry,
        reply(403, br#"{"Forbidden":{"message":"denied"}}"#),
    )
    .unwrap();
    assert!(core.view().greeting.data().is_none());
    assert!(matches!(
        core.view().greeting,
        GreetingRegion::Failed(RequestError::Denied { .. })
    ));
}

#[test]
fn undeclared_401_and_proxy_html_are_invalid_replies() {
    for body in [
        br#"{"Undeclared":{}}"#.as_slice(),
        b"<html>Sign in at the proxy</html>",
    ] {
        let core = Core::<Sample>::new();
        let mut request = http(start(&core));
        core.resolve(&mut request, reply(401, body)).unwrap();
        assert!(matches!(
            core.view().greeting,
            GreetingRegion::Failed(RequestError::InvalidReply { .. })
        ));
    }
}

#[test]
fn start_before_session_does_not_request_a_greeting() {
    let core = Core::<Sample>::new();
    let effects = core.process_event(Event::Start {
        api_url: "http://localhost".into(),
    });
    assert!(
        effects
            .iter()
            .all(|effect| matches!(effect, Effect::Render(_)))
    );
    assert!(!core.view().signed_in);
    assert!(core.view().greeting.data().is_none());
    let mut request = http(session(&core, Some("token")));
    core.resolve(&mut request, reply(200, br#"{"message":"Hello"}"#))
        .unwrap();
    assert!(core.view().signed_in);
    assert_eq!(core.view().greeting.data().unwrap().message, "Hello");
}

#[test]
fn sign_in_recovery_clears_locally_even_when_sdk_sign_out_fails() {
    let core = Core::<Sample>::new();
    let mut old = http(session(&core, Some("token")));
    let mut cleanup = auth(core.process_event(Event::Recover(Recovery::SignIn)));
    assert!(!core.view().signed_in);
    assert!(core.view().greeting.data().is_none());
    core.resolve(&mut cleanup, AuthResult::Err("SDK unavailable".into()))
        .unwrap();
    assert!(!core.view().signed_in);
    core.resolve(&mut old, reply(200, br#"{"message":"Private"}"#))
        .unwrap();
    assert!(core.view().greeting.data().is_none());
    assert!(matches!(core.view().sign_out, Submission::Failed(_)));
    assert!(matches!(
        auth(core.process_event(Event::SignIn("new@example.test".into()))).operation,
        AuthOperation::SendMagicLink { .. }
    ));
}

#[test]
fn authentication_submissions_are_typed_and_retryable() {
    let core = Core::<Sample>::new();
    let mut request = auth(core.process_event(Event::SignIn("person@example.test".into())));
    assert!(matches!(core.view().sign_in, Submission::Pending));
    assert!(core.process_event(Event::SignIn("other".into())).is_empty());
    core.resolve(&mut request, AuthResult::Err("secret SDK detail".into()))
        .unwrap();
    let Submission::Failed(error) = core.view().sign_in else {
        panic!("failed submission")
    };
    let error = common_view(&error);
    assert_eq!(error.title, "Authentication failed");
    let mut retry = auth(core.process_event(Event::Recover(error.actions[0].recovery.clone())));
    assert!(
        matches!(&retry.operation, AuthOperation::SendMagicLink { email } if email == "person@example.test")
    );
    core.resolve(&mut retry, AuthResult::Ok).unwrap();
    assert!(matches!(
        core.view().sign_in_outcome,
        SignInOutcome::Sent(_)
    ));
    let mut request = auth(core.process_event(Event::SignOut));
    core.resolve(&mut request, AuthResult::Ok).unwrap();
    assert!(matches!(core.view().sign_in_outcome, SignInOutcome::None));
    assert!(!core.view().signed_in);
}

#[test]
fn late_auth_result_does_not_cross_session_boundary() {
    let core = Core::<Sample>::new();
    let mut request = auth(core.process_event(Event::SignIn("first".into())));
    greeting(&core);
    core.resolve(&mut request, AuthResult::Err("old".into()))
        .unwrap();
    assert!(matches!(core.view().sign_in, Submission::Idle));
    assert!(core.view().signed_in);
}
