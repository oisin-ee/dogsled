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
/// The `Dogsled` app keeps no server text: every `message` is empty.
pub(crate) fn board_error(failure: RequestFailure<dogsled_contract::NoError>) -> RequestError {
    match failure {
        RequestFailure::Denied { .. } => denied(),
        RequestFailure::SignedOut { .. } => RequestError::SignedOut {
            view: error(
                "Sign in required",
                "Sign in to continue.",
                Some(Recovery::SignIn),
            ),
            message: String::new(),
        },
        RequestFailure::Declared(never) => match never {},
        RequestFailure::NotFound
        | RequestFailure::BadInput { .. }
        | RequestFailure::RateLimited { .. }
        | RequestFailure::Unavailable { .. } => RequestError::Unavailable {
            view: error(
                "Temporarily unavailable",
                "Try again later.",
                Some(Recovery::Retry(Region::Board)),
            ),
            message: String::new(),
        },
        RequestFailure::Malformed { .. } => RequestError::InvalidReply {
            view: error(
                "Unexpected response",
                "The service returned an unreadable response.",
                Some(Recovery::Retry(Region::Board)),
            ),
        },
        RequestFailure::Transport { .. } => RequestError::Offline {
            view: error(
                "Connection failed",
                "Check your connection and try again.",
                Some(Recovery::Retry(Region::Board)),
            ),
        },
    }
}

/// This identity may not open the portal: from a 403 reply or a gateway close.
pub(crate) fn denied() -> RequestError {
    RequestError::Denied {
        view: error(
            "No access",
            "This account cannot open this portal.",
            Some(Recovery::SignOut),
        ),
        message: String::new(),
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
        LiveEnd::Stopped => RequestError::Offline {
            view: error(
                "Live updates stopped",
                "The live connection ended.",
                Some(Recovery::Retry(Region::Live)),
            ),
        },
        LiveEnd::Refused => RequestError::Unavailable {
            view: error(
                "Live updates were refused",
                "The service did not accept this session for live updates.",
                Some(Recovery::Retry(Region::Live)),
            ),
            message: String::new(),
        },
        LiveEnd::Unverified => RequestError::Unavailable {
            view: error(
                "Live updates did not start",
                "The service could not confirm this session.",
                Some(Recovery::Retry(Region::Live)),
            ),
            message: String::new(),
        },
        LiveEnd::Unpublished => RequestError::Unavailable {
            view: error(
                "Live updates did not start",
                "The service did not send live updates.",
                Some(Recovery::Retry(Region::Live)),
            ),
            message: String::new(),
        },
    }
}

/// A refusal parked the live stream until a board read checks the session. The read may be
/// slow: `Retry(Board)` replaces it.
pub(crate) fn verifying() -> ViewError {
    error(
        "Checking your session",
        "Live updates resume after the check.",
        Some(Recovery::Retry(Region::Board)),
    )
}

/// The server published that it cannot observe a lane or a projection: the portal, the
/// inbox, the board, the agents, the catalogue or a history. The live stream recovers it by
/// itself, so it offers no action. The server's text stays out of the view.
pub(crate) fn not_observed(title: &str) -> RequestError {
    RequestError::Unavailable {
        view: error(title, "The data shown may be out of date.", None),
        message: String::new(),
    }
}

/// The live connection was lost: why a lane is stale or has no data.
pub(crate) fn connection_lost() -> RequestError {
    RequestError::Offline {
        view: error("Connection lost", "Live updates were interrupted.", None),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveEnd {
    /// The shell cannot keep a live connection.
    Unsupported,
    /// The shell ended the stream without a `Close`.
    Stopped,
    /// The reconnects that the probes of one credential generation released did not publish.
    Refused,
    /// The probe of `Retry(Live)` got no answer about the credential.
    Unverified,
    /// The connections of one credential generation failed before their first publication,
    /// without a refusal to probe, until the budget was spent.
    Unpublished,
}

/// A failed Auth SDK call of the `Dogsled` app. The SDK's text stays out of the view.
pub(crate) fn auth_failed(at: Region) -> RequestError {
    RequestError::Unavailable {
        view: error(
            "Authentication failed",
            "Try again.",
            Some(Recovery::Retry(at)),
        ),
        message: String::new(),
    }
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
