//! Device credentials are only sent to the origin that stored them.
pub fn api_url(credentialed: bool) -> String {
    if !credentialed && let Some(url) = development_api() {
        return url.to_owned();
    }
    web_sys::window()
        .and_then(|window| window.location().origin().ok())
        .unwrap_or_default()
}

#[cfg(debug_assertions)]
fn development_api() -> Option<&'static str> {
    option_env!("WEB_API_URL")
}

#[cfg(not(debug_assertions))]
fn development_api() -> Option<&'static str> {
    None
}
