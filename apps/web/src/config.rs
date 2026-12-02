//! The service addresses, read when `dx` compiles the app.
//!
//! An unset address means the page's own origin, where a reverse proxy serves
//! the API and Auth.

pub struct Config {
    pub api_url: String,
    pub auth_url: String,
    pub publishable_key: &'static str,
}

impl Config {
    pub fn from_build() -> Self {
        Self {
            api_url: option_env!("WEB_API_URL").map_or_else(origin, str::to_owned),
            auth_url: option_env!("WEB_AUTH_URL").map_or_else(origin, str::to_owned),
            publishable_key: option_env!("WEB_SUPABASE_PUBLISHABLE_KEY").unwrap_or_default(),
        }
    }
}

pub fn origin() -> String {
    web_sys::window()
        .and_then(|window| window.location().origin().ok())
        .unwrap_or_default()
}
