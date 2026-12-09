//! Local files become bounded byte payloads. Only the core contacts a review host.
use super::act;
use crate::{home::use_screen, inbox::media::AttachmentImage};
use dioxus::{html::FileData, prelude::*};
use dogsled_core::app::review::{Control, Feedback, Intent};

/// Capture the editor and its control before the first file read. The core will
/// reject a late callback if navigation, the revision, or the dialog changed.
pub(super) fn use_files(
    control: Control,
    editor: u64,
) -> (Callback<Vec<FileData>>, Signal<Option<String>>) {
    let screen = use_screen();
    use_image_files(move |files| act(screen, &control, Intent::Upload { editor, files }))
}

/// Snapshot the upload action before reading browser files.
pub(crate) fn use_image_files(
    send: impl Fn(Vec<Vec<u8>>) + Clone + 'static,
) -> (Callback<Vec<FileData>>, Signal<Option<String>>) {
    let mut error = use_signal(|| None);
    let upload = use_callback(move |files: Vec<FileData>| {
        if files.is_empty() {
            return;
        }
        error.set(None);
        let send = send.clone();
        spawn(async move {
            let mut batch = Vec::new();
            for file in files {
                if file.size() > 10 * 1024 * 1024 {
                    error.set(Some(Feedback::InvalidImage.message().to_owned()));
                    break;
                }
                match file.read_bytes().await {
                    Ok(bytes) => batch.push(bytes.to_vec()),
                    Err(_) => {
                        error.set(Some("Could not read the selected image.".into()));
                        break;
                    }
                }
            }
            if !batch.is_empty() {
                send(batch);
            }
        });
    });
    (upload, error)
}

#[component]
pub(super) fn Images(paths: Vec<String>, send: Callback<Intent>) -> Element {
    rsx! { for (index, path) in paths.iter().enumerate() {
        if let Some(name) = path.rsplit('/').next().filter(|n| !n.is_empty()) {
            Image { key: "{index}:{name}", name: name.to_owned(), index, send }
        }
    } }
}
#[component]
fn Image(name: String, index: usize, send: Callback<Intent>) -> Element {
    let screen = use_screen();
    let state = screen.review.detail.read().as_ref().and_then(|v| {
        v.images
            .iter()
            .find(|r| r.name == name)
            .map(|r| r.state.clone())
    });
    // A replacement revision can keep the filename but retire its resource.
    let missing = state.is_none();
    use_effect(use_reactive!(|missing, name| {
        if missing {
            send.call(Intent::ShowImage { name });
        }
    }));
    rsx! { AttachmentImage { state, alt: format!("Annotation image {}", index + 1) } }
}
