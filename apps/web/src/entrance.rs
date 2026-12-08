//! The shared entrance card for pairing, denial and connection status.
use crate::{pairing::Problem, shell::Shell, status::RegionError};
use dioxus::prelude::*;
use dogsled_core::app::BoardRegion;
use dogsled_web::components::card::Card;
use dogsled_web::frame::ForgetDevice;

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

/// The core supplies the pairing instructions or denial. Forgetting is a local action.
#[component]
pub fn DeviceEntrance() -> Element {
    let board = use_context::<Shell>().regions().board;
    rsx! {
        EntranceCard {
            if let BoardRegion::Failed(error) = board() { RegionError { error } }
            ForgetDevice {}
        }
    }
}

#[component]
pub fn PairingProblem(problem: Problem) -> Element {
    let message = match problem {
        Problem::Storage => {
            "This browser cannot keep the pairing. Allow site storage, then open the pairing link again."
        }
        Problem::Address => {
            "The browser could not clear the pairing link from the address. Close this tab and open the link again."
        }
        Problem::InvalidLink => {
            "This pairing link is not valid. Run dogsled pair on the host and open the new link on this device."
        }
    };
    rsx! { EntranceCard { p { role: "alert", "{message}" } } }
}
