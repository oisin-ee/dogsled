//! Supabase Auth for the web shell: the sign-in link's redirect, the stored
//! session, its renewal, and sign-out. The SDK owns the session; the core decides
//! what it means. No SDK error text is logged or shown: it can carry the bearer.
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    future::poll_fn,
    task::{Poll, Waker},
    time::Duration,
};

use supabase_client_auth::{AuthClient, AuthError, Session, SignOutScope};
use web_sys::wasm_bindgen::JsValue;

use dogsled_core::{AuthResult, app::Credentials};

use crate::config::Config;

pub const STORAGE_KEY: &str = "dogsled.auth.session";
/// The session renews this many seconds before its access token expires.
const REFRESH_MARGIN: i64 = 90;

/// The address fragment that Auth's sign-in link redirects to.
#[derive(Debug, PartialEq, Eq)]
pub enum Fragment {
    Session(Redirect),
    Failed,
    Other,
}

/// The tokens of a sign-in link's redirect.
#[derive(Debug, PartialEq, Eq)]
pub struct Redirect {
    access_token: String,
    refresh_token: String,
    token_type: String,
    expires_in: i64,
    /// Only the link's own value: an expiry is never estimated from a callback's time.
    expires_at: Option<i64>,
}

/// The outcome of a session renewal.
pub enum Refreshed {
    /// The SDK rotated the session's tokens.
    Session(Box<Session>),
    /// Auth refused the refresh token: the SDK session ended.
    Ended,
    /// Auth did not answer; try again later.
    Retry,
}

pub struct Auth {
    client: Option<AuthClient>,
    /// One SDK operation that changes the session at a time, so a renewal and a
    /// sign-out never interleave.
    lock: Lock,
}

impl Auth {
    pub fn new(config: &Config) -> Self {
        let client = AuthClient::new(&config.auth_url, config.publishable_key)
            .inspect_err(|_| tracing::error!("auth: the client is not available"))
            .ok();
        Self {
            client,
            lock: Lock::default(),
        }
    }

    /// Starts from the sign-in link's redirect, else from the stored session. Without
    /// either, it sends nothing: the loopback entrance makes no Auth request.
    pub async fn restore(&self, redirect: Option<Redirect>) -> Option<Session> {
        let client = self.client.as_ref()?;
        let _guard = self.lock.acquire().await;
        let session = match redirect {
            Some(redirect) => adopt(client, redirect).await,
            None => stored(),
        };
        match session {
            Some(session) => client.set_session(session).await,
            None => client.clear_session().await,
        }
        persist(client).await;
        if until_refresh(client).await == Some(Duration::ZERO) {
            // A failed renewal keeps or ends the session itself.
            let _ = refresh(client).await;
        }
        client.get_session().await
    }

    /// The SDK's current session, without a request.
    pub async fn session(&self) -> Option<Session> {
        self.client.as_ref()?.get_session().await
    }

    /// The wait until the session renews, or `None` without a session.
    pub async fn until_refresh(&self) -> Option<Duration> {
        until_refresh(self.client.as_ref()?).await
    }

    pub async fn refresh(&self) -> Refreshed {
        let Some(client) = &self.client else {
            return Refreshed::Ended;
        };
        let _guard = self.lock.acquire().await;
        refresh(client).await
    }

    /// Takes the session that another tab of this origin stored for the same user.
    pub async fn adopt_stored(&self, session: Session) {
        let Some(client) = &self.client else {
            return;
        };
        let _guard = self.lock.acquire().await;
        client.set_session(session).await;
    }

    pub async fn send_magic_link(&self, email: &str) -> AuthResult {
        let Some(client) = &self.client else {
            return AuthResult::Err("unavailable".into());
        };
        // Auth's site address receives the link.
        match client.sign_in_with_otp_email(email).await {
            Ok(()) => AuthResult::Ok,
            Err(error) => {
                tracing::warn!("auth: the sign-in link failed: {}", kind(&error));
                AuthResult::Err(kind(&error).into())
            }
        }
    }

    /// Ends this browser's session on Auth and in the browser.
    pub async fn sign_out(&self) -> AuthResult {
        let Some(client) = &self.client else {
            return AuthResult::Ok;
        };
        let _guard = self.lock.acquire().await;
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
            Err(error) => {
                tracing::warn!("auth: sign-out failed: {}", kind(&error));
                return AuthResult::Err(kind(&error).into());
            }
        }
        persist(client).await;
        AuthResult::Ok
    }
}

/// The core's credentials of an SDK session (session duty 3).
pub fn credentials(session: &Session) -> Credentials {
    Credentials {
        token: session.access_token.clone(),
        subject: session.user.id.clone(),
        expires_at: expiry(session).and_then(|seconds| u64::try_from(seconds).ok()),
    }
}

/// The session's `expires_at`, else the `exp` claim of its access token.
fn expiry(session: &Session) -> Option<i64> {
    session
        .expires_at
        .or_else(|| exp_claim(&session.access_token))
}

/// The `exp` claim of a JWT, in Unix seconds. The token is not verified: the server does.
fn exp_claim(token: &str) -> Option<i64> {
    let payload = token.split('.').nth(1)?;
    let mut base64: String = payload
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    while !base64.len().is_multiple_of(4) {
        base64.push('=');
    }
    let json = web_sys::window()?.atob(&base64).ok()?;
    serde_json::from_str::<serde_json::Value>(&json)
        .ok()?
        .get("exp")?
        .as_i64()
}

async fn until_refresh(client: &AuthClient) -> Option<Duration> {
    let session = client.get_session().await?;
    // Scheduling only: the core's expiry is never estimated.
    let expires_at = expiry(&session).unwrap_or_else(|| now().saturating_add(session.expires_in));
    Some(refresh_delay(expires_at, now()))
}

async fn refresh(client: &AuthClient) -> Refreshed {
    let Some(session) = client.get_session().await else {
        return Refreshed::Ended;
    };
    let outcome = match client.refresh_session(&session.refresh_token).await {
        Ok(session) => Refreshed::Session(Box::new(session)),
        Err(AuthError::Api { status, .. }) if (400..500).contains(&status) => {
            client.clear_session().await;
            Refreshed::Ended
        }
        Err(error) => {
            tracing::warn!("auth: renewal failed: {}", kind(&error));
            Refreshed::Retry
        }
    };
    // The SDK's newest session is stored even when nobody waits for it any more: its
    // refresh token replaced the stored one.
    persist(client).await;
    outcome
}

async fn adopt(client: &AuthClient, redirect: Redirect) -> Option<Session> {
    match client.get_user(&redirect.access_token).await {
        Ok(user) => Some(Session {
            access_token: redirect.access_token,
            refresh_token: redirect.refresh_token,
            expires_in: redirect.expires_in,
            expires_at: redirect.expires_at,
            token_type: redirect.token_type,
            user,
        }),
        Err(error) => {
            tracing::warn!(
                "auth: the sign-in link's session was refused: {}",
                kind(&error)
            );
            None
        }
    }
}

/// The kind of an SDK failure, without its text.
fn kind(error: &AuthError) -> &'static str {
    match error {
        AuthError::Api { status, .. } if *status >= 500 => "server",
        AuthError::Api { .. } => "refused",
        AuthError::Http(_) => "transport",
        _ => "other",
    }
}

/// Removes a recognised sign-in callback from the address, keeping its path and query,
/// and returns the redirect's session. Call it before the router reads the address.
pub fn take_redirect() -> Option<Redirect> {
    let window = web_sys::window()?;
    let location = window.location();
    let hash = location.hash().ok()?;
    let fragment = parse_fragment(hash.strip_prefix('#')?);
    if fragment == Fragment::Other {
        return None;
    }
    let address = format!("{}{}", location.pathname().ok()?, location.search().ok()?);
    if window
        .history()
        .and_then(|history| history.replace_state_with_url(&JsValue::NULL, "", Some(&address)))
        .is_err()
    {
        tracing::warn!("auth: the sign-in callback stayed in the address");
    }
    match fragment {
        Fragment::Session(redirect) => Some(redirect),
        Fragment::Failed => {
            tracing::warn!("auth: the sign-in link failed");
            None
        }
        Fragment::Other => None,
    }
}

/// Recognises Auth's success and error callbacks. Any other fragment is the page's own.
pub fn parse_fragment(fragment: &str) -> Fragment {
    let field = |name: &str| {
        form_urlencoded::parse(fragment.as_bytes())
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if field("error").is_some()
        && (field("error_code").is_some() || field("error_description").is_some())
    {
        return Fragment::Failed;
    }
    let (Some(access_token), Some(refresh_token)) = (field("access_token"), field("refresh_token"))
    else {
        return Fragment::Other;
    };
    Fragment::Session(Redirect {
        access_token,
        refresh_token,
        token_type: field("token_type").unwrap_or_else(|| "bearer".into()),
        expires_in: field("expires_in")
            .and_then(|value| value.parse().ok())
            .unwrap_or_default(),
        expires_at: field("expires_at").and_then(|value| value.parse().ok()),
    })
}

/// The wait until the renewal of a token that expires at `expires_at`.
pub fn refresh_delay(expires_at: i64, now: i64) -> Duration {
    let seconds = expires_at
        .saturating_sub(REFRESH_MARGIN)
        .saturating_sub(now);
    Duration::from_secs(seconds.try_into().unwrap_or_default())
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

/// The session that this origin stored, by this tab or another one.
pub fn stored() -> Option<Session> {
    let json = storage()?.get_item(STORAGE_KEY).ok()??;
    serde_json::from_str(&json).ok()
}

async fn persist(client: &AuthClient) {
    store(client.get_session().await.as_ref());
}

fn store(session: Option<&Session>) {
    let Some(storage) = storage() else {
        return;
    };
    let result = match session {
        Some(session) => match serde_json::to_string(session) {
            Ok(json) => storage.set_item(STORAGE_KEY, &json),
            Err(_) => {
                tracing::warn!("auth: the session was not stored");
                return;
            }
        },
        None => storage.remove_item(STORAGE_KEY),
    };
    if result.is_err() {
        tracing::warn!("auth: the browser did not store the session");
    }
}

/// A first-come lock for the page's single thread.
#[derive(Default)]
struct Lock {
    held: Cell<bool>,
    waiting: RefCell<VecDeque<Waker>>,
}

struct Guard<'a>(&'a Lock);

impl Lock {
    async fn acquire(&self) -> Guard<'_> {
        poll_fn(|cx| {
            if self.held.replace(true) {
                self.waiting.borrow_mut().push_back(cx.waker().clone());
                Poll::Pending
            } else {
                Poll::Ready(Guard(self))
            }
        })
        .await
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.0.held.set(false);
        let next = self.0.waiting.borrow_mut().pop_front();
        if let Some(waker) = next {
            waker.wake();
        }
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
            ),
            Fragment::Session(Redirect {
                access_token: "a.b.c".into(),
                refresh_token: "r1".into(),
                token_type: "bearer".into(),
                expires_in: 600,
                expires_at: Some(1_700_000_600),
            })
        );
    }

    #[test]
    fn never_estimates_the_expiry() {
        let Fragment::Session(redirect) =
            parse_fragment("access_token=a&refresh_token=r&expires_in=600")
        else {
            panic!("expected a session");
        };
        assert_eq!(redirect.expires_at, None);
    }

    #[test]
    fn reads_the_failure_of_a_sign_in_link() {
        assert_eq!(
            parse_fragment(
                "error=access_denied&error_code=otp_expired&error_description=Email+link+is+invalid+or+has+expired",
            ),
            Fragment::Failed
        );
    }

    #[test]
    fn keeps_another_fragment() {
        assert_eq!(parse_fragment("section-2"), Fragment::Other);
        assert_eq!(parse_fragment("access_token=only"), Fragment::Other);
        assert_eq!(parse_fragment("error=mine"), Fragment::Other);
    }

    #[test]
    fn renews_before_expiry() {
        assert_eq!(refresh_delay(1_000, 400), Duration::from_secs(510));
        assert_eq!(refresh_delay(1_000, 950), Duration::ZERO);
        assert_eq!(refresh_delay(10, 0), Duration::ZERO);
    }
}
