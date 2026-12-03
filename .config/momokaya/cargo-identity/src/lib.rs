//! Cargo-owned compiler version inspection, without a workspace or compilation.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use cargo::util::GlobalContext;

pub const CARGO_RELEASE: &str = "1.97.1";
pub const CARGO_COMMIT: &str = "c980f4866141969fab6254a680546a277789d6f0";

// These are bytes, not paths to the checkout that compiled this executable.
pub const COMPONENT_FILES: &[(&str, &[u8])] = &[
    ("Cargo.toml", include_bytes!("../Cargo.toml")),
    ("Cargo.lock", include_bytes!("../Cargo.lock")),
    ("src/lib.rs", include_bytes!("lib.rs")),
    ("src/main.rs", include_bytes!("main.rs")),
    ("tests/identity.rs", include_bytes!("../tests/identity.rs")),
    ("README.md", include_bytes!("../README.md")),
];

/// Find the component in the calling checkout, including from nested projects.
pub fn component_directory(cwd: &Path) -> Result<PathBuf> {
    for ancestor in cwd.ancestors() {
        let candidate = ancestor.join(".config/momokaya/cargo-identity");
        if candidate.is_dir() {
            return Ok(candidate);
        }
    }
    bail!("component source is missing: run from a checkout with .config/momokaya/cargo-identity")
}

/// Reject a binary from different source, without depending on checkout paths.
pub fn check_component(directory: &Path) -> Result<()> {
    for (name, compiled) in COMPONENT_FILES {
        let current = fs::read(directory.join(name)).with_context(|| {
            format!("component source is missing: {name}; repeat explicit setup")
        })?;
        if current != *compiled {
            bail!("stale identity component: {name} changed; repeat explicit setup");
        }
    }
    for tree in ["src", "tests"] {
        check_source_tree(directory, Path::new(tree))?;
    }
    if directory.join("build.rs").exists() {
        bail!("stale identity component: unexpected build.rs; repeat explicit setup");
    }
    Ok(())
}

fn check_source_tree(directory: &Path, relative: &Path) -> Result<()> {
    for entry in fs::read_dir(directory.join(relative))? {
        let entry = entry?;
        let name = relative.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            check_source_tree(directory, &name)?;
        } else if !COMPONENT_FILES
            .iter()
            .any(|(known, _)| Path::new(known) == name)
        {
            bail!("stale identity component: source inventory changed; repeat explicit setup");
        }
    }
    Ok(())
}

fn check_cargo() -> Result<()> {
    let executable =
        env::var_os("CARGO").context("CARGO is missing; use cargo momokaya-rustc-identity")?;
    if !Path::new(&executable).is_absolute() {
        bail!("CARGO must be the absolute executable supplied by native Cargo dispatch");
    }
    let output = Command::new(executable)
        .args(["--version", "--verbose"])
        .output()
        .context("cannot inspect CARGO; use the supported Cargo release")?;
    if !output.status.success() {
        const STDERR_LIMIT: usize = 4096;
        let stderr =
            String::from_utf8_lossy(&output.stderr[..output.stderr.len().min(STDERR_LIMIT)]);
        let end = stderr.floor_char_boundary(stderr.len().min(STDERR_LIMIT));
        let truncated = output.stderr.len() > STDERR_LIMIT || end < stderr.len();
        let diagnostic = &stderr[..end];
        bail!(
            "CARGO version inspection failed ({}); stderr{}: {}",
            output.status,
            if truncated { " (truncated)" } else { "" },
            if diagnostic.trim().is_empty() {
                "(empty)"
            } else {
                diagnostic
            }
        );
    }
    let version = std::str::from_utf8(&output.stdout).context("CARGO version is not UTF-8")?;
    if !version
        .lines()
        .any(|line| line == format!("release: {CARGO_RELEASE}"))
        || !version
            .lines()
            .any(|line| line == format!("commit-hash: {CARGO_COMMIT}"))
        || !version.starts_with(&format!("cargo {CARGO_RELEASE} ("))
    {
        bail!("unsupported Cargo; expected stable {CARGO_RELEASE}, source {CARGO_COMMIT}");
    }
    Ok(())
}

/// Inspect the compiler selected by Cargo's native configuration API.
/// Config arguments remain unchanged, including file paths and TOML expressions.
pub fn query(directory: &Path, config: &[String]) -> Result<String> {
    check_component(directory)?;
    check_cargo()?;
    let mut context = GlobalContext::default()?;
    context.nightly_features_allowed = false;
    context.configure(
        0,
        false,
        Some("never"),
        false,
        false,
        false,
        &None,
        &[],
        config,
    )?;
    Ok(context.load_global_rustc(None)?.verbose_version)
}
