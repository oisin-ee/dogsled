# Unit P1a: read retained history from the store in pages

**Outcome.** `observation::history::read` returns a page, or one exact record, of items, tickets, jobs, handoff marks, lead members, and lead receipts from this host's `state.db`, read-only and bounded in bytes. No caller uses it yet.

**Cause.** `serve` loads every item and ticket on each pass (`apps/dogsled/src/observation/collect.rs`, lines 69 to 76) and every job on each sample (`node.rs`, lines 404 to 409), because no reader can get one page or one record. This unit adds that read. It removes nothing from the publication. Design: decision `r-1796406655798-98864-31`.

**Edits.** Paths are under `apps/dogsled/src/`.

1. `store.rs`: remove `#[cfg(debug_assertions)]` from `open_read_only` (line 277). Add `pub(crate) fn history<T>(ledger, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T>`: it opens with `open_read_only` and runs `f` in one deferred transaction. It must not create the file or its directory, and must not upgrade a store. Leave `read_only` (line 302) and `read` (line 250) as they are.
2. Add one keyset reader beside each row decoder. Each takes `after` (the last key returned, or none) and a row limit, uses `WHERE key > ? ORDER BY key LIMIT ?`, and returns stored rows whether the work is open or ended:
   - `tables.rs`: items and tickets by `id` (unique, lines 36 and 63), decoded with `item_row` and `ticket_row`. Exact reads reuse `item`, `ticket`, and `ticket_by_request`.
   - `job_store.rs`: jobs by `id`, decoded with `job_row` (line 261). The exact read reuses `load` (line 187).
   - `host_store.rs`: marks of the owner key that `marks_rows` (line 3724) reads, ordered as the index `host_marks_identity` (line 497): `pane`, `ifnull(item,'')`, `ifnull(session,'')`. Factor the row decoder out of `load_marks_entries` (line 2725). Never read `host_peer_handoffs`. `position` and `row_key` are not keys.
   - `lead_history.rs`: members by the primary key `(item_id, kind)` (line 31); for one lead, by the index `lead_members_team` (line 33). Reuse `load` (line 80). Derive `Serialize` for `Member`.
   - `lead_receipts.rs`: receipts by the primary key `(lead_id, repository, number)` (line 25). Factor the decoder out of `list` (line 185). Do not call `refresh`.
3. New file `observation/history.rs`, registered in `observation.rs` (after line 9). It defines, all `Serialize` and `Deserialize`: `Kind` (the six kinds); `Key` (`Id`, `Request` for a ticket by request ID, `Mark { pane, item, session }`, `Member { item_id, kind }`, `Receipt { lead_id, repository, number }`); `Scope` (`All`, `Lead(id)`, `Unattributed` for members without a lead, `Pane(id)` for marks); `Query` (`Page { kind, scope, after: Option<Cursor>, max_bytes }`, `Exact { kind, key }`); `Row { key, value: Option<serde_json::Value> }`; `Reply` (`Page { rows, next: Option<Cursor> }`, `Found(Row)`, `NotFound`); `Failure` (`Unavailable(String)`, `InvalidCursor`, `TooLarge`); and `pub(crate) fn read(ledger: &Ledger, query: &Query) -> Result<Reply, Failure>`.
4. Rules of `read`: one `store::history` transaction for each call. `Cursor` holds a version, the kind, the scope, and the last key; a cursor for another kind or scope is `InvalidCursor`. A page holds rows until their encoded JSON reaches `min(max_bytes, PAGE_LIMIT_BYTES)`, with `PAGE_LIMIT_BYTES` of 512 KiB. A row that alone is over the budget is returned with `value: None`, and the page moves on. `next` is set only when a later row exists. Every error from `store::history` is `Unavailable`; only a query that ran can return an empty page or `NotFound`. An exact value over 8 MiB is `TooLarge`.

Add no index, no schema or revision change, and no caller. Do not change `ipc.rs`, `peer_channel.rs`, the collectors, or the projections.

**Paths.** Owned: `apps/dogsled/src/store.rs`, `tables.rs`, `job_store.rs`, `host_store.rs`, `lead_history.rs`, `lead_receipts.rs`, `observation.rs`, `observation/history.rs`. Read: `apps/dogsled/src/`.

**Tests.** In `observation/history.rs`, on a real temporary store (`Ledger::temporary()`), each named `history_…`:

1. For each of the six kinds: seed rows with equal and null timestamps, page with a small `max_bytes`, and assert that the joined keys equal the seeded keys, each once, and that the last page has no `next`.
2. Each page's encoded size is at most the budget, and a row over the budget arrives as a key with no value, followed by the next ordinary row.
3. Exact reads: found, `NotFound`, a ticket by request ID, a mark with a null item and session, a member whose `item_id` exists under both kinds.
4. A cursor of another kind or scope is `InvalidCursor`.
5. With no `state.db`, `read` returns `Unavailable`, and the file and directory are still absent.
6. A page read changes no row: `total_changes` is 0 and the store revision is the same.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- history_ tables job_store host_store lead_history lead_receipts store::` passes at your head, and at least 10 `history_` tests run.

**Publication.** One commit on `feat/history-reads` with the title `feat(observation): read retained history from the store in pages`. Push, and open a draft pull request against `main`. Its body holds a research note: the question; the `rusqlite` version from `Cargo.lock`; how the repository solves nearby reads (`tables::ticket_by_request`, `store::open_read_only`); the decision; the rejected choices (`OFFSET` paging, a transaction held across pages, a new index); and the open risks. Do not merge. Do not start agents.

**Checks.** Do not run `cargo test`, `cargo build`, a web build, or the binary. Commit through the intact pre-commit hook. Its first Clippy run in a new worktree compiles every dependency and takes over 15 minutes, so run the commit as a `dogsled run` job from the start. If a query needs an index to avoid a full scan, do not add it: report the `EXPLAIN QUERY PLAN` output in your reply.

**Finish.** Reply with the branch, the head SHA, the PR URL, the changed paths, the test names, and anything unverified. If a fact in this brief does not match the code, stop and reply `blocked` with the file and line.

**Base.** `origin/main` at the commit that contains this brief; the source is that of `40a76e659e35380ec72b36558ab788aa00196caa`.
