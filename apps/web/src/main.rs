//! The Dioxus web shell of Dogsled.
mod auth;
mod config;
mod http;
mod live;
mod shell;
mod sign_in;
mod status;
mod styles;

use dioxus::prelude::*;

use dogsled_core::app::Entrance;

use dogsled_web::component_styles::ComponentStyles;
use dogsled_web::frame::FrameStyles;
use dogsled_web::routes::Route;
use shell::Shell;
use sign_in::{Denied, SignIn};
use status::{Checking, Unavailable};
use styles::Styles;

const FAVICON: Asset = asset!("/assets/favicon.ico");

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    // The shell removes a sign-in callback from the address before the router reads it.
    let shell = use_hook(Shell::start);
    let entrance = shell.regions().entrance;
    use_context_provider(|| shell);
    rsx! {
        document::Link { rel: "icon", href: FAVICON }
        Styles {}
        ComponentStyles {}
        FrameStyles {}
        // The core's entrance gates every route, so a deep link cannot skip it.
        match entrance() {
            Entrance::Portal => rsx! { Router::<Route> {} },
            Entrance::SignIn => rsx! { SignIn {} },
            Entrance::Denied => rsx! { Denied {} },
            Entrance::Unavailable => rsx! { Unavailable {} },
            Entrance::Restoring | Entrance::Checking => rsx! { Checking {} },
        }
    }
}
