# Dependable Dogsled children: close, address, start, supply, retry, and orphans

**Plan, revision 3 · 2 December 2026.** The work is ordered by 30 days of measured tool failures. The owner answered each open choice in a form on 2 December. This document records those answers as decisions and holds no open question.

## Decisions

The owner made these decisions on 2 December 2026.

| Topic | Decision |
| --- | --- |
| Order | Work from the measured order of revision 2, not from revision 1 (`eca1fecf`) |
| Close | The `close` tool returns `closing` after 30 seconds. The service finishes the close, and the result goes to the inbox |
| Close on a peer | The service of the origin finishes a slow close on a peer. It calls the peer, as it does for a `done` child. The peer gets no queue of its own (owner, second form of 2 December) |
| `repositoryId` | Optional. pi-todo derives it from the origin of the checkout |
| Files | `run` and `spawn` accept `files` at launch. A launch does not carry commits or uncommitted work |
| Metrics | `metrics.db` keeps the first line of each failed tool result, on its own host, masked in reports |
| Retry | `spawn {unit, retry: true}` is part of this plan. If the earlier attempt is still queued, the call cancels it and starts the new one |
| Orphans | The portal shows an orphan under Needs you with its last reply or question. The owner can answer it, hand it to another lead, or close it |
| Children without `done` | This plan diagnoses why children end without a `done` reply |
| Fresh base | Preparation fetches an `origin/<branch>` base before it makes the worktree (owner, third form of 2 December) |
| Kept out | Follow-up to a finished child, native resume for Claude and Codex, idempotency keys, and host checks at admission |

## Steps

| Step | What changes | Measured today (30 days) |
| --- | --- | --- |
| 0 | One command shows why a Dogsled tool fails, and how children end | The causes below needed a one-off transcript parse, as on 18 November |
| 1 | A refused `close` names the next action. A slow `close` finishes in the background | 285 of 418 calls failed. 21 of 48 failed in the last 7 days |
| 2 | One ID works for `read`, `send`, `transfer`, `close`, `drop`, and `cancel` | 224 reads failed with `result unavailable`. 25 drops and 48 sends found no target |
| 3 | `spawn` derives the repository and names the fix for a repeat dispatch | 186 of 665 calls failed. 86 were `repositoryId`. 49 were repeat dispatches |
| 4 | A local file reaches a peer job or child without `scp` | 3 `transfer_send` calls against 735 `scp` commands |
| 5 | One call starts a new attempt of a unit | 49 repeat-dispatch failures |
| 6 | An orphan reaches the owner in the portal | 4 orphans now. No Pi session on the Mac called `claim` in 30 days |
| 7 | Each child that ends without `done` has a known cause | 56 of 140 children in the last 14 days |
| 8 | A new worktree starts from the current remote base | 2 of the 6 children of this plan stopped at startup on a host with an old `origin/main` |

Placement, custody rules, and the loss rule do not change. The portal changes only in step 6.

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
| Follow-up | Claude Code resumes a finished subagent with its history. Dogsled closes a finished child. | Kept out by the owner. Leads sent to a finished child 8 times in 30 days |

## Changes

Each step lists its cause in the source at `f821e4bf`, the change, and a pass condition. Commit `ea5423e8` later moved `src/` and `tests/` to `apps/dogsled/`, and `pi/` to `packages/pi-dogsled/pi/`. The links follow the new layout. A path in code text is the path at `f821e4bf`.

### 0. Report failure causes

- **Cause.** `tool_calls` in [`src/metrics/store.rs`](../../../apps/dogsled/src/metrics/store.rs) stores an error flag and no text. Each investigation parses transcripts again.
- **Change.**
  1. The indexer saves the first line of a failed result. `dogsled metrics --tool NAME --errors` lists the causes with counts. It masks IDs, panes, paths, and host names. The list is a CLI report of the local host, and the portal does not merge it.
  2. The `runs` rows also record the kind of the last `end_turn` call of each child, and if a `done` call was refused. Steps 6 and 7 use this.
  3. The report counts the children that became orphans in the window.
- **Note.** `metrics.db` is derived data, so the schema change rebuilds it from transcripts ([`plans/metrics.md`](../../../plans/metrics.md), D2).
- **Pass.** The command lists the causes of the `close` failures. Their counts add up to the error count of `close`. The runs report shows how many children ended with each `end_turn` kind.

### 1. Close names the next action and stops holding the lead

- **Cause.** The `close` tool in [`src/mcp.rs`](../../../apps/dogsled/src/mcp.rs) calls `runtime::close` with the ten-minute setup budget. That one call runs teardown, both snapshots, normalization, and worktree removal, locally or through SSH ([`src/runtime.rs`](../../../apps/dogsled/src/runtime.rs), [`src/close.rs`](../../../apps/dogsled/src/close.rs)). A closed target is an error (`pane … does not exist`). A hold gives a PID or a job ID and no next action. A hold on a peer gives neither.
- **Change, part A: refusals.** These cover 16 of the 21 failures of the last week.
  1. A close of a closed child returns its saved result.
  2. A hold returns typed fields: the kind of holder, its PID or job ID, and the next command. A peer sends these fields and no text, as the refusal codes do today.
  3. The operation saves the start time of each stage. The next slow close then shows which stage took the time.
- **Change, part B: duration.**
  1. The call runs the refusal checks and saves the close request. It waits for the result for at most the 30-second call budget (`budget::CALL_LIMIT`). After that, it returns `closing` with the operation ID.
  2. The service finishes the saved operation, as it does for `done` handoffs and stopped orphans ([`src/sweep.rs`](../../../apps/dogsled/src/sweep.rs)). It reuses `preservation::Operation` ([`src/preservation.rs`](../../../apps/dogsled/src/preservation.rs)). There is no second close path. For a child on a peer, the service of the origin calls the peer, as `sweep::close` does for a `done` child. The peer keeps its saved operation, so a repeat replays it.
  3. The service continues only from a stage that a repeated close continues today. An entered teardown with an unknown outcome still waits for `--rerun-teardown`.
  4. The owner gets one inbox record with the result: closed, with the branch and recovery ID, or held, with the typed fields. `read` shows the same result. A repeat during `closing` returns the same operation.
- **No change.** The loss rule, preservation, and the busy check stay. The CLI command still waits and prints the result. A `closing` child counts as open for the `done` of its owner.
- **Reference.** Kubernetes accepts a delete, marks the object, and [removes it when cleanup finishes](https://kubernetes.io/docs/concepts/overview/working-with-objects/finalizers/).
- **Pass.** In a disposable repository on a peer: close a child with a teardown that runs for one minute. The call returns `closing` after 30 seconds. Restart the service during the close. The same operation finishes and one inbox record arrives. Close the child again and get the saved result. Start a process in the worktree and close: the refusal names the process and the command to inspect it. No file is lost in any case.

### 2. One ID from spawn to drop

- **Cause.** Each verb resolves its target in its own way. `read` takes an item ID, pane, or name (`runtime::recorded_item`). `close` takes a pane, or the name or ID of an open child (`runtime::named_child`). `send` and `transfer` take a live pane or agent name from the fleet probe ([`inbox::resolve`](../../../apps/dogsled/src/inbox.rs)). `drop` takes an item ID only ([`src/drop.rs`](../../../apps/dogsled/src/drop.rs)). `cancel` takes a ticket only. A queued `spawn` or `run` returns `{queued, ticket}` (`runtime::start_using`). The ticket ID is not the request ID that becomes the item ID ([`work::enqueue`, `work::item`](../../../apps/dogsled/src/work.rs)).
- **Change.**
  1. `spawn` and `run` always return `id`, the request ID. They keep `ticket`.
  2. One resolver serves `read`, `send`, `transfer_send`, `close`, `drop`, and `cancel`. It accepts the ID or the ticket. Names and panes stay as explicit forms with their current rules. `send` also accepts `lead-<id>`, as `close` does.
  3. `read` of a queued or starting child or job returns its state.
  4. `send` and `transfer_send` by ID deliver only to the terminal in the launch record. A reused pane or name gets nothing.
  5. A call with an ID needs no `host`. The origin record gives the route.
- **No change.** An ID is valid on the host that issued it. Items stay owner-host records. There is no fleet-wide ID and no new store.
- **Pass.** Queue a job and a child on a full host. `read` by the returned ID shows `queued`, then `working`, then the result, with no `host` argument. Send, transfer, close, and drop by the same ID. Reuse the pane with another agent: a send to the old ID is refused and the new agent gets nothing.

### 3. Spawn derives the repository and names the next call

- **Cause.** `scope.repositoryId` is a required free string in [`pi/todo/src/schema.ts`](../../../packages/pi-dogsled/pi/todo/src/schema.ts), with no format in the tool schema. The spawn bridge compares it with the origin of the checkout and gives neither value in its error ([`pi/unit-bridge.ts`](../../../packages/pi-dogsled/pi/unit-bridge.ts), line 98). For a repeat dispatch, `placement changed for this origin` and `prepared request was permanently abandoned` ([`src/unit_request.rs`](../../../apps/dogsled/src/unit_request.rs)) do not name the earlier request or the fix. The fix depends on the state of that request. For an ended request, it is a `todo update` to a new revision ([`docs/todo-workflows.md`](../../todo-workflows.md)).
- **Change.**
  1. `repositoryId` becomes optional. Without it, pi-todo takes the identity from the origin of the session checkout. A unit for another repository still names that repository.
  2. The mismatch error of the bridge shows the given value and the expected value.
  3. Each repeat-dispatch error names the earlier request, its state, and the next call for that state.
- **Pass.** Create a unit with no `repositoryId` and spawn it. Spawn a unit that has `owner/name`: the error shows `github.com/owner/name`. Spawn a queued unit again on another host: the error names the queued ticket and the next call.

### 4. Local files reach a peer without `scp`

- **Cause.** The `transfer_send` description says "another agent on this host" ([`src/mcp.rs`](../../../apps/dogsled/src/mcp.rs)), but [`src/transfer/peer.rs`](../../../apps/dogsled/src/transfer/peer.rs) delivers to peers. A transfer needs a live agent with an inbox reader ([`docs/transfer.md`](../../transfer.md)). It cannot go to a job, and nothing can go with a launch. So a script for a peer travels by `scp`.
- **Change.**
  1. Correct the description of `transfer_send`.
  2. `transfer_send` accepts the ID from step 2.
  3. `run` and `spawn` accept `files`. Dogsled stores them on the execution host before the command or the first prompt starts. It reuses the attachment limits, the digest check, and the peer envelope of the transfer code. One environment variable names their directory.
- **No change.** A launch still does not copy commits or uncommitted work. The owner cut that on 10 November ([`plans/repository-transfer.md`](../../../plans/repository-transfer.md)). Changes still need `transfer_send --changes` and an explicit apply.
- **Pass.** From the Mac, run a local script on a peer with one `run` call. Spawn a child on a peer with one input file: the file exists before the first prompt. An 11 MiB file is refused before a write. A peer without the capability refuses before a write.

### 5. One call starts a new attempt of a unit

- **Cause.** A second `spawn` of one unit revision with another placement is a conflict (`placement changed for this origin` in [`src/unit_request.rs`](../../../apps/dogsled/src/unit_request.rs)). pi-todo binds one revision to one execution and needs a `todo update` before another ([`crates/todo-core/src/provider.rs`](../../../crates/todo-core/src/provider.rs), [`operations.rs`](../../../crates/todo-core/src/operations.rs)). The spawn bridge has no retry path ([`pi/unit-bridge.ts`](../../../packages/pi-dogsled/pi/unit-bridge.ts)). The lead must know these rules and make two or three calls.
- **Change.** `spawn {unit: {id}, retry: true}` takes the same placement arguments as `spawn`. The result depends on the earlier attempt:

  | Earlier attempt | Result of the call |
  | --- | --- |
  | Queued, not admitted | The bridge cancels the ticket, applies the `not_started` settlement, takes a new revision, and dispatches. Cancellation is atomic against admission ([`work::cancel`](../../../apps/dogsled/src/work.rs)) |
  | Ended, and its binding is released | The bridge takes a new revision and dispatches |
  | Launched, and it can still run | Refused. The error names the child ID, its state, and the next call: `send` or `close`. This includes a stopped child that is open, a `closing` child, and a child on a host that does not answer |
  | The unit is completed or dropped | Refused. Completed and dropped units cannot restart ([`docs/todo-workflows.md`](../../todo-workflows.md)). The error says to add a follow-up unit |

  1. The provider gets one new capability method that starts a new revision of a unit with no held binding. It applies the rule that `todo update` applies today. The contract fields do not change.
  2. The new request records the ID of the earlier request. `read` of each ID names the other. Temporal links the runs of one workflow [in the same way](https://docs.temporal.io/workflow-execution/workflowid-runid).
  3. A `spawn` without `retry` does not change. It gives the errors of step 3.
- **No change.** There is never a second writer for one unit. A timeout, a failed ticket, or an unreachable host is not proof that the earlier attempt stopped.
- **Pass.** Queue a unit on a full host and retry it on another host: one call, the first ticket is cancelled, and one child starts. Retry a unit with a working child: the call is refused and names the child. Close that child and retry: a new child starts on the same branch, and `read` names the earlier request. Retry at the moment of admission: one child starts, never two.

### 6. An orphan reaches the owner in the portal

- **Cause.** A child is an orphan when the pane of its custodian is gone or its session ended ([`custody::classify`](../../../apps/dogsled/src/custody.rs)). The service closes an orphan that is done or stopped ([`src/sweep.rs`](../../../apps/dogsled/src/sweep.rs)). A working, asking, or blocked orphan stays open. Its replies and questions go to no one ([`src/holds.rs`](../../../apps/dogsled/src/holds.rs), `child_event_undelivered`). Only `dogsled status` lists it. The portal has no row for a child without a lead ([`PRODUCT.md`](../../../PRODUCT.md), principle 7).
- **Change.**
  1. The portal publication includes each orphan with its state, its last reply, and its open question.
  2. The portal shows the orphan under Needs you.
  3. **Answer** sends the text of the owner to the inbox of the child. An open `ask` form is answered as for any child.
  4. **Hand to a lead** gives custody to a lead that the owner selects. The service makes the claim with the live pane and session of that lead ([`custody::claim`](../../../apps/dogsled/src/custody.rs)). Later replies go to that lead.
  5. **Close** uses the close of step 1.
  6. `PRODUCT.md` principle 7 gets this exception.
- **Wireframe first.** Draw the orphan item and its three actions in Squig, in `docs/plans/subagent-lifecycle/orphans.squig.json`. The owner reviews the wireframe before UI code starts.
- **No change.** The service still closes done and stopped orphans. `claim` still works for a lead. A hand-over does not change the original owner or the task binding.
- **Pass.** With disposable children: end the pane of a lead that has one working child and one blocked child. The two children appear under Needs you with the last reply and the blocker. Answer the blocked child in the portal: it continues. Hand the working child to another lead: its next reply reaches the inbox of that lead. Close a child from the portal.

### 7. Each child that ends without `done` has a known cause

- **Measured.** Of the 140 children of the last 14 days, 79 ended with a `done` handoff. 48 were closed with no reply, and 8 were closed with a reply and no `done`. 36 of the 48 have a recovery snapshot, which an explicit close makes. The 48 lived for a median of 92 minutes. The 79 lived for a median of 23 minutes.
- **First cause.** Nine of the local children have a readable transcript. Five of them called `end_turn` with kind `done`, and the call succeeded. None had closed its unit with `todo done`. Each stayed open until its lead closed it, 6 minutes to 3.5 days later. Commit `f5664148` (2 December) refuses that `done` and names the open unit. No release contains it yet.
- **Second cause.** For two more, `done` was refused for uncommitted changes. The child then ended with `blocked` or `reply` and stayed open.
- **Work.**
  1. After the release of `f5664148`, use the step 0 report on each host for one week.
  2. Group each child that ended without `done` by its last `end_turn` kind, a refused `done`, and how it was closed.
  3. For each group, name the cause in the source, or state that the lead closed the child on purpose.
  4. Report the groups to the owner. A cause that needs a product choice goes to the owner as a form. A defect gets its own fix.
- **Pass.** Each child of that week that ended without `done` is in a group with a cause. No child that called `done` with success is still open after its turn ended.

### 8. A new worktree starts from the current remote base

- **Cause.** Preparation fetches an `origin/<branch>` base only when the ref does not resolve ([`prepare.rs`](../../../apps/dogsled/src/prepare.rs), `local_guarded`). A ref from an earlier fetch resolves, so a peer uses it as it is. On 2 December a worktree on momokaya-2 started one commit behind `origin/main` and did not contain its brief. The agent read the missing file, and Pi 1.5.2 then stopped with an uncaught `AbortError`. An earlier child stopped in the same way on the same host. Children on netcup had a current ref and started.
- **Change.** For an `origin/<branch>` base, preparation fetches that one branch before it resolves the base, each time. A fetch that cannot run or that fails refuses the preparation. Dogsled does not use the older ref.
- **No change.** A base that is a local branch or a commit is not fetched. The Pi fault is in third-party code, and this plan does not change it.
- **Pass.** With real repositories: a clone that is one commit behind its remote prepares a branch at the commit of the remote. With the remote out of reach, the preparation is refused and makes no branch and no worktree.

## Not in this plan

- **Follow-up to a finished child, and native resume for Claude and Codex.** The owner kept these out. Leads sent to a finished child 8 times in 30 days, and all 665 `spawn` calls asked for a Pi child.
- **Caller idempotency keys for `send` and `spawn`.** The owner kept these out. Duplicate deliveries were not measured.
- **Host checks at admission.** The owner kept these out. A missing profile or directory on the selected host caused 24 `spawn` and `place` failures.
- **Commits or uncommitted work at launch.** The owner cut this on 10 November and confirmed the cut on 2 December.
- **The hold backlog.** The fleet reports 1,623 holds, and the status publication is 6.5 MB. [`plans/lifecycle-cleanup.md`](../../../plans/lifecycle-cleanup.md) owns retention.

## Delivery

| Step | Owns | Depends on |
| --- | --- | --- |
| 0 | `src/metrics/`, and the `metrics` command in `src/cli.rs` and `src/main.rs` | Nothing |
| 1 | `src/close.rs`, `src/preservation.rs`, `src/sweep.rs`, `src/holds.rs`, and the close paths of `src/runtime.rs`, `src/mcp.rs`, `src/cli.rs` | Nothing |
| 2 | The resolver, `src/inbox.rs`, `src/drop.rs`, `src/work.rs`, and the other paths of `src/runtime.rs`, `src/mcp.rs`, `src/cli.rs` | Step 1, because both change the same files |
| 3 | `pi/todo/src/`, `pi/unit-bridge.ts`, `src/unit_request.rs` (error text), `docs/todo-workflows.md` | Nothing |
| 4 | `src/transfer/`, and the launch paths of `src/work.rs`, `src/mcp.rs` | Step 2 |
| 5 | `pi/unit-bridge.ts`, `pi/unit-protocol.ts`, the provider capability in `pi/todo/src/` and `crates/todo-core/`, `src/unit_request.rs` | Steps 2 and 3 |
| 6 | The wireframe, `portal-types/`, `web/`, `src/web/`, the hand-over path of `src/custody.rs`, `PRODUCT.md` | Steps 1 and 2 |
| 7 | No source file. It is a read-only diagnosis | Step 0 and a release that contains `f5664148` |
| 8 | `apps/dogsled/src/prepare.rs` and its tests | Nothing |

1. **Order.** Step 0 lands first. Step 3 owns separate files and can run at the same time as step 1. Steps 1, 2, and 4 run in sequence in one lead session. Step 5 follows step 3. Step 6 follows step 2, and its wireframe can start at once.
2. **Checks for each step.** The pre-commit hook, and the tests of the changed files as a job on a fleet host. Then the pass condition on real hosts, with a disposable repository and disposable children. No new end-to-end suite. Full builds run only before a release.
3. **Compatibility.** Each new peer operation has a capability check before a write, as `transfer` has (`TRANSFER_VERSION` in [`src/node.rs`](../../../apps/dogsled/src/node.rs)). Store changes are additive revisions ([`src/store.rs`](../../../apps/dogsled/src/store.rs)). Current arguments and result fields stay.
4. **Documentation.** Each step updates `README.md`, `docs/lifecycle.md` or `docs/transfer.md`, and the command reference of the Dogsled skill in the same change.
5. **Measure.** A release and a fleet install need separate approval. One week after the install, run the step 0 command. The gate is zero failures in these classes:
   - Time budget and already gone, for `close`.
   - `result unavailable`, for the ID or ticket of a queued or running child or job.
   - `unknown item`, for a child of the caller.
   - `checkout origin differs from repositoryId`.
   - `placement changed for this origin`, for a call with `retry`.

   Each `close` refusal that remains must name its holder and a next command. Each orphan with an open question must show under Needs you.

Stop a step and report in these three cases:

- A close removes content that no ref holds.
- A message reaches a terminal that the launch record does not name.
- Two children run for one unit.

Do not work on the four open orphans or the held checkouts as part of this plan.
