//! Home and New share the core's single draft. File handles live only in this browser view.
use super::{
    Draft, Problem,
    picker::{CompactSelect, ModelPicker},
};
use crate::{
    components::{
        button::{Button, ButtonVariant},
        input::Input,
        select::SelectOption,
        textarea::Textarea,
    },
    home::{Alert, Screen, Status, use_screen},
    inbox::media::AttachmentImage,
    routes::Route,
    thread::composer::{Thumbnail, file_drag},
};
use dioxus::{
    html::{FileData, HasFileData},
    prelude::*,
};
use dioxus_icons::lucide::{ArrowUp, Paperclip, Server, X};
use dioxus_primitives::{
    ContentSide,
    combobox::{Combobox, ComboboxInput, ComboboxList, ComboboxOption},
};
use dogsled_core::app::lead::{Composer, DraftIntent, RepositoryStatus};
use std::collections::{BTreeMap, VecDeque};

pub(super) fn submit(
    crypto: Option<web_sys::Crypto>,
    send: impl FnOnce(DraftIntent),
) -> Result<(), &'static str> {
    let unavailable = "Could not generate a lead request key.";
    let mut nonce = [0; 16];
    crypto
        .ok_or(unavailable)?
        .get_random_values_with_u8_array(&mut nonce)
        .map_err(|_| unavailable)?;
    send(DraftIntent::Start {
        request_nonce: nonce.into(),
    });
    Ok(())
}

#[component]
pub(crate) fn Launch(focus: bool, phone: bool) -> Element {
    let lead = use_screen().lead;
    let (Some(identity), Some(c)) = ((lead.identity)(), (lead.composer)()) else {
        return rsx! { Status { "Loading composer…" } };
    };
    rsx! { LaunchForm { key: "{identity}", identity, c, focus, phone } }
}

#[derive(Default)]
struct Batch {
    files: VecDeque<FileData>,
    reading: bool,
    awaiting: Option<(FileData, Option<u64>)>,
    host: Option<String>,
}
impl Batch {
    fn busy(&self) -> bool {
        self.reading || self.awaiting.is_some() || !self.files.is_empty()
    }
}
struct Images {
    pick: Callback<Vec<FileData>>,
    local: Signal<BTreeMap<u64, FileData>>,
    busy: bool,
    error: Signal<Option<&'static str>>,
}
fn use_images(screen: Screen, identity: u64) -> Images {
    let mut batch = use_signal(Batch::default);
    let mut local = use_signal(BTreeMap::new);
    let mut error = use_signal(|| None);
    let composer = screen.lead.composer;
    let pick = use_callback(move |files: Vec<FileData>| {
        if files.is_empty() || batch.peek().busy() {
            return;
        }
        if let Some(c) = composer.peek().as_ref().filter(|c| c.can_attach) {
            error.set(None);
            batch.set(Batch {
                files: files.into(),
                host: c.location.clone(),
                ..Default::default()
            });
        }
    });
    use_effect(move || {
        let c = composer.read();
        let Some(c) = c.as_ref() else {
            return;
        };
        if local
            .peek()
            .keys()
            .any(|id| !c.images.iter().any(|i| i.id == *id))
        {
            local
                .write()
                .retain(|id, _| c.images.iter().any(|i| i.id == *id));
        }
        if !batch.read().busy() || c.uploading || batch.peek().reading {
            return;
        }
        if batch.peek().host != c.location || !c.can_attach {
            batch.set(Batch::default());
            return;
        }
        let awaiting = batch.peek().awaiting.clone();
        if let Some((file, previous)) = awaiting {
            if let Some(image) = c.images.last().filter(|i| Some(i.id) != previous) {
                local.write().insert(image.id, file);
            } else {
                batch.set(Batch::default());
                return;
            }
            batch.write().awaiting = None;
        }
        let next = batch.write().files.pop_front();
        if let Some(file) = next {
            batch.write().reading = true;
            spawn(async move {
                let content_type = file.content_type().unwrap_or_default();
                let bytes = if file.size() > 10 * 1024 * 1024
                    || !matches!(
                        content_type.as_str(),
                        "image/png" | "image/jpeg" | "image/webp"
                    ) {
                    Err("Use a PNG, JPEG or WebP image of at most 10 MiB.")
                } else {
                    file.read_bytes()
                        .await
                        .map_err(|_| "Could not read the selected image.")
                };
                let Ok(bytes) = bytes else {
                    error.set(bytes.err());
                    batch.set(Batch::default());
                    return;
                };
                let current = composer
                    .peek()
                    .as_ref()
                    .filter(|c| c.can_attach && c.location == batch.peek().host)
                    .map(|c| (c.revision, c.images.last().map(|i| i.id)));
                let Some((revision, previous)) = current else {
                    batch.set(Batch::default());
                    return;
                };
                batch.write().reading = false;
                batch.write().awaiting = Some((file, previous));
                Draft { identity, revision }.edit(
                    screen,
                    DraftIntent::Attach {
                        content_type,
                        bytes: bytes.to_vec(),
                    },
                );
            });
        }
    });
    Images {
        pick,
        local,
        busy: batch.read().busy(),
        error,
    }
}

#[component]
fn LaunchForm(identity: u64, c: Composer, focus: bool, phone: bool) -> Element {
    let screen = use_screen();
    let router = router();
    let mut error = use_signal(|| None);
    let mut chooser = use_signal(|| 0u64);
    let mut over = use_signal(|| false);
    let files = use_images(screen, identity);
    let draft = Draft {
        identity,
        revision: c.revision,
    };
    let edit = move |intent| draft.edit(screen, intent);
    let can_send = c.can_send && !files.busy;
    let attach = c.can_attach && !files.busy;
    let mut send = move || {
        if !can_send
            || !matches!(
                router.current::<Route>(),
                Route::Home { .. } | Route::New {}
            )
        {
            return;
        }
        let current = screen
            .lead
            .composer
            .peek()
            .as_ref()
            .map(|view| (view.revision, view.started));
        let Some((revision, before)) = current else {
            return;
        };
        if revision != draft.revision || *screen.lead.identity.peek() != Some(identity) {
            return;
        }
        match submit(web_sys::window().and_then(|w| w.crypto().ok()), edit) {
            Ok(()) => {
                error.set(None);
                let after = screen.lead.composer.peek().as_ref().and_then(|c| c.started);
                if let Some(handle) = after.filter(|h| Some(*h) != before) {
                    router.push(Route::Start {
                        id: handle.to_string(),
                    });
                }
            }
            Err(text) => error.set(Some(text)),
        }
    };
    let reset_model = use_callback(move |()| edit(DraftIntent::DefaultModel));
    let default_model = c.picker.model.is_some().then_some(reset_model);
    let location = c.location.clone();
    let selected = use_memo(use_reactive!(|location| Some(location)));
    let location_name = c.location.as_ref().or(c.likely_host.as_ref());
    let load = location_name
        .and_then(|n| c.locations.iter().find(|h| &h.label == n))
        .and_then(|h| h.load.as_deref())
        .and_then(|v| v.split_once('/'));
    rsx! {
        div { class: "new-lead-body",
            match c.repository_status {
                RepositoryStatus::Current => rsx!{}, RepositoryStatus::Loading => rsx!{ Status { "Loading projects" } }, RepositoryStatus::Empty => rsx!{ Status { "No GitHub repositories found" } },
                RepositoryStatus::RefreshWarning => rsx!{ Alert { "Could not refresh the GitHub repository catalogue." } }, RepositoryStatus::Retained => rsx!{ Alert { "Last-known repository choices" } }, RepositoryStatus::Unavailable => rsx!{ Alert { "Projects unavailable" } },
                RepositoryStatus::Removed => rsx!{ Status { "{c.repository.as_deref().unwrap_or(\"Repository\")} was removed from the catalogue. Select a repository before sending." } },
            }
            if c.models_loading { span { role: "status", "Loading models…" } }
            if c.model_warning { Alert { "Could not refresh the model list." } }
            if let Some(problem) = c.model_error { Problem { error: problem } }
            if let Some(problem) = c.failure { Problem { error: problem } }
            if let Some(text) = c.notice { Status { "{text}" } }
            if let Some(text) = error().or((files.error)()) { Alert { "{text}" } }
        }
        form { class: "console-composer message-composer", aria_label: "New lead message", aria_busy: files.busy || c.uploading, "data-drop-target": over() && attach,
            onsubmit: move |e| e.prevent_default(),
            ondragover: move |e| if let Some(d) = file_drag(&e) { e.prevent_default(); d.set_drop_effect(if attach { "copy" } else { "none" }); over.set(attach); },
            ondragleave: move |_| over.set(false),
            ondrop: move |e| { let list = e.data_transfer().files(); if !list.is_empty() || file_drag(&e).is_some() { e.prevent_default(); over.set(false); if attach { files.pick.call(list); } } },
            div { class: "composer-field",
                Textarea { name: "message", id: "launch-message", aria_label: "Message", placeholder: "Send a message or start a task…", rows: "1", value: c.text,
                    onmounted: move |e: MountedEvent| async move { if focus { let _ = e.set_focus(true).await; } },
                    oninput: move |e: FormEvent| edit(DraftIntent::Text(e.value())),
                    onpaste: move |e: ClipboardEvent| { let files_in = e.files(); if !files_in.is_empty() { e.prevent_default(); if attach { files.pick.call(files_in); } } },
                    onkeydown: move |e: KeyboardEvent| if e.key() == Key::Named(NamedKey::Enter) && !e.modifiers().shift() && !e.is_composing() { e.prevent_default(); send(); }
                }
            }
            div { class: "composer-toolbar",
                Repository { selected: c.repository.clone(), query: c.repository_query, choices: c.repositories, edit }
                ModelPicker { id: "launch-model-list", side: ContentSide::Bottom, picker: c.picker, busy: false, default_model, browse: move |w| edit(DraftIntent::BrowseModels(w)), change: move |s| edit(DraftIntent::Select(s)) }
                CompactSelect::<Option<String>> { label: "Location", display: c.location.clone().unwrap_or_else(|| "Auto".into()), selected, disabled: c.location_locked || files.busy,
                    on_change: move |value| edit(DraftIntent::Location(value)),
                    SelectOption::<Option<String>> { index: 0usize, value: None, text_value: "Auto", "Auto · most room" }
                    for (i,h) in c.locations.iter().enumerate() { SelectOption::<Option<String>> { key: "{h.label}", index: i+1, value: Some(h.label.clone()), text_value: h.label.clone(), disabled: !h.reachable, "{h.label}" if !h.reachable { " · offline" } } }
                }
                div { class: "composer-actions",
                    Button { class: "icon-button attach-button", variant: ButtonVariant::Ghost, r#type: "button", aria_label: "Attach images", title: if c.location.is_none() { "Select a Location before attaching images" } else { "Attach images" }, disabled: !attach,
                        onclick: move |_| { document::eval("document.getElementById('launch-images')?.click()"); }, Paperclip { size: 16, "aria-hidden": "true" } }
                    Button { class: "icon-button send-button", r#type: "button", aria_label: "Send message", title: "Send message", tabindex: "-1", disabled: !can_send, onclick: move |_| send(), ArrowUp { size: 16, "aria-hidden": "true" } }
                }
                for round in [chooser()] { Input { key: "{round}", id: "launch-images", name: "images", hidden: true, multiple: true, r#type: "file", accept: "image/png,image/jpeg,image/webp", disabled: !attach,
                    onchange: move |e: FormEvent| { files.pick.call(e.files()); chooser += 1; } } }
            }
            if over() && attach { div { class: "composer-drop-label", "Drop images here" } }
            if c.uploading { Status { "Uploading image…" } }
            if !c.images.is_empty() { div { class: "composer-images",
                for (i,image) in c.images.iter().enumerate() { div { key: "{image.id}", class: "composer-image",
                    if let Some(file) = files.local.read().get(&image.id) { Thumbnail { file: file.clone(), alt: format!("Attached image {}",i+1) } }
                    else if c.preview_id == Some(image.id) { AttachmentImage { state: c.preview.clone(), alt: image.name.clone() } }
                    else { Button { class: "attachment-preview", r#type: "button", onclick: { let id = image.id; move |_| edit(DraftIntent::Preview(Some(id))) }, "Preview {image.name}" } }
                    Button { class: "icon-button", r#type: "button", variant: ButtonVariant::Secondary, aria_label: "Remove image {i+1}", disabled: c.uploading || files.busy,
                        onclick: { let id = image.id; move |_| edit(DraftIntent::Remove(id)) }, X { size: 16, "aria-hidden": "true" } }
                } }
            } }
        }
        if let Some(label) = location_name { div { class: "new-lead-fact", span { class: "fact-icon", Server { size: 16, "aria-hidden": "true" } }
            div { p { class: "fact-label", if c.location.is_some() { "Starts on" } else { "Likely host" } } p { class: "fact-value", "{label}" }
                if let Some((busy,total)) = load { p { class: "fact-note", "{busy} of {total} cores busy" } }
            }
        } }
        if c.location_locked { p { class: "fact-note", "Location is locked while uploading or holding images." } }
        else if c.location.is_none() { p { class: "fact-note", "To attach images, choose a Location." } }
        if !phone && let Some(slug) = c.repository.filter(|_| !c.running.is_empty()) {
            section { class: "new-lead-running", aria_label: "Already running", h2 { "Already running in {slug.rsplit('/').next().unwrap_or(&slug)}" }
                ul { for row in c.running { li { span { class: "agent-dot", "data-status": if matches!(row.state.as_str(),"running"|"working") { "running" } else { "muted" }, aria_hidden: "true" } span { class: "running-title", "{row.title}" } span { class: "running-state", "{row.state}" } code { "{row.host}" } } } }
            }
        }
        if !phone { p { class: "new-lead-keys", span { kbd { "Enter" } " start" } span { kbd { "Tab" } " repository, model, effort, location" } span { kbd { "Shift Enter" } " new line" } } }
    }
}

#[component]
fn Repository(
    selected: Option<String>,
    query: Option<String>,
    choices: Vec<dogsled_core::app::lead::RepositoryOption>,
    edit: Callback<DraftIntent>,
) -> Element {
    let chosen = use_memo(use_reactive!(|selected| selected));
    let open = query.is_some();
    rsx! { Combobox::<String> { class: "new-lead-repo", value: Some(ReadSignal::from(chosen)), query, open: Some(open), filter: |_| true,
        on_query_change: move |q| edit.call(DraftIntent::BrowseRepositories(Some(q))),
        on_open_change: move |value: bool| if !value && open { edit.call(DraftIntent::BrowseRepositories(None)); },
        on_value_change: move |slug| if let Some(slug) = slug { edit.call(DraftIntent::Repository(slug)); },
        ComboboxInput { class: "repo-search", aria_label: "GitHub repository", "name": "repository", placeholder: "GitHub repository" }
        ComboboxList { class: "repo-options", aria_label: "GitHub repositories",
            if !open && let Some(slug) = selected { ComboboxOption::<String> { index: 0usize, value: slug.clone(), text_value: slug.clone(), "{slug}" } }
            for (index,r) in choices.iter().enumerate() { ComboboxOption::<String> { key: "{r.slug}", index, value: r.slug.clone(), text_value: r.slug.clone(), div { class: "repo-slug", "{r.slug}" } if let Some(desc) = &r.description { div { class: "repo-description", "{desc}" } } } }
            if open && choices.is_empty() { div { class: "repo-empty", "No matching repositories" } }
        }
    } }
}

#[component]
pub(crate) fn CatchUp() -> Element {
    let screen = use_screen();
    let list = screen.regions.list.read();
    let Some(rows) = list
        .as_ref()
        .and_then(|l| l.since_you_left.as_ref())
        .filter(|r| !r.is_empty())
    else {
        return rsx! {};
    };
    rsx! {
        section { class: "new-lead-running lead-catch-up",
            h2 { "Since you left" }
            ul {
                for r in rows {
                    li {
                        Link { to: Route::Lead { host: r.target.host.clone(), pane: r.target.pane.clone() },
                            span { class: "running-title", "{r.title}" }
                            span { class: "catch-up-preview", "{r.said}" }
                        }
                    }
                }
            }
        }
    }
}
