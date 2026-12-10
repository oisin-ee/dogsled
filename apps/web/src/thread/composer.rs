//! File selection and keyboard handling only. The core owns drafts, upload references and sends.
use super::{Failure, act, activity::Activity};
use crate::sled::{SledWords, Sledding};
use crate::{
    attachment::AttachmentImage,
    components::{
        button::{Button, ButtonVariant},
        input::Input,
        textarea::Textarea,
    },
    home::{Alert, Screen, use_screen},
};
use dioxus::{
    core::{Runtime, Task},
    html::{FileData, HasFileData},
    prelude::*,
    web::WebEventExt,
};
use dioxus_icons::lucide::{ArrowUp, Paperclip, X};
use dogsled_core::app::{
    AgentKey,
    thread::{CommandKind, CommandMenu, Composer, Intent},
};
use std::collections::{BTreeMap, VecDeque};
use web_sys::wasm_bindgen::JsCast;

#[component]
pub(crate) fn Dock(target: AgentKey, now: bool) -> Element {
    let t = use_screen().thread;
    let g = t.generation(&target);
    rsx! {
        footer { class: "conversation-footer", "data-frame-footer": "true",
            if now {
                Activity { target: target.clone() }
            }
            InputForm { key: "{g:?}", target, generation: g }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Shortcut {
    Send,
    Recall(bool),
}
pub(super) fn shortcut(key: &Key, modifiers: Modifiers, composing: bool) -> Option<Shortcut> {
    if composing {
        return None;
    }
    match key {
        Key::Named(NamedKey::Enter) if !modifiers.shift() => Some(Shortcut::Send),
        Key::Named(NamedKey::ArrowUp) if modifiers.is_empty() => Some(Shortcut::Recall(true)),
        Key::Named(NamedKey::ArrowDown) if modifiers.is_empty() => Some(Shortcut::Recall(false)),
        _ => None,
    }
}

/// While the command menu lists choices, these keys act on it instead of the draft.
#[derive(Clone, Copy, PartialEq, Debug)]
enum MenuKey {
    Move { down: bool },
    Choose { tab: bool },
    Close,
}
fn menu_key(key: &Key, modifiers: Modifiers, composing: bool) -> Option<MenuKey> {
    if composing {
        return None;
    }
    match key {
        Key::Named(NamedKey::ArrowDown) if modifiers.is_empty() => {
            Some(MenuKey::Move { down: true })
        }
        Key::Named(NamedKey::ArrowUp) if modifiers.is_empty() => {
            Some(MenuKey::Move { down: false })
        }
        Key::Named(NamedKey::Enter) if modifiers.is_empty() => Some(MenuKey::Choose { tab: false }),
        Key::Named(NamedKey::Tab) if modifiers.is_empty() => Some(MenuKey::Choose { tab: true }),
        Key::Named(NamedKey::Escape) if modifiers.is_empty() => Some(MenuKey::Close),
        _ => None,
    }
}

/// An idle view can precede the upload result. Only an appended ID or an error
/// settles the file; neither requires seeing the intermediate uploading view.
#[derive(Debug, PartialEq)]
pub(super) enum UploadResult {
    Pending,
    Attached(u64),
    Failed,
}
impl UploadResult {
    pub(super) fn observe(c: &Composer, previous: Option<u64>) -> Self {
        if c.uploading {
            Self::Pending
        } else if let Some(image) = c.images.last().filter(|i| Some(i.id) != previous) {
            Self::Attached(image.id)
        } else if c.error.is_some() {
            Self::Failed
        } else {
            Self::Pending
        }
    }
}

#[derive(Default)]
struct Batch {
    generation: Option<u64>,
    remaining: VecDeque<FileData>,
    reading: Option<Task>,
    awaiting: Option<(FileData, Option<u64>)>,
}
impl Batch {
    fn busy(&self) -> bool {
        self.reading.is_some() || self.awaiting.is_some() || !self.remaining.is_empty()
    }
}

/// The binding owns the file handles and reads, not the current layout's input.
#[derive(Clone, Copy)]
pub(super) struct DraftFiles {
    batch: Signal<Batch>,
    local: Signal<BTreeMap<u64, FileData>>,
    error: Signal<Option<String>>,
}
impl DraftFiles {
    pub(super) fn new() -> Self {
        Self {
            batch: Signal::new(Batch::default()),
            local: Signal::new(BTreeMap::new()),
            error: Signal::new(None),
        }
    }

    pub(super) fn start_read(mut self, read: impl Future<Output = ()> + 'static) {
        let task = Runtime::current().in_scope(self.batch.origin_scope(), || spawn(read));
        self.batch.write().reading = Some(task);
    }

    pub(super) fn clear(mut self) {
        if let Some(task) = self.batch.take().reading {
            task.cancel();
        }
        self.local.write().clear();
        self.error.set(None);
    }
}

struct Files {
    pick: Callback<Vec<FileData>>,
    busy: bool,
    local: Signal<BTreeMap<u64, FileData>>,
    error: Signal<Option<String>>,
}
fn use_files(screen: Screen, generation: Option<u64>, composer: Option<&Composer>) -> Files {
    let t = screen.thread;
    let DraftFiles {
        mut batch,
        mut local,
        mut error,
    } = t.files;
    let pick = use_callback(move |files: Vec<FileData>| {
        if files.is_empty()
            || t.binding
                .peek()
                .as_ref()
                .is_none_or(|(_, g)| Some(*g) != generation)
            || batch.peek().busy()
            || !t
                .composer
                .peek()
                .as_ref()
                .is_some_and(|c| c.writable && !c.uploading)
        {
            return;
        }
        error.set(None);
        let mut batch = batch.write();
        batch.generation = generation;
        batch.remaining.extend(files);
    });
    // Match the file before Images renders, using the very view that added the chip.
    if let Some(c) = composer {
        if local
            .peek()
            .keys()
            .any(|id| !c.images.iter().any(|i| i.id == *id))
        {
            local
                .write()
                .retain(|id, _| c.images.iter().any(|i| i.id == *id));
        }
        let result = batch
            .peek()
            .awaiting
            .as_ref()
            .map(|(_, previous)| UploadResult::observe(c, *previous));
        match result {
            Some(UploadResult::Failed) => batch.set(Batch::default()),
            Some(UploadResult::Attached(id)) => {
                if let Some((file, _)) = batch.write().awaiting.take() {
                    local.write().insert(id, file);
                }
            }
            Some(UploadResult::Pending) | None => {}
        }
    }
    use_effect(use_reactive!(|generation| {
        let Some(g) = generation else { return };
        let writable = |c: &Composer| c.writable && !c.uploading;
        if !t.composer.read().as_ref().is_some_and(writable) {
            return;
        };
        let ready = {
            let b = batch.read();
            b.generation == Some(g)
                && b.reading.is_none()
                && b.awaiting.is_none()
                && !b.remaining.is_empty()
        };
        if !ready {
            return;
        }
        let next = batch.write().remaining.pop_front();
        if let Some(file) = next {
            t.files.start_read(async move {
                let content_type = file.content_type().unwrap_or_default();
                let bytes = if file.size() > 10 * 1024 * 1024 {
                    Err("Use a PNG, JPEG or WebP image of at most 10 MiB.")
                } else {
                    file.read_bytes()
                        .await
                        .map_err(|_| "Could not read the selected image.")
                };
                // A new binding may already have started its own batch.
                if batch.peek().generation != Some(g) {
                    return;
                }
                if !t
                    .binding
                    .peek()
                    .as_ref()
                    .is_some_and(|(_, current)| *current == g)
                {
                    batch.set(Batch::default());
                    return;
                }
                batch.write().reading = None;
                match bytes {
                    Ok(bytes) => {
                        // Compare against the draft at dispatch, not at the start of the read.
                        let Some(previous) = t
                            .composer
                            .peek()
                            .as_ref()
                            .filter(|c| writable(c))
                            .map(|c| c.images.last().map(|i| i.id))
                        else {
                            batch.set(Batch::default());
                            return;
                        };
                        batch.write().awaiting = Some((file, previous));
                        act(
                            screen,
                            g,
                            Intent::AttachImage {
                                content_type,
                                bytes: bytes.to_vec(),
                            },
                        );
                    }
                    Err(text) => {
                        batch.write().remaining.clear();
                        error.set(Some(text.to_owned()));
                    }
                }
            });
        }
    }));
    Files {
        pick,
        busy: generation.is_some() && batch.read().busy(),
        local,
        error,
    }
}

pub(crate) fn file_drag(event: &DragEvent) -> Option<web_sys::DataTransfer> {
    event
        .data()
        .try_as_web_event()?
        .data_transfer()
        .filter(|d| d.types().includes(&"Files".into(), 0))
}
#[component]
fn InputForm(target: AgentKey, generation: Option<u64>) -> Element {
    let screen = use_screen();
    let t = screen.thread;
    let c = generation.and_then(|_| (t.composer)());
    let d = screen
        .thread
        .draft
        .read()
        .as_ref()
        .filter(|d| d.target == target && Some(d.generation) == generation)
        .cloned();
    let files = use_files(screen, generation, c.as_ref());
    let mut chooser = use_signal(|| 0u64);
    let mut over = use_signal(|| false);
    // The highlighted row belongs to one query. Escape hides the menu until the draft changes.
    let mut highlight = use_signal(|| (String::new(), 0usize));
    let mut dismissed = use_signal(|| None::<u64>);
    let writable = d.is_some() && c.as_ref().is_some_and(|c| c.writable);
    let uploading = c.as_ref().is_some_and(|c| c.uploading);
    let attach = writable && !uploading && !files.busy;
    let revision = d
        .as_ref()
        .filter(|_| !files.busy && c.as_ref().is_some_and(|c| c.can_send))
        .map(|d| d.revision);
    let send = move |intent| {
        if let Some(g) = generation {
            act(screen, g, intent)
        }
    };
    let submit = move || {
        if let Some(revision) = revision {
            send(Intent::Send { revision })
        }
    };
    let placeholder = generation
        .and_then(|_| t.header.read().as_ref()?.title.clone())
        .map_or_else(
            || "Message this agent…".to_owned(),
            |name| format!("Message {name}…"),
        );
    let menu = c
        .as_ref()
        .and_then(|c| c.commands.clone())
        .filter(|_| writable && *dismissed.read() != d.as_ref().map(|d| d.revision));
    let names = menu
        .as_ref()
        .map(|m| m.choices.iter().map(|c| c.name.clone()).collect::<Vec<_>>())
        .unwrap_or_default();
    let query = menu.as_ref().map(|m| m.query.clone());
    let active = {
        let h = highlight.read();
        if query.as_ref() == Some(&h.0) {
            h.1.min(names.len().saturating_sub(1))
        } else {
            0
        }
    };
    let choose = move |name: String| send(Intent::EditDraft(format!("/{name} ")));
    let expanded = query.is_some();
    let descendant = (!names.is_empty()).then(|| format!("composer-command-{active}"));
    let keys = move |e: KeyboardEvent| {
        if let Some(query) = query.as_ref().filter(|_| !names.is_empty())
            && let Some(key) = menu_key(&e.key(), e.modifiers(), e.is_composing())
        {
            e.prevent_default();
            match key {
                MenuKey::Move { down } => {
                    let n = names.len();
                    let next = if down {
                        (active + 1) % n
                    } else {
                        (active + n - 1) % n
                    };
                    highlight.set((query.clone(), next));
                    document::eval(&format!(
                        "document.getElementById('composer-command-{next}')?.scrollIntoView({{block:'nearest'}})"
                    ));
                }
                // A fully typed name sends on Enter. Otherwise Enter completes it.
                MenuKey::Choose { tab: false } if names[active] == *query => submit(),
                MenuKey::Choose { .. } => choose(names[active].clone()),
                MenuKey::Close => {
                    e.stop_propagation();
                    dismissed.set(screen.thread.draft.peek().as_ref().map(|d| d.revision));
                }
            }
            return;
        }
        match shortcut(&e.key(), e.modifiers(), e.is_composing()) {
            Some(Shortcut::Send) => {
                e.prevent_default();
                submit();
            }
            Some(Shortcut::Recall(earlier)) if writable => {
                let rev = || screen.thread.draft.peek().as_ref().map(|d| d.revision);
                let before = rev();
                send(Intent::Recall { earlier });
                if rev() != before {
                    e.prevent_default();
                }
            }
            _ => {}
        }
    };
    rsx! {
        form {
            class: "console-composer message-composer",
            aria_label: "Message composer",
            aria_busy: files.busy || uploading,
            "data-drop-target": over() && attach,
            // Enter in a picker is never a Send. Only the message key or the Send button sends.
            onsubmit: move |e| e.prevent_default(),
            ondragover: move |e| {
                if let Some(data) = file_drag(&e) {
                    e.prevent_default();
                    data.set_drop_effect(if attach { "copy" } else { "none" });
                    if *over.peek() != attach {
                        over.set(attach);
                    }
                }
            },
            ondragleave: move |e| {
                let inside = e
                    .data()
                    .try_as_web_event()
                    .and_then(|e| e.related_target())
                    .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                    .is_some_and(|e| e.closest(".message-composer").ok().flatten().is_some());
                if !inside {
                    over.set(false);
                }
            },
            ondrop: move |e| {
                let list = e.data_transfer().files();
                if !list.is_empty() || file_drag(&e).is_some() {
                    e.prevent_default();
                    over.set(false);
                    if attach {
                        files.pick.call(list);
                    }
                }
            },
            if let Some(c) = &c {
                Images {
                    composer: c.clone(),
                    local: files.local,
                    attach,
                    send,
                }
            }
            if let Some(menu) = menu {
                Commands { menu, active, choose }
            }
            div { class: "composer-field",
                Textarea {
                    name: "message",
                    aria_label: "Message this agent",
                    aria_autocomplete: "list",
                    aria_controls: expanded.then_some("composer-commands"),
                    aria_expanded: expanded,
                    aria_activedescendant: descendant,
                    rows: "1",
                    placeholder,
                    disabled: !writable,
                    value: d.map(|d| d.text).unwrap_or_default(),
                    oninput: move |e: FormEvent| send(Intent::EditDraft(e.value())),
                    onpaste: move |e: ClipboardEvent| {
                        let list = e.files();
                        if !list.is_empty() {
                            e.prevent_default();
                            if attach {
                                files.pick.call(list);
                            }
                        }
                    },
                    onkeydown: keys,
                }
            }
            div { class: "composer-toolbar",
                // C1: Read-only model and effort chips for harnesses without a live setter.
                crate::lead::picker::SessionControls { target }
                div { class: "composer-actions",
                    Button {
                        class: "icon-button attach-button",
                        variant: ButtonVariant::Ghost,
                        r#type: "button",
                        aria_label: "Attach images",
                        title: "Attach images",
                        disabled: !attach,
                        onclick: move |_| {
                            document::eval("document.getElementById('composer-images')?.click()");
                        },
                        Paperclip { size: 16, "aria-hidden": "true" }
                    }
                    Button {
                        class: "icon-button send-button",
                        variant: ButtonVariant::Primary,
                        r#type: "button",
                        aria_label: "Send message",
                        title: "Send message",
                        disabled: revision.is_none(),
                        onclick: move |_| submit(),
                        ArrowUp { size: 16, "aria-hidden": "true" }
                    }
                }
                for round in [chooser()] {
                    Input {
                        key: "{round}",
                        id: "composer-images",
                        name: "images",
                        r#type: "file",
                        hidden: true,
                        multiple: true,
                        accept: "image/png,image/jpeg,image/webp",
                        disabled: !attach,
                        onchange: move |e: FormEvent| {
                            files.pick.call(e.files());
                            chooser += 1;
                        },
                    }
                }
            }
            if over() && attach {
                div { class: "composer-drop-label", "Drop images here" }
            }
            if uploading {
                Sledding { "Uploading image" }
            }
            if let Some(message) = generation.and_then(|_| (files.error)()) {
                Alert { "{message}" }
            }
            if let Some(error) = c.and_then(|c| c.error) {
                Failure { error }
            }
        }
    }
}
const fn kind(kind: CommandKind) -> &'static str {
    match kind {
        CommandKind::Command => "command",
        CommandKind::Prompt => "prompt",
        CommandKind::Skill => "skill",
    }
}
/// The menu sits above the draft. A row press keeps focus in the draft, so typing continues.
#[component]
fn Commands(menu: CommandMenu, active: usize, choose: Callback<String>) -> Element {
    let loading = menu.choices.is_empty();
    rsx! {
        div {
            id: "composer-commands",
            class: "composer-commands",
            role: "listbox",
            aria_label: "Commands",
            aria_busy: menu.loading,
            if loading {
                div { class: "composer-commands-empty", role: "status", SledWords { "Loading commands" } }
            }
            for (i, choice) in menu.choices.iter().enumerate() {
                div {
                    key: "{choice.name}",
                    id: "composer-command-{i}",
                    role: "option",
                    aria_selected: i == active,
                    "data-highlighted": i == active,
                    title: choice.description.clone().unwrap_or_else(|| format!("/{}", choice.name)),
                    onmousedown: move |e| e.prevent_default(),
                    onclick: {
                        let name = choice.name.clone();
                        move |_| choose.call(name.clone())
                    },
                    span { class: "composer-command-name", "/{choice.name}" }
                    if let Some(description) = &choice.description {
                        span { class: "composer-command-description", "{description}" }
                    }
                    {
                        let label = kind(choice.kind);
                        rsx! { span { class: "composer-command-kind", "{label}" } }
                    }
                }
            }
        }
    }
}
#[component]
fn Images(
    composer: Composer,
    local: Signal<BTreeMap<u64, FileData>>,
    attach: bool,
    send: Callback<Intent>,
) -> Element {
    if composer.images.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "composer-images",
            for (i, image) in composer.images.iter().enumerate() {
                div { class: "composer-image", key: "{image.id}",
                    if let Some(file) = local.read().get(&image.id) {
                        Thumbnail {
                            file: file.clone(),
                            alt: format!("Attached image {}", i + 1),
                        }
                    } else if composer.preview_id == Some(image.id) {
                        AttachmentImage {
                            state: composer.preview.clone(),
                            alt: format!("Attached image {}", i + 1),
                        }
                    } else {
                        Button {
                            class: "attachment-preview",
                            title: image.name.clone(),
                            variant: ButtonVariant::Ghost,
                            r#type: "button",
                            disabled: !composer.writable,
                            onclick: {
                                let id = image.id;
                                move |_| send.call(Intent::Preview { id: Some(id) })
                            },
                            "Preview {image.name}"
                        }
                    }
                    Button {
                        class: "icon-button",
                        variant: ButtonVariant::Secondary,
                        r#type: "button",
                        aria_label: "Remove image {i+1}",
                        title: "Remove image {i+1}",
                        disabled: !attach,
                        onclick: {
                            let id = image.id;
                            move |_| send.call(Intent::RemoveImage { id })
                        },
                        X { size: 16, "aria-hidden": "true" }
                    }
                }
            }
        }
    }
}
#[component]
pub(crate) fn Thumbnail(file: FileData, alt: String) -> Element {
    let url = use_hook(|| {
        file.inner()
            .downcast_ref::<web_sys::File>()
            .and_then(|f| web_sys::Url::create_object_url_with_blob(f).ok())
    });
    let release = url.clone();
    use_drop(move || {
        if let Some(url) = release {
            let _ = web_sys::Url::revoke_object_url(&url);
        }
    });
    rsx! {
        if let Some(url) = url {
            img { src: url, alt }
        } else {
            span { "{alt}" }
        }
    }
}
