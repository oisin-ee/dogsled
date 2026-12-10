//! The Sled Run loaders. While a region loads, Momo and Kaya ride their sled past the
//! mountains: the sled bobs, their heads nod, their ears flap, Kaya's scarf streams and
//! her tail wags. Beside inline words, a small sled glides along its track. The words
//! stay: they are the status that a screen reader announces. `sled.css` stops every
//! movement when the reader asks for reduced motion.
use dioxus::prelude::*;

use crate::components::item::{Item, ItemContent, ItemMedia, ItemTitle, ItemVariant};

mod rig;

/// A sine wave over time: `amplitude * sin(2π t / period + phase)`.
struct Wave {
    amplitude: f32,
    period: f32,
    phase: f32,
}

impl Wave {
    /// The CSS animation runs from `-amplitude` to `amplitude` and back, with a sine
    /// ease, so it starts a quarter period before the sine's zero. The negative delay
    /// moves it to the phase.
    fn delay(&self) -> f32 {
        let turns = (self.phase / std::f32::consts::TAU + 0.25).rem_euclid(1.0);
        -turns * self.period
    }
}

/// A piece of art and where it sits, in scene units from the duo's top left corner.
struct Art {
    image: Asset,
    frame: [f32; 4],
}

/// A node of the rig. It turns its art and its children around the pivot and lifts them.
struct Node {
    parent: Option<usize>,
    art: Option<Art>,
    pivot: [f32; 2],
    turn: Option<Wave>,
    lift: Option<Wave>,
}

/// The snow that the back of the runners throws up.
struct Spray {
    at: [f32; 2],
    travel: [f32; 2],
    period: f32,
    radii: &'static [f32],
}

fn percent(value: f32, whole: f32) -> f32 {
    value / whole * 100.0
}

fn node_style(node: &Node) -> String {
    let [width, height] = rig::SIZE;
    let mut style = format!(
        "transform-origin:{}% {}%;",
        percent(node.pivot[0], width),
        percent(node.pivot[1], height)
    );
    if let Some(turn) = &node.turn {
        style += &format!(
            "--turn:{}deg;--turn-time:{}s;--turn-delay:{}s;",
            turn.amplitude,
            turn.period / 2.0,
            turn.delay()
        );
    }
    if let Some(lift) = &node.lift {
        style += &format!(
            "--lift:{}%;--lift-time:{}s;--lift-delay:{}s;",
            percent(lift.amplitude, height),
            lift.period / 2.0,
            lift.delay()
        );
    }
    style
}

fn art_style(art: &Art) -> String {
    let [width, height] = rig::SIZE;
    let [left, top, wide, tall] = art.frame;
    format!(
        "left:{}%;top:{}%;width:{}%;height:{}%;",
        percent(left, width),
        percent(top, height),
        percent(wide, width),
        percent(tall, height)
    )
}

/// A node, its art, then its children: the rig's drawing order.
fn rig_node(index: usize) -> Element {
    let node = &rig::NODES[index];
    let children =
        (index + 1..rig::NODES.len()).filter(move |&child| rig::NODES[child].parent == Some(index));
    rsx! {
        div {
            class: "sled-piece",
            class: if node.turn.is_some() { "sled-turns" },
            class: if node.lift.is_some() { "sled-lifts" },
            style: node_style(node),
            if let Some(art) = &node.art {
                img {
                    class: "sled-piece-art",
                    src: art.image,
                    style: art_style(art),
                    alt: "",
                    draggable: "false",
                }
            }
            for child in children {
                {rig_node(child)}
            }
        }
    }
}

/// Momo and Kaya on the sled, with the snow that the runners throw up behind them.
#[component]
pub(crate) fn SledDuo() -> Element {
    let [width, height] = rig::SIZE;
    let spray = &rig::SPRAY;
    let at = format!(
        "left:{}%;top:{}%;--travel-x:{}px;--travel-y:{}px;",
        percent(spray.at[0], width),
        percent(spray.at[1], height),
        spray.travel[0],
        spray.travel[1]
    );
    let ground = rig::GROUND;
    rsx! {
        div {
            class: "sled-run-duo",
            style: "aspect-ratio:{width} / {height};bottom:{ground}px;",
            {rig_node(0)}
            span { class: "sled-run-spray", style: at,
                for (index, radius) in spray.radii.iter().enumerate() {
                    i {
                        style: format!(
                            "--size:{}px;animation-duration:{}s;animation-delay:{}s;",
                            radius * 2.0,
                            spray.period,
                            -(index as f32) * spray.period / spray.radii.len() as f32
                        ),
                    }
                }
            }
        }
    }
}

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
                SledDuo {}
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
