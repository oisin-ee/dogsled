use dioxus::{html::HasFileData, prelude::*};
use dogsled_core::app::ask::Intent;

use crate::{
    components::{
        button::{Button, ButtonVariant},
        input::Input,
        label::Label,
    },
    home::{Alert, use_screen},
    inbox::media::AttachmentImage,
    review::media::use_image_files,
};

#[derive(Clone, Copy)]
pub(super) struct AskMedia(pub Callback<Intent>);

#[component]
pub(crate) fn AskImage(name: String, alt: String) -> Element {
    let send = use_context::<AskMedia>().0;
    let screen = use_screen();
    let state = screen.inbox.ask.read().as_ref().and_then(|view| {
        view.images
            .iter()
            .find(|image| image.name == name)
            .map(|image| image.state.clone())
    });
    let missing = state.is_none();
    use_effect(use_reactive!(|missing, name| {
        if missing {
            send.call(Intent::ShowImage { name });
        }
    }));
    rsx! { AttachmentImage { state, alt } }
}

#[component]
pub(super) fn Images(paths: Vec<String>) -> Element {
    rsx! {
        for (index, path) in paths.iter().enumerate() {
            if let Some(name) = path.rsplit('/').next().filter(|name| !name.is_empty()) {
                AskImage { key: "{index}:{name}", name: name.to_owned(), alt: format!("Attachment {}", index + 1) }
            }
        }
    }
}

#[component]
pub(super) fn AnswerImages(field: String, paths: Vec<String>, editable: bool) -> Element {
    let send = use_context::<AskMedia>().0;
    let upload_field = field.clone();
    let (files, error) = use_image_files(move |files| {
        send.call(Intent::UploadAnswerImages {
            field: upload_field.clone(),
            files,
        })
    });
    let mut chooser = use_signal(|| 0u64);
    let input_id = format!("ask-file-{field}");
    rsx! {
        Label { html_for: "{input_id}", "Add images" }
        for round in [chooser()] {
            Input { key: "{round}", id: "{input_id}", disabled: !editable, r#type: "file", accept: "image/png,image/jpeg,image/webp", multiple: true,
                onchange: move |event: FormEvent| { files.call(event.files()); chooser += 1; },
            }
        }
        Images { paths: paths.clone() }
        for (index, path) in paths.iter().enumerate() {
            if let Ok(index) = u32::try_from(index) {
                Button { key: "{index}:{path}", variant: ButtonVariant::Outline, disabled: !editable,
                    onclick: { let field = field.clone(); move |_| { send.call(Intent::RemoveAnswerImage { field: field.clone(), index }); send.call(Intent::SaveAnswers); } },
                    "Remove image {index+1}"
                }
            }
        }
        if let Some(message) = error() { Alert { "{message}" } }
    }
}
