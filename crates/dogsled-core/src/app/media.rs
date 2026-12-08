//! Binary transport for an image already authorized by the active form or review.
use super::{Effect, Event as AppEvent, Model};
use crate::region::RequestError;
use crux_core::{Command, command::RequestBuilder};
use dogsled_contract::{
    Endpoint,
    endpoints::{
        Attachment, AttachmentPath, DraftAttachmentPath, GetDraftAttachment, GetHostAttachment,
    },
};
use facet::Facet;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::Arc;

/// The image types that the shell may show from an object URL. An attachment of any other
/// type is refused: an object URL shares the page's origin, so it must never hold a
/// document or a script.
const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/webp", "image/gif"];

/// An attachment's bytes, shared between the model and each view without a copy.
#[derive(Facet, Clone, PartialEq, Eq)]
#[facet(rename = "AttachmentBytes")] // Kotlin imports the Bincode runtime’s `Bytes`.
pub struct Bytes(pub Arc<Vec<u8>>);

impl std::fmt::Debug for Bytes {
    /// Image bytes are never logged: only their length.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bytes({})", self.0.len())
    }
}

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<u8>::deserialize(deserializer).map(|bytes| Self(Arc::new(bytes)))
    }
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum AttachmentState {
    Loading,
    /// An image of one of the allowed types.
    Ready {
        content_type: String,
        bytes: Bytes,
    },
    Failed(RequestError),
}

/// A read's outcome, without the reply body of a failure.
#[derive(Clone)]
pub enum Fetched {
    Image {
        content_type: String,
        bytes: Bytes,
    },
    SignedOut,
    Denied,
    /// Any other failure: missing, unavailable, in transport, or not an allowed image.
    Failed,
}

pub(super) fn get(
    model: &Model,
    host: &str,
    name: &str,
    receive: impl FnOnce(Fetched) -> AppEvent + Send + 'static,
) -> Command<Effect, AppEvent> {
    read::<GetHostAttachment>(
        model,
        &AttachmentPath {
            host: host.to_owned(),
            name: name.to_owned(),
        },
        receive,
    )
}

pub(super) fn get_draft(
    model: &Model,
    name: &str,
    receive: impl FnOnce(Fetched) -> AppEvent + Send + 'static,
) -> Command<Effect, AppEvent> {
    read::<GetDraftAttachment>(
        model,
        &DraftAttachmentPath {
            name: name.to_owned(),
        },
        receive,
    )
}

fn read<E: Endpoint<Response = Attachment>>(
    model: &Model,
    path: &E::Path,
    receive: impl FnOnce(Fetched) -> AppEvent + Send + 'static,
) -> Command<Effect, AppEvent>
where
    E::Path: Serialize,
{
    let url = crate::api_request::render_path(E::PATH, path)
        .map(|path| format!("{}{path}", model.session.api_url().trim_end_matches('/')));
    let token = model.session.token().map(str::to_owned);
    let built = url
        .and_then(|url| Ok(crux_http::Url::parse(&url)?))
        .map(|url| {
            let mut request =
                crux_http::Http::<Effect, AppEvent>::request(crux_http::Method::GET, url);
            if let Some(token) = token {
                request = request.header("Authorization", format!("Bearer {token}"));
            }
            request
        });
    RequestBuilder::new(move |ctx| async move {
        let Ok(request) = built else {
            return Fetched::Failed;
        };
        match request.build().into_future(ctx).await {
            Ok(mut response) => {
                let content_type = response
                    .header("content-type")
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.split(';').next())
                    .map(|value| value.trim().to_ascii_lowercase());
                let bytes = response.take_body().unwrap_or_default();
                match content_type {
                    Some(content_type)
                        if response.status().as_u16() == E::SUCCESS
                            && !bytes.is_empty()
                            && IMAGE_TYPES.contains(&content_type.as_str()) =>
                    {
                        Fetched::Image {
                            content_type,
                            bytes: Bytes(Arc::new(bytes)),
                        }
                    }
                    _ => Fetched::Failed,
                }
            }
            Err(error) => match error.code() {
                Some(401) => Fetched::SignedOut,
                Some(403) => Fetched::Denied,
                _ => Fetched::Failed,
            },
        }
    })
    .then_send(move |fetched| {
        if matches!(fetched, Fetched::Failed) {
            // The contract's path only: never the URL, the name or the credential.
            log::warn!(target: "core::media", "Get {} failed", E::PATH);
        }
        receive(fetched)
    })
}
