//! Decode wire failures without losing their case or server message.
use dogsled_contract::{CommonError, DecodeFailure, EndpointError, Failure, JsonFailure};

/// Causes retain structure, never arbitrary error text or response values.
#[derive(Debug, Clone, PartialEq)]
pub enum MalformedCause {
    UnexpectedStatus {
        expected: u16,
        actual: u16,
    },
    MissingBody,
    /// A projection reply without a valid version, epoch and revision header.
    ObservationStamp,
    Json(JsonFailure),
    ErrorEnvelope(DecodeFailure),
}

impl From<serde_json::Error> for MalformedCause {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error.into())
    }
}

impl From<DecodeFailure> for MalformedCause {
    fn from(error: DecodeFailure) -> Self {
        Self::ErrorEnvelope(error)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TransportCause {
    Url,
    Io,
    Timeout,
    Json,
    BodyAlreadyTaken,
    InvalidStatusCode(u16),
}

#[derive(Clone, PartialEq)]
pub enum RequestFailure<D> {
    Declared(D),
    NotFound,
    Denied { message: String },
    SignedOut { message: String },
    BadInput { message: String },
    RateLimited { message: String },
    Unavailable { message: String },
    Malformed { cause: MalformedCause },
    Transport { cause: TransportCause },
}

// Logging may use Debug without disclosing server messages or declared fields.
impl<D: EndpointError> std::fmt::Debug for RequestFailure<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Declared(error) => f
                .debug_struct("Declared")
                .field("type", &std::any::type_name::<D>())
                .field("tag", &error.tag())
                .finish(),
            Self::NotFound => f.write_str("NotFound"),
            Self::Denied { .. } => f.write_str("Denied"),
            Self::SignedOut { .. } => f.write_str("SignedOut"),
            Self::BadInput { .. } => f.write_str("BadInput"),
            Self::RateLimited { .. } => f.write_str("RateLimited"),
            Self::Unavailable { .. } => f.write_str("Unavailable"),
            Self::Malformed { cause } => f.debug_struct("Malformed").field("cause", cause).finish(),
            Self::Transport { cause } => f.debug_struct("Transport").field("cause", cause).finish(),
        }
    }
}

impl<D> From<Failure<D>> for RequestFailure<D> {
    fn from(failure: Failure<D>) -> Self {
        match failure {
            Failure::Declared(error) => Self::Declared(error),
            Failure::Common(common) => match common {
                CommonError::Unauthorized(body) => Self::SignedOut {
                    message: body.message,
                },
                CommonError::Forbidden(body) => Self::Denied {
                    message: body.message,
                },
                CommonError::NotFound(_) => Self::NotFound,
                CommonError::BadInput(body) => Self::BadInput {
                    message: body.message,
                },
                CommonError::TooManyRequests(body) => Self::RateLimited {
                    message: body.message,
                },
                CommonError::ServiceUnavailable(body) => Self::Unavailable {
                    message: body.message,
                },
            },
        }
    }
}

impl<D: EndpointError> From<crux_http::HttpError> for RequestFailure<D> {
    fn from(error: crux_http::HttpError) -> Self {
        if let crux_http::HttpError::Http { code, .. } = &error {
            return Failure::<D>::decode(*code, error.body())
                .map_or_else(Self::malformed, Self::from);
        }
        let cause = match error {
            crux_http::HttpError::Url(_) => TransportCause::Url,
            crux_http::HttpError::Io(_) => TransportCause::Io,
            crux_http::HttpError::Timeout => TransportCause::Timeout,
            crux_http::HttpError::Json(_) => TransportCause::Json,
            crux_http::HttpError::BodyAlreadyTaken => TransportCause::BodyAlreadyTaken,
            crux_http::HttpError::InvalidStatusCode(code) => {
                TransportCause::InvalidStatusCode(code)
            }
            crux_http::HttpError::Http { .. } => unreachable!("HTTP rejection decoded above"),
        };
        Self::Transport { cause }
    }
}

impl<D> RequestFailure<D> {
    pub(crate) fn malformed(cause: impl Into<MalformedCause>) -> Self {
        Self::Malformed {
            cause: cause.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dogsled_contract::NoError;

    #[derive(Clone, PartialEq)]
    struct DeclaredMessage(String);

    impl EndpointError for DeclaredMessage {
        fn status(&self) -> u16 {
            422
        }
        fn tag(&self) -> &'static str {
            "DeclaredMessage"
        }
        fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
            Ok(serde_json::json!({"DeclaredMessage": {"message": self.0}}))
        }
        fn decode(
            status: u16,
            tag: &str,
            body: serde_json::Value,
        ) -> Option<Result<Self, DecodeFailure>> {
            (status == 422 && tag == "DeclaredMessage").then(|| {
                #[derive(serde::Deserialize)]
                struct Body {
                    message: String,
                }
                serde_json::from_value::<Body>(body["DeclaredMessage"].clone())
                    .map(|body| Self(body.message))
                    .map_err(DecodeFailure::from)
            })
        }
    }

    #[test]
    fn diagnostics_keep_declared_tag_without_requiring_payload_debug() {
        let body = br#"{"DeclaredMessage":{"message":"sentinel-private-message"}}"#;
        let failure =
            RequestFailure::<DeclaredMessage>::from(Failure::decode(422, Some(body)).unwrap());
        let diagnostic = format!("{failure:?}");
        assert!(diagnostic.contains("Declared"));
        assert!(diagnostic.contains("DeclaredMessage"));
        assert!(!diagnostic.contains("sentinel-private"));
        assert!(
            matches!(failure, RequestFailure::Declared(DeclaredMessage(message)) if message == "sentinel-private-message")
        );
    }

    #[test]
    fn diagnostics_keep_transport_kind_without_source_text() {
        for (error, kind) in [
            (
                crux_http::HttpError::Url("https://private.invalid?sentinel-private-token".into()),
                "Url",
            ),
            (
                crux_http::HttpError::Io("https://private.invalid?sentinel-private-token".into()),
                "Io",
            ),
            (
                crux_http::HttpError::Json("sentinel-private-value".into()),
                "Json",
            ),
            (crux_http::HttpError::Timeout, "Timeout"),
            (crux_http::HttpError::BodyAlreadyTaken, "BodyAlreadyTaken"),
            (
                crux_http::HttpError::InvalidStatusCode(42),
                "InvalidStatusCode(42)",
            ),
        ] {
            let failure = RequestFailure::<NoError>::from(error);
            let diagnostic = format!("{failure:?}");
            assert!(diagnostic.contains("Transport"));
            assert!(diagnostic.contains(kind));
            assert!(!diagnostic.contains("sentinel-private"));
            assert!(!diagnostic.contains("private.invalid"));
        }
    }
}
