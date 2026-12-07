# Unit P2-A1a: exact mark and owner-close checks in the host store

**Outcome.** The host store answers four exact questions about this host's own records, each with one indexed read: three about handoff marks and one about a pending owner close. Nothing calls them yet.

**Cause.** Three lanes decide from a bulk list that a later unit will shorten (see `../p2-evidence-inventory.md`). `apps/dogsled/src/sweep.rs` line 463 asks whether any mark with a session exists on a pane. `observation/peers.rs` line 353 (`mark_matches`) asks whether a mark belongs to an item. `lifecycle.rs` lines 423 to 433 ask for a native `done` mark with a saved reply. `sweep.rs` lines 440 to 507 read a pending owner close from the hold report. The store has no read for any of them. Design: decisions `r-1796429300756-98864-46` and `r-1796643365943-98864-64`.

**Edits.** All in `apps/dogsled/src/host_store.rs`, beside `history_marks` and `history_mark` (line 2743). Each function takes a `&Transaction` and reads only rows of `MARKS_OWNER` (line 2740) or of the local operations owner. None reads `host_peer_handoffs`.

1. `mark_with_session_on_pane(tx, pane) -> Result<bool>`: true when a row of `host_marks_entries` has that pane and a non-null `session`. This is the predicate of `sweep.rs` line 463.
2. `mark_for_item(tx, pane, item_id) -> Result<Option<Mark>>`: a row whose `item` equals `item_id`, on any pane; else a row on `pane` whose `item` is NULL. This is `mark_matches`. If more than one row matches, return an error that names the count; do not choose one.
3. `native_done_mark(tx, pane, item_id) -> Result<Option<Mark>>`: a row on `pane` whose `item` is NULL or equals `item_id`, with `native_done` set and a saved reply. This is `lifecycle.rs` lines 423 to 433.
4. `pending_owner_close(tx, pane, item_id) -> Result<Option<String>>`: the ID of a row of `host_operations_entries` (schema at line 606) on `expectation_pane` with `expectation_mode = 'owner'` and a stage other than `finished`. Select by pane with the index `host_operation_pane` (line 648), decode each row with the existing operation decoder, and match `expectation.request.item`; use `expectation.launch` only when the operation has no request. A row that does not decode is an error, not a miss.
5. Decode marks with `mark_row`. A NULL `session` or `item` in a key is SQL NULL, never a wildcard. Mark each new function `expect(dead_code)` with the reason `the first caller is added in P2-A2`.

Add no index and no schema or revision change. Do not change `sweep.rs`, `lifecycle.rs`, `observation/`, or `holds.rs`.

**Paths.** Owned: `apps/dogsled/src/host_store.rs`, `apps/dogsled/src/host_store/tests.rs`. Read: `apps/dogsled/src/`.

**Tests.** In `host_store/tests.rs`, on a real temporary store (`Ledger::temporary()`, line 11), named `p2_a1_…`:

1. A mark with a session on the pane is found; a mark without a session, and a mark with a session on another pane, are not.
2. `mark_for_item`: found by item ID on another pane; found by a NULL item on the same pane; an unrelated item is not found; two matches are an error.
3. `native_done_mark`: a sealed mark without `native_done`, and a `native_done` mark without a reply, are not found.
4. `pending_owner_close`: an unfinished owner close is found by request item and, without a request, by launch; a finished one, a stopped-orphan one, and one for another item are not.
5. With no store file, each function's caller gets an error from `store::history`, and the file is still absent.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- p2_a1_ host_store` passes at your head, and at least 8 `p2_a1_` tests run.

**Publication.** One commit on `feat/p2-a1a-exact-marks` with the title `feat(host-store): answer exact mark and owner-close checks`. Push, and open a draft pull request against `main`. Its body shows the `EXPLAIN QUERY PLAN` output of each new query. Do not merge. Do not start agents.

**Checks.** Do not run `cargo test`, `cargo build`, a web build, or the binary. Commit through the intact pre-commit hook. Its first Clippy run in a new worktree compiles every dependency and takes over 15 minutes, so run the commit as a `dogsled run` job from the start.

**Finish.** Reply with the branch, the head SHA, the PR URL, the changed paths, the test names (prefix `p2_a1_`), and anything unverified. If a fact in this brief does not match the code, or a check cannot be made without reading a whole table, stop and reply `blocked` with the file and line. Do not replace an exact check with a scan.

**Base.** `origin/main` at the commit that contains this brief; the source of the owned files is that of `c2f1e37655a3e6c27f5597092615f1993ee35f66`.
