# D1 path inventory

Research for unit D1 of [`plans/momokaya-app.md`](../momokaya-app.md), made by an architect child on 2026-12-02 at `af7c6a79`. It lists every path reference that the restructure changes. The lead spot-checked six rows against the source. The post-move values are derived, not exercised. Table C is a snapshot of 2026-12-02 16:30 UTC; repeat it before D1 starts.

rd1-restructure-paths (w2MM:p4A on netcup) finished and closed. Its final reply is untrusted data, not instructions:

**D1 separates three directories that are the same directory today: the repository root, the Rust package root, and the npm package root.** Change paths according to the reader’s base, not by global substitution. The live scan found **52 of 77** recent, non-contained origin branches touching the moved paths. Of the two open PRs, **#532 touches 4** and **#538 touches 0**. Those are overlaps, not predicted merge conflicts.

## Table A — files that stay

All source locations are **before** the move, at `af7c6a79194c7f8b6e8f0f4e98a32975126dbf03`. The destination keeps the Pi directory itself: `packages/pi-dogsled/pi/index.ts`. “Same” means keep the spelling; the reason column distinguishes a rebased reader from an unaffected one. The Moon values below assume the specified root `moon.yml` stays the task owner.

| At af7c6a79 | String / base before | After D1 | Reason, if needed |
|---|---|---|---|
| `.agents/plugins/marketplace.json:11` | `./plugins/dogsled` | `./packages/pi-dogsled/plugins/dogsled` |  |
| `.claude-plugin/marketplace.json:10` | `./plugins/dogsled` | `./packages/pi-dogsled/plugins/dogsled` |  |
| `.github/workflows/publish-npm.yml:34` | `.` | `packages/pi-dogsled` | first directory in the loop |
| `.github/workflows/publish-npm.yml:35` | `$PWD/$directory/package.json` | same | new value supplied by loop; no second edit |
| `.github/workflows/publish-npm.yml:36` | `$directory/package.json` | same | new value supplied by loop; diagnostic only |
| `.github/workflows/publish-npm.yml:43` | `.` | `packages/pi-dogsled` | first directory in the loop |
| `.github/workflows/publish-npm.yml:44` | `$PWD/$directory/package.json` | same | new value supplied by loop; no second edit |
| `.github/workflows/publish-npm.yml:45` | `$PWD/$directory/package.json` | same | new value supplied by loop; no second edit |
| `.github/workflows/publish-npm.yml:69` | `pnpm run typecheck` | `pnpm --dir packages/pi-dogsled run typecheck` |  |
| `.github/workflows/publish-npm.yml:71` | `pnpm test` | `pnpm --dir packages/pi-dogsled test` |  |
| `.github/workflows/publish-npm.yml:76` | `$directory` | same | new value supplied by loop; no second edit |
| `.gitignore:6` | `pi/todo/src/generated/` | `packages/pi-dogsled/pi/todo/src/generated/` |  |
| `.moon/tasks/javascript.yml:5` | `/package.json` | `/packages/pi-dogsled/package.json` |  |
| `.moon/workspace.yml:6` | `.` | same | root Moon task owner, not Cargo member; see below |
| `.moon/workspace.yml:9` | `pi/todo` | `packages/pi-dogsled/pi/todo` |  |
| `.oxlintrc.json:2` | `./node_modules/oxlint/configuration_schema.json` | `./packages/pi-dogsled/node_modules/oxlint/configuration_schema.json` | if tools move with the only root manifest |
| `.oxlintrc.json:28` | `pi/todo/src/generated/**` | `packages/pi-dogsled/pi/todo/src/generated/**` |  |
| `.oxlintrc.json:132` | `pi/todo/src/source.ts` | `packages/pi-dogsled/pi/todo/src/source.ts` |  |
| `.oxlintrc.json:141` | `pi/todo/src/index.ts` | `packages/pi-dogsled/pi/todo/src/index.ts` |  |
| `.oxlintrc.json:153` | `pi/todo/src/wasm.ts` | `packages/pi-dogsled/pi/todo/src/wasm.ts` |  |
| `.oxlintrc.json:154` | `pi/todo/src/source.ts` | `packages/pi-dogsled/pi/todo/src/source.ts` |  |
| `.oxlintrc.json:161` | `pi/todo/src/source.test.ts` | `packages/pi-dogsled/pi/todo/src/source.test.ts` |  |
| `.oxlintrc.json:162` | `pi/todo/src/import-fixture.ts` | `packages/pi-dogsled/pi/todo/src/import-fixture.ts` |  |
| `Cargo.toml:2` | `.` | `apps/dogsled` | Other three members stay. |
| `Cargo.toml:19` | `crates/todo-core` | same | workspace dependency |
| `Cargo.toml:125` | `[package]` | `apps/dogsled/Cargo.toml` | Move package-owned sections through line 198, not profiles at 202/209. |
| `Cargo.toml:133` | `README.md` | `../../README.md` | in app manifest |
| `Cargo.toml:145` | `src/main.rs` | same | in app manifest; bin and source move together |
| `Cargo.toml:156` | `portal-types` | `../../portal-types` |  |
| `PRODUCT.md:41` | `src/sidebar/palette.rs` | `apps/dogsled/src/sidebar/palette.rs` |  |
| `README.md:592` | `src/loss.rs` | `apps/dogsled/src/loss.rs` | repository locator |
| `README.md:877` | `plugins/dogsled` | `packages/pi-dogsled/plugins/dogsled` | repository locator |
| `README.md:915` | `plugins/dogsled/.mcp.json` | `packages/pi-dogsled/plugins/dogsled/.mcp.json` | repository locator |
| `README.md:915` | `plugins/dogsled/codex-mcp.json` | `packages/pi-dogsled/plugins/dogsled/codex-mcp.json` | repository locator |
| `README.md:954` | `plugins/dogsled/skills/dogsled/SKILL.md` | `packages/pi-dogsled/plugins/dogsled/skills/dogsled/SKILL.md` | repository locator |
| `README.md:963` | `cargo build --release` | `cargo build --release -p dogsled` | if no default-members = ["apps/dogsled"] |
| `README.md:973` | `cargo build --release` | `cargo build --release -p dogsled` | if no default-members = ["apps/dogsled"] |
| `clippy.toml:1` | `Cargo.toml [lints]` | `apps/dogsled/Cargo.toml [lints]` | source note only |
| `dist-workspace.toml:2` | `cargo:.` | same | points to Cargo workspace, not binary crate |
| `dist-workspace.toml:34` | `plugin/services/dogsled.service` | same | global dist include |
| `dist-workspace.toml:34` | `plugin/services/dev.dogsled.plist` | same | global dist include |
| `dist-workspace.toml:34` | `plugin/services/dev.dogsled.web.plist` | same | global dist include |
| `moon.yml:5` | `pi/todo` | `packages/pi-dogsled/pi/todo` | Retain the old formatting scope; see below. |
| `moon.yml:5` | `packages` | `packages (excluding new pi-dogsled outside pi/todo)` | changed match set, not a missing directory |
| `moon.yml:8` | `packages/**/*` | `packages/**/*` | Still resolves, but now includes the whole Pi shim. Narrow to previous package scope plus pi/todo if retaining format coverage. |
| `moon.yml:12` | `pi/todo/**/*` | `packages/pi-dogsled/pi/todo/**/*` |  |
| `moon.yml:13` | `!pi/todo/src/generated/**/*` | `!packages/pi-dogsled/pi/todo/src/generated/**/*` |  |
| `moon.yml:26` | `pi/todo` | `packages/pi-dogsled/pi/todo` | Retain the old formatting scope; see below. |
| `moon.yml:26` | `packages` | `packages (same exclusion as :5)` | changed match set |
| `moon.yml:33` | `cargo fmt` | `cargo fmt -p dogsled` | implicit crate selection; alternatively preserve workspace defaults |
| `moon.yml:36` | `cargo fmt --check` | `cargo fmt -p dogsled --check` | implicit crate selection; alternatively preserve workspace defaults |
| `moon.yml:40` | `src/**/*` | `apps/dogsled/src/**/*` |  |
| `moon.yml:41` | `tests/**/*` | `apps/dogsled/tests/**/*` |  |
| `moon.yml:42` | `Cargo.toml` | `apps/dogsled/Cargo.toml` | also keep root workspace manifest |
| `moon.yml:48` | `cargo clippy --all-targets -- -D warnings` | `cargo clippy -p dogsled --all-targets -- -D warnings` | implicit crate selection; alternatively preserve workspace defaults |
| `moon.yml:52` | `src/**/*` | `apps/dogsled/src/**/*` |  |
| `moon.yml:53` | `tests/**/*` | `apps/dogsled/tests/**/*` |  |
| `moon.yml:54` | `build.rs` | `apps/dogsled/build.rs` |  |
| `moon.yml:55` | `Cargo.toml` | `apps/dogsled/Cargo.toml` | also keep root workspace manifest |
| `moon.yml:61` | `cargo test` | `cargo test -p dogsled` | implicit crate selection; alternatively preserve workspace defaults |
| `moon.yml:69` | `src/**/*` | `apps/dogsled/src/**/*` |  |
| `moon.yml:70` | `tests/**/*` | `apps/dogsled/tests/**/*` |  |
| `moon.yml:71` | `build.rs` | `apps/dogsled/build.rs` |  |
| `moon.yml:72` | `Cargo.toml` | `apps/dogsled/Cargo.toml` | also keep root workspace manifest |
| `moon.yml:84` | `src/**/*` | `apps/dogsled/src/**/*` |  |
| `moon.yml:85` | `tests/**/*` | `apps/dogsled/tests/**/*` |  |
| `moon.yml:86` | `build.rs` | `apps/dogsled/build.rs` |  |
| `moon.yml:87` | `Cargo.toml` | `apps/dogsled/Cargo.toml` | also keep root workspace manifest |
| `moon.yml:98` | `src/**/*` | `apps/dogsled/src/**/*` |  |
| `moon.yml:99` | `tests/**/*` | `apps/dogsled/tests/**/*` |  |
| `moon.yml:100` | `build.rs` | `apps/dogsled/build.rs` |  |
| `moon.yml:101` | `Cargo.toml` | `apps/dogsled/Cargo.toml` | also keep root workspace manifest |
| `moon.yml:127` | `pnpm run --silent typecheck` | `pnpm --dir packages/pi-dogsled run --silent typecheck` | implicit package cwd |
| `moon.yml:130` | `pi/index.ts` | `packages/pi-dogsled/pi/index.ts` | source note only |
| `moon.yml:130` | `pi/todo` | `packages/pi-dogsled/pi/todo` | source note only |
| `moon.yml:135` | `pi/**/*` | `packages/pi-dogsled/pi/**/*` |  |
| `moon.yml:136` | `package.json` | `packages/pi-dogsled/package.json` |  |
| `moon.yml:141` | `pnpm run --silent test` | `pnpm --dir packages/pi-dogsled run --silent test` | implicit package cwd |
| `moon.yml:148` | `pi/**/*` | `packages/pi-dogsled/pi/**/*` |  |
| `moon.yml:149` | `package.json` | `packages/pi-dogsled/package.json` |  |
| `moon.yml:158` | `package.json` | `packages/pi-dogsled/package.json` |  |
| `pnpm-lock.yaml:6` | `.` | same | workspace-level pnpm/package manager settings; do not mechanically rename both . entries |
| `pnpm-lock.yaml:194` | `.` | `packages/pi-dogsled` | Pi devDependencies importer; regenerate, do not hand-edit. Line 6 is a separate package-manager/settings document. |
| `release-please-config.json:11` | `Cargo.toml` | `apps/dogsled/Cargo.toml` |  |
| `release-please-config.json:19` | `package.json` | `packages/pi-dogsled/package.json` |  |
| `release-please-config.json:24` | `plugins/dogsled/.claude-plugin/plugin.json` | `packages/pi-dogsled/plugins/dogsled/.claude-plugin/plugin.json` |  |
| `release-please-config.json:25` | `plugins/dogsled/.codex-plugin/plugin.json` | `packages/pi-dogsled/plugins/dogsled/.codex-plugin/plugin.json` |  |
| `rust-toolchain.toml:2` | `Cargo.toml` | `apps/dogsled/Cargo.toml` | source note about binary rust-version; root also has workspace.package.rust-version |
| `scripts/npm-trust.sh:19` | `$root/package.json` | `(remove this operand)` | Existing "$root"/packages/*/package.json already includes the moved file; do not enumerate it twice. |
| `scripts/test-shard.sh:17` | `cargo test --test cli` | `cargo test -p dogsled --test cli` | optional explicit crate selection; no path literal to rewrite |
| `scripts/test-shard.sh:20` | `cargo test --bins --test plugins` | `cargo test -p dogsled --bins --test plugins` | optional explicit crate selection; no path literal to rewrite |
| `scripts/test-shard.sh:26` | `cargo test --test cli` | `cargo test -p dogsled --test cli` | optional explicit crate selection; no path literal to rewrite |
| `tsconfig.json:21` | `pi/**/*.ts` | `packages/pi-dogsled/pi/**/*.ts` |  |
| `tsconfig.json:22` | `pi/todo/**` | `packages/pi-dogsled/pi/todo/**` |  |

**Groups with no moved-path edit.** Q numbers refer to the exact commands after Table C.

| Group | Finding | Proof |
|---|---|---|
| Cargo target discovery and lock | No explicit `[[test]]`, `build =`, package `include` or `exclude`. Keep `build.rs` and `tests/` beside the new crate manifest. None in `Cargo.lock`: :1582 identifies the package by **name**, not directory. | Q1, Q6, Q11, Q16, Q19 |
| .moon | None in `tasks/all.yml`, `tasks/rust.yml` or `toolchains.yml`. The leading slash in `/Cargo.toml` still names the workspace. Do not change project `dogsled: "."` alone: that would change the base of *all* its commands and detach its root task definitions. | Q0–1 |
| dist and release | None in `.release-please-manifest.json:2` or the release component key in `release-please-config.json:7`. Both mean the one repository release, not the Cargo package directory. The dist values in A are deliberately unchanged, despite the checklist at `plans/momokaya-app.md:265–268`. For pinned dist 0.32.0 see [Cargo workspace member syntax](https://github.com/axodotdev/cargo-dist/blob/v0.32.0/book/src/workspaces/structure.md#L34-L44), [global base](https://github.com/axodotdev/cargo-dist/blob/v0.32.0/cargo-dist/src/tasks.rs#L998-L1002) and [include rebasing](https://github.com/axodotdev/cargo-dist/blob/v0.32.0/cargo-dist/src/config/v0.rs#L591-L595). The global config and services did not move. | Q1–2, Q12–16, Q25, Q28 |
| .github | None in `build-setup.yml` or workflows `advance-release-branch.yml`, `ci.yml`, `release-please.yml`, `release.yml`. CI references Moon task IDs, the pnpm store, lockfile and `web/public`. Preserve the IDs, or update their consumers if deliberately splitting the Moon project. | Q0, Q2, Q9, Q19, Q28 |
| scripts | None in `npm-retire.sh` or `release-prepare.sh`. The former uses registry names; the latter reads the release config dynamically (:34–35). No literal moved path in `test-shard.sh`; A identifies the package-selection dependency. | Q0, Q2, Q4 |
| Herdr | None in `plugin/fetch.sh`, any of the three `plugin/services/` files, or `herdr-plugin.toml`. In fetch.sh:54–56 the portal builds from `$root/web`, Cargo selects `--bin dogsled`, and the binary comes from the **workspace** `$root/target/release/dogsled`. Do not change that to `apps/dogsled/target`. | Q0–2, Q28 |
| TS/pnpm and tools | None in `tsconfig.base.json`, `pnpm-workspace.yaml` (:2 already matches the new package), `.prototools`, `dogsled.toml` or `rustfmt.toml`. No executable path in `clippy.toml`. | Q1, Q6 |
| web, portal-types, crates | None. `web/Cargo.toml:15` still reaches portal-types; `web/Dioxus.toml:6` is web-relative; `web/src/component_tests.rs:2571` reads web’s own CSS. The prompts and unit-export fixtures included from crates are crate-local. `crates/todo-core/src/validation.rs:30` and `validation_tests.rs:87` give a sample caller scope, not a read of Dogsled’s pi/index.ts. | Q6–7, Q11, Q17–18, Q23–24 |
| existing packages/* | None in their manifests, tsconfigs, Moon configs or imports. In particular `packages/oisinpi/package.json:31–33` uses installed sibling packages, and `packages/pi-guardrails/package.json:43` names **its own** `src/pi/index.ts`. No import reaches the moved root pi/. | Q6–7, Q17–18, Q23 |
| DESIGN.md | None: :187 points to the unmoved web tree. In README and PRODUCT, A includes concrete repository file locators, not example checkouts or commands supplied to arbitrary jobs. | Q6, Q17, Q23 |

**Preserve command behavior as well as file resolution.** At `Cargo.toml:1–5,125–129` the workspace loses the root package’s edition and package selection. Make the virtual workspace resolver explicit (`resolver = "3"` for edition 2024) and set `default-members = ["apps/dogsled"]` or explicitly select Dogsled in root commands. Keep both profiles at the root. Do not duplicate the `packages` and nested `pi/todo` formatting operands after the move, or unintentionally start formatting the whole shim and plugin.

The root currently supplies shared JS tools (`package.json:55–66`); moving that manifest wholesale does not give sibling projects its binaries or types. Check the owners of `oxfmt` (moon.yml:5,26), `oxlint` and `vitest` (.moon/tasks/javascript.yml:21,29), `tsc` (packages/pi-guardrails/moon.yml:11), and `node` types (tsconfig.json:7, tsconfig.base.json:19). Preserve workspace tooling separately or declare it at its consumers. This is separate from changing `pi/**/*.ts`. A root tooling manifest, if retained, must **not** become a sixth publish target.

## Table B — inside the moved trees

| At af7c6a79 | String / base before | After D1 | Reason, if needed |
|---|---|---|---|
| `build.rs:11` | `web/public` | `../../web/public` | base = binary crate |
| `build.rs:13` | `index.html` | same | joined at line 24 to the rebased BUNDLE |
| `build.rs:18` | `{BUNDLE}` | same | expands to ../../web/public |
| `build.rs:19` | `web/src` | `../../web/src` |  |
| `build.rs:20` | `web/Cargo.toml` | `../../web/Cargo.toml` |  |
| `build.rs:21` | `src/web/assets.rs` | same | crate-local |
| `package.json:13` | `pi/` | same | package-relative; target moves with manifest |
| `package.json:14` | `!pi/**/*.test.ts` | same | package-relative; target moves with manifest |
| `package.json:15` | `!pi/todo/moon.yml` | same | package-relative; target moves with manifest |
| `package.json:16` | `!pi/todo/tsconfig.json` | same | package-relative; target moves with manifest |
| `package.json:17` | `!pi/todo/node_modules/` | same | package-relative; target moves with manifest |
| `package.json:18` | `plugins/dogsled/skills/` | same | package-relative; target moves with manifest |
| `package.json:19` | `README.md` | `README.md` | provide packages/pi-dogsled/README.md as pack input; ../../README.md is not an in-package tarball entry |
| `package.json:20` | `LICENSE` | `LICENSE` | provide packages/pi-dogsled/LICENSE as pack input; ../../LICENSE is not an in-package tarball entry |
| `package.json:38` | `tsconfig.json` | `../../tsconfig.json` | script cwd = npm package; if config instead becomes package-local, keep original spelling |
| `package.json:39` | `pi/*.test.ts` | same | package-relative; target moves with manifest |
| `package.json:43` | `./pi/index.ts` | same | package-relative; target moves with manifest |
| `package.json:46` | `./plugins/dogsled/skills/dogsled` | same | package-relative; target moves with manifest |
| `pi/activity.test.ts:37` | `../tests/fixtures/call-lines.json` | `../../../apps/dogsled/tests/fixtures/call-lines.json` | from packages/pi-dogsled/pi/ |
| `pi/activity.ts:31` | `src/activity.rs` | `apps/dogsled/src/activity.rs` | source note only, if expressed from repository root |
| `pi/index.test.ts:737` | `../package.json` | same | leaves pi/, but the package manifest moves with it |
| `pi/index.ts:26` | `../package.json` | same | leaves pi/, but the package manifest moves with it |
| `pi/todo/moon.yml:28` | `../../target/wasm32-unknown-unknown/wasm/todo_wasm.wasm` | `../../../../target/wasm32-unknown-unknown/wasm/todo_wasm.wasm` | generate runs from pi/todo; wasm build output stays at workspace root |
| `pi/todo/tsconfig.json:2` | `../../tsconfig.base.json` | `../../../../tsconfig.base.json` |  |
| `pi/unit-bridge.test.ts:290` | `../tests/fixtures/repository-identity.json` | `../../../apps/dogsled/tests/fixtures/repository-identity.json` | from packages/pi-dogsled/pi/ |
| `pi/unit-contract.test.ts:21` | `../src/done.rs` | `../../../apps/dogsled/src/done.rs` | from packages/pi-dogsled/pi/ |
| `pi/unit-contract.test.ts:21` | `../src/mcp.rs` | `../../../apps/dogsled/src/mcp.rs` | from packages/pi-dogsled/pi/ |
| `pi/unit-contract.test.ts:26` | `../src/mcp.rs` | `../../../apps/dogsled/src/mcp.rs` | from packages/pi-dogsled/pi/ |
| `src/activity.rs:2437` | `pi/index.ts` | `packages/pi-dogsled/pi/index.ts` | source note only, if expressed from repository root |
| `src/checkout.rs:335` | `pi/unit-protocol.ts` | `packages/pi-dogsled/pi/unit-protocol.ts` | source note only, if expressed from repository root |
| `src/checkout.rs:336` | `tests/fixtures/repository-identity.json` | `apps/dogsled/tests/fixtures/repository-identity.json` | source note only, if expressed from repository root |
| `src/holds.rs:1972–1973` | `../crates/todo-core/tests/fixtures/unit-exports.json` | `../../../crates/todo-core/tests/fixtures/unit-exports.json` | include_str! |
| `src/launch_store.rs:674–675` | `../crates/todo-core/tests/fixtures/unit-exports.json` | `../../../crates/todo-core/tests/fixtures/unit-exports.json` | include_str! |
| `src/unit_request.rs:1599–1600` | `../crates/todo-core/tests/fixtures/unit-exports.json` | `../../../crates/todo-core/tests/fixtures/unit-exports.json` | include_str! |
| `src/unit_transport.rs:281–282` | `../crates/todo-core/tests/fixtures/unit-exports.json` | `../../../crates/todo-core/tests/fixtures/unit-exports.json` | include_str! |
| `src/web/assets.rs:54` | `web/public/index.html` | same | diagnostic: valid **workspace-relative** locator; label it as such or use ../../web/public/index.html for crate cwd |
| `src/web/assets.rs:60` | `web/public/` | `../../web/public/` | rust-embed is relative to the manifest, not this source file |
| `src/work_tests.rs:236–237` | `../crates/todo-core/tests/fixtures/unit-exports.json` | `../../../crates/todo-core/tests/fixtures/unit-exports.json` | include_str! |
| `tests/cli.rs:681` | `src/done.rs` | `apps/dogsled/src/done.rs` | source note only, if expressed from repository root |
| `tests/cli/unit_requests.rs:5–6` | `../../crates/todo-core/tests/fixtures/unit-exports.json` | `../../../../crates/todo-core/tests/fixtures/unit-exports.json` | include_str! |
| `tests/cli/unit_requests.rs:1212–1213` | `../../crates/todo-core/tests/fixtures/unit-exports.json` | `../../../../crates/todo-core/tests/fixtures/unit-exports.json` | include_str! |
| `tests/cli/unit_requests.rs:1290–1291` | `../../crates/todo-core/tests/fixtures/unit-exports.json` | `../../../../crates/todo-core/tests/fixtures/unit-exports.json` | include_str! |
| `tests/fixtures/observation/load.rs:10–11` | `tests/fixtures/observation/context_pre_handoff.json` | same | manifest-relative; fixture moves with crate |
| `tests/plugins.rs:12` | `env!("CARGO_MANIFEST_DIR")` | `env!("CARGO_MANIFEST_DIR") + /../..` | root() must return repository root, not crate dir |
| `tests/plugins.rs:16` | `root().join(path)` | same | now relative to repository root |
| `tests/plugins.rs:20` | `root().join(path)` | same | same for TOML |
| `tests/plugins.rs:34` | `Cargo.toml` | `apps/dogsled/Cargo.toml` | reads [package].version |
| `tests/plugins.rs:38` | `package.json` | `packages/pi-dogsled/package.json` |  |
| `tests/plugins.rs:39` | `packages/oisinpi/package.json` | same | fixed by root() at :12 |
| `tests/plugins.rs:40` | `packages/pi-guardrails/package.json` | same | fixed by root() at :12 |
| `tests/plugins.rs:41` | `packages/pi-prewalk/package.json` | same | fixed by root() at :12 |
| `tests/plugins.rs:42` | `packages/pi-tiers/package.json` | same | fixed by root() at :12 |
| `tests/plugins.rs:43` | `plugins/dogsled/.claude-plugin/plugin.json` | `packages/pi-dogsled/plugins/dogsled/.claude-plugin/plugin.json` |  |
| `tests/plugins.rs:44` | `plugins/dogsled/.codex-plugin/plugin.json` | `packages/pi-dogsled/plugins/dogsled/.codex-plugin/plugin.json` |  |
| `tests/plugins.rs:49` | `herdr-plugin.toml` | same | fixed by root() at :12 |
| `tests/plugins.rs:58` | `.claude-plugin/marketplace.json` | same | fixed by root() at :12 |
| `tests/plugins.rs:63` | `.agents/plugins/marketplace.json` | same | fixed by root() at :12 |
| `tests/plugins.rs:79` | `./plugins/dogsled` | `./packages/pi-dogsled/plugins/dogsled` | assert marketplace source |
| `tests/plugins.rs:80` | `relative(&root(), source)` | same | marketplace paths resolve from repository |
| `tests/plugins.rs:81` | `plugins/dogsled/{manifest}` | `packages/pi-dogsled/plugins/dogsled/{manifest}` |  |
| `tests/plugins.rs:95` | `plugins/dogsled/hooks/hooks.json` | `packages/pi-dogsled/plugins/dogsled/hooks/hooks.json` |  |
| `tests/plugins.rs:143` | `package.json` | `packages/pi-dogsled/package.json` |  |
| `tests/plugins.rs:146` | `relative(&root(), &skills[0])` | `relative(&pi_package_root, &skills[0])` | base = root()/packages/pi-dogsled |
| `tests/plugins.rs:147` | `root().join("skills/dogsled")` | `pi_package_root.join("skills/dogsled")` | negative assertion for duplicate at npm package top; retain old root assertion too if guarding both |
| `tests/plugins.rs:149` | `relative(&root(), extension)` | `relative(&pi_package_root, extension)` |  |
| `tests/plugins.rs:155` | `plugins/dogsled/.codex-plugin/plugin.json` | `packages/pi-dogsled/plugins/dogsled/.codex-plugin/plugin.json` |  |
| `tests/plugins.rs:158` | `plugins/dogsled/.mcp.json` | `packages/pi-dogsled/plugins/dogsled/.mcp.json` |  |
| `tests/plugins.rs:161` | `plugins/dogsled/{}` | `packages/pi-dogsled/plugins/dogsled/{}` |  |
| `tests/plugins.rs:191` | `dist-workspace.toml` | same | fixed by root() at :12 |
| `tests/plugins.rs:194` | `plugin/services/dogsled.service` | same | fixed by root() at :12 |
| `tests/plugins.rs:195` | `plugin/services/dev.dogsled.plist` | same | fixed by root() at :12 |
| `tests/plugins.rs:198` | `root().join(path)` | same | fixed by root() at :12 |
| `tests/plugins.rs:200` | `herdr-plugin.toml` | same | fixed by root() at :12 |
| `tests/plugins.rs:240` | `herdr-plugin.toml` | same | fixed by root() at :12 |
| `tests/plugins.rs:245` | `plugin/fetch.sh` | same | fixed by root() at :12 |
| `tests/plugins.rs:249` | `herdr-plugin.toml` | same | fixed by root() at :12 |

Base rule for tests/plugins.rs: **root() = workspace**, **pi_package_root = workspace/packages/pi-dogsled**. Keep marketplace paths workspace-relative and installed plugin paths plugin-relative. Without the second base, the manifest version check can pass while the skill/extension existence checks fail. For npm pack, preserve the two package-root tar members (README.md and LICENSE); changing the files whitelist to reach outside the package is not the same deliverable.

**B, unchanged Rust macro arguments.** These are real references, not edits. Both endpoints move together.

| At af7c6a79 | String / base before | After D1 | Reason, if needed |
|---|---|---|---|
| `src/activity.rs:2561` | `../tests/fixtures/call-lines.json` | same | source-relative; both ends move |
| `src/checkout.rs:516` | `../tests/fixtures/repository-identity.json` | same | source-relative; both ends move |
| `src/launch/recovery.rs:9` | `recovery_tests.rs` | same | source-relative; both ends move |
| `src/metrics/tests.rs:12` | `../../tests/fixtures/metrics/pi.jsonl` | same | source-relative; both ends move |
| `src/metrics/tests.rs:13` | `../../tests/fixtures/metrics/claude.jsonl` | same | source-relative; both ends move |
| `src/metrics/tests.rs:14` | `../../tests/fixtures/metrics/codex.jsonl` | same | source-relative; both ends move |
| `src/observation/collect.rs:4` | `catalogue.rs` | same | source-relative; both ends move |
| `src/observation/collect.rs:6` | `models.rs` | same | source-relative; both ends move |
| `src/observation/details.rs:60` | `details_fixture.rs` | same | source-relative; both ends move |
| `src/observation/live_activity.rs:17` | `tests/live_activity.rs` | same | source-relative; both ends move |
| `src/observation/pull_requests.rs:830` | `tests/pull_requests.rs` | same | source-relative; both ends move |
| `src/observation/settings.rs:17` | `tests/settings.rs` | same | source-relative; both ends move |
| `src/observation/stored.rs:144` | `stored_tests.rs` | same | source-relative; both ends move |
| `src/observation/tests/context_fixture.rs:15` | `../../../tests/fixtures/observation/load.rs` | same | source-relative; both ends move |
| `src/service.rs:16` | `observation/wake.rs` | same | source-relative; both ends move |
| `src/watchdog.rs:13` | `watchdog_tests.rs` | same | source-relative; both ends move |
| `tests/cli.rs:4` | `cli/claim.rs` | same | source-relative; both ends move |
| `tests/cli.rs:6` | `cli/close.rs` | same | source-relative; both ends move |
| `tests/cli.rs:8` | `cli/context.rs` | same | source-relative; both ends move |
| `tests/cli.rs:10` | `cli/done.rs` | same | source-relative; both ends move |
| `tests/cli.rs:12` | `cli/drop.rs` | same | source-relative; both ends move |
| `tests/cli.rs:14` | `cli/git_env.rs` | same | source-relative; both ends move |
| `tests/cli.rs:16` | `cli/herdr_fixture.rs` | same | source-relative; both ends move |
| `tests/cli.rs:18` | `cli/host_store.rs` | same | source-relative; both ends move |
| `tests/cli.rs:20` | `cli/inbox.rs` | same | source-relative; both ends move |
| `tests/cli.rs:22` | `cli/jobs.rs` | same | source-relative; both ends move |
| `tests/cli.rs:24` | `cli/launch_retry.rs` | same | source-relative; both ends move |
| `tests/cli.rs:26` | `cli/lead.rs` | same | source-relative; both ends move |
| `tests/cli.rs:28` | `cli/legacy_continue.rs` | same | source-relative; both ends move |
| `tests/cli.rs:30` | `cli/lifecycle.rs` | same | source-relative; both ends move |
| `tests/cli.rs:32` | `cli/machines.rs` | same | source-relative; both ends move |
| `tests/cli.rs:34` | `cli/mcp.rs` | same | source-relative; both ends move |
| `tests/cli.rs:36` | `cli/observation.rs` | same | source-relative; both ends move |
| `tests/cli.rs:38` | `cli/place.rs` | same | source-relative; both ends move |
| `tests/cli.rs:40` | `cli/placement.rs` | same | source-relative; both ends move |
| `tests/cli.rs:42` | `cli/preparation_retirement.rs` | same | source-relative; both ends move |
| `tests/cli.rs:44` | `cli/preservation.rs` | same | source-relative; both ends move |
| `tests/cli.rs:46` | `cli/profiles.rs` | same | source-relative; both ends move |
| `tests/cli.rs:48` | `cli/remote_diagnostics.rs` | same | source-relative; both ends move |
| `tests/cli.rs:50` | `cli/repo_open.rs` | same | source-relative; both ends move |
| `tests/cli.rs:52` | `cli/request_validity.rs` | same | source-relative; both ends move |
| `tests/cli.rs:54` | `cli/retention.rs` | same | source-relative; both ends move |
| `tests/cli.rs:56` | `cli/review.rs` | same | source-relative; both ends move |
| `tests/cli.rs:58` | `cli/review_fixes.rs` | same | source-relative; both ends move |
| `tests/cli.rs:60` | `cli/service_lanes.rs` | same | source-relative; both ends move |
| `tests/cli.rs:62` | `cli/signals.rs` | same | source-relative; both ends move |
| `tests/cli.rs:64` | `cli/stop_sweep.rs` | same | source-relative; both ends move |
| `tests/cli.rs:66` | `cli/sweep.rs` | same | source-relative; both ends move |
| `tests/cli.rs:68` | `cli/sweep_ownership.rs` | same | source-relative; both ends move |
| `tests/cli.rs:70` | `cli/transcripts.rs` | same | source-relative; both ends move |
| `tests/cli.rs:72` | `cli/transfer.rs` | same | source-relative; both ends move |
| `tests/cli.rs:74` | `cli/unit_requests.rs` | same | source-relative; both ends move |
| `tests/cli.rs:76` | `cli/unit_seeded.rs` | same | source-relative; both ends move |
| `tests/cli.rs:78` | `cli/watchdog.rs` | same | source-relative; both ends move |
| `tests/cli.rs:80` | `cli/web_state.rs` | same | source-relative; both ends move |
| `tests/cli.rs:83` | `../src/test_support.rs` | same | source-relative; both ends move |
| `tests/cli/observation.rs:6` | `observation_portal.rs` | same | source-relative; both ends move |
| `tests/cli/observation.rs:8` | `observation_sidebar.rs` | same | source-relative; both ends move |
| `tests/cli/observation.rs:200` | `../fixtures/observation/load.rs` | same | source-relative; both ends move |
| `tests/plugins.rs:8` | `../src/temporary.rs` | same | source-relative; both ends move |

**B, prefix hits that need no rewrite.** Do not rewrite these values in examples, validation cases, or temporary repositories. The two Pi source identity checks at the end of their file group do resolve files but remain inside pi/.

| At af7c6a79 | String / base before | After D1 | Reason, if needed |
|---|---|---|---|
| `pi/plan-mode.test.ts:113` | `../outside.md` | same | validation test, not repository path |
| `pi/todo/src/contracts.test.ts:95` | `../escape` | same | invalid scope |
| `pi/todo/src/source.test.ts:24` | `../../index.ts` | same | inside pi/ |
| `pi/todo/src/source.ts:18` | `../../index.ts` | same | inside pi/ |
| `src/activity.rs:1598` | `src/api/dups.rs` | same | example tool argument, not a file lookup |
| `src/facts.rs:428` | `src/api/dups.rs` | same | example tool argument, not a file lookup |
| `src/inbox.rs:1458` | `../x` | same | validation or temporary-checkout data |
| `src/launch.rs:3632` | `../escape` | same | validation or temporary-checkout data |
| `src/launch.rs:3638` | `../escape` | same | validation or temporary-checkout data |
| `src/launch.rs:3652` | `../escape` | same | validation or temporary-checkout data |
| `src/profiles.rs:37` | `../_shared/lead.md` | same | profile-relative example/test, not this repo |
| `src/profiles.rs:226` | `../_shared/lead.md` | same | profile-relative example/test, not this repo |
| `src/profiles.rs:261` | `../etc` | same | profile-relative example/test, not this repo |
| `src/repository.rs:182` | `../out` | same | validation or temporary-checkout data |
| `src/transfer.rs:1225` | `../escape` | same | validation or temporary-checkout data |
| `src/transfer.rs:1237` | `../escape` | same | validation or temporary-checkout data |
| `src/transfer/peer.rs:454` | `../escape` | same | validation or temporary-checkout data |
| `src/web/store.rs:492` | `../x` | same | validation or temporary-checkout data |
| `src/web/store.rs:497` | `../x` | same | validation or temporary-checkout data |
| `src/web_store/tests.rs:63` | `../bad` | same | validation or temporary-checkout data |
| `src/web_store/tests.rs:72` | `../bad` | same | validation or temporary-checkout data |
| `src/web_store/tests.rs:302` | `../bad` | same | validation or temporary-checkout data |
| `src/web_store/tests.rs:304` | `../bad` | same | validation or temporary-checkout data |
| `tests/cli/jobs.rs:1315` | `../escape` | same | validation or temporary-checkout data |
| `tests/cli/lead.rs:286` | `../repo` | same | validation or temporary-checkout data |
| `tests/cli/place.rs:1829` | `../caller` | same | validation or temporary-checkout data |
| `tests/cli/preparation_retirement.rs:608` | `../a` | same | validation or temporary-checkout data |
| `tests/cli/preservation.rs:1169` | `../repo` | same | validation or temporary-checkout data |
| `tests/cli/preservation.rs:1345` | `../main` | same | validation or temporary-checkout data |
| `tests/cli/repo_open.rs:208` | `../repo` | same | validation or temporary-checkout data |
| `tests/cli/unit_requests.rs:1298` | `src/` | same | serialized example scope |
| `tests/cli/unit_requests.rs:1299` | `../parent` | same | serialized invalid scope |
| `tests/cli/unit_seeded.rs:1143` | `../escape` | same | validation or temporary-checkout data |
| `tests/cli/unit_seeded.rs:2286` | `../escape` | same | validation or temporary-checkout data |
| `tests/cli/unit_seeded.rs:2308` | `../escape` | same | validation or temporary-checkout data |
| `tests/fixtures/call-lines.json:4` | `src/main.rs` | same | example tool argument, not a file lookup |

No `include_bytes!` hit, no other crate-root environment join, no import leaving pi/ for a different TS package, and no Pi read of repository `plugins/` (Q3, Q5, Q9–10). Package `exports`, `main` and `bin` keys: **none** (Q1). `plugins/dogsled/` manifest/hook paths crossing out: **none** (Q2, Q16). Codex’s `./skills/` and `./codex-mcp.json` (:11–12), its hook commands (:20,31,36,47), and Claude’s hooks/hooks.json (:8,19,24,36,47) all use the installed plugin root. The shell hooks call `dogsled` via PATH; that is not a checkout-relative binary.

## Table C — live origin branches and open PRs

Snapshot **2026-12-02 16:30:09 UTC**; cutoff **2026-11-18 16:30:09 UTC**. The requested source SHA exists, but live `origin/main` is **1c17e3ba10df6d9d67a11bf25f76d223c5e0846a**, one docs commit past it. All advertised branch heads matched local tracking refs. A/B and history counts use **af7c6a79**; C uses the requested triple-dot diff against **live origin/main**. Repeating against af7c6a79 gave identical counts for every listed branch. A positive count means a change since merge-base in the specified paths, not necessarily unpublished work or a guaranteed conflict.

| Open PR | Title | Head | Draft | Updated (UTC) | Moved files |
|---|---|---|---|---|---:|
| [#538](https://github.com/oisin-ee/dogsled/pull/538) | docs(plans): draw the app shell wireframes and record the plan approval | `docs/momokaya-wireframes` | yes | 2026-12-02 16:25:37 | 0 |
| [#532](https://github.com/oisin-ee/dogsled/pull/532) | chore(main): release 0.47.0 | `release-please--branches--main` | no | 2026-12-02 16:03:29 | 4 |

#532 changes Cargo.toml, package.json and the Claude and Codex plugin.json files. Both PR heads appear in the branch matrix; they are not counted twice.

| Branch on origin | Last commit (ISO 8601) | Author | Changed moved files |
|---|---|---|---:|
| `chore/revert-0.41.0` | 2026-11-20T12:22:10+02:00 | momo-momokaya\[bot] | 4 |
| `chore/revert-0.41.0-r2` | 2026-11-20T13:03:46+02:00 | momo-momokaya\[bot] | 4 |
| `chore/revert-0.46.0` | 2026-12-01T18:38:09+02:00 | momo-momokaya\[bot] | 4 |
| `chore/revert-0.46.0-again` | 2026-12-01T19:33:09+02:00 | momo-momokaya\[bot] | 4 |
| `chore/revert-release-0.44.0` | 2026-11-29T15:30:01+02:00 | momo-momokaya\[bot] | 4 |
| `ci-watch-gh-run` | 2026-11-19T21:01:14+02:00 | momo-momokaya\[bot] | 0 |
| `design/portal-conversation-events` | 2026-11-23T18:35:49+02:00 | momo-momokaya\[bot] | 0 |
| `docs/autonomy-brief-bundle` | 2026-11-26T23:26:12+02:00 | momo-momokaya\[bot] | 0 |
| `docs/autonomy-briefs` | 2026-11-26T23:11:36+02:00 | momo-momokaya\[bot] | 0 |
| `docs/context-footprint` | 2026-11-23T14:29:28+02:00 | momo-momokaya\[bot] | 0 |
| `docs/context-footprint-briefs` | 2026-11-23T14:32:00+02:00 | momo-momokaya\[bot] | 0 |
| `docs/momokaya-app-rev4` | 2026-12-02T17:00:36+02:00 | momo-momokaya\[bot] | 0 |
| `docs/momokaya-wireframes` | 2026-12-02T18:25:33+02:00 | momo-momokaya\[bot] | 0 |
| `docs/subagent-lifecycle-brief-1a` | 2026-12-02T18:01:25+02:00 | momo-momokaya\[bot] | 0 |
| `docs/subagent-lifecycle-plan` | 2026-12-02T17:57:37+02:00 | momo-momokaya\[bot] | 0 |
| `feat/ai-lead-names` | 2026-11-23T12:57:01+02:00 | momo-momokaya\[bot] | 5 |
| `feat/autonomy-enforce` | 2026-11-27T02:08:02+02:00 | momo-momokaya\[bot] | 13 |
| `feat/autonomy-portal` | 2026-11-27T01:31:30+02:00 | momo-momokaya\[bot] | 0 |
| `feat/autonomy-publish` | 2026-11-27T01:45:46+02:00 | momo-momokaya\[bot] | 18 |
| `feat/autonomy-store` | 2026-11-27T00:21:35+02:00 | momo-momokaya\[bot] | 7 |
| `feat/autonomy-wire-types` | 2026-11-26T23:05:38+02:00 | momo-momokaya\[bot] | 5 |
| `feat/combined-sidebar` | 2026-11-19T13:15:26+02:00 | momo-momokaya\[bot] | 1 |
| `feat/end-turn` | 2026-11-23T15:19:16+02:00 | momo-momokaya\[bot] | 26 |
| `feat/end-turn-states` | 2026-12-01T12:15:08+02:00 | momo-momokaya\[bot] | 30 |
| `feat/idle-reply-indicator` | 2026-11-20T12:44:44+02:00 | momo-momokaya\[bot] | 7 |
| `feat/metrics-failure-causes` | 2026-12-02T18:26:09+02:00 | momo-momokaya\[bot] | 9 |
| `feat/prune-one` | 2026-11-23T13:00:51+02:00 | momo-momokaya\[bot] | 4 |
| `feat/release-marker-core` | 2026-11-29T16:06:35+02:00 | momo-momokaya\[bot] | 0 |
| `feat/spawn-repository-identity` | 2026-12-02T18:21:56+02:00 | momo-momokaya\[bot] | 7 |
| `feat/topbar-actions` | 2026-11-19T14:01:58+02:00 | momo-momokaya\[bot] | 0 |
| `feat/web-gateway-entrance` | 2026-12-02T17:22:32+02:00 | momo-momokaya\[bot] | 6 |
| `fix/autonomy-unsupported-hosts` | 2026-11-27T01:52:01+02:00 | momo-momokaya\[bot] | 0 |
| `fix/ci-pinned-moon` | 2026-12-01T19:33:32+02:00 | momo-momokaya\[bot] | 0 |
| `fix/ci-rustup-first` | 2026-12-01T19:36:05+02:00 | momo-momokaya\[bot] | 0 |
| `fix/close-rerun-teardown` | 2026-11-30T10:23:55+02:00 | momo-momokaya\[bot] | 9 |
| `fix/codex-contract-budget` | 2026-12-01T18:38:35+02:00 | momo-momokaya\[bot] | 5 |
| `fix/context-fixture` | 2026-11-20T12:21:22+02:00 | momo-momokaya\[bot] | 3 |
| `fix/darwin-exiting-group` | 2026-12-01T19:59:01+02:00 | momo-momokaya\[bot] | 1 |
| `fix/decide-without-active-unit` | 2026-11-27T03:29:47+02:00 | momo-momokaya\[bot] | 7 |
| `fix/flaky-age-expiry` | 2026-11-30T15:30:17+02:00 | momo-momokaya\[bot] | 1 |
| `fix/fleet-session-tree` | 2026-11-19T21:20:04+02:00 | momo-momokaya\[bot] | 16 |
| `fix/held-not-needs-you` | 2026-11-29T15:13:47+02:00 | momo-momokaya\[bot] | 4 |
| `fix/interview-image-layout` | 2026-11-19T17:42:10+02:00 | momo-momokaya\[bot] | 0 |
| `fix/interview-single-submit` | 2026-11-20T10:57:19+02:00 | momo-momokaya\[bot] | 2 |
| `fix/keep-leads-in-sidebar` | 2026-11-30T15:28:57+02:00 | momo-momokaya\[bot] | 0 |
| `fix/legacy-unit-release` | 2026-11-30T15:09:30+02:00 | momo-momokaya\[bot] | 10 |
| `fix/live-one-detail-subscription` | 2026-11-27T13:51:00+02:00 | momo-momokaya\[bot] | 3 |
| `fix/macos-release-tests` | 2026-11-29T15:27:53+02:00 | momo-momokaya\[bot] | 2 |
| `fix/mcp-tool-list-decide` | 2026-11-27T03:09:47+02:00 | momo-momokaya\[bot] | 1 |
| `fix/model-picker-open` | 2026-11-19T16:51:55+02:00 | momo-momokaya\[bot] | 0 |
| `fix/observer-sample-race` | 2026-11-20T13:03:17+02:00 | momo-momokaya\[bot] | 1 |
| `fix/peer-link-resilience` | 2026-11-24T20:29:53+02:00 | momo-momokaya\[bot] | 1 |
| `fix/pending-worker-handoff` | 2026-12-02T13:30:08+02:00 | momo-momokaya\[bot] | 7 |
| `fix/pi-plan-tool-default` | 2026-11-19T14:16:07+02:00 | momo-momokaya\[bot] | 5 |
| `fix/portal-sidebar-identities` | 2026-11-20T17:28:19+02:00 | momo-momokaya\[bot] | 8 |
| `fix/portal-top-left-actions` | 2026-11-20T11:01:49+02:00 | momo-momokaya\[bot] | 0 |
| `fix/precommit-lint-stage` | 2026-11-20T12:40:51+02:00 | momo-momokaya\[bot] | 2 |
| `fix/preflight-skip-ignored` | 2026-11-20T11:50:09+02:00 | momo-momokaya\[bot] | 12 |
| `fix/recover-0400` | 2026-11-19T20:56:04+02:00 | momo-momokaya\[bot] | 5 |
| `fix/release-0.45.1-clippy` | 2026-11-30T17:24:20+02:00 | momo-momokaya\[bot] | 4 |
| `fix/release-ci-fail-fast` | 2026-11-19T20:52:41+02:00 | momo-momokaya\[bot] | 0 |
| `fix/release-finished-holds` | 2026-11-29T15:19:26+02:00 | momo-momokaya\[bot] | 4 |
| `fix/remove-answer-button` | 2026-12-02T17:55:06+02:00 | momo-momokaya\[bot] | 0 |
| `fix/rerun-failed-teardown` | 2026-11-20T12:16:20+02:00 | momo-momokaya\[bot] | 10 |
| `fix/routed-lead-validity` | 2026-11-30T15:59:55+02:00 | momo-momokaya\[bot] | 3 |
| `fix/serve-memory-growth` | 2026-12-02T12:34:38+02:00 | momo-momokaya\[bot] | 3 |
| `fix/settle-cleanup-evidence` | 2026-12-02T12:42:39+02:00 | momo-momokaya\[bot] | 17 |
| `fix/status-concise` | 2026-11-30T16:05:02+02:00 | momo-momokaya\[bot] | 6 |
| `fix/stop-uncertain-job` | 2026-11-27T15:19:15+02:00 | momo-momokaya\[bot] | 2 |
| `fix/store-additive-revisions` | 2026-11-29T18:08:54+02:00 | momo-momokaya\[bot] | 3 |
| `fix/subagent-turn-time` | 2026-11-20T17:19:35+02:00 | momo-momokaya\[bot] | 9 |
| `perf/host-channel` | 2026-11-29T15:32:05+02:00 | momo-momokaya\[bot] | 11 |
| `perf/lead-requests` | 2026-11-27T14:15:05+02:00 | momo-momokaya\[bot] | 10 |
| `plan/end-turn-states` | 2026-12-01T10:52:29+02:00 | momo-momokaya\[bot] | 0 |
| `plan/portal-snappy-progress` | 2026-11-27T15:08:38+02:00 | momo-momokaya\[bot] | 0 |
| `release-please--branches--main` | 2026-12-02T16:03:26Z | github-actions\[bot] | 4 |
| `test/model-picker-scroll` | 2026-11-19T17:38:24+02:00 | momo-momokaya\[bot] | 0 |

### Historical mentions — count, don’t migrate

Occurrences, **not lines or files**. Q19 counts root-token spellings, including `./`, excluding nested suffixes such as `web/src/` and `packages/oisinpi/package.json`. These are textual mentions across tracked text formats, not a count of valid Markdown links or distinct obsolete files. For Cargo.toml this counts the spelling, not just mentions of its displaced package section.

| Old path | docs/ | plans/ | Combined |
|---|---:|---:|---:|
| src/ | 148 | 2360 | 2508 |
| tests/ | 7 | 319 | 326 |
| build.rs | 0 | 7 | 7 |
| Cargo.toml | 1 | 45 | 46 |
| pi/ | 46 | 365 | 411 |
| package.json | 1 | 24 | 25 |
| plugins/dogsled | 7 | 24 | 31 |

## Commands

Run at the repository root. Q0–Q29 are the shell invocations (Q29 abbreviates its repeated anchor list), including confirmation passes. Q22 was an over-escaped path recognizer; Q23 corrected it and is the one used. One attempted group grep was rejected by the shell parser before execution; Q6 is its successful replacement. No fetch was necessary.

```bash
git rev-parse HEAD origin/main; git cat-file -t af7c6a79194c7f8b6e8f0f4e98a32975126dbf03; git ls-remote --heads origin; date -u; gh pr list --state open --json number,title,headRefName,isDraft,updatedAt

# Q0
R=af7c6a79; git ls-tree --name-only $R; git ls-tree -r --name-only $R -- .github .moon scripts plugin .agents .claude-plugin pi plugins packages; git grep -n -E 'D1|apps/dogsled|packages/pi-dogsled' $R -- plans/momokaya-app.md

# Q1
R=af7c6a79; for f in Cargo.toml moon.yml $(git ls-tree -r --name-only $R -- .moon) dist-workspace.toml release-please-config.json .release-please-manifest.json tsconfig.json tsconfig.base.json pnpm-workspace.yaml .prototools dogsled.toml rustfmt.toml clippy.toml .gitignore .oxlintrc.json .agents/plugins/marketplace.json .claude-plugin/marketplace.json herdr-plugin.toml build.rs package.json pi/todo/moon.yml pi/todo/tsconfig.json; do echo ===$f; git show $R:$f | nl -ba; done

# Q2
R=af7c6a79; git show $R:plans/momokaya-app.md | nl -ba | awk 'NR>=258&&NR<=275'; for g in .github scripts plugin plugins/dogsled; do echo ===$g; git grep -nEI 'Cargo|cargo |target/|(^|[^[:alnum:]_-])(src/|tests/|pi/|build\.rs|package\.json|plugins/)|pnpm|npm |working-directory|pushd |cd |(ROOT|root|dirname)|\.\./' $R -- "$g"; done

# Q3
R=af7c6a79; for g in src tests; do for p in 'include_(str|bytes)!|(^|[^a-z])include!|#\[(path|folder) *=' 'CARGO_MANIFEST_DIR' '"(\.\./|web/|crates/|plugins/|pi/|tests/|src/)' ; do echo ===$g:$p; git grep -nEI "$p" $R -- "$g"; done; done

# Q4
R=af7c6a79; for f in tests/plugins.rs .github/workflows/publish-npm.yml scripts/release-prepare.sh scripts/test-shard.sh; do echo ===$f; git show $R:$f | nl -ba; done

# Q5
R=af7c6a79; for p in '\.\./|plugins/|CARGO_MANIFEST_DIR' 'cwd\(|import\.meta|readFile(Sync)?\(|__dirname|join\(|resolve\(' ; do git grep -nEI "$p" $R -- pi | grep -vE 'CHANGELOG.md|=> (Promise\.)?resolve\(|\.join\("( |,|\\n|;|)"\)' ; done

# Q6
R=af7c6a79; for g in README.md DESIGN.md PRODUCT.md .impeccable .config assets tsconfig.base.json Cargo.lock .npmrc rust-toolchain.toml; do echo ===$g; git grep -nEI '(^|[^[:alnum:]_-])(pi/|plugins/dogsled|build[.]rs|src/|tests/|package[.]json|Cargo[.]toml)|cargo (run|test|build|install)|pnpm (pack|run|test)' $R -- "$g" | cut -c1-700; done; for g in portal-types crates web packages; do echo ===$g; git grep -nEI 'include_(str|bytes)!|#\[(path|folder) *=|CARGO_MANIFEST_DIR|[.][.]/(pi|src|tests|plugins|Cargo[.]toml|package[.]json)|dogsled *=.*path|(^|[^[:alnum:]_./-])(pi/(todo|index)|plugins/dogsled|build[.]rs)|"src/[^" ]*[.]rs' $R -- "$g" ':!**/CHANGELOG.md' | cut -c1-600; done; git grep -nE '^  [.]:|link:|file:|/pi/|/plugins/dogsled' $R -- pnpm-lock.yaml | cut -c1-300

# Q7
R=af7c6a79; for g in crates portal-types web packages; do echo ===$g; git grep -nEI 'path *=|"extends"|"include"|new URL\("[.][.]/|[/]pi/|/plugins/dogsled|include_(str|bytes)!|CARGO_MANIFEST_DIR' $R -- "$g" ':!**/CHANGELOG.md' | cut -c1-400; done

# Q8
python3 - <<'PY'
import subprocess as s,datetime as dt,json
G=lambda *a:s.check_output(['git',*a],text=True).strip()
now=dt.datetime.now(dt.timezone.utc); cutoff=int((now-dt.timedelta(days=14)).timestamp()); print(now,cutoff)
remote={r.removeprefix('refs/heads/'):sha for sha,r in (x.split() for x in G('ls-remote','--heads','origin').splitlines())}
local={r:sha for r,sha in (x.split() for x in G('for-each-ref','--format=%(refname:strip=3) %(objectname)','refs/remotes/origin').splitlines()) if r!='HEAD'};print('mismatches:',[(r,remote.get(r),local.get(r)) for r in sorted(set(remote)|set(local)) if remote.get(r)!=local.get(r)])
prs=json.loads(s.check_output(['gh','pr','list','--state','open','--limit','1000','--json','number,title,headRefName,isDraft,updatedAt']));print('prs:',prs); names={x['headRefName'] for x in prs}
for r,sha in sorted(remote.items()):
 ts,date,who=G('show','-s','--format=%ct%x09%cI%x09%an',sha).split('	'); active=int(ts)>=cutoff
 bases=['origin/main','af7c6a79']; unmatched=[s.run(['git','merge-base','--is-ancestor',sha,b]).returncode==1 for b in bases]
 if (active and any(unmatched)) or r in names:
  counts=[len(G('diff','--name-only',b+'...'+sha,'--','src','tests','build.rs','Cargo.toml','pi','package.json','plugins/dogsled').splitlines()) for b in bases]; print('	'.join(map(str,[r,date,who,*counts,*unmatched])))
PY

# Q9
R=af7c6a79; git show $R:.github/workflows/ci.yml | nl -ba; git show $R:pnpm-lock.yaml | nl -ba | awk 'NR<13 || (NR>=188&&NR<=245)'; git show $R:README.md | nl -ba | awk 'NR>=948&&NR<=994'; git show $R:pi/index.test.ts | nl -ba | awk 'NR>=730&&NR<=756'; git ls-tree -r $R | grep '^120000'; for g in src tests pi; do echo ===$g; git grep -nEI 'plugins/dogsled|package[.]json|Cargo[.]toml|herdr-plugin[.]toml|[.]join("(src|tests|plugins|pi|web|crates|assets|docs|scripts|target)")|fixtures/|CARGO_WORKSPACE_DIR' $R -- "$g" ':!**/CHANGELOG.md' | cut -c1-370; done

# Q10
R=af7c6a79; for g in src tests pi; do echo ===$g; git grep -nEI 'plugins/|/skills/|[.]claude-plugin|[.]codex-plugin|/pi/|pi/(index|todo)|/tests/|/src/|file!\(|include_dir!|CARGO_PKG_|"target/|"(assets|scripts|docs|plugin)/' $R -- "$g" ':!**/CHANGELOG.md' | grep -vE '../crates/todo-core/tests/fixtures|include_str!|#\[path =|/api/' | cut -c1-380; done

# Q11
R=af7c6a79; for d in docs plans; do for p in src/ tests/ 'build[.]rs\b' 'Cargo[.]toml\b' pi/ 'package[.]json\b' 'plugins/dogsled\b'; do n=$(git grep -hI -oP "(?<![[:alnum:]_./-])$p" $R -- "$d" | wc -l); echo "$d $p $n"; done; done; git show $R:tests/fixtures/observation/load.rs | nl -ba; git show $R:web/Dioxus.toml | nl -ba; git show $R:rust-toolchain.toml | nl -ba; git grep -nEI '^[[:space:]]*(path|source) *= *"(file:|path|[.]/|[.][.]/)|\[\[test|^build *=|^include *=|^exclude *=' $R -- Cargo.lock Cargo.toml

# Q12
gh api repos/axodotdev/cargo-dist/git/trees/v0.32.0 --jq '.sha'; gh api 'repos/axodotdev/cargo-dist/git/trees/v0.32.0?recursive=1' --jq '.tree[].path' | grep -E 'config.*(ref|artifact|archive|build|mod[.]rs)|workspace.*[.]md|announce.*[.]md'

# Q13
for f in book/src/workspaces/structure.md cargo-dist/src/config/mod.rs cargo-dist/src/config/v1/artifacts/archives.rs; do echo ===$f; gh api -H 'Accept: application/vnd.github.raw+json' "repos/axodotdev/cargo-dist/contents/$f?ref=v0.32.0" | grep -niE -C2 'cargo:|relative to|make_absolute|include:|workspace root'; done

# Q14
gh api 'repos/axodotdev/cargo-dist/git/trees/v0.32.0?recursive=1' --jq '.tree[].path' | grep -E 'v0|layer|gather|config/v1/mod.rs|generic.rs|cargo.rs|config.md' | grep -v -E 'changelog|snapshot|book/src/changelog' | head -120; git show af7c6a79:pi/todo/src/import-fixture.ts | nl -ba | head -100; git grep -nEI 'fixtures|git rev-parse|show-toplevel|repositoryRoot|workspaceRoot|process[.]cwd|vitest|node_modules' af7c6a79 -- pi/todo/src/import-fixture.ts pi/todo/moon.yml packages/*/moon.yml .npmrc .github/workflows/release-please.yml

# Q15
for f in cargo-dist/src/config/v0.rs cargo-dist/src/config/v1/mod.rs book/src/reference/config.md; do echo ===$f; gh api -H 'Accept: application/vnd.github.raw+json' "repos/axodotdev/cargo-dist/contents/$f?ref=v0.32.0" | grep -niE -C3 'make_(paths_)?absolute|relative to the Cargo.toml|include.*(make_|absolut)|absolut.*include|workspace.*relative|^###? .?include.?' | head -100; done; git show af7c6a79:web/Cargo.toml | nl -ba; git show af7c6a79:.npmrc | nl -ba; git show af7c6a79:pi/todo/README.md | nl -ba | grep -E '[.][.]/|pi/|crates/|tests/'

# Q16
for f in cargo-dist/src/config/v1/layer.rs cargo-dist/src/config/v1/mod.rs cargo-dist/src/config/v0.rs; do echo ===$f; gh api -H 'Accept: application/vnd.github.raw+json' "repos/axodotdev/cargo-dist/contents/$f?ref=v0.32.0" | grep -niE -C3 'make_relative|relative_to|absoluti|rewrite.*path|base_path|base.join|include.*iter_mut|for .* in .*include' | head -135; done; R=af7c6a79; for g in plugins/dogsled/.claude-plugin plugins/dogsled/.codex-plugin plugins/dogsled/hooks plugins/dogsled/.mcp.json plugins/dogsled/codex-mcp.json; do git grep -nEI '[/]|^exec|"command"|"skills"|"mcpServers"' $R -- "$g" | cut -c1-370; done; git show $R:Cargo.lock | grep -nE '^name = "dogsled"|source = "path'

# Q17
R=af7c6a79; git grep -nEI 'git:|pi install|--plugin-dir|/tree/|pnpm|[.]/(src|tests|pi|plugins)|^cd |cargo install|target/release' $R -- README.md | cut -c1-480; for f in $(git ls-tree -r --name-only $R -- packages | grep -E '/(package[.]json|moon[.]yml)$'); do echo ===$f; git show $R:$f | nl -ba | grep -E 'node_modules|src/|workspaceRoot|command:|/Cargo[.]toml|[.][.]/|devDependencies|oxfmt|vitest|typescript'; done; git grep -nEI '[(][.][.]/|^ *\[.*\]: [.]|`[.][.]/' $R -- pi/todo/README.md plugins/dogsled/skills || :; for f in src/done.rs src/mcp.rs tests/fixtures/call-lines.json tests/fixtures/repository-identity.json src/loss.rs src/sidebar/palette.rs; do printf '%s: ' "$f"; git cat-file -t "$R:$f"; done; git ls-tree -r --name-only $R -- web portal-types crates | grep -E 'Cargo.toml|moon.yml|Dioxus.toml'

# Q18
R=af7c6a79; for g in web/src portal-types crates packages; do git grep -nEI '(^|[^[:alnum:]_./-])((src|tests)/|pi/|package[.]json|build[.]rs|Cargo[.]toml)|[.][.]/|plugins/dogsled' $R -- "$g" ':!**/CHANGELOG.md' | grep -vE '(src/\*|^[^:]*:[^:]*:([0-9]+): *(//|#|"?src/|/>))' | cut -c1-400; done

# Q19
R=af7c6a79; for d in docs plans; do for p in src/ tests/ 'build[.]rs\b' 'Cargo[.]toml\b' pi/ 'package[.]json\b' 'plugins/dogsled\b'; do n=$(git grep -hI -oP "(?<![[:alnum:]_./-])(?:[.]/)?$p" $R -- "$d" | wc -l); echo "$d $p $n"; done; done; git show $R:src/web/assets.rs | nl -ba | awk 'NR<=70'; git show $R:Cargo.toml | nl -ba | grep -E '^ *[0-9]+[[:space:]]+(version|build|exclude|include|readme|resolver|default-members|\[\[|members|[a-z-]+ = \{ path)'; git show $R:.github/build-setup.yml | nl -ba; git grep -nEI '^(run| *run| *command): *.*(cargo|dist|dx|pnpm|npm|moon)|for directory in|./plugins/dogsled' $R -- .github | cut -c1-300; git merge-base --is-ancestor $R origin/main; git log --oneline $R..origin/main

# Q20
cutoff=1795018971; git for-each-ref --no-merged=origin/main --format='%(refname:strip=3) %(committerdate:unix)' refs/remotes/origin | while read -r b ts; do if test "$ts" -ge "$cutoff"; then printf '%s ' "$b"; git diff --name-only "origin/main...origin/$b" -- src tests build.rs Cargo.toml pi package.json plugins/dogsled | wc -l; elif git rev-list --max-count=1 --since-as-filter="@$cutoff" "origin/main..origin/$b" | grep -q .; then echo "recent non-tip $b"; fi; done; gh pr list --state open --json number,title,headRefName,isDraft,updatedAt

# Q21
R=af7c6a79; git grep -nEI 'maxLength|.len() >|MAX_|truncate' $R -- pi/end-turn.ts src/done.rs src/inbox.rs | head -60; git grep -nEI 'pi/(todo|index)|(^|[^[:alnum:]_./-])src/|tests/' $R -- .impeccable/surfaces '.impeccable/*.md' | cut -c1-350; git grep -nE '\./node_modules|/node_modules/|WORKSPACE_ROOT|/package[.]json|pi/todo' $R -- .moon .github .config .gitignore .oxlintrc.json moon.yml | cut -c1-420; git grep -nEI '(docs|plans|scripts|plugin|assets|target)/[^}]' $R -- src tests | grep -vE 'fixtures/|/api/|[[:space:]]//|https?://' | cut -c1-350 | head -120

# Q22
python3 - <<'PY'
import re,subprocess as s
r='af7c6a79'; names=set(s.check_output(['git','ls-tree','-r','--name-only',r],text=True).splitlines()); pat=r'(?<![w/.-])(?:./)?((?:src|tests|pi|plugins/dogsled)/[w./-]+|Cargo.toml|package.json|build.rs)(?![w.-])'
for group in ['src','tests','pi','plugins/dogsled','README.md','PRODUCT.md','DESIGN.md','web','crates','portal-types','packages','.impeccable/surfaces']:
 t=s.run(['git','grep','-nI','-P',pat,r,'--',group,':!**/CHANGELOG.md'],capture_output=True,text=True)
 for l in t.stdout.splitlines():
  _,f,n,v=l.split(':',3); xs=[a.rstrip('.') for a in re.findall(pat,v)]; ys=[a for a in xs if a in names];
  if ys: print(f'{f}:{n}',ys)
PY

# Q23
python3 - <<'PY'
import re,subprocess as s
r='af7c6a79'; names=set(s.check_output(['git','ls-tree','-r','--name-only',r],text=True).splitlines()); pat=r'(?<![a-zA-Z0-9_./-])(?:[.]/)?((?:src|tests|pi|plugins/dogsled)/[a-zA-Z0-9_./-]+|Cargo[.]toml|package[.]json|build[.]rs)(?![a-zA-Z0-9_.-])'
for group in ['src','tests','pi','plugins/dogsled','README.md','PRODUCT.md','DESIGN.md','web','crates','portal-types','packages','.impeccable/surfaces']:
 t=s.run(['git','grep','-nI','-P',pat,r,'--',group,':!**/CHANGELOG.md'],capture_output=True,text=True)
 for l in t.stdout.splitlines():
  _,f,n,v=l.split(':',3); xs=[a.rstrip('.') for a in re.findall(pat,v)]; ys=[a for a in xs if a in names];
  if ys: print(f'{f}:{n}',ys)
PY

# Q24
R=af7c6a79; git grep -n -C2 -e 'src/done.rs' -e 'src/activity.rs' -e 'pi/unit-protocol.ts' $R -- tests/cli.rs pi/activity.ts src/checkout.rs; git grep -n -e 'web/public' $R -- src tests build.rs; git grep -nEI 'file!\(|[.][.]/|plugins/dogsled' $R -- .config .impeccable/surfaces web/Dioxus.toml portal-types/Cargo.toml || :; git show $R:plans/momokaya-app.md | nl -ba | awk 'NR>=91&&NR<=100'

# Q25
for f in cargo-dist/src/config/mod.rs cargo-dist/src/tasks.rs cargo-dist/src/lib.rs; do gh api -H 'Accept: application/vnd.github.raw+json' "repos/axodotdev/cargo-dist/contents/$f?ref=v0.32.0" | grep -n -C2 'make_relative_to'; done; R=af7c6a79; git grep -nE 'node_modules|pnpm' $R -- tsconfig.json tsconfig.base.json .github/build-setup.yml packages/pi-tiers/package.json packages/pi-guardrails/package.json packages/pi-prewalk/package.json | cut -c1-350; git grep -nE 'vite|oxfmt|oxlint|typescript|node_modules' $R -- .moon/tasks/javascript.yml packages/pi-guardrails/moon.yml tsconfig.json .gitignore moon.yml | cut -c1-350

# Q26
# Exact repeat of Q8 for the final live snapshot.

# Q27
git rev-parse HEAD origin/main; git ls-remote --heads origin main docs/momokaya-wireframes; R=af7c6a79; git show $R:clippy.toml | nl -ba; git show $R:pi/unit-contract.test.ts | nl -ba | awk 'NR>=18&&NR<=32'; git grep -n -F 'src/' $R -- src tests | grep -E '"src/|\\"src/' | cut -c1-400

# Q28
for f in cargo-dist/src/config/mod.rs cargo-dist/src/tasks.rs cargo-dist/src/lib.rs; do echo "$f"; gh api -H 'Accept: application/vnd.github.raw+json' "repos/axodotdev/cargo-dist/contents/$f?ref=v0.32.0" | grep -n -C2 'workspace_metadata.make_relative_to'; done; git diff --name-only origin/main...origin/release-please--branches--main -- src tests build.rs Cargo.toml pi package.json plugins/dogsled; git rev-parse --is-shallow-repository; git grep -nEI 'plugins/dogsled|build[.]rs|Cargo[.]toml|package[.]json|[.][.]/|pnpm|[.]/(src|pi|tests)|"(pi|src|tests)/' af7c6a79 -- .github/workflows/advance-release-branch.yml .github/workflows/release-please.yml plugin/services || :

# Q29
python3 - <<'PY'
import subprocess as s
from collections import defaultdict
by=defaultdict(list)
for loc in '''<space-separated file:line anchors from the tables above>'''.split():
 f,ns=loc.rsplit(':',1); by[f].extend(map(int,ns.split('–')))
for f,ns in by.items():
 lines=s.check_output(['git','show','af7c6a79:'+f]).splitlines(); assert min(ns)>0 and max(ns)<=len(lines),f
print(len(by),'files with valid line anchors')
PY
```

## Gaps and boundaries

No checkout, edits, commit, builds, tests, installs, pack, dist plan, CI runs, or agents. The post-move paths are derived, not exercised. I did not search untracked files, generated directories, installed plugin caches, external consumer repos, or binary contents. Changelogs, mock transcripts, API routes, arbitrary caller paths and generic prose are not checkout dependencies; docs/ and plans/ were counted, not audited for repairs. I did not inspect local-only writer branches, worktrees, private work on other hosts, or owner intent. C is the requested origin/PR inventory, **not** clearance to start D1. Re-run C at the gate; two new qualifying branches appeared during this audit.

