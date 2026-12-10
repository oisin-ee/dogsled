//! Track the shell that the binary embeds. `workspace:portal-bundles` builds it.

use std::path::Path;

const SHELL: &str = "../../target/dx/dogsled-web/release/web/public";

fn main() {
    println!("cargo:rerun-if-changed=../../apps/web/src");
    println!("cargo:rerun-if-changed=../../apps/web/Cargo.toml");
    println!("cargo:rerun-if-changed=src/web/assets.rs");
    println!("cargo:rerun-if-changed={SHELL}");
    println!("cargo:rustc-check-cfg=cfg(shell_index_missing)");
    if !Path::new(SHELL).join("index.html").is_file() {
        println!("cargo:rustc-cfg=shell_index_missing");
    }
}
