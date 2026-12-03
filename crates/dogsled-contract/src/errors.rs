//! Error bodies shared by endpoints. The enclosing enum supplies the external
//! variant name; the same types cross JSON and the binary shell bridge.

/// One error body and its HTTP status.
pub trait ErrorBody: serde::Serialize + serde::de::DeserializeOwned {
    const STATUS: u16;
}

/// Declare an error body with a globally unique Rust name.
/// `error_body!(Name, status: 409, { field: Type });`.
#[macro_export]
macro_rules! error_body {
    ($name:ident, status: $status:literal, { $($(#[$attr:meta])* $field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        #[cfg_attr(feature = "facet", derive(facet::Facet))]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        pub struct $name {
            $($(#[$attr])* pub $field: $ty,)*
        }

        impl $name {
            #[must_use]
            pub fn new($($field: $ty),*) -> Self {
                Self { $($field,)* }
            }
        }
        impl $crate::errors::ErrorBody for $name {
            const STATUS: u16 = $status;
        }
    };
}

error_body!(Unauthorized, status: 401, { message: String });
error_body!(Forbidden, status: 403, { message: String });
error_body!(BadInput, status: 400, { message: String });
error_body!(TooManyRequests, status: 429, { message: String });
error_body!(NotFound, status: 404, {});
error_body!(ServiceUnavailable, status: 503, { message: String });

impl Default for NotFound {
    fn default() -> Self {
        Self::new()
    }
}

crate::endpoint_errors!(CommonError {
    Unauthorized,
    Forbidden,
    NotFound,
    BadInput,
    TooManyRequests,
    ServiceUnavailable
});
