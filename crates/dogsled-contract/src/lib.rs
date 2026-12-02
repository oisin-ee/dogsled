//! Shared endpoint declarations and strict typed error decoding.

/// Declare an endpoint:
/// `endpoint!(Name, Method, "/api/path", Path, Query, Body, Response, Error);`.
/// Doc comments before the name document the endpoint type.
#[macro_export]
macro_rules! endpoint {
    ($(#[$doc:meta])* $name:ident, $method:ident, $path:literal, $params:ty, $query:ty, $body:ty, $response:ty, $error:ty $(, success: $success:literal)? $(,)?) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub struct $name;
        impl $crate::Endpoint for $name {
            const METHOD: $crate::Method = $crate::Method::$method;
            const PATH: &'static str = $path;
            type Path = $params;
            type Query = $query;
            type Body = $body;
            type Response = $response;
            type Error = $error;
            $(const SUCCESS: u16 = $success;)?
        }
    };
}

pub mod errors;
pub use errors::CommonError;

/// The closed set of domain errors declared by an endpoint.
pub trait EndpointError: Sized {
    fn status(&self) -> u16;
    /// The declaration's tag, never a value read from a response.
    fn tag(&self) -> &'static str;
    fn body(&self) -> Result<serde_json::Value, serde_json::Error>;
    fn decode(
        status: u16,
        tag: &str,
        body: serde_json::Value,
    ) -> Option<Result<Self, DecodeFailure>>;
}

/// An operation without domain errors still admits common failures.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum NoError {}

impl EndpointError for NoError {
    fn status(&self) -> u16 {
        match *self {}
    }
    fn tag(&self) -> &'static str {
        match *self {}
    }
    fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
        match *self {}
    }
    fn decode(_: u16, _: &str, _: serde_json::Value) -> Option<Result<Self, DecodeFailure>> {
        None
    }
}

/// Declare an error enum using local or qualified body names.
/// `endpoint_errors!(NotesUpdateError as UpdateError { errors::RevisionConflict });`.
/// The unique Rust name is used by codegen; callers may use the local alias.
/// Default serde external tagging works for JSON and the binary shell bridge.
#[macro_export]
macro_rules! endpoint_errors {
    ($full:ident as $name:ident { $($body:tt)* }) => {
        $crate::endpoint_errors!(@collect [$full $name] [] $($body)* ,);
    };
    ($name:ident { $($body:tt)* }) => {
        $crate::endpoint_errors!(@collect [$name] [] $($body)* ,);
    };
    (@collect $names:tt [$($pairs:tt)*] ,) => {
        $crate::endpoint_errors!(@emit $names [$($pairs)*]);
    };
    (@collect $names:tt [$($pairs:tt)*]) => {
        $crate::endpoint_errors!(@emit $names [$($pairs)*]);
    };
    (@collect $names:tt [$($pairs:tt)*] $head:ident $($tail:tt)*) => {
        $crate::endpoint_errors!(@path $names [$($pairs)*] [] $head $($tail)*);
    };
    (@path $names:tt [$($pairs:tt)*] [$($prefix:tt)*] $head:ident :: $($tail:tt)*) => {
        $crate::endpoint_errors!(@path $names [$($pairs)*] [$($prefix)* $head ::] $($tail)*);
    };
    (@path $names:tt [$($pairs:tt)*] [$($prefix:tt)*] $last:ident, $($tail:tt)*) => {
        $crate::endpoint_errors!(@collect $names [$($pairs)* ($last, $($prefix)* $last)] $($tail)*);
    };
    (@emit [$full:ident $name:ident] $pairs:tt) => {
        $crate::endpoint_errors!(@enum $full $pairs);
        pub type $name = $full;
    };
    (@emit [$name:ident] $pairs:tt) => {
        $crate::endpoint_errors!(@enum $name $pairs);
    };
    (@enum $name:ident [$(($variant:ident, $body:ty))*]) => {
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        #[cfg_attr(feature = "facet", derive(facet::Facet))]
        #[repr(C)]
        pub enum $name { $($variant($body),)* }

        impl $crate::EndpointError for $name {
            fn status(&self) -> u16 {
                match self { $(Self::$variant(_) => <$body as $crate::errors::ErrorBody>::STATUS,)* }
            }
            fn body(&self) -> Result<serde_json::Value, serde_json::Error> {
                serde_json::to_value(self)
            }
            fn tag(&self) -> &'static str {
                match self { $(Self::$variant(_) => stringify!($variant),)* }
            }
            fn decode(status: u16, tag: &str, body: serde_json::Value) -> Option<Result<Self, $crate::DecodeFailure>> {
                $(if status == <$body as $crate::errors::ErrorBody>::STATUS && tag == stringify!($variant) {
                    return Some(serde_json::from_value(body).map_err($crate::DecodeFailure::from));
                })*
                None
            }
        }
    };
}

/// JSON failure structure without the input value or serde's value-bearing prose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonFailure {
    pub category: serde_json::error::Category,
    pub line: usize,
    pub column: usize,
}

impl From<serde_json::Error> for JsonFailure {
    fn from(error: serde_json::Error) -> Self {
        Self {
            category: error.classify(),
            line: error.line(),
            column: error.column(),
        }
    }
}

/// Strict decoding failures contain no response values, including unknown tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeFailure {
    MissingBody { status: u16 },
    InvalidEnvelope { status: u16 },
    Undeclared { status: u16 },
    Json(JsonFailure),
}

impl From<serde_json::Error> for DecodeFailure {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error.into())
    }
}

/// A non-success response contains either a declared or a common error.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure<D> {
    Common(CommonError),
    Declared(D),
}

impl<D: EndpointError> Failure<D> {
    /// Decode an error only when its status, tag, and fields match the contract.
    ///
    /// # Errors
    /// Returns a diagnostic for missing, malformed, or undeclared bodies.
    pub fn decode(status: u16, body: Option<&[u8]>) -> Result<Self, DecodeFailure> {
        let body: serde_json::Value =
            serde_json::from_slice(body.ok_or(DecodeFailure::MissingBody { status })?)
                .map_err(DecodeFailure::from)?;
        let tag = body
            .as_object()
            .filter(|object| object.len() == 1)
            .and_then(|object| object.iter().next())
            .filter(|(_, payload)| payload.is_object())
            .map(|(tag, _)| tag)
            .ok_or(DecodeFailure::InvalidEnvelope { status })?
            .to_owned();
        if let Some(result) = D::decode(status, &tag, body.clone()) {
            return result.map(Self::Declared);
        }
        if let Some(result) = CommonError::decode(status, &tag, body) {
            return result.map(Self::Common);
        }
        Err(DecodeFailure::Undeclared { status })
    }
}

/// An HTTP method of an endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

/// One API operation, declared once for the server and the core.
pub trait Endpoint {
    /// The HTTP method.
    const METHOD: Method;
    /// The HTTP status of a successful response.
    const SUCCESS: u16 = 200;
    /// The domain failures this operation can return.
    type Error: EndpointError;
    /// The path template with `{name}` segments, such as `/api/events/{id}/rsvps`.
    const PATH: &'static str;
    /// The path parameters: a struct whose serialized field names are the
    /// template's segment names, or `()`.
    type Path;
    /// The query parameters, or `()`.
    type Query;
    /// The JSON request body, or `()`.
    type Body;
    /// The JSON success response, or `()` for an empty body.
    type Response;
}

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Greeting {
    pub message: String,
}
endpoint!(
    GetGreeting,
    Get,
    "/api/greeting",
    (),
    (),
    (),
    Greeting,
    NoError
);
