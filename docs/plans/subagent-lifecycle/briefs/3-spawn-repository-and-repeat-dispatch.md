# Brief: derive the repository of a unit and name the fix for a repeat dispatch (step 3)

Plan: `docs/plans/subagent-lifecycle/PLAN.md`, step 3.

**Outcome.** A unit made without `scope.repositoryId` gets the identity of the checkout origin. A mismatch error shows the given and the expected value. A repeat-dispatch error names the earlier request, its state, and the next call.

**Cause.**

- `pi/todo/src/schema.ts` (line 16) declares `repositoryId: Type.String()`, required and with no description. Leads guess its form.
- `pi/unit-bridge.ts` (line 98) throws `REQUEST_CONFLICT: checkout origin differs from repositoryId` and shows neither value.
- `src/unit_request.rs`: `prepare` (line 83) returns `placement changed for this origin`, and `commit_using` (line 220) returns `prepared request was permanently abandoned`. Neither names the earlier request, its state, or the next call.

**Edits.**

- `pi/todo/src/schema.ts`: make `repositoryId` optional. Give it a short description: `host/owner/name; omit it to use the checkout origin`. Keep the `$defs` declaration inside its 2,000-character budget (comment at line 5).
- `pi/todo/src/index.ts`: `createTodo` takes one more option, `origin: (cwd: string) => Promise<string | undefined>`, next to `seedPath` (line 69). In `execute` (line 45), before `provider.run`, give each contract scope that has no `repositoryId` the value `repositoryIdentity(origin)` (`pi/todo/src/repository.ts`). This covers `init`, `append`, and `update`, with subtasks. If a scope has no value and the checkout has no origin, fail with `CONTRACT_INCOMPLETE: scope.repositoryId is required outside a checkout with an origin remote`. Do not change a value that the caller gave. Do not change `crates/todo-core`.
- `pi/index.ts` (line 36): pass `origin`. Read it with `git remote get-url origin` in the given directory, as `pi/unit-bridge.ts` (line 97) does. pi-todo starts no process itself.
- `pi/unit-bridge.ts` (line 98): split the check. An unreadable origin keeps a `REQUEST_CONFLICT` error that says so. A mismatch gives `REQUEST_CONFLICT: scope.repositoryId is "<given>", but the checkout origin is "<expected>"; update the unit with that value, or omit repositoryId`.
- `src/unit_request.rs`, line 83: keep the code `REQUEST_CONFLICT` and one line of text. Add the request ID of the earlier attempt, its state, and the next call:
  - Queued: name the ticket. `cancel` it, then `todo update` the unit, then `spawn`.
  - Launched and open: name the child ID. `send` to it or `close` it.
  - Ended: `todo update` the unit to a new revision, then `spawn`.
  Take the state from the phase rule of `observe` (line 310). Do not write a second classifier.
- `src/unit_request.rs`, line 220: add `; update the unit to a new revision with todo update, then spawn again`.
- `docs/todo-workflows.md` (line 105 and the example at line 19) and `README.md`: state that `repositoryId` is optional and derived, and list the three next calls.
- Tests: in `pi/todo/src/`, a unit with no `repositoryId` gets the origin identity, a given value stays, and a missing origin fails. In `pi/unit-bridge.test.ts`, the mismatch error shows both values. In `src/unit_request.rs` tests or `tests/cli/unit_requests.rs`, the placement conflict names the request, the state, and the next call for a queued attempt and for an ended attempt.

**Owned paths.** `pi/todo/src/`, `pi/index.ts` (the `createTodo` call only), `pi/unit-bridge.ts`, `pi/unit-bridge.test.ts`, `src/unit_request.rs`, `tests/cli/unit_requests.rs`, `docs/todo-workflows.md`, `README.md` (unit and todo sections). Do not change `crates/`, `src/mcp.rs`, or `pi/unit-protocol.ts`.

**Acceptance.** `proto run moon -- run pi-todo:test dogsled:test-shim dogsled:typecheck` passes with the new tests, and `cargo test --locked unit_request` passes with the new tests. Paste the three new error lines into the reply.

**Checks.** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and the two acceptance commands. No other build or test run.

**Base.** `origin/main` at the commit that contains this brief.
