# Brief: close refusals name the next action (step 1, part A)

Plan: `docs/plans/subagent-lifecycle/PLAN.md`, step 1, part A. Part B (a close that finishes in the service) is a later unit. Do not start it.

**Outcome.** A close of a closed child returns its saved result. A held close names each holder and a next command, also when the child is on a peer. Each close operation records when each stage started.

**Cause.**

- `runtime::close` (`src/runtime.rs`, line 399) finds a child by name or ID only among open items (`named_child`, line 927). For a closed child it continues to the host, and `validate_target` (`src/close.rs`, line 826) refuses with `ClosePaneMissing`: "pane … does not exist on this host".
- `held` in `src/cleanup.rs` (line 1815) returns text only. `close_holds` (line 1925) joins it into one `CloseHeld` refusal. The text gives a PID or a job ID and no next command.
- A peer sends only `{"code": …}` (`src/main.rs`, line 164). The caller maps the code to one fixed sentence (`src/hosts.rs`, line 722, and `Refusal::message` in `src/error.rs`, line 244). The caller thus learns nothing about the holder.
- `preservation::Operation` (`src/preservation.rs`, line 184) saves its current `stage` and no time. `advance` is at line 352.

**Edits.**

- `src/runtime.rs`, `close`: before the host call, look for an item of the caller that is closed and that the target names by ID or by name. If the target is a pane, use the newest item of the caller on that host and pane, and only when that pane has no open item. Return its saved result: the pane, the retained branch, and the recovery. Add `already_closed: bool` to `close::Closed` (`src/close.rs`, line 24) with a serde default, and say "was already closed" in `closed_line`. Do not contact the host for this case. For a target that matches no item, keep the refusal of today.
- `src/cleanup.rs`: add a typed holder next to each text that `held`, `pane_holds`, and `lead_holds` return: `kind` (`process`, `job`, `pane`, `lead`, `caller`, `launch`, `lock`, `other`), and optional `pid`, `job`, and `pane`. Keep each text of today as its `Display`, so cleanup and doctor output does not change.
- `src/error.rs`: `Error::Refused` and `Error::Ssh` carry the holders of a `CloseHeld` or `CloseBusy` refusal. The message adds one next command for each holder: `dogsled stop <job>` or `dogsled read <job>` for a job, `dogsled read <pane> --host <host>` for a pane, and `dogsled run --host <host> -- ps -o pid,etime,command -p <pid>` for a process.
- `src/main.rs` (line 164): a peer adds `"holders"` to its refusal body. `src/hosts.rs` (line 722): the caller reads it. It accepts only the listed kinds, a numeric PID, a job ID that passes `jobs::validate_id`, and a pane ID of the pane form. It drops each other field and all text. A peer that sends no holders gives the sentence of today.
- `src/preservation.rs`: `Operation` saves the start time of each stage that `advance` enters. Store it through `host_store::operations_rows` and `replace_operations`, with an additive revision in `src/store.rs` (`revise`). An operation saved before this change loads with no times. Show the times in `Operation::refusal` text only as the name and age of the current stage.
- `README.md` and `docs/lifecycle.md` ("Close and inspect recovery"): describe the three behaviors.

**Owned paths.** `src/close.rs`, `src/cleanup.rs`, `src/error.rs`, `src/hosts.rs`, `src/runtime.rs` (`close`, `named_child`, `close_host`, `closed_line` only), `src/main.rs` (the refusal body near line 164 only), `src/preservation.rs`, `src/host_store.rs` (operation rows only), `src/store.rs` (one revision), `src/items.rs`, `tests/cli/close.rs`, `README.md` (close section), `docs/lifecycle.md`. Do not change `src/mcp.rs`, `src/cli.rs`, `src/metrics/`, `src/unit_request.rs`, or `src/sweep.rs`.

**Rules.** The loss rule, preservation, the busy check, and `--rerun-teardown` do not change. No refusal becomes a success except the close of a child that the item record shows as closed. No peer text reaches the caller.

**Acceptance.** `cargo test --locked --test cli close` passes with these new tests, written with the rig of `tests/cli/close.rs`:

1. Close a child, then close it again by ID, by name, and by pane: each repeat returns the saved result with `already_closed`, and runs no teardown.
2. A close that a job holds is refused, and the error names the job ID and `dogsled stop`. A close that a foreign process holds names the PID and the `ps` command.
3. A refusal body from a peer with one valid holder and one invalid field gives the valid holder and no other text.
4. An operation that passes three stages has three start times, and an operation without times still loads.

Paste the four refusal lines into the reply.

**Checks.** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --locked --test cli close`, and `cargo test --locked preservation::`. No other build or test run.

**Base.** `origin/main` at the commit that contains this brief.
