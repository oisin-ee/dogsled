//! An authenticated image in the page. The core fetches the bytes with the bearer in a
//! header; this module makes an object URL from them and revokes it when the image leaves.
//! No bearer goes into a URL or the markup.
use std::{cell::RefCell, rc::Rc, sync::Arc};

use dioxus::prelude::*;
use dogsled_core::app::AttachmentState;

use crate::home::{Alert, error_view};
use crate::sled::Sledding;

/// Create and revoke one authenticated attachment's browser URL while it is displayed.
#[component]
pub(crate) fn AttachmentImage(state: Option<AttachmentState>, alt: String) -> Element {
    let ready = match &state {
        Some(AttachmentState::Ready {
            content_type,
            bytes,
        }) => Some((content_type.clone(), bytes.0.clone())),
        _ => None,
    };
    let url = use_object_url(ready);
    match (state, url) {
        (Some(AttachmentState::Ready { .. }), Some(url)) => rsx! {
            a { class: "question-image-link", href: "{url}", target: "_blank", rel: "noopener noreferrer",
                title: "Open full-size image in a new tab",
                img { class: "question-image", src: "{url}", alt: "{alt}" }
            }
        },
        (Some(AttachmentState::Failed(error)), _) => {
            let title = error_view(&error).title.clone();
            rsx! { Alert { "{title}" } }
        }
        _ => rsx! { Sledding { "Loading image" } },
    }
}

/// The object URL of the current bytes. A change of bytes and the image's removal
/// revoke the URL before.
fn use_object_url(ready: Option<(String, Arc<Vec<u8>>)>) -> Option<String> {
    let slot = use_hook(|| Rc::new(RefCell::new(None::<(usize, String)>)));
    let dropped = slot.clone();
    use_drop(move || {
        if let Some((_, url)) = dropped.borrow_mut().take() {
            object_url::revoke(&url);
        }
    });
    let identity = ready.as_ref().map(|(_, bytes)| Arc::as_ptr(bytes).addr());
    let mut current = slot.borrow_mut();
    if current.as_ref().map(|(shown, _)| *shown) != identity {
        if let Some((_, url)) = current.take() {
            object_url::revoke(&url);
        }
        if let Some((content_type, bytes)) = &ready {
            *current =
                object_url::create(content_type, bytes).map(|url| (Arc::as_ptr(bytes).addr(), url));
        }
    }
    current.as_ref().map(|(_, url)| url.clone())
}

#[cfg(target_arch = "wasm32")]
mod object_url {
    /// A `blob:` URL of the bytes, typed as the core checked them.
    pub fn create(content_type: &str, bytes: &[u8]) -> Option<String> {
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let options = web_sys::BlobPropertyBag::new();
        options.set_type(content_type);
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options).ok()?;
        web_sys::Url::create_object_url_with_blob(&blob).ok()
    }

    pub fn revoke(url: &str) {
        let _ = web_sys::Url::revoke_object_url(url);
    }
}

/// Outside a browser there is no object URL: the image stays loading.
#[cfg(not(target_arch = "wasm32"))]
mod object_url {
    pub fn create(_content_type: &str, _bytes: &[u8]) -> Option<String> {
        None
    }

    pub fn revoke(_url: &str) {}
}
