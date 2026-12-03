//! The Dioxus web shell of Dogsled.
mod auth;
mod config;
mod http;
mod shell;
mod status;
mod styles;

use std::cell::Cell;

use dioxus::prelude::*;

use dogsled_core::{Event, GreetingRegion, ViewModel, region::Refresh};
use dogsled_core::{
    SignInOutcome,
    region::{Recovery, RequestError, Submission},
};

use dogsled_web::component_styles::ComponentStyles;
use dogsled_web::frame::FrameStyles;
use dogsled_web::routes::Route;
use shell::Shell;
use status::{RefreshNotice, RegionError, SubmissionStatus};
use styles::Styles;

const FAVICON: Asset = asset!("/assets/favicon.ico");

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let view = use_signal(ViewModel::default);
    // The shell removes the sign-in link's tokens before the router reads the address.
    let shell = use_hook(|| Shell::start(view));
    use_context_provider(|| shell);
    rsx! {
        document::Link { rel: "icon", href: FAVICON }
        Styles {}
        ComponentStyles {}
        FrameStyles {}
        Router::<Route> {}
    }
}

/// The sample sign-in screen. F2-C replaces it with the entrance gate.
#[component]
fn SignIn() -> Element {
    let shell = use_context::<Shell>();
    let view = shell.view();
    let mut email = use_signal(String::new);
    let signed_out = use_memo(move || signed_out(&view.read()));
    // Recover once per signed-out failure, as the other shells do.
    let recovered = use_hook(|| std::rc::Rc::new(Cell::new(false)));
    use_effect({
        let shell = shell.clone();
        move || {
            if signed_out() {
                if !recovered.replace(true) {
                    shell.dispatch(Event::Recover(Recovery::SignIn));
                }
            } else {
                recovered.set(false);
            }
        }
    });
    let current = view.read().clone();
    let dispatch = {
        let shell = shell.clone();
        move |event: Event| {
            let shell = shell.clone();
            move |_| shell.dispatch(event.clone())
        }
    };
    rsx! {
        main { class: "mx-auto my-[12vh] max-w-md p-(--spacing-large)",
            h1 { "Dogsled" }
            if current.signed_in {
                h2 { "You are signed in" }
                match current.greeting.clone() {
                    GreetingRegion::Loading => rsx! {
                        p { role: "status", "Loading greeting…" }
                    },
                    GreetingRegion::Failed(error) => rsx! {
                        RegionError { error }
                    },
                    GreetingRegion::Ready { data, refresh } => rsx! {
                        p { role: "status", "{data.message}" }
                        RefreshNotice { refresh }
                    },
                }
                button {
                    r#type: "button",
                    disabled: match &current.greeting {
                        GreetingRegion::Loading => true,
                        GreetingRegion::Ready { refresh, .. } => matches!(refresh, Refresh::Refreshing),
                        GreetingRegion::Failed(_) => false,
                    },
                    onclick: dispatch(Event::RefreshGreeting),
                    "Refresh greeting"
                }
                button {
                    r#type: "button",
                    disabled: matches!(current.sign_out, Submission::Pending),
                    onclick: dispatch(Event::SignOut),
                    "Sign out"
                }
            } else {
                h2 { "Sign in" }
                form {
                    class: "my-(--spacing-large) grid gap-(--spacing-small)",
                    onsubmit: move |event: FormEvent| {
                        event.prevent_default();
                        shell.dispatch(Event::SignIn(email()));
                    },
                    label { r#for: "email", "Email" }
                    input {
                        id: "email",
                        r#type: "email",
                        autocomplete: "email",
                        required: true,
                        value: "{email}",
                        disabled: matches!(current.sign_in, Submission::Pending),
                        oninput: move |event| email.set(event.value()),
                    }
                    button {
                        r#type: "submit",
                        disabled: matches!(current.sign_in, Submission::Pending),
                        "Send sign-in link"
                    }
                    SubmissionStatus { submission: current.sign_in.clone() }
                }
                match current.sign_in_outcome.clone() {
                    SignInOutcome::None => rsx! {},
                    SignInOutcome::Sent(message) => rsx! {
                        p { role: "status", "{message}" }
                    },
                }
            }
            SubmissionStatus { submission: current.sign_out.clone() }
        }
    }
}

/// A view whose request failed because the session ended.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the sample sign-in screen reads it until F2-C"
    )
)]
fn signed_out(view: &ViewModel) -> bool {
    let ended = |error: &RequestError| matches!(error, RequestError::SignedOut { .. });
    let region = |state: &GreetingRegion| match state {
        GreetingRegion::Failed(error) => ended(error),
        GreetingRegion::Ready {
            refresh: Refresh::Failed(error),
            ..
        } => ended(error),
        _ => false,
    };
    let submission =
        |state: &Submission| matches!(state, Submission::Failed(error) if ended(error));
    region(&view.greeting) || submission(&view.sign_in) || submission(&view.sign_out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dogsled_core::region::ViewError;

    fn ended() -> RequestError {
        RequestError::SignedOut {
            view: ViewError {
                title: String::new(),
                description: None,
                actions: Vec::new(),
            },
            message: String::new(),
        }
    }

    #[test]
    fn a_signed_out_failure_recovers() {
        assert!(!signed_out(&ViewModel::default()));
        let view = ViewModel {
            greeting: GreetingRegion::Failed(ended()),
            ..ViewModel::default()
        };
        assert!(signed_out(&view));
        let view = ViewModel {
            sign_out: Submission::Failed(ended()),
            ..ViewModel::default()
        };
        assert!(signed_out(&view));
    }

    #[test]
    fn another_failure_does_not_recover() {
        let view = ViewModel {
            greeting: GreetingRegion::Failed(RequestError::Offline {
                view: ViewError {
                    title: String::new(),
                    description: None,
                    actions: Vec::new(),
                },
            }),
            ..ViewModel::default()
        };
        assert!(!signed_out(&view));
    }
}
