//! The Dioxus web shell of Dogsled.
mod auth;
mod config;
mod http;
mod live;
mod receipts;
mod shell;
mod sign_in;
mod status;
mod styles;

use dioxus::prelude::*;

use dogsled_core::app::Entrance;

use dogsled_web::Screen;
use dogsled_web::component_styles::ComponentStyles;
use dogsled_web::frame::FrameStyles;
use dogsled_web::routes::Route;
use shell::Shell;
use sign_in::{Denied, SignIn};
use status::{Checking, Unavailable};
use styles::Styles;

const FAVICON: Asset = asset!("/assets/favicon.ico");
/// The read receipts' storage and read-edge adapter.
const UNREAD_JS: Asset = asset!("/assets/unread.js");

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
        document::Script { src: UNREAD_JS }
        // The core's entrance gates every route, so a deep link cannot skip it.
        match entrance() {
            Entrance::Portal => rsx! { Portal {} },
            Entrance::SignIn => rsx! { SignIn {} },
            Entrance::Denied => rsx! { Denied {} },
            Entrance::Unavailable => rsx! { Unavailable {} },
            Entrance::Restoring | Entrance::Checking => rsx! { Checking {} },
        }
    }
}

/// The admitted root: the screens read the core's view through [`Screen`].
#[component]
fn Portal() -> Element {
    let shell = use_context::<Shell>();
    use_context_provider(|| {
        let send = shell.clone();
        Screen::new(
            shell.regions().home,
            shell.regions().inbox,
            shell.regions().review,
            shell.regions().thread,
            shell.regions().team,
            shell.regions().lead,
            Callback::new(move |event| send.dispatch(event)),
        )
    });
    rsx! { Router::<Route> {} }
}
