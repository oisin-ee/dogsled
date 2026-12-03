// The API without `dogsled web`: the gateway's entrance is a closed port, so
// a reply here comes from the gateway itself. The gateway's tests need a built
// `dogsled web` and are in tests/gateway.rs, which `moon run api:test-gateway`
// runs.
include!("common/harness.rs");

/// Identity comes only from the verified token, never from a header. Each
/// refusal comes before the closed upstream, which would answer 503.
#[tokio::test]
async fn board_admission_ignores_a_forged_identity_header() {
    let api = TestApi::start().await;
    let anonymous = api
        .server
        .get("/api/board")
        .add_header("x-user-email", OWNER)
        .await;
    anonymous.assert_status(StatusCode::UNAUTHORIZED);
    assert!(matches!(
        failure::<GetBoard>(&anonymous),
        Failure::Common(CommonError::Unauthorized(_))
    ));
    let outsider = api.sign_in("outsider@example.test", 600).await;
    let refused = api
        .server
        .get("/api/board")
        .add_header("x-user-email", OWNER)
        .authorization_bearer(&outsider.token)
        .await;
    refused.assert_status(StatusCode::FORBIDDEN);
    assert!(matches!(
        failure::<GetBoard>(&refused),
        Failure::Common(CommonError::Forbidden(_))
    ));
}
