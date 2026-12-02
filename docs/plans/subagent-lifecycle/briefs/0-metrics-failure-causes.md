# Brief: report tool failure causes and child endings (step 0)

Plan: `docs/plans/subagent-lifecycle/PLAN.md`, step 0.

**Outcome.** `dogsled metrics` shows why a tool fails, how the child sessions of this host ended, and how many children became orphans, with no transcript parse by hand.

**Cause.** `tool_calls` in `src/metrics/store.rs` (schema, line 17) stores `error INTEGER` and no text. `events` in `src/metrics/index.rs` (line 304) reads the result block for its size only, and drops the arguments of each call. `metrics.db` has no orphan record: `host_store::orphans` holds the current orphans only.

**Edits.**

- `src/metrics/store.rs`: bump `VERSION` to 3. The existing open path drops and rebuilds the tables. Add to `tool_calls`: `error_text TEXT` (first line of a failed result, at most 240 characters) and `end_kind TEXT` (the `kind` argument of an `end_turn` call). Add a table `orphans(item TEXT PRIMARY KEY, host TEXT NOT NULL, since_ms INTEGER NOT NULL)` and add it to `retain`.
- `src/metrics/index.rs`, `events`: for a result with `ToolStatus::Error`, save the first line of its text. For a call, save the kind when the tool is an end-turn tool. Reuse the rule of `end_turn_call` in `src/activity.rs` (line 1314). Expose it; do not write a second parser.
- `src/metrics/harvest.rs`: in `Source::write`, insert each entry of `crate::host_store::orphans` with its `since_ms`. `ON CONFLICT(item) DO NOTHING`.
- `src/metrics/report.rs`: two local reports. They are not part of `MetricsReport`, and `merge` does not read them.
  1. Errors of one tool: rows of `{cause, count}`, most first, and `total`. `cause` is the saved line after masking.
  2. Children: for each Pi transcript under `<state>/launches/` or with `transcripts.item` set, the kind of its last `end_turn` call (`none` when it has no call). Print the count for each kind, the count of sessions with a failed `end_turn` of kind `done`, and the count of `orphans` rows in the window.
- Masking: replace each token that is a request ID (`r-<n>-<n>-<n>`), a pane (`w…:p…`), a unit name (`u-<hex>`), a path with two or more segments, a hex string of 7 or more characters, a fleet host label, or a number. Mask token by token. Do not add a dependency.
- `src/cli.rs`, `MetricsArgs` (line 27): add `--errors` (requires `--tool`) and `--children`. They conflict with each other.
- `src/main.rs`, `metrics_command` (line 747): print the selected report as text, or as JSON with `--json`.
- `src/metrics/tests.rs`: add the three tests of the acceptance section. Use real transcript files and a real SQLite store, as the existing tests do.
- `README.md` and `plans/metrics.md`: describe the two flags and the two columns.

**Owned paths.** `src/metrics/`, `src/cli.rs` (`MetricsArgs` only), `src/main.rs` (`metrics_command` only), `src/activity.rs` (visibility of the end-turn rule only), `README.md` (metrics section), `plans/metrics.md`. Do not change `portal-types/` or `web/`.

**Acceptance.** `cargo test --locked metrics::` passes, with these new tests:

1. A failed tool result stores its first line. The errors report groups masked causes, and its counts add up to the error count of the tool.
2. The children report counts sessions by the kind of the last `end_turn` call and counts a refused `done`.
3. An orphan is counted once for each item, also after a second pass.

Then run the built binary once with `DOGSLED_STATE` set to a new temporary directory and one copied transcript. Paste the output of `--tool NAME --errors` and `--children` into the reply.

CAUTION: Do not run the built binary against the state directory of the host. It rebuilds `metrics.db` at version 3, and the installed service then refuses the file.

**Checks.** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --locked metrics::`. No other build or test run.

**Base.** `origin/main` at the commit that contains this brief.
