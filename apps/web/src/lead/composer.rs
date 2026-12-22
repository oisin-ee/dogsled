//! New lead edits the core's draft. File handles live only in this browser view.
use super::{
    Draft, Problem,
    picker::{CompactSelect, ModelPicker},
};
use crate::sled::{SledRun, SledWords, Sledding};
use crate::{
    attachment::AttachmentImage,
    commands::use_commands,
    components::{
        button::{Button, ButtonVariant},
        combobox::{Combobox, ComboboxEmpty, ComboboxOption},
        dialog::{Dialog, DialogDescription, DialogTitle},
        input::Input,
        select::SelectOption,
        sheet::{Sheet, SheetHeader, SheetTitle},
        textarea::Textarea,
    },
    home::{Alert, Screen, Status, use_screen},
    routes::Route,
    thread::composer::{Thumbnail, file_drag},
};
use dioxus::{
    html::{FileData, HasFileData},
    prelude::*,
};
use dioxus_icons::lucide::{ArrowUp, Folder, Paperclip, X};
use dioxus_primitives::ContentSide;
use dogsled_core::app::lead::{Composer, DraftIntent, RepositoryOption, RepositoryStatus};
use std::collections::{BTreeMap, VecDeque};

pub(crate) fn request_nonce(crypto: Option<web_sys::Crypto>) -> Result<Vec<u8>, &'static str> {
    let unavailable = "Could not generate a lead request key.";
    let mut nonce = [0; 16];
    crypto
        .ok_or(unavailable)?
        .get_random_values_with_u8_array(&mut nonce)
        .map_err(|_| unavailable)?;
    Ok(nonce.into())
}

pub(super) fn submit(
    crypto: Option<web_sys::Crypto>,
    send: impl FnOnce(DraftIntent),
) -> Result<(), &'static str> {
    send(DraftIntent::Start {
        request_nonce: request_nonce(crypto)?,
    });
    Ok(())
}

#[component]
pub(crate) fn Launch(phone: bool) -> Element {
    let lead = use_screen().lead;
    let navigator = use_navigator();
    let router = router();
    let close = move || {
        if matches!(router.current::<Route>(), Route::New {}) {
            navigator.replace(Route::home());
        }
    };
    let (identity, composer) = ((lead.identity)(), (lead.composer)());
    let body = rsx! {
        if let (Some(identity), Some(c)) = (identity, composer) {
            LaunchForm { key: "{identity}", identity, c, phone }
        } else {
            if phone { LaunchHeader {} }
            div { class: "new-lead-composer", SledRun { "Loading composer" } }
        }
    };
    if phone {
        rsx! {
            Sheet { class: "new-lead new-lead-sheet", "data-side": "bottom", open: true, is_modal: true,
                on_open_change: move |open: bool| if !open { close(); },
                {body}
            }
        }
    } else {
        rsx! {
            Dialog { class: "new-lead new-lead-dialog", open: true, is_modal: true,
                on_open_change: move |open: bool| if !open { close(); },
                DialogTitle { class: "new-lead-title", "New lead" }
                DialogDescription { class: "new-lead-lede", "Describe the task. Dogsled picks a machine with room." }
                {body}
                Button { class: "new-lead-close", variant: ButtonVariant::Ghost, r#type: "button",
                    aria_label: "Close new lead", title: "Close new lead", onclick: move |_| close(),
                    X { size: 20, "aria-hidden": "true" }
                }
            }
        }
    }
}

#[component]
fn LaunchHeader(start: Option<Callback<()>>) -> Element {
    rsx! {
        SheetHeader { class: "new-lead-header",
            crate::components::sheet::SheetClose { class: "new-lead-cancel", "Cancel" }
            SheetTitle { class: "new-lead-title", "New lead" }
            Button { class: "new-lead-start", r#type: "button", disabled: start.is_none(),
                onclick: move |_| if let Some(start) = start { start.call(()); }, "Start" }
        }
    }
}

#[derive(Default)]
struct Batch {
    files: VecDeque<FileData>,
    reading: bool,
    awaiting: Option<(FileData, Option<u64>)>,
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
        if composer.peek().as_ref().is_some_and(|c| c.can_attach) {
            error.set(None);
            batch.set(Batch {
                files: files.into(),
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
        if !c.can_attach {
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
                    .filter(|c| c.can_attach && *screen.lead.identity.peek() == Some(identity))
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
fn LaunchForm(identity: u64, c: Composer, phone: bool) -> Element {
    let screen = use_screen();
    let router = router();
    let navigator = use_navigator();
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
    let send = use_callback(move |()| {
        if !can_send || !matches!(router.current::<Route>(), Route::New {}) {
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
                if let Some(id) = after.filter(|_| after != before) {
                    navigator.replace(Route::Start { id: id.to_string() });
                }
            }
            Err(text) => error.set(Some(text)),
        }
    });
    let reset_model = use_callback(move |()| edit(DraftIntent::DefaultModel));
    let default_model = c.picker.model.is_some().then_some(reset_model);
    let location = c.location.clone();
    let selected = use_memo(use_reactive!(|location| Some(location)));
    let location_display = c.location.clone().unwrap_or_else(|| {
        if phone {
            c.likely_host.as_ref().map_or_else(
                || "Auto".to_owned(),
                |host| format!("Auto · {host} has the most room"),
            )
        } else {
            "Auto".into()
        }
    });
    // Each location option is an unchanging name-over-detail row, like the model list. An option
    // must not add or drop a node when the choice changes: Dioxus 0.8.0-alpha panics in
    // placement when an `if` drops in the render that moves the select's check mark
    // (DioxusLabs/dioxus#6200), and the page stops.
    let auto_detail = c.likely_host.as_deref().map_or_else(
        || "Picks the machine with the most room".to_owned(),
        |host| format!("{host} has the most room"),
    );
    let hosts = c
        .locations
        .iter()
        .map(|h| {
            let detail = if h.reachable {
                h.load
                    .as_deref()
                    .map(|load| format!("{load} cores"))
                    .unwrap_or_default()
            } else {
                "Offline".to_owned()
            };
            (h.label.clone(), h.reachable, detail)
        })
        .collect::<Vec<_>>();
    let choose = use_callback(move |name: String| edit(DraftIntent::Text(format!("/{name} "))));
    let mut commands = use_commands(c.commands, "launch-commands", Some(c.revision), choose);
    let controls = commands.controls();
    let descendant = commands.descendant();
    let menu = commands.render();
    let form = rsx! {
        div { class: "new-lead-body",
            match c.repository_status {
                RepositoryStatus::Current => rsx!{}, RepositoryStatus::Loading => rsx!{ Sledding { "Loading projects" } }, RepositoryStatus::Empty => rsx!{ Status { "No GitHub repositories found" } },
                RepositoryStatus::RefreshWarning => rsx!{ Alert { "Could not refresh the GitHub repository catalogue." } }, RepositoryStatus::Retained => rsx!{ Alert { "Last-known repository choices" } }, RepositoryStatus::Unavailable => rsx!{ Alert { "Projects unavailable" } },
                RepositoryStatus::Removed => rsx!{ Status { "{c.repository.as_deref().unwrap_or(\"Repository\")} was removed from the catalogue. Select a repository before sending." } },
            }
            if c.models_loading { SledWords { role: "status", "Loading models" } }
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
                Textarea { name: "message", aria_label: "Message", placeholder: "What should the team pull next?", rows: "4", value: c.text,
                    aria_autocomplete: "list", aria_controls: controls, aria_expanded: controls.is_some(), aria_activedescendant: descendant,
                    oninput: move |e: FormEvent| edit(DraftIntent::Text(e.value())),
                    onpaste: move |e: ClipboardEvent| { let files_in = e.files(); if !files_in.is_empty() { e.prevent_default(); if attach { files.pick.call(files_in); } } },
                    onkeydown: move |e: KeyboardEvent| {
                        if !commands.handle(&e) && e.key() == Key::Named(NamedKey::Enter) && !e.modifiers().shift() && !e.is_composing() {
                            e.prevent_default();
                            send.call(());
                        }
                    }
                }
            }
            {menu}
            div { class: "composer-toolbar",
                Repository { selected: c.repository.clone(), query: c.repository_query, choices: c.repositories, phone, edit }
                ModelPicker { id: "launch-model-list", side: ContentSide::Bottom, picker: c.picker, busy: false, default_model, labelled: phone,
                    browse: move |w| edit(DraftIntent::BrowseModels(w)), change: move |s| edit(DraftIntent::Select(s)) }
                CompactSelect::<Option<String>> { label: "Location", display: location_display, selected, disabled: false, labelled: phone,
                    on_change: move |value| edit(DraftIntent::Location(value)),
                    SelectOption::<Option<String>> { index: 0usize, value: None, text_value: "Auto",
                        div { class: "location-choice", div { class: "repo-slug", "Auto" } div { class: "repo-description", "{auto_detail}" } }
                    }
                    for (i, (label, reachable, detail)) in hosts.into_iter().enumerate() {
                        SelectOption::<Option<String>> { key: "{label}", index: i+1, value: Some(label.clone()), text_value: label.clone(), disabled: !reachable,
                            div { class: "location-choice", div { class: "repo-slug", "{label}" } div { class: "repo-description", "{detail}" } }
                        }
                    }
                }
                div { class: "composer-actions",
                    Button { class: "new-lead-attach", variant: ButtonVariant::Outline, r#type: "button", aria_label: "Attach images", title: "Attach images", disabled: !attach,
                        onclick: move |_| { document::eval("document.getElementById('launch-images')?.click()"); },
                        Paperclip { size: 16, "aria-hidden": "true" }
                        if phone { "Attach images" }
                    }
                    if !phone {
                        Button { class: "new-lead-send", r#type: "button", aria_label: "Start lead", title: "Start lead", disabled: !can_send,
                            onclick: move |_| send.call(()),
                            ArrowUp { size: 16, "aria-hidden": "true" }
                        }
                    }
                }
                for round in [chooser()] { Input { key: "{round}", id: "launch-images", name: "images", hidden: true, multiple: true, r#type: "file", accept: "image/png,image/jpeg,image/webp", disabled: !attach,
                    onchange: move |e: FormEvent| { files.pick.call(e.files()); chooser += 1; } } }
            }
            if over() && attach { div { class: "composer-drop-label", "Drop images here" } }
            if c.uploading { Sledding { "Uploading image" } }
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
        if !phone {
            p { class: "new-lead-keys",
                span { kbd { "↵" } " start" }
                span { kbd { "Tab" } " repository, model, effort, location" }
                span { kbd { "/" } " commands" }
                span { kbd { "⇧↵" } " new line" }
            }
            if let Some(slug) = c.repository.filter(|_| !c.running.is_empty()) {
                section { class: "new-lead-running", aria_label: "Already running",
                    h2 { "Already running in {slug.rsplit('/').next().unwrap_or(&slug)} · {c.running.len()}" }
                    ul {
                        for row in c.running {
                            li {
                                span { class: "agent-dot", "data-status": if matches!(row.state.as_str(), "running" | "working") { "running" } else { "muted" }, aria_hidden: "true" }
                                span { class: "running-title", "{row.title}" }
                                span { class: "running-state", "{row.state}" }
                            }
                        }
                    }
                }
            }
        }
    };
    rsx! {
        if phone { LaunchHeader { start: can_send.then_some(send) } }
        div { class: "new-lead-composer", {form} }
    }
}

#[component]
fn Repository(
    selected: Option<String>,
    query: Option<String>,
    choices: Vec<RepositoryOption>,
    phone: bool,
    edit: Callback<DraftIntent>,
) -> Element {
    let chosen = use_memo(use_reactive!(|selected| selected));
    let open = query.is_some();
    // The core filters both the slug and description. Keep all projected choices visible.
    rsx! {
        div { class: "new-lead-repository",
            if phone {
                span { class: "new-lead-picker-icon", Folder { size: 18, "aria-hidden": "true" } }
                strong { class: "new-lead-picker-label", "Repository" }
            }
            Combobox::<String> { class: "new-lead-repo", value: Some(ReadSignal::from(chosen)), query, open: Some(open),
                aria_label: "GitHub repository", list_aria_label: "GitHub repositories", placeholder: "GitHub repository",
                filter: |_| true,
                on_query_change: move |q| edit.call(DraftIntent::BrowseRepositories(Some(q))),
                on_open_change: move |value: bool| if !value && open { edit.call(DraftIntent::BrowseRepositories(None)); },
                on_value_change: move |slug| if let Some(slug) = slug { edit.call(DraftIntent::Repository(slug)); },
                if !open && let Some(slug) = selected {
                    ComboboxOption::<String> { index: 0usize, value: slug.clone(), text_value: slug.clone(), "{slug}" }
                }
                for (index, repo) in choices.iter().enumerate() {
                    ComboboxOption::<String> { key: "{repo.slug}", index, value: repo.slug.clone(), text_value: repo.slug.clone(),
                        div { class: "new-lead-repo-option",
                            div { class: "repo-slug", "{repo.slug}" }
                            if let Some(text) = &repo.description { div { class: "repo-description", "{text}" } }
                        }
                    }
                }
                ComboboxEmpty { "No matching repositories" }
            }
        }
    }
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
