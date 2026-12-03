# Cargo-owned compiler identity

This standalone component reports the compiler that Cargo selects. It does not compile a workspace, install tools, or create `.rustc_info.json`.

## Explicit setup

From a generated checkout root, run:

```sh
cargo install --locked --path .config/momokaya/cargo-identity --root target/momokaya-tools --target-dir target/momokaya-tool-build
```

Expose `target/momokaya-tools/bin` for Cargo subcommand lookup. Keep the existing Cargo and compiler authority.

Run the query from that checkout or a nested project:

```sh
cargo momokaya-rustc-identity
cargo momokaya-rustc-identity --config 'build.rustc="tools/custom-rustc"'
cargo momokaya-rustc-identity --config path/to/override.toml
```

Pass explicit `--config` values after the subcommand. Repeat `--config` for multiple values. The query passes each value unchanged to Cargo.

Never call setup from a fingerprint. A missing or stale component requires explicit setup. The query never installs itself or selects another toolchain.

## Native boundary

The exact library dependency is released `cargo = '=0.98.0'`. The supported dispatcher is stable Cargo `1.97.1`, source `c980f4866141969fab6254a680546a277789d6f0`. The query inspects the executable in `CARGO`, which native subcommand dispatch supplies. Missing, failed, or unsupported Cargo stops the query.

The query creates `GlobalContext::default()` and disables nightly features before `configure`. It calls `load_global_rustc(None)`, without a `Workspace` or compilation operation. Only `Rustc.verbose_version` goes to stdout. Errors go to stderr with a nonzero status.

Cargo owns ancestor and home configuration, includes, relative paths, environment precedence, wrappers, and `[env]` values. The query does not parse Cargo configuration. A new query reads the compiler version again, without an identity cache on disk.

Compiled-in bytes cover the manifest, lock, Rust source, tests, and this README. The query compares those bytes with the calling checkout. Equal source in another checkout works. Checkout paths do not appear in successful output. Changed or missing source stops the query.

Compiler identity means the reported verbose version, not an executable digest. Byte replacement with the same verbose output remains indistinguishable. Moon fingerprint injection of `task.env` and `envFile` values remains separately unproven. This component does not resolve Moon environments. Root registration, presets, bootstrap, and fingerprint integration remain separate work.

## Focused tests

From the template repository root, run:

```sh
cargo test --locked --manifest-path template/.config/momokaya/cargo-identity/Cargo.toml
cargo fmt --manifest-path template/.config/momokaya/cargo-identity/Cargo.toml -- --check
```

Tests use native Cargo dispatch and the actual library query. Each subprocess receives an explicit environment and an isolated `CARGO_HOME`. Only the subcommand directory enters `PATH`. Synthetic compilers accept only `-vV` and provide complete host, release, and commit fields. Wrappers preserve that restriction. File snapshots reject writes, including identity files and compilation artifacts, throughout each query fixture.

API evidence: [configuration and compiler loading](https://github.com/rust-lang/cargo/blob/c980f4866141969fab6254a680546a277789d6f0/src/cargo/util/context/mod.rs), [version inspection](https://github.com/rust-lang/cargo/blob/c980f4866141969fab6254a680546a277789d6f0/src/cargo/util/rustc.rs), and [native dispatch](https://github.com/rust-lang/cargo/blob/c980f4866141969fab6254a680546a277789d6f0/src/bin/cargo/main.rs).
