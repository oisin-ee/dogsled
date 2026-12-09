//! The owner’s document and questions share one core-controlled review surface.
use dioxus::prelude::*;
use dioxus_icons::lucide::{ChevronLeft, X};
use dogsled_core::{
    app::{
        AgentKey, Event,
        ask::{
            AskAction, AskData, AskDocument, AskFailure, AskOutcomeKind, AskSubmission, AskView,
            Event as AskEvent, Intent, Tab,
        },
        inbox::PendingRef,
    },
    region::{Refresh, ViewError},
};

use crate::{
    components::{
        button::{Button, ButtonVariant},
        dialog::{Dialog, DialogDescription, DialogTitle},
        label::Label,
        tabs::{TabContent, TabList, TabTrigger, Tabs},
        textarea::Textarea,
    },
    frame::ConsoleWidth,
    home::{Alert, Status, error_view, failure_text, use_screen},
    inbox::open_chat,
    routes::Route,
    sled::{SledRun, Sledding},
};

mod document;
pub(crate) mod form;
mod media;
mod notes;

/// The ask that takes `target`'s whole thread: the one the core shows for that pane.
pub(crate) fn replacing_thread(screen: crate::home::Screen, target: &AgentKey) -> Option<String> {
    screen
        .inbox
        .ask
        .read()
        .as_ref()
        .filter(|ask| {
            ask.control.key.host == target.host && ask.pane.as_ref() == Some(&target.pane)
        })
        .map(|ask| ask.control.key.id.clone())
}

#[component]
pub(crate) fn AskScreen(host: String, id: String, pane: String) -> Element {
    let screen = use_screen();
    let navigator = use_navigator();
    let view = screen.inbox.ask.read();
    let view = view.as_ref().filter(|view| {
        view.control.key.host == host
            && view.control.key.id == id
            && (pane.is_empty() || view.pane.as_ref() == Some(&pane))
    });
    let target = if pane.is_empty() {
        view.and_then(|v| v.pane.clone())
    } else {
        Some(pane)
    }
    .map(|pane| AgentKey {
        host: host.clone(),
        pane,
    });
    let close = use_callback(move |()| {
        if let Some(target) = &target {
            open_chat(
                screen,
                navigator,
                target,
                Some(PendingRef::Ask(id.clone())),
                false,
            );
        } else {
            navigator.push(Route::home());
        }
    });
    rsx! {
        section { class: "ask-screen", aria_label: "Ask",
            if let Some(view) = view {
                AskPage { key: "{host}:{view.control.key.id}:{view.control.generation}", view: view.clone(), close }
            } else {
                header { class: "ask-header", Back { close } h1 { "Ask" } Close { close } }
                SledRun { "Loading ask" }
            }
        }
    }
}

#[component]
fn Back(close: Callback<()>) -> Element {
    rsx! { Button { class: "ask-back", variant: ButtonVariant::Ghost, aria_label: "Back to conversation", onclick: move |_| close.call(()), ChevronLeft { size: 20, "aria-hidden": "true" } } }
}

#[component]
fn Close(close: Callback<()>) -> Element {
    rsx! { Button { class: "ask-close icon-button", variant: ButtonVariant::Outline, aria_label: "Close ask", onclick: move |_| close.call(()), X { size: 16, "aria-hidden": "true" } } }
}

#[component]
fn AskPage(view: AskView, close: Callback<()>) -> Element {
    let screen = use_screen();
    let control = view.control;
    let send = use_callback(move |intent| {
        screen.send(Event::Ask(AskEvent::Act {
            control: control.clone(),
            intent,
        }))
    });
    use_context_provider(|| media::AskMedia(send));
    use_context_provider(|| document::QuestionJump(Signal::new(None)));
    let width = use_context::<ConsoleWidth>().0;
    let (data, refresh) = match view.document {
        AskDocument::Loading => {
            return rsx! {
                header { class: "ask-header", Back { close } h1 { "Ask" } Close { close } }
                SledRun { "Loading ask" }
            };
        }
        AskDocument::Failed(error) => {
            return rsx! {
                header { class: "ask-header", Back { close } h1 { "Ask" } Close { close } }
                div { class: "ask-feedback", Alert { "{error_view(&error).title}" } Retry { send } }
            };
        }
        AskDocument::Ready { data, refresh } => (*data, refresh),
    };
    let narrow = width() < 1100;
    let plan = data.path.is_some();
    // Notes only occupies the document slot at narrow widths.
    let tab = match view.tab {
        Tab::Notes if narrow && plan => "notes",
        Tab::Changes => "changes",
        _ => "document",
    };
    let show_tabs = data.has_previous || (plan && narrow);
    let notes_index = usize::from(data.has_previous) + 1;
    let meta = metadata(&data, view.lead.as_deref(), view.repository.as_deref());
    let editable = view.writable;
    let draft_note = view
        .editor
        .as_ref()
        .filter(|editor| editor.note.id.is_empty())
        .map(|editor| editor.note.clone());
    rsx! {
        Tabs { class: "ask-editor", horizontal: true, value: Some(tab.to_owned()), on_value_change: move |value: String| {
            let next = match value.as_str() { "document" => Tab::Plan, "changes" => Tab::Changes, "notes" => Tab::Notes, _ => return }; send.call(Intent::Tab(next));
        },
            header { class: "ask-header", Back { close }
                div { class: "ask-heading", h1 { "{data.title}" } p { "{meta}" } }
                if show_tabs {
                    TabList { class: "ask-tabs", aria_label: "Ask view",
                        TabTrigger { value: "document", index: 0usize, "Document" }
                        if data.has_previous { TabTrigger { value: "changes", index: 1usize, "Changes" } }
                        if narrow && plan { TabTrigger { value: "notes", index: notes_index, "Notes {data.notes.len()}" } }
                    }
                }
                Close { close }
            }
            div { class: "ask-body", "data-margin": !narrow,
                if show_tabs {
                    TabContent { class: "ask-scroll console-scroll", value: "document", index: 0usize,
                        document::Document { data: data.clone(), editable, draft_note, send }
                    }
                } else {
                    div { class: "ask-scroll console-scroll", tabindex: "0", aria_label: "Document",
                        document::Document { data: data.clone(), editable, draft_note, send }
                    }
                }
                if data.has_previous {
                    TabContent { class: "ask-scroll console-scroll", value: "changes", index: 1usize,
                        if let Some(diff) = view.diff { document::Changes { diff, send } }
                    }
                }
                if narrow && plan {
                    TabContent { class: "ask-scroll console-scroll", value: "notes", index: notes_index,
                        document::Margin { data: data.clone(), editable, send }
                    }
                } else if !narrow {
                    aside { class: "ask-margin console-scroll", aria_label: "Open questions and notes",
                        document::Margin { data: data.clone(), editable, send }
                    }
                }
            }
            footer { class: "ask-footer", "data-frame-footer": "true",
                if let Refresh::Failed(error) = refresh {
                    div { class: "ask-feedback", Alert { "{error_view(&error).title}" } Retry { send } }
                }
                if let Some(message) = view.dismiss.as_ref().and_then(|c| failure_text(&c.state)) {
                    Alert { "{message}" }
                }
                match view.submission {
                    AskSubmission::Failed(failure) => rsx! { div { class: "ask-feedback", Failure { failure } Retry { send } } },
                    AskSubmission::Pending => rsx! { Sledding { "Saving ask" } },
                    AskSubmission::Idle => rsx! {},
                }
                Decision { data, outcomes: view.outcomes, editable, send }
            }
        }
        if let Some(editor) = view.editor {
            notes::NoteEditor { key: "{editor.instance}", editor, editable, send }
        }
    }
}

fn metadata(data: &AskData, lead: Option<&str>, repository: Option<&str>) -> String {
    let open = data.path.is_some();
    let count = if open {
        data.total.saturating_sub(data.answered)
    } else {
        data.total
    };
    let noun = if count == 1 { "question" } else { "questions" };
    let mut parts = Vec::new();
    if let Some(path) = &data.path {
        parts.push(format!("Revision {}", data.revision));
        if count > 0 {
            parts.push(format!("{count} open {noun}"));
        }
        parts.extend(lead.map(str::to_owned));
        parts.push(path.clone());
    } else {
        parts.push(format!("{count} {noun}"));
        parts.extend(lead.map(str::to_owned));
        parts.extend(repository.map(str::to_owned));
    }
    parts.join(" · ")
}

#[component]
fn Retry(send: Callback<Intent>) -> Element {
    rsx! { Button { variant: ButtonVariant::Outline, onclick: move |_| send.call(Intent::Retry), "Try again" } }
}

#[component]
fn Failure(failure: AskFailure) -> Element {
    let message: &ViewError = match &failure {
        AskFailure::Common(error) => error_view(error),
        AskFailure::Declared { view, .. } => view,
    };
    rsx! { Alert { "{message.title}" if let Some(description) = &message.description { " {description}" } } }
}

fn outcome_label(kind: AskOutcomeKind) -> &'static str {
    match kind {
        AskOutcomeKind::Approve => "Approve",
        AskOutcomeKind::RequestChanges => "Request changes",
        AskOutcomeKind::SendAnswers => "Send answers",
        AskOutcomeKind::Reject => "Reject",
    }
}

#[component]
fn Decision(
    data: AskData,
    outcomes: Vec<AskAction>,
    editable: bool,
    send: Callback<Intent>,
) -> Element {
    let mut rejecting = use_signal(|| false);
    if let Some(outcome) = data.outcome {
        let result = match outcome.kind {
            AskOutcomeKind::Approve => "Approved",
            AskOutcomeKind::RequestChanges => "Changes requested",
            AskOutcomeKind::SendAnswers => "Answers sent",
            AskOutcomeKind::Reject => "Rejected",
        };
        return rsx! {
            Status {
                strong { "{result}" }
                if outcome.autonomous { div { "Decided in autonomous mode" } }
                if !outcome.reason.is_empty() { div { "{outcome.reason}" } }
            }
        };
    }
    if data.withdrawn || data.dismissed {
        return rsx! { Status { if data.dismissed { "Ask dismissed. No reply was sent." } else { "This ask was withdrawn." } } };
    }
    let plan = data.path.is_some();
    let label = if plan {
        "Note for the whole plan"
    } else {
        "Note for the agent"
    };
    let hint = outcomes.iter().find_map(|action| action.hint.clone());
    let primary = if plan {
        vec![AskOutcomeKind::RequestChanges, AskOutcomeKind::Approve]
    } else {
        vec![AskOutcomeKind::SendAnswers]
    };
    let reject = outcomes
        .iter()
        .any(|a| a.kind == AskOutcomeKind::Reject && a.enabled);
    rsx! {
        div { class: "ask-decision",
            Textarea { name: "ask-general", aria_label: label, placeholder: label, rows: "2", value: data.general, disabled: !editable,
                oninput: move |event: FormEvent| send.call(Intent::EditGeneral { text: event.value() }),
            }
            p { class: "ask-count", role: "status", "Answered {data.answered} of {data.total}."
                if let Some(hint) = hint { span { "{hint}" } }
            }
            div { class: "ask-actions",
                details { class: "ask-more",
                    summary { aria_label: "More ask actions", "⋯" }
                    div { class: "ask-more-menu",
                        Button { variant: ButtonVariant::Ghost, disabled: !editable || data.total == 0, onclick: move |_| send.call(Intent::SaveAnswers), "Save draft answers" }
                        Button { variant: ButtonVariant::Ghost, disabled: !editable, onclick: move |_| send.call(Intent::SaveGeneral), "Save draft note" }
                        Button { class: "ask-overflow-reject", variant: ButtonVariant::Ghost, disabled: !reject, onclick: move |_| rejecting.set(true), "Reject" }
                    }
                }
                Button { class: "ask-reject", variant: ButtonVariant::Ghost, disabled: !reject, onclick: move |_| rejecting.set(true), "Reject" }
                for kind in primary {
                    Button { key: "{kind:?}", class: if kind == AskOutcomeKind::RequestChanges { "" } else { "send-button" },
                        variant: if kind == AskOutcomeKind::RequestChanges { ButtonVariant::Outline } else { ButtonVariant::Primary },
                        disabled: !outcomes.iter().any(|a| a.kind == kind && a.enabled),
                        onclick: move |_| send.call(Intent::SendOutcome(kind)), "{outcome_label(kind)}"
                    }
                }
            }
        }
        if rejecting() {
            Dialog { class: "review-dialog", open: true, aria_label: "Reject ask", on_open_change: move |open: bool| rejecting.set(open),
                div { class: "review-dialog-content",
                    DialogTitle { "Reject ask" }
                    DialogDescription { "Rejection is not approval. The agent receives your reason if you give one." }
                    Label { html_for: "ask-reason", "Reason (optional)" }
                    Textarea { id: "ask-reason", rows: "3", value: data.reason, oninput: move |event: FormEvent| send.call(Intent::EditReason { reason: event.value() }) }
                    div { class: "ask-actions",
                        Button { variant: ButtonVariant::Outline, onclick: move |_| rejecting.set(false), "Cancel" }
                        Button { variant: ButtonVariant::Destructive, disabled: !reject, onclick: move |_| { rejecting.set(false); send.call(Intent::SendOutcome(AskOutcomeKind::Reject)); }, "Reject ask" }
                    }
                }
            }
        }
    }
}
