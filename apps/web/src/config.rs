//! The service addresses.
//!
//! A release build has no build-time values: the API and Auth are on the page's own
//! origin, where `dogsled web` or the gateway serves them, and the key is empty. A
//! development build (`dx serve`) reads overrides when `dx` compiles it, so the
//! development stack can point the page at its own API and Auth.

pub struct Config {
    pub api_url: String,
    pub auth_url: String,
    pub publishable_key: &'static str,
}

impl Config {
    pub fn current() -> Self {
        let (api_url, auth_url, publishable_key) = overrides();
        Self {
            api_url: api_url.map_or_else(origin, str::to_owned),
            auth_url: auth_url.map_or_else(origin, str::to_owned),
            publishable_key: publishable_key.unwrap_or_default(),
        }
    }
}

/// The development overrides: the API, Auth and the Auth key.
#[cfg(debug_assertions)]
fn overrides() -> (
    Option<&'static str>,
    Option<&'static str>,
    Option<&'static str>,
) {
    (
        option_env!("WEB_API_URL"),
        option_env!("WEB_AUTH_URL"),
        option_env!("WEB_SUPABASE_PUBLISHABLE_KEY"),
    )
}

/// A release build has no overrides.
#[cfg(not(debug_assertions))]
fn overrides() -> (
    Option<&'static str>,
    Option<&'static str>,
    Option<&'static str>,
) {
    (None, None, None)
}

pub fn origin() -> String {
    web_sys::window()
        .and_then(|window| window.location().origin().ok())
        .unwrap_or_default()
}
