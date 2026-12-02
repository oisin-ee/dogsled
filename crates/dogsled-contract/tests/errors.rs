use dogsled_contract::{CommonError, DecodeFailure, EndpointError, Failure, NoError, errors};

#[test]
fn decode_failures_retain_structure_without_wire_values() {
    let cases: &[(u16, Option<&[u8]>)] = &[
        (403, None),
        (403, Some(br#"{}"#)),
        (403, Some(br#"{"sentinel-private-tag":{}}"#)),
        (
            403,
            Some(br#"{"Forbidden":{"sentinel-private-field":"sentinel-private-value"}}"#),
        ),
        (403, Some(br#""sentinel-private-value""#)),
        (
            403,
            Some(br#"{"Forbidden":{"message":"sentinel-private-message""#),
        ),
    ];
    for &(status, body) in cases {
        let failure = Failure::<NoError>::decode(status, body).unwrap_err();
        assert!(!format!("{failure:?}").contains("sentinel-private"));
    }
    assert_eq!(
        Failure::<NoError>::decode(403, None),
        Err(DecodeFailure::MissingBody { status: 403 })
    );
    for body in [
        br#"{}"#.as_slice(),
        br#"[]"#,
        br#"{"Forbidden":{},"NotFound":{}}"#,
    ] {
        assert_eq!(
            Failure::<NoError>::decode(403, Some(body)),
            Err(DecodeFailure::InvalidEnvelope { status: 403 })
        );
    }
    assert_eq!(
        Failure::<NoError>::decode(403, Some(br#"{"sentinel-private-tag":{}}"#)),
        Err(DecodeFailure::Undeclared { status: 403 })
    );
    let Err(DecodeFailure::Json(cause)) = Failure::<NoError>::decode(403, Some(br#"{"Forbidden":{"message":"sentinel-private-message","sentinel-private-field":true}}"#)) else {
        panic!("expected structural JSON failure");
    };
    assert_eq!(cause.category, serde_json::error::Category::Data);
    assert_eq!((cause.line, cause.column), (0, 0));
}

#[test]
fn undeclared_401_is_rejected() {
    assert_eq!(
        Failure::<NoError>::decode(401, Some(br#"{"Undeclared":{}}"#)),
        Err(DecodeFailure::Undeclared { status: 401 })
    );
    let declared_statuses: &[u16] = &[401];
    let decoded =
        Failure::<NoError>::decode(401, Some(br#"{"Unauthorized":{"message":"Sign in."}}"#));
    match declared_statuses.first() {
        Some(_) => assert!(decoded.is_ok()),
        None => assert_eq!(decoded, Err(DecodeFailure::Undeclared { status: 401 })),
    }
}

#[test]
fn error_variant_payloads_must_be_objects() {
    for (status, body) in [
        (404, br#"{"NotFound":[]}"#.as_slice()),
        (403, br#"{"Forbidden":null}"#),
        (403, br#"{"Forbidden":"x"}"#),
        (401, br#"{"Unauthorized":["x"]}"#),
        (401, br#"{"Unauthorized":null}"#),
        (401, br#"{"Unauthorized":"x"}"#),
    ] {
        assert_eq!(
            Failure::<NoError>::decode(status, Some(body)),
            Err(DecodeFailure::InvalidEnvelope { status })
        );
    }
}

#[test]
fn common_errors_require_the_declared_status_variant_and_fields() {
    let cases = [
        CommonError::Unauthorized(errors::Unauthorized::new("Sign in.".into())),
        CommonError::Forbidden(errors::Forbidden::new("No access.".into())),
        CommonError::NotFound(errors::NotFound::new()),
        CommonError::BadInput(errors::BadInput::new("Check input.".into())),
        CommonError::TooManyRequests(errors::TooManyRequests::new("Wait.".into())),
        CommonError::ServiceUnavailable(errors::ServiceUnavailable::new("Unavailable.".into())),
    ];
    for error in cases {
        let value = error.body().unwrap();
        assert_eq!(value, serde_json::to_value(&error).unwrap());
        assert_eq!(value.as_object().unwrap().len(), 1);
        assert!(value.get(error.tag()).is_some());
        let bytes = serde_json::to_vec(&value).unwrap();
        assert_eq!(
            Failure::<NoError>::decode(error.status(), Some(&bytes)),
            Ok(Failure::Common(error.clone()))
        );
        assert!(Failure::<NoError>::decode(500, Some(&bytes)).is_err());
    }
    assert_eq!(
        CommonError::NotFound(errors::NotFound::new())
            .body()
            .unwrap(),
        serde_json::json!({"NotFound": {}})
    );
    assert_eq!(
        CommonError::Unauthorized(errors::Unauthorized::new("Sign in.".into()))
            .body()
            .unwrap(),
        serde_json::json!({"Unauthorized": {"message": "Sign in."}})
    );
    for (status, bytes) in [
        (404, br#"{"Unknown":{}}"#.as_slice()),
        (401, br#"{"Unauthorized":{}}"#),
        (404, br#"{"NotFound":{"extra":true}}"#),
        (401, br#"{"Unauthorized":{"message":42}}"#),
        (401, br#"{"_tag":"Unauthorized","message":"legacy"}"#),
        (404, br#"{"_tag":"NotFound"}"#),
        (404, b"not json"),
    ] {
        assert!(Failure::<NoError>::decode(status, Some(bytes)).is_err());
    }
}
