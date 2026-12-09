//! The Sled Run loaders. While a region loads, Momo and Kaya ride the sled of the
//! README picture past the mountains. Beside inline words, a small sled glides along
//! its track. The words stay: they are the status that a screen reader announces.
//! `sled.css` stops every movement when the reader asks for reduced motion.
use dioxus::prelude::*;

use crate::components::item::{Item, ItemContent, ItemMedia, ItemTitle, ItemVariant};

/// Momo (left) and Kaya (right) on the sled, cut from the README picture.
/// `assets/loader/derive.py` writes it from `assets/loader/sled-duo.png`.
const SLED_DUO: Asset = asset!("/assets/sled-duo.webp");

/// A region whose content is loading: the sled scene above the words.
#[component]
pub fn SledRun(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        div { class: "sled-run", role: "status", ..attributes,
            div { class: "sled-run-scene", aria_hidden: "true",
                span { class: "sled-run-ridge" }
                span { class: "sled-run-pines" }
                span { class: "sled-run-snow" }
                img { class: "sled-run-duo", src: SLED_DUO, alt: "", draggable: "false" }
                span { class: "sled-run-spray", i {} i {} i {} }
            }
            p { class: "sled-run-label", {children} }
        }
    }
}

/// A notice for work in progress, in place of a status item: the sled on its track
/// before the words.
#[component]
pub fn Sledding(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        Item { variant: ItemVariant::Muted, role: "status", attributes,
            ItemMedia { SledTrack {} }
            ItemContent { ItemTitle { {children} } }
        }
    }
}

/// Inline words for work in progress, such as a delivery or a button label, after the
/// sled on its track. The caller sets the role when the words are a status.
#[component]
pub fn SledWords(
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        span { class: "sled-words", ..attributes,
            SledTrack {}
            span { {children} }
        }
    }
}

/// The small sled on its track, without words. It faces left like the README sled,
/// and glides to the left.
#[component]
pub fn SledTrack() -> Element {
    rsx! {
        span { class: "sled-track", aria_hidden: "true",
            svg {
                class: "sled-glyph",
                view_box: "0 0 20 10",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.5",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M19 9H5C2.8 9 1.25 8 1.25 6.6C1.25 5.4 2.3 4.8 3.4 5.3" }
                path { d: "M4 5.25H18.5M8 5.25V9M14 5.25V9" }
            }
        }
    }
}
