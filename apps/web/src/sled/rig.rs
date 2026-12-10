//! The Sled Run rig. momokaya-brand brand/animation/sled-run/derive.py writes this file from rig.toml beside it. Edit those, not this file.
use dioxus::prelude::*;

use super::{Art, Node, Spray, Wave};

/// The duo, in scene units.
pub(super) const SIZE: [f32; 2] = [220.0, 137.52];

/// How far the runners sit above the ground line, in scene units.
pub(super) const GROUND: f32 = 2.0;

pub(super) const SPRAY: Spray = Spray {
    at: [205.63, 135.23],
    travel: [34.0, -18.0],
    period: 0.8,
    radii: &[2.4, 1.6, 2.0, 1.4, 2.2],
};

/// The nodes in drawing order. A parent comes before its children.
pub(super) const NODES: [Node; 19] = [
    // sled
    Node {
        parent: None,
        art: None,
        pivot: [181.95, 136.05],
        turn: Some(Wave {
            amplitude: 2.0,
            period: 0.7,
            phase: 0.0,
        }),
        lift: Some(Wave {
            amplitude: 2.61,
            period: 0.7,
            phase: 1.2,
        }),
    },
    // kaya-tail
    Node {
        parent: Some(0),
        art: Some(Art {
            image: asset!("/assets/sled/kaya-tail.webp"),
            frame: [173.78, 69.09, 43.28, 51.28],
        }),
        pivot: [183.9, 114.0],
        turn: Some(Wave {
            amplitude: 12.0,
            period: 0.6,
            phase: 0.0,
        }),
        lift: None,
    },
    // body
    Node {
        parent: Some(0),
        art: Some(Art {
            image: asset!("/assets/sled/body.webp"),
            frame: [0.0, 37.73, 220.0, 99.79],
        }),
        pivot: [0.0, 0.0],
        turn: None,
        lift: None,
    },
    // momo-head
    Node {
        parent: Some(0),
        art: None,
        pivot: [65.17, 72.84],
        turn: Some(Wave {
            amplitude: 4.0,
            period: 1.4,
            phase: 0.0,
        }),
        lift: None,
    },
    // momo-ear-left
    Node {
        parent: Some(3),
        art: Some(Art {
            image: asset!("/assets/sled/momo-ear-left.webp"),
            frame: [40.67, 0.16, 18.46, 24.5],
        }),
        pivot: [49.49, 17.8],
        turn: Some(Wave {
            amplitude: 10.0,
            period: 0.45,
            phase: 0.0,
        }),
        lift: None,
    },
    // momo-ear-right
    Node {
        parent: Some(3),
        art: Some(Art {
            image: asset!("/assets/sled/momo-ear-right.webp"),
            frame: [63.86, 0.0, 21.89, 27.93],
        }),
        pivot: [74.48, 20.09],
        turn: Some(Wave {
            amplitude: 9.0,
            period: 0.45,
            phase: 1.2,
        }),
        lift: None,
    },
    // momo-face
    Node {
        parent: Some(3),
        art: Some(Art {
            image: asset!("/assets/sled/momo-head.webp"),
            frame: [28.42, 12.41, 66.31, 59.12],
        }),
        pivot: [0.0, 0.0],
        turn: None,
        lift: None,
    },
    // kaya-head
    Node {
        parent: Some(0),
        art: None,
        pivot: [137.85, 71.54],
        turn: Some(Wave {
            amplitude: 4.0,
            period: 1.4,
            phase: 1.6,
        }),
        lift: None,
    },
    // kaya-ear-left
    Node {
        parent: Some(7),
        art: Some(Art {
            image: asset!("/assets/sled/kaya-ear-left.webp"),
            frame: [110.73, 0.16, 16.82, 24.83],
        }),
        pivot: [118.25, 18.13],
        turn: Some(Wave {
            amplitude: 10.0,
            period: 0.5,
            phase: 0.5,
        }),
        lift: None,
    },
    // kaya-ear-right
    Node {
        parent: Some(7),
        art: Some(Art {
            image: asset!("/assets/sled/kaya-ear-right.webp"),
            frame: [136.05, 0.0, 21.72, 30.87],
        }),
        pivot: [147.48, 21.89],
        turn: Some(Wave {
            amplitude: 9.0,
            period: 0.5,
            phase: 1.8,
        }),
        lift: None,
    },
    // kaya-face
    Node {
        parent: Some(7),
        art: Some(Art {
            image: asset!("/assets/sled/kaya-head.webp"),
            frame: [100.94, 8.17, 64.19, 65.98],
        }),
        pivot: [0.0, 0.0],
        turn: None,
        lift: None,
    },
    // kaya-scarf-upper
    Node {
        parent: Some(0),
        art: None,
        pivot: [158.75, 60.1],
        turn: Some(Wave {
            amplitude: 7.0,
            period: 0.6,
            phase: 0.0,
        }),
        lift: None,
    },
    // kaya-scarf-upper-tip
    Node {
        parent: Some(11),
        art: Some(Art {
            image: asset!("/assets/sled/kaya-scarf-upper-tip.webp"),
            frame: [185.21, 37.89, 29.89, 15.68],
        }),
        pivot: [186.84, 47.36],
        turn: Some(Wave {
            amplitude: 10.0,
            period: 0.6,
            phase: -1.2,
        }),
        lift: None,
    },
    // kaya-scarf-upper-root
    Node {
        parent: Some(11),
        art: Some(Art {
            image: asset!("/assets/sled/kaya-scarf-upper.webp"),
            frame: [155.81, 40.18, 31.03, 22.38],
        }),
        pivot: [0.0, 0.0],
        turn: None,
        lift: None,
    },
    // kaya-scarf-lower
    Node {
        parent: Some(0),
        art: None,
        pivot: [158.75, 65.0],
        turn: Some(Wave {
            amplitude: 7.0,
            period: 0.6,
            phase: 1.0,
        }),
        lift: None,
    },
    // kaya-scarf-lower-tip
    Node {
        parent: Some(14),
        art: Some(Art {
            image: asset!("/assets/sled/kaya-scarf-lower-tip.webp"),
            frame: [186.84, 52.59, 32.99, 14.54],
        }),
        pivot: [188.48, 60.92],
        turn: Some(Wave {
            amplitude: 10.0,
            period: 0.6,
            phase: -0.2,
        }),
        lift: None,
    },
    // kaya-scarf-lower-root
    Node {
        parent: Some(14),
        art: Some(Art {
            image: asset!("/assets/sled/kaya-scarf-lower.webp"),
            frame: [155.81, 55.69, 32.67, 14.86],
        }),
        pivot: [0.0, 0.0],
        turn: None,
        lift: None,
    },
    // momo-scarf
    Node {
        parent: Some(0),
        art: Some(Art {
            image: asset!("/assets/sled/momo-scarf.webp"),
            frame: [41.32, 60.43, 48.34, 21.89],
        }),
        pivot: [0.0, 0.0],
        turn: None,
        lift: None,
    },
    // kaya-scarf
    Node {
        parent: Some(0),
        art: Some(Art {
            image: asset!("/assets/sled/kaya-scarf.webp"),
            frame: [114.33, 57.82, 44.59, 22.21],
        }),
        pivot: [0.0, 0.0],
        turn: None,
        lift: None,
    },
];
