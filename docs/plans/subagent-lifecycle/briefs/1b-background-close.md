# Brief: the service finishes a slow close (step 1, part B)

Plan: `docs/plans/subagent-lifecycle/PLAN.md`, step 1, part B. Part A is merged (`8f69c85b`). All paths are on the layout after `ea5423e8`.

**Outcome.** The `close` tool saves the close request of an owner, waits at most 30 seconds, and then returns `closing`. The service of the origin finishes the close and tells the owner the result in one inbox record.

**Cause.** The `close` tool in `apps/dogsled/src/mcp.rs` (line 688) calls `runtime::close` inside `call_bounded` with the ten-minute `SETUP_LIMIT`. `runtime::close` (`apps/dogsled/src/runtime.rs`, line 399) runs the whole close in that call, locally or through SSH. A successful close held the lead for a median of 99 seconds in the last measured week.

**Design.** One runner, the service. Do not continue a close in the MCP process, and do not add a lease.

**Edits.**

- New table `close_requests`, one row for each child item: the item ID, the request time, the caller (`close::Caller`: pane, workspace, directory), the state (`pending`, `closed`, `held`), and the outcome text. Add it with revision 17 in `apps/dogsled/src/store.rs` (`REVISION`, line 21, and `revise`). Put its typed read and write functions in `apps/dogsled/src/items.rs`. Do not add a field to `items::Item`: about 20 files build that struct in full.
- `apps/dogsled/src/runtime.rs`: split `close` (line 399) into two functions. The first resolves the target: a lead, a saved result, or an open child item of the caller with its host. The second runs the close for one item with a given caller and returns the result. It contains the code from "let request = records" to the end of `close`, with `close_failed`. `close` calls both, so the CLI does not change.
- `apps/dogsled/src/mcp.rs`, the `close` tool: use the first function. For a lead, a saved result, or a target that is not an open child item of the caller, do what the tool does today. For an open child item of the caller:
  1. If the item has a `pending` request, keep it. If not, save a new one with the caller from `Caller::from_env()`.
  2. Call `sweep::wake` (`apps/dogsled/src/sweep.rs`, line 155).
  3. Read the request until it leaves `pending`, for at most `budget::CALL_LIMIT` (30 seconds). Then return the saved result, or the refusal with its text, as the tool does today.
  4. After that time, return `{"state":"closing","id":<item id>,"pane":<pane>,"host":<label>}`. Do not return an error.
- `apps/dogsled/src/sweep.rs`, `children` (line 233): before `landing`, run each `pending` request of an open item with the second function of `runtime.rs`, and with the saved caller, not the environment of the service. One attempt for each request. Save `closed` or `held` with the outcome text. A request whose item is closed or gone becomes `closed` with no attempt. Do not use `sweep::close` (line 777): it has no owner request and no saved caller.
- `apps/dogsled/src/sweep.rs`, `tell` (line 584): after an attempt, send one record to the custodian with `inbox::notify_child` and a captured `ChildIdentity` (`apps/dogsled/src/inbox.rs`, lines 1212 and 1264). Use the ID `close-<item id>-<request time>`, and the kind `closed` or `close-held`. The text is `runtime::closed_line`, or the refusal text with its holders. Mark the request as told only when `notify_child` returns `true`.
- `apps/dogsled/src/runtime.rs`, `read_on` (line 630): add `"closing": true` while a request is `pending`.
- Text: the `close` tool description, `README.md`, `docs/lifecycle.md` ("Close and inspect recovery"), and `commands.md` and `trouble.md` under `packages/pi-dogsled/plugins/dogsled/skills/dogsled/references/`. State that the tool can return `closing`, that the result comes to the inbox, and that a `closing` child still counts as open for `done`.

**Rules.**

- The loss rule, preservation, the busy check, and the holds do not change. An entered teardown with an unknown outcome still waits for `--rerun-teardown`. The service never passes that flag.
- For a child on a peer, the service of the origin calls the peer, as the second function does today. Add no peer command and no queue on the peer.
- The service makes one attempt for each request. A held close stays held until the owner calls `close` again.
- The CLI command `dogsled close` still waits and prints the result.

**Owned paths.** `apps/dogsled/src/mcp.rs` (the `close` tool only), `apps/dogsled/src/runtime.rs` (`close`, `close_failed`, `closed_line`, `read_on`, `named_child`, `close_host`), `apps/dogsled/src/sweep.rs`, `apps/dogsled/src/items.rs`, `apps/dogsled/src/store.rs` (one revision), `apps/dogsled/src/host_store.rs` or `apps/dogsled/src/tables.rs` (rows of the new table only), `apps/dogsled/tests/cli/close.rs`, `README.md` (close section), `docs/lifecycle.md`, and the two skill reference files. Do not change `apps/dogsled/src/close.rs`, `preservation.rs`, `cleanup.rs`, `cli.rs`, `inbox.rs`, or `portal-types/`.

If a type change forces an edit outside these paths, stop and send me the file and line before you make it.

**Tests.** Write them in `apps/dogsled/tests/cli/close.rs` with its rig. `mcp_disconnect_finishes_preservation_and_owner_retry_replays_the_result` (line 184) shows how to drive the MCP server, and `apps/dogsled/tests/cli/done.rs` (line 115) shows `serve --once`. For the 30-second wait, add one debug-only override in the style of `unit_request::crash_point`.

1. `close` of a child returns `closing`. Then `serve --once` closes it. The item is closed, and the owner has one `closed` record.
2. A second `close` during `closing` saves no second request. A `close` after the service closed the child returns `already_closed`.
3. A held close ends as `held` with one `close-held` record that names the holder. A second `serve --once` makes no second attempt and sends no second record.
4. A request saved before the service starts is finished by the first `serve --once`.

**Checks.** Do not run `cargo test`, `:web-build`, or the binary. Your profile forbids builds, and the tests of this crate need the portal bundle. Commit through the intact pre-commit hook. Its `cargo clippy --all-targets` compiles the tests. In your reply, list the tests by name and state that they were compiled but not run. I run `cargo test --locked -p dogsled --test cli close::` at your head.

**Finish.** Close your unit with `todo` op `done` and its unit ID. Then call the `end_turn` tool with kind `done` and your final reply as its message. A text reply does not finish the handoff.

**Base.** `origin/main` at the commit that contains this brief.
