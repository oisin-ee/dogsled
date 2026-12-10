//! The browser owns one device token per origin. Neither the router nor diagnostics see it.
use web_sys::{Storage, wasm_bindgen::JsValue};

pub const STORAGE_KEY: &str = "dogsled.pairing.token";
const OLD_SESSION: &str = "dogsled.auth.session";

#[derive(Clone, Copy, PartialEq)]
pub enum Problem {
    Storage,
    Address,
    InvalidLink,
}

fn fragment(hash: &str) -> Option<&str> {
    hash.strip_prefix("#pair=")
}

fn storage() -> Result<Storage, Problem> {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .ok_or(Problem::Storage)
}

/// Remove only a pairing fragment, before accessing storage or mounting the router.
pub fn initialize() -> Result<Option<String>, Problem> {
    let window = web_sys::window().ok_or(Problem::Address)?;
    let location = window.location();
    let hash = location.hash().map_err(|_| Problem::Address)?;
    let token = fragment(&hash);
    if token.is_some() {
        let href = location.href().map_err(|_| Problem::Address)?;
        let address = href.split('#').next().ok_or(Problem::Address)?;
        window
            .history()
            .and_then(|h| h.replace_state_with_url(&JsValue::NULL, "", Some(address)))
            .map_err(|_| Problem::Address)?;
    }
    if loopback() {
        // Clear legacy data when available, but loopback admission does not need storage.
        if let Ok(store) = storage() {
            let _ = store.remove_item(OLD_SESSION);
        }
        return Ok(None);
    }
    let store = storage()?;
    store
        .remove_item(OLD_SESSION)
        .map_err(|_| Problem::Storage)?;
    if let Some(token) = token {
        if !dogsled_core::app::valid_device_token(token) {
            return Err(Problem::InvalidLink);
        }
        store
            .set_item(STORAGE_KEY, token)
            .map_err(|_| Problem::Storage)?;
        Ok(Some(token.to_owned()))
    } else {
        read(&store)
    }
}

/// True when the address holds a pairing fragment that `initialize` has not taken.
pub fn pending() -> bool {
    web_sys::window()
        .and_then(|w| w.location().hash().ok())
        .is_some_and(|hash| fragment(&hash).is_some())
}

/// The loopback entrance needs no pairing on any configured port. The direct entrance
/// binds only a tailnet address, never a loopback name.
fn loopback() -> bool {
    matches!(
        web_sys::window()
            .and_then(|w| w.location().hostname().ok())
            .as_deref(),
        Some("127.0.0.1" | "localhost" | "[::1]")
    )
}

fn read(store: &Storage) -> Result<Option<String>, Problem> {
    store.get_item(STORAGE_KEY).map_err(|_| Problem::Storage)
}

pub fn restored() -> Result<Option<String>, Problem> {
    if loopback() {
        Ok(None)
    } else {
        read(&storage()?)
    }
}

pub fn forget() -> Result<(), Problem> {
    storage()?
        .remove_item(STORAGE_KEY)
        .map_err(|_| Problem::Storage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_pairing_fragment_supplies_a_token() {
        assert_eq!(fragment("#pair=aBc0-_"), Some("aBc0-_"));
        for other in ["", "#section", "#other=pair=abc", "#access_token=old"] {
            assert_eq!(fragment(other), None);
        }
    }
}
