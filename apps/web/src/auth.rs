//! Supabase Auth for the web shell: the sign-in link's redirect, the stored
//! session, its refresh, and sign-out.
use std::time::Duration;

use supabase_client_auth::{AuthClient, AuthError, Session, SignOutScope};
use web_sys::wasm_bindgen::JsValue;

use dogsled_core::AuthResult;

use crate::config::Config;

const STORAGE_KEY: &str = "dogsled.auth.session";
/// The session refreshes this many seconds before its access token expires.
const REFRESH_MARGIN: i64 = 90;
/// The wait after a refresh that Auth did not answer.
pub const RETRY_DELAY: Duration = Duration::from_secs(10);

/// The address fragment that Auth's sign-in link redirects to.
#[derive(Debug, PartialEq, Eq)]
pub enum Fragment {
    Session(Redirect),
    Failed(String),
    Other,
}

/// The tokens of a sign-in link's redirect.
#[derive(Debug, PartialEq, Eq)]
pub struct Redirect {
    access_token: String,
    refresh_token: String,
    token_type: String,
    expires_in: i64,
    expires_at: i64,
}

/// The outcome of a session refresh.
pub enum Refreshed {
    Token(String),
    Ended,
    Retry,
}

pub struct Auth {
    client: Option<AuthClient>,
}

impl Auth {
    pub fn new(config: &Config) -> Self {
        let client = AuthClient::new(&config.auth_url, config.publishable_key)
            .inspect_err(|error| tracing::error!("Auth is not available: {error}"))
            .ok();
        Self { client }
    }

    /// Starts from the sign-in link's redirect, else from the stored session.
    /// Returns the access token of the session.
    pub async fn restore(&self, redirect: Option<Redirect>) -> Option<String> {
        let client = self.client.as_ref()?;
        let session = match redirect {
            Some(redirect) => adopt(client, redirect).await,
            None => stored(),
        };
        match session {
            Some(session) => client.set_session(session).await,
            None => client.clear_session().await,
        }
        self.persist().await;
        if self.until_refresh().await == Some(Duration::ZERO) {
            // A failed refresh keeps or ends the session itself.
            let _ = self.refresh().await;
        }
        self.token().await
    }

    pub async fn token(&self) -> Option<String> {
        Some(self.client.as_ref()?.get_session().await?.access_token)
    }

    /// The wait until the session refreshes, or `None` without a session.
    pub async fn until_refresh(&self) -> Option<Duration> {
        let session = self.client.as_ref()?.get_session().await?;
        let expires_at = session
            .expires_at
            .unwrap_or_else(|| now().saturating_add(session.expires_in));
        Some(refresh_delay(expires_at, now()))
    }

    pub async fn refresh(&self) -> Refreshed {
        let Some(client) = &self.client else {
            return Refreshed::Ended;
        };
        let Some(session) = client.get_session().await else {
            return Refreshed::Ended;
        };
        let result = client.refresh_session(&session.refresh_token).await;
        let outcome = match result {
            Ok(session) => Refreshed::Token(session.access_token),
            Err(AuthError::Api { status, .. }) if (400..500).contains(&status) => {
                client.clear_session().await;
                Refreshed::Ended
            }
            Err(error) => {
                tracing::warn!("Session refresh failed: {error}");
                Refreshed::Retry
            }
        };
        self.persist().await;
        outcome
    }

    pub async fn send_magic_link(&self, email: &str) -> AuthResult {
        let Some(client) = &self.client else {
            return AuthResult::Err("Auth is not available".into());
        };
        // Auth's site address, the development stack's web app, receives the link.
        match client.sign_in_with_otp_email(email).await {
            Ok(()) => AuthResult::Ok,
            Err(error) => AuthResult::Err(message(&error)),
        }
    }

    /// Ends this browser's session on Auth and in the browser.
    pub async fn sign_out(&self) -> AuthResult {
        let Some(client) = &self.client else {
            return AuthResult::Ok;
        };
        let Some(session) = client.get_session().await else {
            return AuthResult::Ok;
        };
        match client
            .sign_out_with_scope(&session.access_token, SignOutScope::Local)
            .await
        {
            Ok(()) => {}
            // Auth no longer knows the session, so only the browser keeps it.
            Err(AuthError::Api {
                status: 401 | 403 | 404,
                ..
            }) => client.clear_session().await,
            Err(error) => return AuthResult::Err(message(&error)),
        }
        self.persist().await;
        AuthResult::Ok
    }

    async fn persist(&self) {
        if let Some(client) = &self.client {
            store(client.get_session().await.as_ref());
        }
    }
}

async fn adopt(client: &AuthClient, redirect: Redirect) -> Option<Session> {
    match client.get_user(&redirect.access_token).await {
        Ok(user) => Some(Session {
            access_token: redirect.access_token,
            refresh_token: redirect.refresh_token,
            expires_in: redirect.expires_in,
            expires_at: Some(redirect.expires_at),
            token_type: redirect.token_type,
            user,
        }),
        Err(error) => {
            tracing::warn!("Auth rejected the sign-in link's session: {error}");
            None
        }
    }
}

/// Removes the sign-in link's redirect from the address and returns it.
pub fn take_redirect() -> Option<Redirect> {
    let window = web_sys::window()?;
    let location = window.location();
    let hash = location.hash().ok()?;
    let fragment = parse_fragment(hash.strip_prefix('#')?, now());
    if fragment == Fragment::Other {
        return None;
    }
    let address = format!("{}{}", location.pathname().ok()?, location.search().ok()?);
    if let Err(error) = window
        .history()
        .and_then(|history| history.replace_state_with_url(&JsValue::NULL, "", Some(&address)))
    {
        tracing::warn!("The sign-in link's address stayed: {error:?}");
    }
    match fragment {
        Fragment::Session(redirect) => Some(redirect),
        Fragment::Failed(description) => {
            tracing::warn!("The sign-in link failed: {description}");
            None
        }
        Fragment::Other => None,
    }
}

pub fn parse_fragment(fragment: &str, now: i64) -> Fragment {
    let field = |name: &str| {
        form_urlencoded::parse(fragment.as_bytes())
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if let Some(error) = field("error") {
        return Fragment::Failed(field("error_description").unwrap_or(error));
    }
    let (Some(access_token), Some(refresh_token)) = (field("access_token"), field("refresh_token"))
    else {
        return Fragment::Other;
    };
    let expires_in = field("expires_in")
        .and_then(|value| value.parse().ok())
        .unwrap_or_default();
    let expires_at = field("expires_at")
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| now.saturating_add(expires_in));
    Fragment::Session(Redirect {
        access_token,
        refresh_token,
        token_type: field("token_type").unwrap_or_else(|| "bearer".into()),
        expires_in,
        expires_at,
    })
}

/// The wait until the refresh of a token that expires at `expires_at`.
pub fn refresh_delay(expires_at: i64, now: i64) -> Duration {
    let seconds = expires_at
        .saturating_sub(REFRESH_MARGIN)
        .saturating_sub(now);
    Duration::from_secs(seconds.try_into().unwrap_or_default())
}

fn message(error: &AuthError) -> String {
    match error {
        AuthError::Api { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

/// The epoch time in seconds. `std::time::SystemTime` panics in the browser.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the epoch time in seconds fits i64"
)]
fn now() -> i64 {
    (js_sys::Date::now() / 1000.0) as i64
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn stored() -> Option<Session> {
    let json = storage()?.get_item(STORAGE_KEY).ok()??;
    serde_json::from_str(&json).ok()
}

fn store(session: Option<&Session>) {
    let Some(storage) = storage() else {
        return;
    };
    let result = match session {
        Some(session) => match serde_json::to_string(session) {
            Ok(json) => storage.set_item(STORAGE_KEY, &json),
            Err(error) => {
                tracing::warn!("The session was not stored: {error}");
                return;
            }
        },
        None => storage.remove_item(STORAGE_KEY),
    };
    if let Err(error) = result {
        tracing::warn!("The browser did not store the session: {error:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_session_of_a_sign_in_link() {
        assert_eq!(
            parse_fragment(
                "access_token=a.b.c&expires_at=1700000600&expires_in=600&refresh_token=r1&token_type=bearer&type=magiclink",
                0,
            ),
            Fragment::Session(Redirect {
                access_token: "a.b.c".into(),
                refresh_token: "r1".into(),
                token_type: "bearer".into(),
                expires_in: 600,
                expires_at: 1_700_000_600,
            })
        );
    }

    #[test]
    fn derives_the_expiry_from_the_lifetime() {
        let Fragment::Session(redirect) =
            parse_fragment("access_token=a&refresh_token=r&expires_in=600", 1_000)
        else {
            panic!("expected a session");
        };
        assert_eq!(redirect.expires_at, 1_600);
    }

    #[test]
    fn reads_the_failure_of_a_sign_in_link() {
        assert_eq!(
            parse_fragment(
                "error=access_denied&error_code=otp_expired&error_description=Email+link+is+invalid+or+has+expired",
                0,
            ),
            Fragment::Failed("Email link is invalid or has expired".into())
        );
    }

    #[test]
    fn ignores_another_fragment() {
        assert_eq!(parse_fragment("section-2", 0), Fragment::Other);
        assert_eq!(parse_fragment("access_token=only", 0), Fragment::Other);
    }

    #[test]
    fn refreshes_before_expiry() {
        assert_eq!(refresh_delay(1_000, 400), Duration::from_secs(510));
        assert_eq!(refresh_delay(1_000, 950), Duration::ZERO);
        assert_eq!(refresh_delay(10, 0), Duration::ZERO);
    }
}
