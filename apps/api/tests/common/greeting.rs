use dogsled_contract::Greeting;

#[tokio::test]
async fn greeting_returns_the_message_without_header_identity() {
    let api = TestApi::start().await;
    let user = api.user().await;
    let response = api
        .server
        .get("/api/greeting")
        .add_header("x-user-email", "forged@example.test")
        .authorization_bearer(&user.token)
        .await;
    response.assert_status_ok();
    assert_eq!(
        response.json::<serde_json::Value>(),
        json!({"message": (["Hello", ", ", OWNER, "!"].concat())})
    );
}

#[tokio::test]
async fn greeting_and_one_shot_faults_are_typed() {
    let api = TestApi::start().await;
    let user = api.user().await;
    for (error, status) in [
        ("Unauthorized", 401),
        ("Forbidden", 403),
        ("NotFound", 404),
        ("BadInput", 400),
        ("TooManyRequests", 429),
        ("ServiceUnavailable", 503),
    ] {
        api.server
            .post("/_dev/faults")
            .json(&json!({"path": "/api/greeting", "error": error}))
            .await
            .assert_status(StatusCode::NO_CONTENT);
        // A different path must not consume the armed fault.
        api.server
            .get("/api/unrelated")
            .await
            .assert_status_not_found();
        let failed = api
            .server
            .get("/api/greeting")
            .authorization_bearer(&user.token)
            .await;
        assert_eq!(failed.status_code().as_u16(), status);
        assert!(matches!(
            failure::<GetGreeting>(&failed),
            Failure::Common(_)
        ));
        assert_eq!(
            failed
                .json::<serde_json::Value>()
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            vec![error]
        );
        let recovered = api
            .server
            .get("/api/greeting")
            .authorization_bearer(&user.token)
            .await;
        assert_eq!(recovered.status_code(), StatusCode::OK);
        assert_eq!(
            recovered.json::<Greeting>().message,
            ["Hello", ", ", OWNER, "!"].concat()
        );
    }
}

/// The public address does not resolve: the keys and the live user come
/// from `auth_internal_base`, and `iss` is still the public issuer.
#[tokio::test]
async fn a_token_verifies_through_the_internal_auth_address() {
    let api = TestApi::start_behind("https://auth.public.invalid").await;
    let user = api.user().await;
    let response = api
        .server
        .get("/api/greeting")
        .authorization_bearer(&user.token)
        .await;
    response.assert_status_ok();
    assert_eq!(
        response.json::<Greeting>().message,
        ["Hello", ", ", OWNER, "!"].concat()
    );
}

#[tokio::test]
async fn anonymous_greeting_is_rejected() {
    let api = TestApi::start().await;
    let response = api.server.get("/api/greeting").await;
    response.assert_status(StatusCode::UNAUTHORIZED);
    assert!(matches!(
        failure::<GetGreeting>(&response),
        Failure::Common(CommonError::Unauthorized(_))
    ));
}

#[tokio::test]
async fn an_auth_outage_is_a_typed_unavailable_reply() {
    let api = TestApi::start().await;
    let user = api.user().await;
    api.auth.reset().await;
    let response = api
        .server
        .get("/api/greeting")
        .authorization_bearer(&user.token)
        .await;
    assert_eq!(response.status_code(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(matches!(
        failure::<GetGreeting>(&response),
        Failure::Common(CommonError::ServiceUnavailable(_))
    ));
}
