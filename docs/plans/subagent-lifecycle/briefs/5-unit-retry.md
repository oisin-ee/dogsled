# Brief: one call starts a new attempt of a unit (step 5)

Plan: `docs/plans/subagent-lifecycle/PLAN.md`, step 5. Steps 2 and 3 are merged. Line numbers are at `c875de56`.

**Outcome.** `spawn {unit: {id}, retry: true, host?, branch?, base?}` starts a new attempt of a unit in one call. The lead no longer cancels, waits for a settlement, runs `todo update`, and spawns again by hand. There is never a second writer for one unit.

**Cause.** A second `spawn` of one revision is a conflict. `placement_conflict` (`apps/dogsled/src/unit_request.rs`, line 382) names the next steps, and `NEW_REVISION` (line 313) tells the lead to run `todo update`. In todo-core, `update` (`crates/todo-core/src/operations.rs`, line 346) makes a new revision when the draft is unchanged and `attempted_revision` equals the current revision. `protect` (`crates/todo-core/src/provider.rs`, line 87) refuses the change while a binding is held. The bridge (`packages/pi-dogsled/pi/unit-bridge.ts`, `call`, line 69) has no retry path.

**Design.**

1. **todo-core: `renew`.** Add `pub fn renew(list, unit_id, session_id) -> Change` next to `claim` in `crates/todo-core/src/provider.rs`.
   - Refuse a unit that is not open, a self-assigned unit (`local_session_id` is set), and a unit whose `binding` is set (`UNIT_ALREADY_BOUND`, with the binding's request ID).
   - When `attempted_revision` equals the current revision, apply the same change as `update` with an unchanged draft: the revision goes up by one, `contract_entry_id` is cleared, and `acceptance_evidence` is cleared. Share that code with `update`. Do not copy it.
   - When the current revision was never attempted, change nothing and return the current reference.
   - Completed and dropped units are refused with `UNIT_FROZEN: add a follow-up unit` (`docs/todo-workflows.md`: completed and dropped leaves cannot restart).
2. **Export it.** Add `renew` to `crates/todo-wasm/src/lib.rs` (next to `claim`, line 97), to `packages/pi-dogsled/pi/todo/src/wasm.ts`, to `TaskProviderV1` (`provider-contract.ts`, line 22), and to `capability()` (`provider.ts`, line 145) through `#save`, as `claim` does. The capability version stays 1. The bridge and the provider ship in one package.
3. **dogsled: `unit latest`.** Add `UnitCommand::Latest` (`apps/dogsled/src/cli.rs`, line 669) and `dogsled unit latest --input '{"unitId":…,"sessionId":…}'`.
   - It reads this owner's attempts (`admissions::owned`, `apps/dogsled/src/admissions.rs`, line 182) and returns the newest one whose origin has that unit ID and session ID, any revision.
   - Output: `{execution, origin, phase, ticket}`. `phase` is `Phase::observed` (`unit_request.rs`, line 330). `ticket` is set only for a queued attempt. With no attempt, the output is `null`.
4. **The previous request.** Add `previous: Option<String>` (a request ID) to `PrepareInput` (`apps/dogsled/src/unit_transport.rs`, line 113) and to `Prepared` (`unit_request.rs`, line 17), both with `serde(default, skip_serializing_if = "Option::is_none")`.
   - `prepare` accepts it only when that request is an attempt of the same owner, session, and unit ID. Otherwise it is a conflict.
   - `read` of a unit request (`runtime::read_on`, `apps/dogsled/src/runtime.rs`, line 785) adds `previous` from its own record and `next` from the attempt whose `previous` names it. Both are local reads of the origin's ledger.
5. **The tool input.** `UnitSpawn` (`apps/dogsled/src/mcp.rs`, line 112) gets `retry: Option<bool>`. `unitInput` (`packages/pi-dogsled/pi/unit-protocol.ts`, line 95) accepts `retry` and returns it. Describe `retry` in the `spawn` tool schema in one sentence. Keep the declaration under its 1,500-character test limit (`mcp_lists_the_tools_with_their_schemas`).
6. **The bridge.** In `UnitBridge.call`, when `retry` is true, before the repository check:
   1. Run `this.drain(ctx)` so that settlements already saved reach the provider.
   2. Run `unit latest` for the unit ID and the session.
   3. Act on its phase:

      | Phase | Action |
      | --- | --- |
      | `null` (no attempt) | Continue as a plain unit spawn |
      | `queued` | Run `dogsled cancel <ticket>` (`work::cancel`, `apps/dogsled/src/work.rs`, line 1130). If it returns `status: too_late`, refuse: name the request ID and say "admitted; use send or close". Otherwise run `this.drain(ctx)`, then continue |
      | `prepared` | Run `unit abandon-prepared` for that execution, then `this.drain(ctx)`, then continue |
      | `returned`, `stopped`, `not_started` | Continue |
      | `running`, `launching`, `unresolved` | Refuse. Name the request ID and the phase. The next call is `send <id>` or `close <id>`. For `launching` and `unresolved`, also name `dogsled unit observe`. An idle child that replied is `unresolved` (`Phase::observed`) |

   4. "Continue" means: call `provider.renew(id)`, then inspect the unit again and use the new reference in the normal path, with `previous` set to the earlier request ID in the `unit prepare` input.
   5. If `renew` returns `UNIT_ALREADY_BOUND`, the settlement of the earlier attempt has not reached the provider. Refuse, name the request ID, and say to retry after its settlement arrives.

   A cancelled ticket is settled as `not_started` by `settle_unlaunched` (`unit_request.rs`, line 562). `unit settlements` runs it through `refresh`, so `drain` applies it.
7. **Messages.** In `placement_conflict`, the queued and ended branches name `spawn {unit, retry: true}` as the next call instead of the manual steps.

**Rules.**

- A timeout, a failed ticket, or a host that does not answer is never proof that an attempt stopped. Only the phases in the table above continue.
- A `spawn` without `retry` does not change.
- Do not add a field to `work::Request`, `work::Launch`, `work::Ticket`, `items::Item`, or the todo-core contract types (`UnitContract`, `Unit`, `ContractDraft`).
- Do not add a store revision or a table.
- `files` on a unit spawn is not in this step. The step 4 brief said step 5 adds it; that is withdrawn, and I record it as a follow-up.

**Owned paths.**

- `crates/todo-core/src/provider.rs`, `crates/todo-core/src/operations.rs` (the shared revision code only), and `crates/todo-core/src/provider_tests.rs`.
- `crates/todo-wasm/src/lib.rs`.
- `packages/pi-dogsled/pi/todo/src/wasm.ts`, `provider.ts`, and `provider-contract.ts`.
- `packages/pi-dogsled/pi/unit-bridge.ts`, `unit-protocol.ts`, and `unit-bridge.test.ts`.
- `apps/dogsled/src/unit_request.rs`, `apps/dogsled/src/unit_transport.rs`, `apps/dogsled/src/cli.rs` (`UnitCommand` only), `apps/dogsled/src/mcp.rs` (`UnitSpawn` and the `spawn` description only), and `apps/dogsled/src/runtime.rs` (`read_on` only).
- `apps/dogsled/tests/cli/unit_requests.rs`.
- `docs/todo-workflows.md`, `docs/unit-requests.md`, and `commands.md` under `packages/pi-dogsled/plugins/dogsled/skills/dogsled/references/`.

If a type change forces an edit outside these paths, stop and send me the file and line before you make it.

**Tests.**

1. todo-core (`provider_tests.rs`): `renew` after an attempt makes revision + 1. `renew` with a held binding is refused. `renew` of a completed unit is refused. `renew` of an unattempted revision changes nothing.
2. Bridge (`unit-bridge.test.ts`, with the fakes the file already uses):
   - A queued attempt is cancelled, drained, renewed, and dispatched with `previous`, in one call.
   - `too_late` is refused and names the child.
   - A `running` attempt is refused and names the child.
   - A `returned` attempt is renewed and dispatched.
3. CLI (`tests/cli/unit_requests.rs`, with its `rig` and `prepare` helpers):
   - `unit latest` returns the newest attempt and its ticket.
   - A `prepare` with `previous` from another unit is a conflict.
   - `read` of the new request names `previous`, and `read` of the earlier one names `next`.

**Checks.** Do not run `cargo test`, the TypeScript tests, `:web-build`, `workspace:portal-bundles`, or the binary. Commit through the intact pre-commit hook. In your reply, list the tests by name and state that they were compiled but not run. I run the tests at your head.

**Finish.** Close your unit with `todo` op `done` and its unit ID. Then call the `end_turn` tool with kind `done` and your final reply as its message. A text reply does not finish the handoff.

**Base.** `origin/main` at the commit that contains this brief.
