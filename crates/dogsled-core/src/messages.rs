//! User-facing error copy has one owner. Wire prose and diagnostic causes are not UI text.
use crate::{
    region::{ErrorAction, Recovery, Region, RequestError, ViewError},
    request_failure::RequestFailure,
};

pub const LINK_SENT: &str = "Check your email for a sign-in link.";

pub(crate) fn error(title: &str, description: &str, recovery: Option<Recovery>) -> ViewError {
    ViewError {
        title: title.into(),
        description: if description.is_empty() {
            None
        } else {
            Some(description.into())
        },
        actions: recovery
            .into_iter()
            .map(|recovery| {
                let label = match recovery {
                    Recovery::Retry(_) => "Retry",
                    Recovery::LoadLatest(_) => "Load latest version",
                    Recovery::SignIn => "Sign in",
                    Recovery::GoBack => "Back",
                    Recovery::SignOut => "Sign out",
                };
                ErrorAction {
                    label: label.into(),
                    recovery,
                }
            })
            .collect(),
    }
}

pub(crate) fn request_error<D, F>(
    failure: RequestFailure<D>,
    at: Region,
    declared: impl FnOnce(D) -> F,
) -> F
where
    F: From<RequestError>,
{
    let common = match failure {
        RequestFailure::Declared(domain) => return declared(domain),
        RequestFailure::NotFound => RequestError::NotFound {
            view: error(
                "Not found",
                "This item no longer exists.",
                Some(Recovery::GoBack),
            ),
        },
        RequestFailure::Denied { message } => RequestError::Denied {
            view: error(
                "No access",
                "You do not have access to this item.",
                Some(Recovery::GoBack),
            ),
            message,
        },
        RequestFailure::SignedOut { message } => RequestError::SignedOut {
            view: error(
                "Sign in required",
                "Sign in to continue.",
                Some(Recovery::SignIn),
            ),
            message,
        },
        RequestFailure::BadInput { message } => RequestError::BadInput {
            view: error(
                "Check your input",
                "Correct the input and submit again.",
                None,
            ),
            message,
        },
        RequestFailure::RateLimited { message } => RequestError::RateLimited {
            view: error(
                "Too many requests",
                "Wait before you try again.",
                Some(Recovery::Retry(at)),
            ),
            message,
        },
        RequestFailure::Unavailable { message } => RequestError::Unavailable {
            view: error(
                "Temporarily unavailable",
                "Try again later.",
                Some(Recovery::Retry(at)),
            ),
            message,
        },
        RequestFailure::Malformed { .. } => RequestError::InvalidReply {
            view: error(
                "Unexpected response",
                "The service returned an unreadable response.",
                Some(Recovery::Retry(at)),
            ),
        },
        RequestFailure::Transport { .. } => RequestError::Offline {
            view: error(
                "Connection failed",
                "Check your connection and try again.",
                Some(Recovery::Retry(at)),
            ),
        },
    };
    common.into()
}

pub(crate) fn auth(at: Region, message: String) -> RequestError {
    RequestError::Unavailable {
        view: error(
            "Authentication failed",
            "Try again.",
            Some(Recovery::Retry(at)),
        ),
        message,
    }
}
