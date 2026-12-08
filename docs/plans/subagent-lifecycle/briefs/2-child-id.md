# Brief: one ID from spawn to drop (step 2)

Plan: `docs/plans/subagent-lifecycle/PLAN.md`, step 2. Step 1 is merged (`8f69c85b`, `05f19013`). All paths are on the layout after `ea5423e8`.

**Outcome.** `spawn` and `run` return the request ID. That ID, or the ticket, works for `read`, `send`, `transfer_send`, `close`, `drop`, and `cancel` on the host that issued it, with no `host` argument. A send by ID reaches only the terminal that the launch record names.

**Cause.** Each verb finds its target in its own way:

- `read`: an item ID, pane, or name (`runtime::recorded_item`, `apps/dogsled/src/runtime.rs` line 637). A ticket gives `result unavailable` because it starts with `r-` (line 663).
- `close`: a pane, or the name or ID of a child (`runtime::named_child`, line 1028).
- `send` and `transfer_send`: a live pane or agent name from the fleet probe (`inbox::target`, `apps/dogsled/src/inbox.rs` line 1071, and `inbox::resolve`, line 566).
- `drop`: an item ID only (`drop::drop`, `apps/dogsled/src/drop.rs` line 45). A ticket gives `unknown item`.
- `cancel`: a ticket only (`work::cancel` and `work::queued_ticket`, `apps/dogsled/src/work.rs` lines 1121 and 3190). A request ID gives `unknown ticket`.

A queued `spawn` or `run` returns `{queued, ticket}` with no request ID (`runtime::start_queued` and `runtime::start_using`, lines 286 and 302). The `tickets` table holds one ticket for each request (`UNIQUE (request_id)`, `apps/dogsled/src/tables.rs` line 52). The item ID is the request ID.

**Edits.**

1. **New module `apps/dogsled/src/address.rs`**, registered with one `mod` line in `apps/dogsled/src/main.rs`. One function reads only this host's ledger and returns the request ID for a target:
   - an item ID, or the request ID of a ticket: that ID;
   - a ticket ID: the `request.id` of that ticket (`work::queue`, line 580);
   - the ID of a retained job (`launch::retained_job`): that ID;
   - anything else: no ID. The caller then uses the name, pane, and `lead-<id>` rules of today.
2. **`spawn` and `run` always return `id`** with the request ID, also when queued. Keep `ticket` and every other field. Change `start_queued` and `start_using` in `runtime.rs`. `start_using` already adds `request_id` for a queued placement: keep that field.
3. **`read`.** Resolve the target with the new function first. For a request with a ticket and no item yet, return `{"id", "ticket", "state", "host"}`. The state is `queued` for a `pending` ticket and `starting` for `admitting`. A failed or cancelled ticket returns its saved error or `cancelled`. A request with an item reads as today.
4. **`send` and `transfer_send` by ID.**
   - The child must be an open agent item on this host.
   - The proof is the launch progress on the host that runs the child: `launch_store::progress(ledger, id)` (struct `Progress` in `apps/dogsled/src/launch.rs`). Deliver only when the launch is confirmed and not closed, and its pane and terminal equal the live agent's. Otherwise refuse and name the pane and host as the next form.
   - Correction of 3 December: this brief first named `Attempt.launch.terminal` in the origin's admission record. A launch without a branch leaves that field empty, so it cannot be the proof.
   - A local child is checked in the local ledger. For a child on a peer, `host inbox-put` and `host transfer-put` take `--launch <request id>`, and the peer runs the same check before it stores anything. An older peer rejects the unknown flag, so nothing is delivered.
   - Change `inbox::target` (used by `send_to` and by `transfer::delivery::send`, `apps/dogsled/src/transfer/delivery.rs` line 308).
   - A target that is not an ID keeps its current rules. `send` also accepts `lead-<id>`, as `close` does (`leads::resolve_local`, `apps/dogsled/src/leads.rs` line 404).
5. **`close`.** In `runtime::close_target` (`runtime.rs`, line 421), turn a ticket into its request ID before `named_child`. The rest of the close path does not change.
6. **`drop`.** In `drop::drop`, turn a ticket into its request ID before the item lookup. Authorization does not change.
7. **`cancel`.** In `work::cancel`, accept a request ID and use its ticket. The result still names the ticket.
8. **`host` is optional with an ID.** The item gives the route (`hosts::request_host`, `apps/dogsled/src/hosts.rs` line 395). A `host` that disagrees with the record is refused, as today.
9. **Text.** The tool descriptions of `spawn`, `run`, `read`, `send`, `transfer_send`, `close`, `drop`, and `cancel` in `apps/dogsled/src/mcp.rs`. Also `README.md`, `docs/lifecycle.md`, and `commands.md` and `trouble.md` under `packages/pi-dogsled/plugins/dogsled/skills/dogsled/references/`. Say that the returned `id` addresses the child or job in every verb.

**Rules.**

- An ID is valid on the host that issued it. Do not add a fleet-wide ID, a new table, or a store revision.
- Do not change a field of `items::Item`, `work::Ticket`, or `inbox::Agent`. About 20 files build `Item` in full.
- A message by ID must never reach a terminal that the launch record does not name. If you cannot prove the terminal, refuse. This is a stop condition of the plan.
- Names, panes, and `lead-<id>` keep their current rules and errors.
- Current arguments and result fields stay.

**Owned paths.**

- `apps/dogsled/src/address.rs` (new), and its `mod` line in `apps/dogsled/src/main.rs`.
- `apps/dogsled/src/runtime.rs`: `start_queued`, `start_using`, `read`, `recorded_item`, `read_selected`, and the target part of `close_target`.
- `apps/dogsled/src/inbox.rs`: `target` and `send_to` only.
- `apps/dogsled/src/drop.rs`: `drop` only.
- `apps/dogsled/src/work.rs`: `cancel` and `queued_ticket` only, and one read function for a ticket by request ID.
- `apps/dogsled/src/transfer/delivery.rs`: the target line of `send` only.
- `apps/dogsled/src/mcp.rs`: the bodies and descriptions of the eight tools above.
- `apps/dogsled/tests/cli/address.rs` (new), and its `mod` lines in `apps/dogsled/tests/cli.rs`.
- `README.md`, `docs/lifecycle.md`, and the two skill reference files.

Do not change `apps/dogsled/src/close.rs`, `sweep.rs`, `items.rs`, `store.rs`, `tables.rs`, `preservation.rs`, `cli.rs`, or `portal-types/`. If a type change forces an edit outside these paths, stop and send me the file and line before you make it.

**Tests.** Write them in `apps/dogsled/tests/cli/address.rs` with the rig. Use the fixtures of these tests:

- `mcp_spawn_returns_queued_at_once_when_every_host_is_full` (`tests/cli/mcp.rs`, line 722): a full host and a queued spawn.
- `send_reaches_only_a_registered_reader_and_ack_ends_redelivery` (`tests/cli/inbox.rs`, line 70): a send with an inbox reader.
- `tests/cli/drop.rs` and `tests/cli/place.rs` (line 55 on): a drop and a cancel.

1. A queued `run` and a queued `spawn` return `id` and `ticket`. `read` by `id` with no `host` gives `queued`, and `read` by `ticket` gives the same. After admission, `read` by `id` gives the running item.
2. `cancel` by the request ID of a queued ticket cancels it. `drop` by the ticket of a closed child with a branch drops it.
3. `send` by ID reaches the launched child. Then the pane gets another agent with another terminal: a send by the old ID is refused, and the new agent's inbox has nothing.
4. `send` by `lead-<id>` reaches the lead.

**Checks.** Do not run `cargo test`, `:web-build`, `workspace:portal-bundles`, or the binary. Your profile forbids builds, and the tests of this crate need both portal bundles. Commit through the intact pre-commit hook. Its `cargo clippy --all-targets` compiles the tests without the bundles. In your reply, list the tests by name and state that they were compiled but not run. I run `cargo test --locked -p dogsled --test cli address::` and the tests of the changed modules at your head.

**Finish.** Close your unit with `todo` op `done` and its unit ID. Then call the `end_turn` tool with kind `done` and your final reply as its message. A text reply does not finish the handoff.

**Base.** `origin/main` at the commit that contains this brief.
