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

/// The portal's first read decides the entrance, so a denial names the account, not an item.
pub(crate) fn board_error(failure: RequestFailure<dogsled_contract::NoError>) -> RequestError {
    match failure {
        RequestFailure::Denied { message } => RequestError::Denied {
            view: error(
                "No access",
                "This account cannot open this portal.",
                Some(Recovery::SignOut),
            ),
            message,
        },
        failure => request_error(failure, Region::Board, |never| match never {}),
    }
}

/// The live stream ended and does not retry by itself.
pub(crate) fn live_ended(reason: LiveEnd) -> RequestError {
    match reason {
        LiveEnd::Unsupported => RequestError::Unavailable {
            view: error(
                "Live updates are not available",
                "This device cannot keep a live connection.",
                None,
            ),
            message: String::new(),
        },
        LiveEnd::InvalidReply => RequestError::InvalidReply {
            view: error(
                "Unexpected response",
                "The live connection sent an unreadable update.",
                Some(Recovery::Retry(Region::Live)),
            ),
        },
    }
}

/// A server publication that it cannot observe a lane: the portal, the inbox or a history.
/// The live stream recovers it by itself, so it offers no action.
pub(crate) fn not_observed(title: &str, message: String) -> RequestError {
    RequestError::Unavailable {
        view: error(title, "The data shown may be out of date.", None),
        message,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveEnd {
    Unsupported,
    InvalidReply,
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
