# Release worker units that finished before provider release markers

## Problem

`dogsled status` reports about 118 permanent holds with the reason "awaiting origin reference release: missing provider release certificate" or "missing ordinary release certificate".

- Each hold is a seeded worker unit. Its admission has terminal evidence ("returned" or "stopped") but no `unit_release_certificate`.
- Provider release markers (#479, #481, #484, shipped in 0.45.0) are written only when a binding is cleared *after* the update.
- By design, `todo-core` does not invent markers for older snapshots.
- `work::expire_admission` waits for `references_released`, so these admissions, validities and holds never expire.
- Evidence: a scratch `work::settlements` run over a copy of the Mac store at `492f960` found 92 records with `PROVIDER_RELEASE_MISSING` and 26 with "missing ordinary release certificate". Most are owned by live lead panes such as `w1D1:p1`.

## Rule (unchanged authority)

Only the provider can certify that it no longer binds a unit to an execution.

- The provider's own todo state is that proof.
- If the unit named by `binding.contract` exists in the provider's list, and its current binding is not this exact binding, then the provider has relinquished it. Its current binding may be absent or may be a different execution.
- Dogsled never infers release from terminal evidence, age, or an absent owner.

## Units

1. **todo-core: adopt a past release** (`crates/todo-core/src/release.rs`, `crates/todo-wasm/src/lib.rs`).
   - Add `adopt_release(state, binding) -> Result<bool>`.
   - It finds the unit by `binding.contract` and refuses an unknown unit.
   - It returns `false` and changes nothing when the unit still holds this binding.
   - Otherwise it records one marker through the existing `record`, with the disposition taken from the unit's state: done → Done, dropped → Dropped, otherwise Returned. A replay of the same marker records nothing.
   - Tests: still bound, cleared, rebound to another execution, unknown unit, replay.
2. **dogsled: list bindings awaiting provider release** (`src/unit_request.rs`, `src/cli.rs`, `docs/unit-requests.md`).
   - Add a read-only `dogsled unit awaiting-release`. Like `unit settlements`, it names the owner by `HERDR_PANE_ID`.
   - It returns the committed `TaskBinding`s of the owner's admissions that have no saved release certificate.
   - CLI test `awaiting_release_lists_committed_bindings_until_a_release_is_saved` in `tests/cli/unit_seeded.rs`.
3. **Pi bridge: backfill once per start** (`pi/unit-bridge.ts`, `pi/todo/src/`).
   - Session start must claim the inbox before any owner query. So the bridge asks once per start, after its first settlement drain (the owner refresh), not in `session_start`.
   - It calls `adoptRelease` for each binding of its own session, then runs the existing `release` pass.
   - Older `dogsled` without the command: skip silently. Other failures are reported as "Dogsled unit release pending".
   - Bridge test: only this session's bindings are adopted, once per start, and a new start asks again.

## What stays held

- Units of lead sessions that no longer run. Without a provider there is no proof, so those holds stay until a lead with that session starts again.
- The display of such holds is a separate change. `dogsled status` printing 2,724 lines is its own fix.

## Acceptance

- `cargo test -p todo-core`, `cargo test --bin dogsled unit_request`, `cargo test --test cli unit`, and the bridge tests all pass.
- After install, restarting lead `fix-dog-sled-performance-jank` releases its old units: its `PROVIDER_RELEASE_MISSING` count on the Mac goes to 0, and `expire_admission` can then age the records out.
