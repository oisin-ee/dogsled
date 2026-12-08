#![cfg(unix)]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use momokaya_cargo_identity::{COMPONENT_FILES, check_component};
use tempfile::{TempDir, tempdir};

const CARGO: &str = env!("CARGO");
const BINARY: &str = env!("CARGO_BIN_EXE_cargo-momokaya-rustc-identity");
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn version(label: &str) -> String {
    format!(
        "rustc 1.97.1 ({label})\nbinary: rustc\ncommit-hash: {COMMIT}\ncommit-date: 2026-07-01\nhost: x86_64-unknown-linux-gnu\nrelease: 1.97.1\nLLVM version: 22.1.0\n"
    )
}

fn write(path: &Path, contents: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn executable(path: &Path, script: &str) {
    write(path, format!("#!/bin/sh\nset -eu\n{script}\n"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, path: &Path, result: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_symlink() {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                result.insert(path.strip_prefix(root).unwrap().to_owned(), Vec::new());
                visit(root, &path, result);
            } else {
                result.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut result = BTreeMap::new();
    visit(root, root, &mut result);
    result
}

struct Fixture {
    temporary: TempDir,
    root: PathBuf,
    component: PathBuf,
    home: PathBuf,
    bin: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temporary = tempdir().unwrap();
        let root = temporary.path().join("checkout");
        let component = root.join(".config/momokaya/cargo-identity");
        for (name, bytes) in COMPONENT_FILES {
            write(&component.join(name), bytes);
        }
        let home = temporary.path().join("home");
        fs::create_dir_all(home.join("cargo")).unwrap();
        let bin = temporary.path().join("subcommands");
        fs::create_dir(&bin).unwrap();
        symlink(BINARY, bin.join("cargo-momokaya-rustc-identity")).unwrap();
        Self {
            temporary,
            root,
            component,
            home,
            bin,
        }
    }

    fn command(&self, cwd: &Path) -> Command {
        let mut command = Command::new(CARGO);
        command
            .env_clear()
            .current_dir(cwd)
            .env("HOME", &self.home)
            .env("CARGO_HOME", self.home.join("cargo"))
            // Only expose the subcommand directory. Cargo stays the real executable.
            .env("PATH", &self.bin)
            .env("CARGO_TERM_COLOR", "never");
        command
    }

    fn compiler(&self, name: &str, label: &str) -> PathBuf {
        let path = self.root.join("tools").join(name);
        executable(
            &path,
            &format!(
                "[ \"$#\" = 1 ] && [ \"$1\" = '-vV' ] || exit 91\nprintf '%s' '{}'",
                version(label)
            ),
        );
        path
    }

    fn config(&self, contents: &str) {
        write(&self.root.join(".cargo/config.toml"), contents);
    }

    fn run(&self, command: &mut Command) -> Output {
        let before = snapshot(self.temporary.path());
        let output = command.output().unwrap();
        assert_eq!(snapshot(self.temporary.path()), before, "query wrote files");
        output
    }

    fn query(&self, env: &[(&str, &Path)], args: &[&str]) -> Output {
        let mut command = self.command(&self.root);
        command.arg("momokaya-rustc-identity").args(args);
        for (key, value) in env {
            command.env(key, value);
        }
        self.run(&mut command)
    }
}

fn success(output: Output, label: &str) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, version(label).as_bytes());
}

fn failure(output: Output, message: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty(), "failure printed stdout");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(message),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn config_only_relative_compiler_and_nested_invocation() {
    let f = Fixture::new();
    f.compiler("selected compiler", "relative");
    f.config("[build]\nrustc = 'tools/selected compiler'\n");
    let nested = f.root.join("crates/deep/project");
    fs::create_dir_all(&nested).unwrap();
    let mut command = f.command(&nested);
    command.arg("momokaya-rustc-identity");
    success(f.run(&mut command), "relative");
}

#[test]
fn home_ancestor_and_nearest_config_precedence() {
    let f = Fixture::new();
    let home = f.compiler("home compiler", "home");
    let ancestor = f.compiler("ancestor compiler", "ancestor");
    let nearest = f.compiler("nearest compiler", "nearest");
    write(
        &f.home.join("cargo/config.toml"),
        format!("[build]\nrustc = '{}'\n", home.display()),
    );
    success(f.query(&[], &[]), "home");
    f.config(&format!("[build]\nrustc = '{}'\n", ancestor.display()));
    success(f.query(&[], &[]), "ancestor");
    let nested = f.root.join("crates/project");
    write(
        &nested.join(".cargo/config.toml"),
        format!("[build]\nrustc = '{}'\n", nearest.display()),
    );
    let mut command = f.command(&nested);
    command.arg("momokaya-rustc-identity");
    success(f.run(&mut command), "nearest");
}

#[test]
fn nested_and_optional_includes_use_native_relative_paths() {
    let f = Fixture::new();
    f.compiler("included compiler", "included");
    f.config("include = [{ path = 'absent.toml', optional = true }, 'nested/first.toml']\n");
    write(
        &f.root.join(".cargo/nested/first.toml"),
        "include = ['../second.toml']\n",
    );
    write(
        &f.root.join(".cargo/second.toml"),
        "[build]\nrustc = 'tools/included compiler'\n",
    );
    success(f.query(&[], &[]), "included");
    write(
        &f.root.join(".cargo/absent.toml"),
        "[build]\nrustc = 'tools/missing'\n",
    );
    // The later include wins, including when an optional file appears.
    success(f.query(&[], &[]), "included");
}

#[test]
fn rustc_and_cargo_build_rustc_override_config_in_native_order() {
    let f = Fixture::new();
    let configured = f.compiler("configured", "configured");
    let build = f.compiler("build", "build");
    let rustc = f.compiler("rustc", "rustc");
    f.config(&format!("[build]\nrustc = '{}'\n", configured.display()));
    success(f.query(&[("CARGO_BUILD_RUSTC", &build)], &[]), "build");
    success(
        f.query(&[("CARGO_BUILD_RUSTC", &build), ("RUSTC", &rustc)], &[]),
        "rustc",
    );
    success(f.query(&[], &[]), "configured");
}

#[test]
fn wrappers_and_env_are_applied_by_cargo() {
    let f = Fixture::new();
    let compiler = f.compiler("wrapped", "wrapped");
    // Require the Cargo [env] value at the compiler as well as in the wrappers.
    let body = fs::read_to_string(&compiler).unwrap();
    write(&compiler, body.replace("set -eu", "set -eu\n[ \"${IDENTITY_ENV:-}\" = forced ]\n[ \"${OUTER:-}\" = yes ]\n[ \"${INNER:-}\" = yes ]"));
    let outer = f.root.join("tools/outer");
    let inner = f.root.join("tools/inner");
    executable(
        &outer,
        "[ \"${IDENTITY_ENV:-}\" = forced ]\nexport OUTER=yes\nexec \"$@\"",
    );
    executable(
        &inner,
        "[ \"${OUTER:-}\" = yes ]\nexport INNER=yes\nexec \"$@\"",
    );
    f.config(&format!("[build]\nrustc = '{}'\nrustc-wrapper = '{}'\nrustc-workspace-wrapper = '{}'\n[env]\nIDENTITY_ENV = {{ value = 'forced', force = true }}\n", compiler.display(), outer.display(), inner.display()));
    let mut command = f.command(&f.root);
    command
        .env("IDENTITY_ENV", "ambient")
        .arg("momokaya-rustc-identity");
    success(f.run(&mut command), "wrapped");
    // Environment wrapper selection has the same native authority.
    f.config(&format!(
        "[build]\nrustc = '{}'\n[env]\nIDENTITY_ENV = 'forced'\n",
        compiler.display()
    ));
    success(
        f.query(
            &[
                ("RUSTC_WRAPPER", &outer),
                ("RUSTC_WORKSPACE_WRAPPER", &inner),
            ],
            &[],
        ),
        "wrapped",
    );
    success(
        f.query(
            &[
                ("CARGO_BUILD_RUSTC_WRAPPER", &outer),
                ("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", &inner),
            ],
            &[],
        ),
        "wrapped",
    );
    f.config(&format!("[build]\nrustc = '{}'\nrustc-wrapper = '{}'\nrustc-workspace-wrapper = '{}'\n[env]\nIDENTITY_ENV = 'ignored'\n", compiler.display(), outer.display(), inner.display()));
    let mut command = f.command(&f.root);
    command
        .env("IDENTITY_ENV", "forced")
        .arg("momokaya-rustc-identity");
    success(f.run(&mut command), "wrapped");
}

#[test]
fn explicit_config_expressions_and_files_preserve_native_precedence() {
    let f = Fixture::new();
    let configured = f.compiler("configured", "configured");
    let explicit = f.compiler("explicit", "explicit");
    let environment = f.compiler("environment", "environment");
    f.config(&format!("[build]\nrustc = '{}'\n", configured.display()));
    let expression = format!("build.rustc='{}'", explicit.display());
    success(
        f.query(
            &[("CARGO_BUILD_RUSTC", &environment)],
            &["--config", &expression],
        ),
        "explicit",
    );
    success(
        f.query(&[("RUSTC", &environment)], &["--config", &expression]),
        "environment",
    );
    write(
        &f.root.join("override.toml"),
        format!("[build]\nrustc = '{}'\n", explicit.display()),
    );
    success(f.query(&[], &["--config=override.toml"]), "explicit");
    let second = format!("build.rustc='{}'", configured.display());
    success(
        f.query(&[], &["--config", &expression, "--config", &second]),
        "configured",
    );
}

#[test]
fn every_query_observes_changed_verbose_version_at_the_same_path() {
    let f = Fixture::new();
    let path = f.compiler("mutable", "first");
    f.config(&format!("[build]\nrustc = '{}'\n", path.display()));
    success(f.query(&[], &[]), "first");
    f.compiler("mutable", "second");
    success(f.query(&[], &[]), "second");
    let body = fs::read_to_string(&path).unwrap();
    write(
        &path,
        format!("{body}\n# different bytes, same reported identity\n"),
    );
    success(f.query(&[], &[]), "second");
}

#[test]
fn missing_compiler_invalid_config_and_arguments_fail_closed() {
    let f = Fixture::new();
    f.config("[build]\nrustc = 'tools/missing'\n");
    failure(f.query(&[], &[]), "could not execute process");
    f.config("[build]\nrustc = [\n");
    failure(f.query(&[], &[]), "could not load Cargo configuration");
    fs::remove_file(f.root.join(".cargo/config.toml")).unwrap();
    failure(f.query(&[], &["--config", "build.rustc=42"]), "string");
    failure(f.query(&[], &["--config"]), "--config requires a value");
    failure(f.query(&[], &["--build"]), "unsupported argument");
    f.config("include = [{ path = 'required.toml', optional = false }]\n");
    failure(f.query(&[], &[]), "could not load Cargo configuration");
}

#[test]
fn missing_unsupported_and_failed_cargo_fail_without_fallback() {
    let f = Fixture::new();
    let cargo = f.root.join("unsupported-cargo");
    for body in [
        "printf 'cargo 1.97.1 (c980f4866 2026-06-01)\\nrelease: 1.97.1\\ncommit-hash: wrong\\n'",
        "printf 'cargo 1.98.0-nightly (c980f4866 2026-06-01)\\nrelease: 1.98.0-nightly\\ncommit-hash: c980f4866141969fab6254a680546a277789d6f0\\n'",
        "exit 9",
    ] {
        executable(
            &cargo,
            &format!(
                "[ \"$#\" = 2 ] && [ \"$1\" = --version ] && [ \"$2\" = --verbose ] || exit 92\n{body}"
            ),
        );
        let mut command = Command::new(BINARY);
        command
            .env_clear()
            .current_dir(&f.root)
            .env("HOME", &f.home)
            .env("CARGO_HOME", f.home.join("cargo"))
            .env("CARGO", &cargo)
            .arg("momokaya-rustc-identity");
        let output = f.run(&mut command);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Cargo")
                || String::from_utf8_lossy(&output.stderr).contains("CARGO")
        );
    }
    let mut command = Command::new(BINARY);
    command
        .env_clear()
        .current_dir(&f.root)
        .arg("momokaya-rustc-identity");
    failure(f.run(&mut command), "CARGO is missing");
    command.env("CARGO", f.root.join("missing-cargo"));
    failure(f.run(&mut command), "cannot inspect CARGO");
    command.env("CARGO", "cargo");
    failure(f.run(&mut command), "CARGO must be the absolute");
}

#[test]
fn failed_cargo_retains_status_and_bounded_stderr_without_stdout() {
    let f = Fixture::new();
    let cargo = f.root.join("failed-cargo");
    let cases = [
        (
            "printf 'distinctive Cargo failure\\n' >&2".to_owned(),
            "distinctive Cargo failure\n".to_owned(),
            false,
        ),
        (String::new(), "(empty)".to_owned(), false),
        (
            "printf '\\377broken Cargo\\376' >&2".to_owned(),
            "\u{fffd}broken Cargo\u{fffd}".to_owned(),
            false,
        ),
        (
            format!("printf '%s' '{}' >&2", "x".repeat(4096)),
            "x".repeat(4096),
            false,
        ),
        (
            format!("printf '%s' '{}OMITTED_TAIL' >&2", "x".repeat(4097)),
            "x".repeat(4096),
            true,
        ),
        (
            format!("printf '%s' '{}' >&2", "界".repeat(1366)),
            "界".repeat(1365),
            true,
        ),
        (
            format!("printf '{}' >&2", "\\377".repeat(4096)),
            "\u{fffd}".repeat(1365),
            true,
        ),
    ];
    for (body, expected, truncated) in cases {
        executable(
            &cargo,
            &format!(
                "[ \"$#\" = 2 ] && [ \"$1\" = --version ] && [ \"$2\" = --verbose ] || exit 92\nprintf 'PRIVATE_VERSION_STDOUT'\n{body}\nexit 23"
            ),
        );
        let mut command = Command::new(BINARY);
        command
            .env_clear()
            .current_dir(&f.root)
            .env("HOME", &f.home)
            .env("CARGO_HOME", f.home.join("cargo"))
            .env("CARGO", &cargo)
            .env("PRIVATE_ENV", "DO_NOT_DUMP_ENV")
            .arg("momokaya-rustc-identity");
        let output = f.run(&mut command);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        let prefix = format!(
            "CARGO version inspection failed (exit status: 23); stderr{}: ",
            if truncated { " (truncated)" } else { "" }
        );
        let diagnostic = error
            .strip_prefix(&prefix)
            .unwrap()
            .strip_suffix('\n')
            .unwrap();
        assert_eq!(diagnostic, expected);
        assert!(diagnostic.len() <= 4096);
        for private in [
            "PRIVATE_VERSION_STDOUT",
            "DO_NOT_DUMP_ENV",
            "--version",
            "OMITTED_TAIL",
        ] {
            assert!(!error.contains(private));
        }
    }
}

#[test]
fn failed_cargo_retains_signal_status() {
    let f = Fixture::new();
    let cargo = f.root.join("signalled-cargo");
    executable(
        &cargo,
        "printf 'signal-specific failure' >&2\nkill -TERM \"$$\"",
    );
    let mut command = Command::new(BINARY);
    command
        .env_clear()
        .current_dir(&f.root)
        .env("HOME", &f.home)
        .env("CARGO_HOME", f.home.join("cargo"))
        .env("CARGO", &cargo)
        .arg("momokaya-rustc-identity");
    let output = f.run(&mut command);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("CARGO version inspection failed (signal: 15"));
    assert!(error.contains("; stderr: signal-specific failure"));
}

#[test]
fn source_bytes_not_checkout_paths_control_staleness() {
    let first = Fixture::new();
    let other = Fixture::new();
    check_component(&first.component).unwrap();
    check_component(&other.component).unwrap();
    let compiler = first.compiler("compiler", "fresh-checkout");
    success(first.query(&[("RUSTC", &compiler)], &[]), "fresh-checkout");
    success(other.query(&[("RUSTC", &compiler)], &[]), "fresh-checkout");
    for (name, _) in COMPONENT_FILES {
        let file = other.component.join(name);
        let original = fs::read(&file).unwrap();
        write(&file, b"changed");
        assert!(
            check_component(&other.component)
                .unwrap_err()
                .to_string()
                .contains("stale")
        );
        write(&file, original);
    }
    write(&other.component.join("src/new.rs"), "// new source\n");
    failure(other.query(&[], &[]), "source inventory changed");
    fs::remove_file(other.component.join("src/new.rs")).unwrap();
    fs::remove_file(other.component.join("Cargo.lock")).unwrap();
    failure(
        other.query(&[], &[]),
        "component source is missing: Cargo.lock",
    );
}
