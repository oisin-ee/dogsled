# Dependable Dogsled children: close, address, start, and supply

**Proposal, revision 2 · 2 December 2026.** Revision 1 (`eca1fecf`) argued from how other systems work. This revision starts from 30 days of Dogsled tool calls and orders the work by measured failures.

Changes since revision 1:

- **Close is now the first step.** It fails more than any other child operation. A successful close also holds the lead for a median of 99 seconds.
- **Two causes are new:** a hand-typed `repositoryId` causes 46% of spawn failures, and `run` returns a ticket that `read` cannot read.
- **Three items are cut:** caller idempotency keys, native resume trials for Claude and Codex, and returned-file receipts. The data does not support them yet.

## Recommendation

Approve steps 0 to 4. Decide step 5 after one week of data from step 3.

| Step | What the lead gets | Measured today (30 days) |
| --- | --- | --- |
| 0 | One command shows why a Dogsled tool fails | The causes below needed a one-off transcript parse, as on 18 November |
| 1 | A refused `close` names the next action. A slow `close` finishes in the background | 285 of 418 calls failed. 21 of 48 failed in the last 7 days |
| 2 | One ID works for `read`, `send`, `transfer`, `close`, `drop`, and `cancel` | 224 reads failed with `result unavailable`. 25 drops and 48 sends found no target |
| 3 | `spawn` derives the repository and names the fix for a repeat dispatch | 186 of 665 calls failed. 86 were `repositoryId`. 49 were repeat dispatches |
| 4 | A local file reaches a peer job or child without `scp` | 3 `transfer_send` calls against 735 `scp` commands |
| 5 | One call starts a new attempt of a unit (decide later) | Depends on step 3 |

The portal does not change. Placement, custody, and the loss rule do not change.

## Evidence

Source: `metrics.db` on the Mac and the Pi transcripts that it indexes, from 2 November to 2 December 2026, 15:14 UTC. Counts come from the `tool_calls` table. Causes come from the first line of each failed tool result, grouped after IDs, panes, paths, and hosts were masked. `dogsled metrics --window month` prints these counts for its current window.

| Tool | Calls | Failed | Causes of the failures |
| --- | --- | --- | --- |
| `close` | 418 | 285 (68%) | Time budget 133. Peer failed with no reason 72. Target already gone 28. Held or busy 25. Preservation or identity 17 |
| `spawn` | 665 | 186 (28%) | `checkout origin differs from repositoryId` 86. Repeat dispatch of a unit 49. Contract or arguments 25. Profile missing on the host 9 |
| `read` | 2,202 | 235 (11%) | `result unavailable: expired or unknown` 224 |
| `send` | 2,142 | 115 (5%) | Target not found 48. Peer failed or reply unreadable 40. Child finished 8 |
| `drop` | 150 | 49 (33%) | `unknown item` 25. Peer failed 15 |
| `transfer_send` | 3 | 1 | Agents do not use it |

More detail on these rows:

- **Close, by week.** In the week to 18 November, 56 calls failed on the time budget and 34 on a peer failure with no reason. Commit `133920cc` (18 November) raised the Pi wait to 660 s and gave peer refusals a code. The two weeks after it had 4 and 0 time-budget failures, and no peer failure with no reason. The last week still had 21 failures in 48 calls: held or busy 10, already gone 6, observation unavailable 3, other 2.
- **Close, by duration.** The 27 successful closes of the last week took a median of 99 s (p95 162 s) inside one tool call. The 106 earlier ones took a median of 34 s.
- **Close, by target.** Of 293 close targets, 105 closed on the first call, 28 closed after retries, and 160 never closed in that session.
- **Read.** In the last 14 days, 59 of the 65 `result unavailable` failures read a ticket from a `run` result. `run` returned `{queued, ticket}` in 545 of 1,245 successful calls.
- **Addressing.** Leads passed a pane to `close` in 399 of 418 calls and a `host` in 307. They passed a pane to `send` in 1,594 of 2,141 calls and a `host` in 1,183.
- **`repositoryId`.** Leads wrote 1,670 values in `todo` calls. 812 were not in the accepted form: 613 bare names, 169 `owner/name`, 22 URLs, and 8 paths.
- **Repeat dispatch.** The 49 failures were `placement changed for this origin` 27, `UNIT_ALREADY_BOUND` 12, and `prepared request was permanently abandoned` 10.
- **Files.** The 735 `scp` commands are in 671 shell calls, and 598 commands pushed files to a peer. 503 calls pushed a script or a patch, and 372 of those calls then ran `ssh`. 132 calls moved a patch or a bundle, and 136 ran a build or a test on the peer.

Limits: this is one host, the one where most leads run. It covers Pi sessions only. Tool calls made on peers are not counted. At least 61 of the 671 `scp` calls were fleet maintenance, not work with children.

## How Claude Code and Codex differ

| Topic | Their behavior | Use in this plan |
| --- | --- | --- |
| Close | Claude Code checks a subagent worktree when the subagent finishes. It removes a clean one at once and [keeps a changed one for a later sweep](https://code.claude.com/docs/en/worktrees#isolate-subagents-with-worktrees). The parent does not wait. | Step 1 |
| Address | Claude Code gives the parent an agent ID. `SendMessage` [refuses a name that now reaches a newer agent](https://code.claude.com/docs/en/sub-agents#resume-subagents). Codex [addresses a thread by ID](https://github.com/openai/codex/blob/360319d8dee62d87e2d59fc0c21805d79519cfed/codex-rs/core/src/tools/handlers/multi_agents/resume_agent.rs). | Step 2 |
| Files | Both run subagents on the machine of the parent. Files need no transfer. | Step 4. A fleet has no shared filesystem, so inputs must travel with the launch |
| Follow-up | Claude Code resumes a finished subagent with its history. Dogsled closes a finished child. | Not planned. Leads sent to a finished child 8 times in 30 days |

## Changes

Each step lists its cause in the source at `eca1fecf`, the change, and a pass condition.

### 0. Report failure causes

- **Cause.** `tool_calls` in [`src/metrics/store.rs`](../../../src/metrics/store.rs) stores an error flag and no text. Each investigation parses transcripts again.
- **Change.** The indexer saves the first line of a failed result. `dogsled metrics --tool NAME --errors` lists the causes with counts. It masks IDs, panes, paths, and host names. The list is a CLI report of the local host, and the portal does not merge it. `metrics.db` is derived data, so the schema change rebuilds it from transcripts ([`plans/metrics.md`](../../../plans/metrics.md), D2).
- **Pass.** The command lists the causes of the `close` failures. Their counts add up to the error count of `close`.

### 1. Close names the next action and stops holding the lead

- **Cause.** The `close` tool in [`src/mcp.rs`](../../../src/mcp.rs) calls `runtime::close` with the ten-minute setup budget. That one call runs teardown, both snapshots, normalization, and worktree removal, locally or through SSH ([`src/runtime.rs`](../../../src/runtime.rs), [`src/close.rs`](../../../src/close.rs)). A closed target is an error (`pane … does not exist`). A hold gives a PID or a job ID and no next action. A hold on a peer gives neither.
- **Change, part A: refusals.** These cover 16 of the 21 failures of the last week.
  1. A close of a closed child returns its saved result.
  2. A hold returns typed fields: the kind of holder, its PID or job ID, and the next command. A peer sends these fields and no text, as the refusal codes do today.
  3. The operation saves the start time of each stage. The next slow close then shows which stage took the time.
- **Change, part B: duration.**
  1. The call runs the refusal checks and saves the close request. It waits for the result for at most the 30-second call budget (`budget::CALL_LIMIT`). After that, it returns `closing` with the operation ID.
  2. The service finishes the saved operation, as it does for `done` handoffs and stopped orphans ([`src/sweep.rs`](../../../src/sweep.rs)). It reuses `preservation::Operation` ([`src/preservation.rs`](../../../src/preservation.rs)). There is no second close path. For a child on a peer, the peer saves the request and its service finishes the close.
  3. The service continues only from a stage that a repeated close continues today. An entered teardown with an unknown outcome still waits for `--rerun-teardown`.
  4. The owner gets one inbox record with the result: closed, with the branch and recovery ID, or held, with the typed fields. `read` shows the same result. A repeat during `closing` returns the same operation.
- **No change.** The loss rule, preservation, and the busy check stay. The CLI command still waits and prints the result. A `closing` child counts as open for the `done` of its owner.
- **Reference.** Kubernetes accepts a delete, marks the object, and [removes it when cleanup finishes](https://kubernetes.io/docs/concepts/overview/working-with-objects/finalizers/).
- **Pass.** In a disposable repository on a peer: close a child with a teardown that runs for one minute. The call returns `closing` after 30 seconds. Restart the service during the close. The same operation finishes and one inbox record arrives. Close the child again and get the saved result. Start a process in the worktree and close: the refusal names the process and the command to inspect it. No file is lost in any case.

### 2. One ID from spawn to drop

- **Cause.** Each verb resolves its target in its own way. `read` takes an item ID, pane, or name (`runtime::recorded_item`). `close` takes a pane, or the name or ID of an open child (`runtime::named_child`). `send` and `transfer` take a live pane or agent name from the fleet probe ([`inbox::resolve`](../../../src/inbox.rs)). `drop` takes an item ID only ([`src/drop.rs`](../../../src/drop.rs)). `cancel` takes a ticket only. A queued `spawn` or `run` returns `{queued, ticket}` (`runtime::start_using`). The ticket ID is not the request ID that becomes the item ID ([`work::enqueue`, `work::item`](../../../src/work.rs)).
- **Change.**
  1. `spawn` and `run` always return `id`, the request ID. They keep `ticket`.
  2. One resolver serves `read`, `send`, `transfer_send`, `close`, `drop`, and `cancel`. It accepts the ID or the ticket. Names and panes stay as explicit forms with their current rules. `send` also accepts `lead-<id>`, as `close` does.
  3. `read` of a queued or starting child or job returns its state.
  4. `send` and `transfer_send` by ID deliver only to the terminal in the launch record. A reused pane or name gets nothing.
  5. A call with an ID needs no `host`. The origin record gives the route.
- **No change.** An ID is valid on the host that issued it. Items stay owner-host records. There is no fleet-wide ID and no new store.
- **Pass.** Queue a job and a child on a full host. `read` by the returned ID shows `queued`, then `working`, then the result, with no `host` argument. Send, transfer, close, and drop by the same ID. Reuse the pane with another agent: a send to the old ID is refused and the new agent gets nothing.

### 3. Spawn derives the repository and names the next call

- **Cause.** `scope.repositoryId` is a required free string in [`pi/todo/src/schema.ts`](../../../pi/todo/src/schema.ts), with no format in the tool schema. The spawn bridge compares it with the origin of the checkout and gives neither value in its error ([`pi/unit-bridge.ts`](../../../pi/unit-bridge.ts), line 98). For a repeat dispatch, `placement changed for this origin` and `prepared request was permanently abandoned` ([`src/unit_request.rs`](../../../src/unit_request.rs)) do not name the earlier request or the fix. The fix depends on the state of that request. For an ended request, it is a `todo update` to a new revision ([`docs/todo-workflows.md`](../../todo-workflows.md)).
- **Change.**
  1. `repositoryId` becomes optional. Without it, pi-todo takes the identity from the origin of the session checkout. A unit for another repository still names that repository.
  2. The mismatch error of the bridge shows the given value and the expected value.
  3. Each repeat-dispatch error names the earlier request, its state, and the next call for that state.
- **Pass.** Create a unit with no `repositoryId` and spawn it. Spawn a unit that has `owner/name`: the error shows `github.com/owner/name`. Spawn a queued unit again on another host: the error names the queued ticket and the next call.

### 4. Local files reach a peer without `scp`

- **Cause.** The `transfer_send` description says "another agent on this host" ([`src/mcp.rs`](../../../src/mcp.rs)), but [`src/transfer/peer.rs`](../../../src/transfer/peer.rs) delivers to peers. A transfer needs a live agent with an inbox reader ([`docs/transfer.md`](../../transfer.md)). It cannot go to a job, and nothing can go with a launch. So a script for a peer travels by `scp`.
- **Change.**
  1. Correct the description of `transfer_send`.
  2. `transfer_send` accepts the ID from step 2.
  3. `run` and `spawn` accept `files`. Dogsled stores them on the execution host before the command or the first prompt starts. It reuses the attachment limits, the digest check, and the peer envelope of the transfer code. One environment variable names their directory.
- **No change.** A launch still does not copy commits or uncommitted work. The owner cut that on 10 November ([`plans/repository-transfer.md`](../../../plans/repository-transfer.md)). Changes still need `transfer_send --changes` and an explicit apply.
- **Pass.** From the Mac, run a local script on a peer with one `run` call. Spawn a child on a peer with one input file: the file exists before the first prompt. An 11 MiB file is refused before a write. A peer without the capability refuses before a write.

### 5. One call for a new attempt (decide later)

Today a repeat dispatch needs `todo update` and then `spawn`. Step 3 makes the errors say so. If step 0 still shows repeat-dispatch failures after one week, add `spawn {unit, retry: true}`. The provider issues a new revision. Dogsled prepares a new request that links to the earlier one, as Temporal gives each retry [a new run ID in one chain](https://docs.temporal.io/workflow-execution/workflowid-runid). The call refuses while the earlier attempt can still run. An unreachable host, a failed ticket, or a timeout is not proof that it stopped.

## Decisions for the owner

| Decision | Recommendation | Why |
| --- | --- | --- |
| Does `close` return before the checkout is removed? This revises the choice of `133920cc`, which made the client wait. | Yes | The wait removed the timeouts. It also holds the lead for a median of 99 s for each close |
| Does `repositoryId` become optional? | Yes | 812 of 1,670 hand-written values did not have the form that `spawn` needs. Dogsled can read the correct one |
| Do `run` and `spawn` accept `files` at launch? | Yes | 503 shell calls pushed a script or a patch by `scp` |
| Does a launch also carry the commits or uncommitted work of the caller? The owner cut this on 10 November. | Not in this plan | 132 calls moved a patch or a bundle by hand. With step 4, a job can apply a patch file. Count again after step 4 |
| Does `metrics.db` keep the first line of each failed result? | Yes, on its host only | Without it, each review of failures needs a transcript parse |

## Not in this plan

- **Follow-up to a finished child, and native resume for Claude and Codex.** Leads sent to a finished child 8 times in 30 days. All 665 `spawn` calls asked for a Pi child.
- **Caller idempotency keys for `send` and `spawn`.** Duplicate deliveries were not measured. 40 sends ended with an unknown result at a peer, and 4 of those were in the last two weeks.
- **The hold backlog.** The fleet reports 1,623 holds, and the status publication is 6.5 MB. [`plans/lifecycle-cleanup.md`](../../../plans/lifecycle-cleanup.md) owns retention.
- **Children that end without `done`.** In the last 14 days, 56 of 140 children were closed or dropped with no recorded `done` reply. The cause is not known. Diagnose it as a separate task.
- **Host checks at admission.** A missing profile or directory on the selected host caused 24 `spawn` and `place` failures.
- **Orphans.** Four children are orphans now. For two of them, the pane of the lead is gone. No Pi session on the Mac called `claim` in 30 days. The metrics do not count orphans, so add a count before a design.

## Delivery

| Step | Owns | Depends on |
| --- | --- | --- |
| 0 | `src/metrics/`, and the `metrics` command in `src/cli.rs` and `src/main.rs` | Nothing |
| 1 | `src/close.rs`, `src/preservation.rs`, `src/sweep.rs`, `src/holds.rs`, and the close paths of `src/runtime.rs`, `src/mcp.rs`, `src/cli.rs` | Nothing |
| 2 | The resolver, `src/inbox.rs`, `src/drop.rs`, `src/work.rs`, and the other paths of `src/runtime.rs`, `src/mcp.rs`, `src/cli.rs` | Step 1, because both change the same files |
| 3 | `pi/todo/src/`, `pi/unit-bridge.ts`, `src/unit_request.rs` (error text), `docs/todo-workflows.md` | Nothing |
| 4 | `src/transfer/`, and the launch paths of `src/work.rs`, `src/mcp.rs` | Step 2 |

1. **Order.** Step 0 lands first. Step 3 owns separate files and can run at the same time as step 1. Steps 1, 2, and 4 run in sequence in one lead session.
2. **Checks for each step.** The pre-commit hook, and the tests of the changed files as a job on a fleet host. Then the pass condition on real hosts, with a disposable repository and disposable children. No new end-to-end suite. Full builds run only before a release.
3. **Compatibility.** Each new peer operation has a capability check before a write, as `transfer` has (`TRANSFER_VERSION` in [`src/node.rs`](../../../src/node.rs)). Store changes are additive revisions ([`src/store.rs`](../../../src/store.rs)). Current arguments and result fields stay.
4. **Documentation.** Each step updates `README.md`, `docs/lifecycle.md` or `docs/transfer.md`, and the command reference of the Dogsled skill in the same change.
5. **Measure.** A release and a fleet install need separate approval. One week after the install, run the step 0 command. The gate is zero failures in these classes:
   - Time budget and already gone, for `close`.
   - `result unavailable`, for the ID or ticket of a queued or running child or job.
   - `unknown item`, for a child of the caller.
   - `checkout origin differs from repositoryId`.

   Each `close` refusal that remains must name its holder and a next command.

Stop a step and report in these two cases: a close removes content that no ref holds, or a message reaches a terminal that the launch record does not name. Do not work on the four open orphans or the held checkouts as part of this plan.
