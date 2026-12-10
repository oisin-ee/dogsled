//! The owner’s document and questions share one core-controlled review surface.
use dioxus::prelude::*;
use dioxus_icons::lucide::{ChevronLeft, Ellipsis, X};
use dogsled_core::{
    app::{
        AgentKey, Event,
        ask::{
            AskAction, AskBlock, AskData, AskDocument, AskFailure, AskOutcomeKind, AskSubmission,
            AskView, Event as AskEvent, Intent, Tab,
        },
        inbox::{DismissControl, PendingRef},
    },
    region::{Refresh, ViewError},
};

use crate::{
    components::{
        button::{Button, ButtonVariant},
        dialog::{Dialog, DialogDescription, DialogTitle},
        dropdown_menu::{DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger},
        label::Label,
        tabs::{TabContent, TabList, TabTrigger, Tabs},
        textarea::Textarea,
    },
    frame::ConsoleWidth,
    home::{Alert, Status, error_view, failure_text, use_screen},
    inbox::{DismissButton, open_chat},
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
    let width = (use_context::<ConsoleWidth>().0)();
    let mut rejecting = use_signal(|| false);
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
    let narrow = width < 1100;
    let plan = data.path.is_some();
    let phone_plan = plan && width < 800;
    let questions = !data.settled.is_empty()
        || data
            .blocks
            .iter()
            .any(|block| matches!(block, AskBlock::Question { .. }));
    let split = !narrow && plan && questions;
    // The core has no Questions tab. At narrow widths the Plan tab includes the cards.
    let tab = match view.tab {
        Tab::Notes if narrow && plan => "notes",
        Tab::Changes => "changes",
        _ => "plan",
    };
    let show_tabs = data.has_previous || (plan && narrow);
    let notes_index = usize::from(data.has_previous) + 1;
    let meta = [view.lead.as_deref(), view.repository.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let kind = if plan {
        format!("Plan review · revision {}", data.revision)
    } else {
        "Question".to_owned()
    };
    let editable = view.writable;
    let open = data.outcome.is_none() && !data.withdrawn && !data.dismissed;
    let reject = view
        .outcomes
        .iter()
        .any(|action| action.kind == AskOutcomeKind::Reject && action.enabled);
    let draft_note = view
        .editor
        .as_ref()
        .filter(|editor| editor.note.id.is_empty())
        .map(|editor| editor.note.clone());
    let document = rsx! {
        div { class: "ask-measure",
            document::Document { data: data.clone(), editable, draft_note, send }
            if questions && !split { document::Questions { data: data.clone(), editable, send } }
            if plan && !narrow && editable && data.notes.is_empty() {
                p { class: "review-empty", "Select plan text to add a note." }
            }
        }
    };
    rsx! {
        Tabs { class: "ask-editor", horizontal: true, value: Some(tab.to_owned()), on_value_change: move |value: String| {
            let next = match value.as_str() { "plan" => Tab::Plan, "changes" => Tab::Changes, "notes" => Tab::Notes, _ => return }; send.call(Intent::Tab(next));
        },
            header { class: "ask-header", Back { close }
                div { class: "ask-heading",
                    h1 { "{data.title}" }
                    if !meta.is_empty() { p { class: "ask-meta", "{meta}" } }
                    div { class: "ask-kinds",
                        span { class: "ask-kind", "{kind}" }
                        if view.dismiss.is_some() && open { span { class: "ask-waiting", "Needs you" } }
                        if let Some(path) = &data.path { code { "{path}" } }
                    }
                }
                div { class: "ask-header-actions",
                    if open {
                        More { editable, has_questions: data.total > 0, reject, send, on_reject: move |()| rejecting.set(true) }
                    }
                    Close { close }
                }
            }
            if show_tabs {
                TabList { class: "ask-tabs", aria_label: "Ask view",
                    TabTrigger { value: "plan", index: 0usize, "Plan" }
                    if data.has_previous { TabTrigger { value: "changes", index: 1usize, "Changes" } }
                    if narrow && plan { TabTrigger { value: "notes", index: notes_index, "Notes {data.notes.len()}" } }
                }
            }
            div { class: "ask-body", "data-split": split,
                if show_tabs {
                    TabContent { class: "ask-scroll console-scroll", value: "plan", index: 0usize, {document} }
                } else {
                    div { class: "ask-scroll console-scroll", tabindex: "0", aria_label: if plan { "Plan" } else { "Questions" }, {document} }
                }
                if data.has_previous {
                    TabContent { class: "ask-scroll console-scroll", value: "changes", index: 1usize,
                        div { class: "ask-measure",
                            if let Some(diff) = view.diff { document::Changes { diff, send } }
                            if !narrow { notes::Notes { notes: data.notes.clone(), editable, send } }
                        }
                    }
                }
                if narrow && plan {
                    TabContent { class: "ask-scroll console-scroll", value: "notes", index: notes_index,
                        div { class: "ask-measure", notes::Notes { notes: data.notes.clone(), editable, send } }
                    }
                }
                if split {
                    aside { class: "ask-side console-scroll", tabindex: "0", aria_label: "Questions",
                        document::Questions { data: data.clone(), editable, send }
                    }
                }
            }
            footer { class: "decision-bar", "data-frame-footer": "true",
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
                Decision { data: data.clone(), outcomes: view.outcomes, dismiss: view.dismiss, phone_plan, editable, send }
            }
        }
        if rejecting() && open {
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
        if let Some(editor) = view.editor {
            notes::NoteEditor { key: "{editor.instance}", editor, editable, send }
        }
    }
}

#[component]
fn More(
    editable: bool,
    has_questions: bool,
    reject: bool,
    send: Callback<Intent>,
    on_reject: Callback<()>,
) -> Element {
    rsx! {
        DropdownMenu {
            DropdownMenuTrigger { class: "ask-more-trigger", aria_label: "More ask actions",
                Ellipsis { size: 18, "aria-hidden": "true" }
            }
            DropdownMenuContent { class: "ask-more-menu",
                DropdownMenuItem::<String> { value: "answers".to_owned(), index: 0usize, disabled: !editable || !has_questions,
                    on_select: move |_| send.call(Intent::SaveAnswers), "Save draft answers"
                }
                DropdownMenuItem::<String> { value: "note".to_owned(), index: 1usize, disabled: !editable,
                    on_select: move |_| send.call(Intent::SaveGeneral), "Save draft note"
                }
                DropdownMenuItem::<String> { value: "reject".to_owned(), index: 2usize, disabled: !reject,
                    on_select: move |_| on_reject.call(()), "Reject"
                }
            }
        }
    }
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

fn outcome_label(kind: AskOutcomeKind, total: u32) -> &'static str {
    match kind {
        AskOutcomeKind::Approve => "Approve plan",
        AskOutcomeKind::RequestChanges => "Request changes",
        AskOutcomeKind::SendAnswers if total == 1 => "Send answer",
        AskOutcomeKind::SendAnswers => "Send answers",
        AskOutcomeKind::Reject => "Reject",
    }
}

/// Dismiss first, then Request changes, then the affirmative action. Reject stays in More.
#[component]
fn Decision(
    data: AskData,
    outcomes: Vec<AskAction>,
    dismiss: Option<DismissControl>,
    phone_plan: bool,
    editable: bool,
    send: Callback<Intent>,
) -> Element {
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
    let dismiss = dismiss.map(|control| rsx! { DismissButton { control, phone_plan } });
    let hint = outcomes.iter().find_map(|action| action.hint.as_deref());
    let actions = [
        AskOutcomeKind::RequestChanges,
        AskOutcomeKind::Approve,
        AskOutcomeKind::SendAnswers,
    ];
    rsx! {
        div { class: "decision-bar-row ask-decision",
            Textarea { class: "decision-field", name: "ask-general", aria_label: "Add a note for the lead", placeholder: "Add a note for the lead",
                rows: "2", value: data.general, disabled: !editable,
                oninput: move |event: FormEvent| send.call(Intent::EditGeneral { text: event.value() }),
            }
            if data.total > 0 || hint.is_some() {
                p { class: "ask-count", role: "status", "{data.answered} of {data.total} answered"
                    if let Some(hint) = hint { span { "{hint}" } }
                }
            }
            div { class: "ask-actions decision-actions",
                if !phone_plan { {dismiss.clone()} }
                for kind in actions {
                    if let Some(action) = outcomes.iter().find(|action| action.kind == kind) {
                        Button { key: "{kind:?}", class: if kind == AskOutcomeKind::RequestChanges { "" } else { "send-button" },
                            variant: if kind == AskOutcomeKind::RequestChanges { ButtonVariant::Outline } else { ButtonVariant::Primary },
                            disabled: !action.enabled,
                            onclick: move |_| send.call(Intent::SendOutcome(kind)), "{outcome_label(kind, data.total)}"
                        }
                    }
                }
                if phone_plan { {dismiss} }
            }
        }
    }
}
