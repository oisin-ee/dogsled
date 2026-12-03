//! The entrance views before admission: sign-in (p1 and d1 of the canvas) and denied.
//! The core owns the sent copy, every failure and every action.
use dioxus::prelude::*;

use dogsled_core::{
    app::{BoardRegion, Event, SignInOutcome},
    region::Submission,
};

use dogsled_web::components::{
    button::{Button, ButtonVariant},
    card::Card,
    input::Input,
    label::Label,
};

use crate::shell::Shell;
use crate::status::{RegionError, SubmissionStatus};

/// The centred card of every entrance view, without the console's chrome: the full
/// width on a phone, 440 px on a wide window.
#[component]
pub fn EntranceCard(children: Element) -> Element {
    rsx! {
        main { class: "grid min-h-dvh place-items-center p-4",
            Card { class: "grid w-full max-w-[440px] gap-4 p-6",
                h1 { class: "text-2xl font-semibold", "Dogsled" }
                {children}
            }
        }
    }
}

#[component]
pub fn SignIn() -> Element {
    let shell = use_context::<Shell>();
    let regions = shell.regions();
    let mut email = use_signal(String::new);
    // "Use another email" returns to the form; the core keeps its sent outcome.
    let mut another = use_signal(|| false);
    let pending = matches!(*regions.sign_in.read(), Submission::Pending);
    let sent = match &*regions.sign_in_outcome.read() {
        SignInOutcome::Sent(message) if !another() => Some(message.clone()),
        _ => None,
    };
    rsx! {
        EntranceCard {
            p { "Sign in to reach your leads." }
            if let Some(message) = sent {
                p { role: "status", "{message}" }
                Button {
                    variant: ButtonVariant::Secondary,
                    r#type: "button",
                    onclick: move |_| {
                        email.set(String::new());
                        another.set(true);
                    },
                    "Use another email"
                }
            } else {
                form {
                    class: "grid gap-2",
                    onsubmit: move |event: FormEvent| {
                        event.prevent_default();
                        another.set(false);
                        shell.dispatch(Event::SignIn(email()));
                    },
                    Label { html_for: "sign-in-email", "Email" }
                    Input {
                        id: "sign-in-email",
                        name: "email",
                        r#type: "email",
                        autocomplete: "email",
                        placeholder: "you@example.com",
                        required: true,
                        value: "{email}",
                        disabled: pending,
                        oninput: move |event: FormEvent| email.set(event.value()),
                    }
                    Button { r#type: "submit", disabled: pending, "Send sign-in link" }
                    if pending {
                        p { class: "text-text-muted", role: "status", "Sending…" }
                    }
                    SubmissionStatus { submission: regions.sign_in.read().clone() }
                }
            }
            SubmissionStatus { submission: regions.sign_out.read().clone() }
        }
    }
}

/// This identity has no access. Signing in again does not help; the core offers
/// sign-out.
#[component]
pub fn Denied() -> Element {
    let regions = use_context::<Shell>().regions();
    let pending = matches!(*regions.sign_out.read(), Submission::Pending);
    rsx! {
        EntranceCard {
            if let BoardRegion::Failed(error) = regions.board.read().clone() {
                RegionError { error }
            }
            if pending {
                p { class: "text-text-muted", role: "status", "Signing out…" }
            }
            SubmissionStatus { submission: regions.sign_out.read().clone() }
        }
    }
}
