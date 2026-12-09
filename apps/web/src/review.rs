//! The admitted review region. The core owns every edit and permit; the screen owns
//! navigation, DOM selection, image input and the document's responsive layout.
use crate::sled::{SledRun, Sledding};
use crate::{
    components::{
        button::{Button, ButtonVariant},
        item::ItemActions,
        tabs::{TabContent, TabList, TabTrigger, Tabs},
        textarea::Textarea,
    },
    frame::ConsoleWidth,
    home::{Alert, Screen, Status, error_view, use_screen},
    inbox::open_chat,
    routes::Route,
};
use dioxus::prelude::*;
use dioxus_icons::lucide::{ChevronLeft, X};
use dogsled_core::app::{
    AgentKey, Event, MessageDraft,
    inbox::PendingRef,
    review::{
        Actions, Control, Event as ReviewEvent, Intent, ListError, Outcome, ReviewView,
        Status as State, Tab,
    },
};
use dogsled_core::region::Submission;
pub(crate) mod document;
pub(crate) mod media;
mod notes;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub struct ReviewRegions {
    pub detail: Signal<Option<ReviewView>>,
    pub list_error: Signal<Option<ListError>>,
    pub draft: Signal<Option<MessageDraft>>,
}
impl ReviewRegions {
    pub fn new() -> Self {
        Self {
            detail: Signal::new(None),
            list_error: Signal::new(None),
            draft: Signal::new(None),
        }
    }
}
impl Default for ReviewRegions {
    fn default() -> Self {
        Self::new()
    }
}

fn act(screen: Screen, control: &Control, intent: Intent) {
    screen.send(Event::Review(ReviewEvent::Act {
        control: control.clone(),
        intent,
    }));
}

#[component]
pub(crate) fn ListFailure(host: String) -> Element {
    let screen = use_screen();
    let Some(error) = screen
        .review
        .list_error
        .read()
        .clone()
        .filter(|e| e.host == host)
    else {
        return rsx! {};
    };
    let title = &error_view(&error.error).title;
    rsx! { Alert { "{title}" }
        Button { variant: ButtonVariant::Outline, onclick: move |_| screen.send(Event::Review(ReviewEvent::RetryList { host: host.clone(), request: error.request })), "Try again" }
    }
}

#[component]
pub fn ReviewScreen(host: String, id: String, pane: String, recorded: bool) -> Element {
    let screen = use_screen();
    let navigator = use_navigator();
    let current = screen.review.detail.read();
    let view = current.as_ref().filter(|v| {
        v.control.key.host == host
            && v.control.key.id == id
            && v.recorded == recorded
            && (pane.is_empty() || v.pane.as_ref() == Some(&pane))
    });
    let target = (!recorded)
        .then(|| {
            if pane.is_empty() {
                view.and_then(|v| v.pane.clone())
            } else {
                Some(pane)
            }
        })
        .flatten()
        .filter(|p| !p.is_empty())
        .map(|pane| AgentKey {
            host: host.clone(),
            pane,
        });
    let pending = PendingRef::Review(id.clone());
    let close = use_callback(move |()| {
        if let Some(target) = &target {
            open_chat(screen, navigator, target, Some(pending.clone()), false);
        } else {
            navigator.push(Route::home());
        }
    });
    rsx! { section { class: "lead-panel", "data-review-open": "true", aria_label: if recorded { "Recorded plan review" } else { "Plan review" },
        div { class: "pending-review", "data-review": "{id}", "data-recorded": recorded,
            if let Some(view) = view {
                ReviewDocument { key: "{recorded}:{host}:{id}", view: view.clone(), on_close: close }
            } else {
                header { class: "review-header", CloseBack { on_close: close } h1 { class: "review-heading", "Plan review" } CloseX { on_close: close } }
                SledRun { "Loading plan" }
            }
        }
    } }
}

#[component]
fn CloseBack(on_close: EventHandler<()>) -> Element {
    rsx! {
        Button { class: "frame-back", variant: ButtonVariant::Ghost, aria_label: "Close plan review", onclick: move |_| on_close.call(()), ChevronLeft { size: 20, "aria-hidden": "true" } }
    }
}
#[component]
fn CloseX(on_close: EventHandler<()>) -> Element {
    rsx! {
        Button { class: "icon-button frame-review-close", variant: ButtonVariant::Outline, aria_label: "Close plan review", title: "Close plan review", onclick: move |_| on_close.call(()), X { size: 16, "aria-hidden": "true" } }
    }
}

#[component]
fn ReviewDocument(view: ReviewView, on_close: EventHandler<()>) -> Element {
    let screen = use_screen();
    let width = use_context::<ConsoleWidth>().0;
    let narrow = width() < 1100;
    let control = view.control.clone();
    let send = use_callback(move |intent| act(screen, &control, intent));
    let tab = view.tab;
    use_effect(use_reactive!(|narrow, tab| {
        if !narrow && tab == Tab::Notes {
            send.call(Intent::Tab(Tab::Plan));
        }
    }));
    let label = match tab {
        Tab::Plan => "plan",
        Tab::Changes => "changes",
        Tab::Notes => "notes",
    };
    let notes_index = if view.has_previous { 2usize } else { 1 };
    let pending = matches!(view.status, State::Stale | State::Editable) && !view.recorded;
    let title = view.title.as_deref().unwrap_or("Plan review");
    let outcome = match &view.outcome {
        Some(Outcome::Approved(note)) => Some(("Approved", note.as_deref())),
        Some(Outcome::ChangesRequested(message)) => {
            Some(("Changes requested", Some(message.as_str())))
        }
        Some(Outcome::NotRecorded) => Some(("No review outcome recorded", None)),
        None => None,
    };
    let allowed = |action| view.actions.contains(&action);
    let errors = rsx! {
        if let Some(error) = &view.read_error { Alert { "{error_view(error).title}" } }
        if view.read_error.is_some() && allowed(Actions::Retry) { RetryRead { send } }
    };
    let notice = rsx! {
        if let Some(text) = &view.notice {
            if view.status == State::Loading { SledRun { "{text}" } } else { Status { "{text}" } }
        }
    };
    rsx! {
        Tabs { class: "review-editor", horizontal: true, value: Some(label.to_owned()), on_value_change: move |name: String| {
            let tab = match name.as_str() { "plan" => Tab::Plan, "changes" => Tab::Changes, "notes" => Tab::Notes, _ => return }; send.call(Intent::Tab(tab));
        },
            header { class: "review-header", CloseBack { on_close }
                div { class: "review-heading", h1 { title: "{title}", "{title}" }
                    p {
                        if view.recorded {
                            if let Some((result, _)) = outcome { span { "{result} ·" } }
                            span { "{view.control.key.host}" }
                            if let Some(n) = view.revision { span { "· Revision {n}" } }
                        } else {
                            if let Some(n) = view.revision { span { "Revision {n}" } }
                            if let Some(lead) = &view.lead { span { "·" } span { class: "review-lead-title", title: "{lead}", "{lead}" } }
                            if let Some(role) = &view.role { span { "· {role}" } }
                            if pending { span { "· {view.repository.as_deref().unwrap_or(\"Unknown repository\")}" } }
                        }
                    }
                }
                if pending {
                    TabList { aria_label: "Review view", TabTrigger { value: "plan", index: 0usize, "Plan" }
                        if view.has_previous { TabTrigger { value: "changes", index: 1usize, "Changes" } }
                        if narrow { TabTrigger { value: "notes", index: notes_index, "Notes {view.notes.len()}" } }
                    }
                }
                CloseX { on_close }
            }
            if pending {
                div { class: "review-body",
                    TabContent { class: "review-document console-scroll", value: "plan", index: 0usize,
                        if let Some(source) = &view.source { document::Plan { key: "{view.revision:?}", source: source.clone(), notes: view.notes.clone(), editing: view.editor.as_ref().filter(|e| e.note.id.is_empty()).map(|e| e.note.clone()), annotate: allowed(Actions::Annotate), send } }
                    }
                    if view.has_previous {
                        TabContent { class: "review-document console-scroll", value: "changes", index: 1usize,
                            if let Some(diff) = &view.diff { document::Changes { diff: diff.clone(), host: view.control.key.host.clone(), retry: allowed(Actions::Retry), send } }
                        }
                    }
                    if narrow { TabContent { class: "review-margin console-scroll", value: "notes", index: notes_index, notes::Margin { notes: view.notes.clone(), annotate: allowed(Actions::Annotate), send } } }
                    else { aside { class: "review-margin console-scroll", aria_label: "Your notes", notes::Margin { notes: view.notes.clone(), annotate: allowed(Actions::Annotate), send } } }
                }
                footer { class: "review-decision", "data-frame-footer": "true", {errors} {notice}
                    if view.editor.is_none() {
                        FeedbackNotice { feedback: view.feedback, retry: allowed(Actions::Retry) && view.read_error.is_none(), send }
                        if view.write == Submission::Pending { Sledding { "Saving" } }
                    }
                    if let Some(message) = view.dismiss.as_ref().and_then(|control| crate::inbox::form::failure_text(&control.state)) {
                        Alert { "{message}" }
                    }
                    div { class: "review-decision-controls",
                        Textarea { id: "review-general", aria_label: "Note for the whole plan", name: "general", rows: "1", value: view.general.clone(), disabled: !allowed(Actions::EditGeneral), oninput: move |e: FormEvent| send.call(Intent::EditGeneral { text: e.value() }), onblur: move |_| send.call(Intent::BlurGeneral) }
                        ItemActions {
                            if let Some(control) = view.dismiss.clone() { crate::inbox::DismissButton { control } }
                            Button { variant: ButtonVariant::Outline, disabled: !allowed(Actions::RequestChanges), onclick: move |_| send.call(Intent::RequestChanges), "Request changes" }
                            Button { class: "send-button", disabled: !allowed(Actions::Approve), onclick: move |_| send.call(Intent::Approve { notes: None }), "Approve plan" }
                        }
                    }
                }
            } else {
                div { class: "review-body recorded-review-body", div { class: "review-document console-scroll", tabindex: "0", aria_label: "Plan text", {errors} {notice}
                    if view.status == State::Recorded {
                        if let Some(source) = &view.source { div { class: "review-prose markdown-body", dangerous_inner_html: crate::markdown::render(source) } }
                        else { Status { "No plan text was recorded." } }
                    }
                    if let Some((_, Some(note))) = outcome { Status { class: "review-outcome-note", "{note}" } }
                } }
            }
        }
        if let Some(editor) = view.editor {
            notes::NoteDialog { key: "{editor.instance}", editor, control: view.control, actions: view.actions, upload_remaining: view.upload_remaining, feedback: view.feedback, send }
        }
    }
}

#[component]
fn RetryRead(send: Callback<Intent>) -> Element {
    rsx! {Button { variant: ButtonVariant::Outline, onclick: move |_| send.call(Intent::Retry), "Try again" }}
}

#[component]
fn FeedbackNotice(
    feedback: Option<dogsled_core::app::review::Feedback>,
    retry: bool,
    send: Callback<Intent>,
) -> Element {
    rsx! {
        if let Some(feedback) = feedback { Alert { "{feedback.message()}" } if retry { RetryRead { send } } }
    }
}
