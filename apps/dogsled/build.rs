//! The build script of the dogsled binary.
//!
//! The server embeds two Dioxus bundles (`src/web/assets.rs`): the old portal
//! in `web/public` for the loopback entrance, and the `apps/web` shell in
//! `target/dx/dogsled-web/release/web/public` for the gateway entrance.
//! `moon run workspace:portal-bundles` writes both folders. Neither folder is
//! in the repository, so a build without one must fail with a message that
//! names the folder and the task that fills it.

use std::path::Path;

/// Each bundle: its folder, relative to this crate, and the cfg that marks
/// its page as missing.
const BUNDLES: [(&str, &str); 2] = [
    ("../../web/public", "loopback_index_missing"),
    (
        "../../target/dx/dogsled-web/release/web/public",
        "gateway_index_missing",
    ),
];
/// The page each bundle holds.
const INDEX: &str = "index.html";

fn main() {
    // A bundle changes whenever its web crate changes, so the build must run
    // again when either folder changes.
    println!("cargo:rerun-if-changed=../../web/src");
    println!("cargo:rerun-if-changed=../../web/Cargo.toml");
    println!("cargo:rerun-if-changed=../../apps/web/src");
    println!("cargo:rerun-if-changed=../../apps/web/Cargo.toml");
    println!("cargo:rerun-if-changed=src/web/assets.rs");

    for (bundle, missing) in BUNDLES {
        println!("cargo:rerun-if-changed={bundle}");
        println!("cargo:rustc-check-cfg=cfg({missing})");
        if !Path::new(bundle).join(INDEX).is_file() {
            println!("cargo:rustc-cfg={missing}");
        }
    }
}
