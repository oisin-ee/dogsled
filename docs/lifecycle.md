# Agent lifecycle and recovery

This guide describes the behavior in the current `main` source.
It does not describe the versions installed on fleet hosts.
The [approved plan](../plans/lifecycle-cleanup.md) also includes work that is not yet released.

## Agent states

Dogsled derives one lifecycle state from recorded evidence.
Herdr terminal observations remain separate inputs for capacity and safety decisions.
Herdr `done` means that a turn ended. It does not prove task completion.

| State       | Evidence and meaning                                                                                               |
| ----------- | ------------------------------------------------------------------------------------------------------------------ |
| `queued`    | A pending ticket waits for admission, without execution evidence.                                                  |
| `starting`  | Correlated admission or launch evidence shows startup in progress.                                                 |
| `working`   | Herdr reports an active turn.                                                                                      |
| `waiting`   | The turn ended. The agent owns open items or pending or admitting child tickets.                                   |
| `asking`    | The turn ended with an explicit `ask` signal. The agent needs an answer.                                           |
| `blocked`   | The agent recorded a `blocked` signal, or Herdr reports an approval dialog.                                        |
| `finishing` | Dogsled accepted `done`. The final reply, turn seal, or required terminal evidence remains pending.                |
| `done`      | Dogsled recorded the final handoff and its required terminal evidence.                                             |
| `stopped`   | The turn ended without a signal or open child work.                                                                |
| `lost`      | The assigned host is unavailable, or correlated evidence proves that the pane disappeared without a final handoff. |
| `unknown`   | Missing, unreadable, or contradictory evidence prevents a state decision.                                          |

A recorded handoff remains terminal if its host later becomes unavailable.
Silence never proves completion. Missing agent data alone never proves startup.

The board separates agent state, resource closure, and retained results:

| Group          | Meaning                                                                                                |
| -------------- | ------------------------------------------------------------------------------------------------------ |
| NEEDS YOU      | Questions, blockers, stopped agents, lost agents, unknown evidence, stale output, or closure blockers. |
| READY TO MERGE | A retained branch awaits integration. This group describes a result, not an agent state.               |
| WORKING        | Agents in `starting`, `working`, `waiting`, or `finishing`.                                            |
| QUEUED         | Tickets in `queued`.                                                                                   |

A working agent with stale transcript output can require attention without a state change.
A missing branch does not prove a merge.

Source: [`src/lifecycle.rs`](../src/lifecycle.rs) and [`src/board.rs`](../src/board.rs).

## End a turn

End each turn with the native `end_turn` tool, `end_turn({ kind, message })`.
The message is the turn's final reply. Its kind is one of five:

- `done`: the final handoff.
- `ask`: a question form for the owner. It needs `questions`.
- `blocked`: an external blocker.
- `waiting`: wait for child work that the agent owns. It is refused when the agent owns none.
- `reply`: any other turn. It records no signal.

A refused call returns an error, records nothing, and pins nothing.
A successful call pins its message as the reply of the turn.
The portal, `read`, and the inbox show the pinned message, even after later check-ins, reminders, or work.
The portal folds that later content under "N follow-ups". Only a new `end_turn` call replaces the pinned message.
A successful call also ends the run where the harness lets it:

- Pi: the native tool ends the run.
- Claude Code: the plugin's `PostToolUse` hook returns `continue: false`, so Claude writes nothing after the reply. If inbox records or a stop reminder wait, the hook gives them to Claude instead, and the run continues. Claude Code runs no Stop hook after this stop.
- Codex: a hook cannot end the run. Codex can write after the call, and the portal folds that text.
The todo reminder does not fire after a successful `end_turn`.
Without `end_turn`, each check-in or reminder starts a new group, so the reply to the owner stays visible.
A `done` call also saves its message on the done mark, and the handoff uses it as the final reply.
Codex in code mode calls tools from a script, so its transcript does not show the call.
For Codex, the portal and `read` use the fallback, but the `done` handoff still uses the saved message.

Dogsled also derives `waiting` from ownership records.
The CLI exposes the same signals:

```sh
dogsled end-turn --kind done --message "Merged in #12."
dogsled end-turn --kind ask --message "I need one choice." --questions questions.json
dogsled end-turn --kind ask --message "Please review the plan." --document plans/plan.md
dogsled done
dogsled ask "Which API owns this operation?"
dogsled blocked "The required host is unavailable."
dogsled send CHILD --message "Use the repository API."
```

For managed agents, use the native `end_turn` tool, not the shell commands, for final completion.
If the worker has an imported unit, close the unit with `todo` first. Until then, Pi refuses `end_turn` with kind `done`.
Call `end_turn` with kind `done` as the last action of the final turn, with the final reply as its message.

`done` refuses open children, pending or admitting child tickets, closed children whose branches are not merged, gone or dropped, and uncommitted work in a managed agent checkout.
A local retained branch protects commits during normal handoff.
The child host captures the final reply and closes eligible resources after the turn ends.
Closure can still refuse when a safety condition changes.

`ask` and `blocked` do not complete the task.
They do not require a clean checkout or finished children.
Each signal binds to the execution, harness session, and turn.
An identical same-turn retry succeeds. A conflicting same-turn signal refuses without a change.
An explicit question or blocker takes priority over inferred `waiting`.

The owner receives the question or blocker through its inbox.
For a signal with no form, such as `dogsled ask`, the owner answers through `send`.
The next positively identified turn clears the visible signal, but not an undelivered event.
A signal is not a done handoff, so the handoff pass never treats it as one.

A signal record, a done call that never sealed, or any record whose branch the owner dropped can outlive its pane.
Retention removes such a record when all of these are true:

- its pane is gone;
- it names no item, or its item is closed or already expired;
- it keeps no open branch;
- it is older than the record retention time.

Removing it releases nothing. For a done call whose item another close already closed, the handoff pass also no longer warns that the removed checkout handoff is unproven.

A sealed done handoff can also lose its pane to another close before the handoff pass closes it.
The pass then records the missing closure, and closes nothing, when all of these are true:

- its pane is gone;
- it keeps no open branch;
- it names no item, or its item is closed with a done reply, or its item is kept only on the owner's host;
- the owner released its launch.

Retention then removes it like any closed handoff. A closed handoff that names no item has no launch or item to keep, so it needs only its age and no open branch.
Questions and blockers never replace the final reply.

### Ask

`end_turn` kind `ask` needs exactly one of these:

- `document`: a Markdown plan file in the working directory. Each fenced `question` block in it holds one question as JSON. Dogsled saves each local Markdown image, such as `![caption](shot.png)` with the path relative to the plan file, so the owner sees it in place. A missing or unreadable image refuses the ask.
- `questions`: a form with no plan, as `{ title?, description?, questions: [...] }`.

The other kinds refuse both.
Dogsled saves the ask, the turn that asked it, and the ask signal in one transaction.
If the transaction fails, Dogsled saves none of them.
Local image paths in the ask go into the attachment store.

A new ask from the same session with the same document is the next revision of that ask.
The owner's notes move to the matching lines of the new revision.

Dogsled refuses `ask` when the agent's terminal has no dogsled inbox reader, so the outcome cannot get to the agent.
It records nothing.

In autonomous mode, Dogsled closes the ask itself. It approves a plan and sends the recommended answers.
It records each choice as a decision. If a question has no recommended answer, Dogsled refuses the ask.

A retry in the same turn returns the ask that is already open.
A lead can end with `ask`. Dogsled posts the ask and records no signal for the lead.

The owner chooses one outcome: **Approve**, **Request changes**, **Send answers**, or **Reject**.
Dogsled then puts one inbox record of kind `answer` for the agent, in the same transaction as the outcome.
The record text gives the outcome, the answers, and the owner's notes.
**Dismiss** closes the ask and sends nothing to the agent.
Withdrawal or a later `end_turn ask` from the same pane also closes the ask.

### End states on the portal

The portal shows how each turn ended as a glyph, not as text.
Each glyph has an `aria-label`.

| Kind | Glyph | Where |
| --- | --- | --- |
| `reply` | Blue unread dot | Right edge of the row |
| `ask` | Yellow disc with `?` | Needs you card, lead row, pinned reply |
| `blocked` | Yellow square with `!` | Needs you card, Workers tab, pinned reply |
| `waiting` | Green ring with a centre dot, and one pip for each worker | Lead row, Now panel, pinned reply |
| `done` | Indigo disc with a check | Workers tab Done group, lead row, pinned reply |

The published agent has an `ending` field with the kind.
Dogsled sets it from the lifecycle state: asking, blocked by a signal, waiting, finishing or done.
For a turn with no signal, such as a lead's `ask`, it uses the kind of the `end_turn` call that pinned the final reply.
The field is absent while the agent works.
A `blocked` ending also adds a Needs you item with the message as its title.

### Dismiss from Needs you

**Dismiss** sends no reply to the agent.

| Item | Effect |
| --- | --- |
| Ask | Closes the ask without an outcome. A new ask with the same plan opens a new ask. |
| Blocked | Hides this blocker from Needs you. The Workers tab still shows the agent as blocked. |
| Idle | Hides the item for this worker message without marking the message as read. |

A new blocker or worker message can add a new item.
A terminal prompt has no **Dismiss** action. It leaves Needs you when it leaves the terminal.

Source: [`src/done.rs`](../src/done.rs), [`src/items.rs`](../src/items.rs), and [`src/inbox.rs`](../src/inbox.rs).

## Stopped agents and orphans

The watchdog sends a recorded prompt for an eligible stop:

> End your turn with end_turn: done, ask, blocked, waiting, or reply.

The prompt uses a stable message ID. Delivery retries do not create another prompt.
The watchdog limits prompts across the same session to prevent a prompt loop.
A stopped agent with a live owner remains under NEEDS YOU.

If the current custodian is gone, the sweep can close a positively identified stopped orphan.
It records the last reply before closure.
A unit-bound orphan receives resource-only closure. Its task binding remains unresolved.
This path does not create a final handoff or prove task completion.
The owner's close of the orphan's lead, or of its vanished owner pane, ends the task.
That prune then reads the host's terminal evidence for the task and releases it.

Owner close and stopped-orphan close save uncommitted work in pinned recovery snapshots before checkout removal.
If preservation cannot prove that content is saved, the checkout remains.
The orphan rule protects `working`, `waiting`, `asking`, `blocked`, `finishing`, `unknown`, and `lost` agents.
Ordinary recorded `done` handoffs use their own closure rules.

The sweep removes tagged build output from unused linked worktrees whose branches have landed, but only after 24 hours without a write.
If free disk space is below the admission gate, the sweep removes tagged build output from every unused linked worktree without an age check.
Before removal, it checks the checkout and tag again. It also checks the age again for build output that it selected by the 24-hour rule.
It does not remove build output from the main checkout. Doctor reports untagged `target/` directories without offering removal.

Source: [`src/watchdog.rs`](../src/watchdog.rs), [`src/sweep.rs`](../src/sweep.rs), and [`src/close.rs`](../src/close.rs).

## Close and inspect recovery

```sh
dogsled close CHILD --host HOST
dogsled recovery list --repo /path/to/repo
dogsled recovery show RECOVERY_ID --repo /path/to/repo
dogsled recovery restore RECOVERY_ID --repo /path/to/repo --to /path/to/new-checkout
dogsled recovery restore RECOVERY_ID --repo /path/to/repo --to /path/to/new-checkout --branch recovered/work
```

`dogsled close` waits for the result. Close refuses busy work and removal that loses unsaved content.

For an owned child, the `close` tool can return `closing` after 30 seconds. The service sends the result to your inbox. A `closing` child still counts as open for `done`.

If the owner closes the same child again by ID, name, or pane, Dogsled returns the saved pane, retained branch, and recovery.
The JSON result sets `already_closed`. Dogsled does not contact the execution host or run teardown again.
If a new open item uses the pane, the pane does not select the old result.

A held close names the holders and gives a command for each, also when the child is on a peer.
Close records when each preservation stage starts. A refusal from the operation shows the current stage and its age when known.
Explicit owner close and stopped-orphan close pin verified recovery snapshots before they remove supported dirty checkouts.
These paths can retain unmerged commits locally without pushing them.
Normal handoff, prune, and other cleanup paths retain their existing loss checks.
Explicit close can restore tracked deletions alone when retained refs protect the tip.
Managed checkouts use the lock reason `agent:worktree`.
Shared checkouts remain while another agent, open item, or busy pane uses them.
A clean detached checkout can close when the default branch or freshly fetched remote refs protect its HEAD.
Dogsled does not create a branch implicitly for a detached checkout.
Close saves the initial snapshot before teardown.
After successful teardown, close saves changed content again before normalization and unforced removal.
A failed or unknown teardown keeps the checkout and its resources.
Dogsled does not automatically repeat an entered teardown with an unknown outcome.
After you inspect the checkout, `dogsled close --rerun-teardown <pane>` runs that teardown again. It does so only when the checkout still matches its initial snapshot.
A teardown that exited with a failure runs again on the next close, after the checkout matches its initial snapshot.
The next close resumes an interrupted normalization from its pinned snapshot.
It continues only when each live path holds its snapshot content, its HEAD content, or nothing.
Other content keeps the checkout for inspection.
When a preserved close fails, the host that ran it saves the error with the operation.
A failed teardown keeps its own saved reason.
A peer does not get that error text, so every refusal that names the close to run again also names this failure.
Shared ownership, changed checkout identity, and unsupported content prevent removal.

Recovery snapshots keep HEAD, the staged index, and working content in local Git refs.
They can preserve untracked files, binary content, deletions, renames, symbolic links, and executable modes.
The snapshot code refuses content that Git cannot store without loss.
Examples include a conflicted index, a dirty submodule, a nested repository, and unsupported file types.
Snapshots exclude ignored files, so ignored content, such as package checkouts in build output, never blocks a close.
Dogsled neither pushes nor expires `refs/dogsled/recovery/<id>`.

`list` and `show` inspect archived snapshots after the original checkout disappears or the process restarts.
Invalid entries remain visible with an error.
There is no separate public snapshot-creation command.
Owner close and stopped-orphan close create snapshots through durable preservation operations.
A successful preservation reports `saved (recovery <id>)` and retains recovery metadata with the resource result.
This result does not complete the original task or prove that its branch merged.
An unfinished preservation operation whose pane is gone can never resume, because each step checks the original pane again.
A close of its closed item replays the saved result, and a close of the bare pane on a peer carries no item request.
The next sweep on the operation's host withdraws it under the ordinary loss rule, as the owner's close of the gone pane does.
The sweep removes the checkout only when refs already hold its content. Otherwise the checkout remains, and the sweep reports why.
The recovery ref stays pinned. An interrupted teardown still waits for the owner's inspection.

`restore` always creates an independent checkout at a new destination.
It refuses an existing destination or a changed recovery ref.
It restores the saved index, exact file bytes, and modes without setup hooks or content filters.
Without `--branch`, it restores a detached HEAD when the snapshot has a commit.
The optional branch must be new.

The restored checkout does not adopt the original task, admission, preparation, capacity grant, pane, or custody.
Restore does not resume the original execution or complete its task.
The recovery ref remains pinned after restore.

The recovery command accepts an explicit `--host HOST` before its subcommand.
It does not select another host or fall back to local recovery after a peer error.

Source: [`src/preservation.rs`](../src/preservation.rs), [`src/runtime.rs`](../src/runtime.rs), and [`src/cli.rs`](../src/cli.rs).

## Close a lead

```sh
dogsled close LEAD_NAME
```

Who closes the lead sets what closes:

| Close | What closes |
| --- | --- |
| An agent: the `close` tool, or `dogsled close` in an agent's pane | The lead's pane only, and only when the lead is idle. Its repository, children, and branches stay. |
| The owner: **Close** on the portal, the sidebar, or `dogsled close` in a terminal that runs no agent | The lead's pane, all its children, and their branches. |

When you close a lead, Dogsled:

1. Closes the lead's pane, also when the lead is in a turn. The lead cannot start new work after this step.
2. Records the prune, and cancels the queued launches of the lead and its children.
3. On each service pass, on every host:
   - stops each running job of the lead;
   - closes each child whose turn has ended, as your own `dogsled close` does, and saves uncommitted work as a pinned recovery;
   - drops each closed child's retained branch, locally and on origin, as `dogsled drop` does.
   - releases each task that the lead dispatched while it ran, as the lead's provider would, when the task's host has terminal evidence. A task that is still running waits for its evidence.
   - acknowledges the terminal event of each released task, as the lead's provider would, so that the task's request finishes. This includes a task whose child another session claimed: a claim moves the child, never its task. The custodian still receives the event.

A closed lead holds nothing on its host. Its request validity stays in its record, but no longer shows as a hold.

A child in a turn finishes that turn first. Dogsled then closes it and drops its branch, with no action from you.
If a child cannot close, for example because its host is unavailable or its checkout is held, the service log names the reason. The next pass tries again.
The lead's name, pane, or `lead-<id>` selects the lead.

A lead that disappears without a close, for example in a crash or a restart, is not pruned.
Its leftover branches show in the portal's toolbar list, where **Drop** deletes each one.
You can still close such a lead as its owner, by its name or `lead-<id>`, and the close prunes its work.
This also applies when another terminal now uses the lead's pane ID and the lead's terminal is in no pane. That pane is not the lead's, so it stays open.
An agent's close of such a lead is refused.

### Close a vanished owner

Only a task's owner pane can release the task's references on its host.
A session that is not a lead, or a lead closed without its prune, keeps its tasks after its pane is gone, and no provider can release them.
To release them, run `dogsled close PANE` with the gone pane in a terminal that runs no agent.
Dogsled accepts the pane only if all of these conditions are true:

- the pane is gone from this host;
- no open lead or child names the pane;
- the pane still owns a queued launch or a task that is not released and settled.

Dogsled then records the prune and cancels the pane's queued launches.
On each service pass, it releases each task that the pane dispatched before the close, as the pane's provider would, when the task's host has terminal evidence.
When the host acknowledges the release, Dogsled also acknowledges the task's terminal event, so that the task's request finishes.
A task that a later session dispatches in a reused pane ID is not released.
An agent's close never releases an owner's tasks, and a pane that disappears without a close releases nothing.

A finished prune, of a lead or of a vanished owner, can still leave a task that is not settled.
For example, an older service can finish the prune on the same store while an update replaces it.
Each service pass then releases and settles that task in the same way. The rest of the prune stays finished.

Source: [`src/lead_prune.rs`](../src/lead_prune.rs), [`src/owner_prune.rs`](../src/owner_prune.rs), [`src/close.rs`](../src/close.rs), and [`src/runtime.rs`](../src/runtime.rs).

## Restart a session

```sh
dogsled restart                       # the calling agent restarts itself
dogsled restart api-dups --message 'Continue with the tests.'
dogsled restart w9:p1 --host netcup
```

A restart ends a Pi agent and starts it again in the same pane, on the same session file.
The conversation, name, model, and thinking level stay. A child also keeps its profile prompts, its `pi_args`, its child contract, and its unit seed.
The agent's children stay in its custody, and its inbox keeps its records.

The same restart runs from `dogsled restart`, the MCP `restart` tool, `/restart` in Pi, and **Restart session** in the portal.

| Caller | What it can restart |
| --- | --- |
| An agent | Itself, and a child in its custody, on any host. |
| The owner: a terminal that runs no agent | Any Pi session. |
| The owner: the portal | Any Pi session on a connected host. |

Only Pi restarts. Dogsled refuses another harness and names it.
Dogsled also refuses a Pi that it did not launch when the Pi start command has a flag that the session does not keep, such as `--tools` or `-e`. The refusal names the flags. Quit that Pi and start it again yourself.

A restart never interrupts a turn:

1. The pane's host records the restart. Each pane has at most one open restart; a second request gets the open one.
2. The Dogsled Pi extension agrees to quit through serve. Pi quits when its current turn ends. An agent that restarts itself must end its turn.
3. The host's serve waits until the same terminal is back at its shell prompt.
4. Serve starts Pi again with `herdr agent start` in that terminal, with `--session <file>` and the launch flags.
5. When Herdr reports Pi on the same session file, the restart is done. The optional message goes to the agent's inbox and starts its next turn.

An agent that asked to restart another agent gets the result in its inbox.

A restart ends in one of these states:

| State | Meaning |
| --- | --- |
| `done` | Pi runs the session again in the same terminal. |
| `failed` | Pi did not agree to quit and keeps running, or Pi did not start again. Dogsled keeps the cause, Pi's last output, and the command that resumes the session by hand. |
| `abandoned` | The pane closed, its terminal changed, or another session started in the pane. |

Run the same restart again to retry a failed one. When Pi is no longer running, the retry starts it again at once.
A Pi whose extension is older than restart support does not answer, so the restart fails and Pi keeps running.
When serve stops during a restart, the next serve continues it. A start that serve did not see end is recorded as failed and can be retried.

In the portal, open the agent and press **Restart session** in its header.
The header shows "Restarts after this turn" until Pi quits, then "Starting again on its session".
The pane's host publishes where its restarts are, so the portal shows the same state for a local and a remote agent.
A failed restart keeps the agent in the list as `stopped`. Its header shows the cause, the command that resumes the session by hand, and the end of Pi's output.
Press **Restart session** again to retry it.

While a restart is open, custody reads the restarting agent's session as running, and the inbox keeps the records of its terminal.
A failed or abandoned restart releases both, so the usual orphan rules apply again.

Source: [`src/restart.rs`](../apps/dogsled/src/restart.rs), [`src/restart/driver.rs`](../apps/dogsled/src/restart/driver.rs), [`src/restart/marks.rs`](../apps/dogsled/src/restart/marks.rs), and [`pi/settings.ts`](../packages/pi-dogsled/pi/settings.ts).

## Repository lock and checkout identity

Repository lifecycle operations share a lock in the canonical Git common directory.
Close, prune, preparation, handoff, and recovery restore use this lock before their final ownership decisions.
They retain protection through record reconciliation.

A repository's setup command does not hold this lock, so other work in the repository continues while setup runs.
Preparation creates the worktree and records its claim under the lock.
It then releases the lock and runs setup.
After setup, it takes the lock again, checks the worktree's identity, and opens the worktree in Herdr.
If setup fails, it removes the new worktree under the lock.
The claim keeps cleanup away from the worktree while setup runs.
Another request does not reuse a worktree whose preparation has not recorded an outcome.
It refuses with `workspace_occupied`.

A repository's teardown command does not hold this lock either.
Under the lock, removal takes a removal lock for the checkout in `.git/dogsled-removing/`.
It then changes the checkout's Git lock reason from `agent:worktree` to the removal mark `agent:removing`.
A checkout that had no lock gets the mark `agent:removing-unlocked`.
Removal releases the lock and runs teardown in the checkout.
It then takes the lock again, checks the checkout's identity, and puts back the previous lock reason.
While the teardown runs, other work in the repository continues.
Close, cleanup, preparation, handoff, jobs, launches, and continuations do not use the checkout while its removal runs.
If a removal stops during teardown, its removal lock is free and the mark stays.
The next close, preparation, or sweep that reads the checkout's lock reason puts back the previous reason.
A close can find its checkout's teardown running in another removal: a second close of the same pane, prune, or the sweep.
It then releases the lifecycle lock and waits for the removal lock.
When that removal is finished, the close reads its result. It does not refuse, and it does not report an unknown teardown outcome.
A prune or a sweep that is about to remove a checkout waits for its running teardown in the same way.
It then reads the checkout again. When the other removal deleted the checkout, the prune forgets it and reports no failure.

Removal deletes a checkout's files without this lock, because ignored build output can take minutes to delete.
Under the lock, Dogsled makes the same checks as `git worktree remove` without `--force`.
It then moves the checkout to `.git/dogsled-removing/` in the Git common directory, and Git forgets the checkout.
After Dogsled releases the lock, it deletes the files.
If a removal stops before its files are deleted, the next sweep deletes them.
A checkout on a different file system from the Git common directory cannot move there, so it is deleted under the lock.

A path alone does not identify a checkout.
The identity includes the Git common directory, administrative directory, and a write-once checkout generation.
A replacement checkout at the same path does not inherit removal authority.
Verified absence permits record reconciliation. An unreadable or changed identity does not prove absence.

Herdr reuses pane IDs, for example after its server restarts, so a pane ID alone does not identify a launch either.
A launch record claims its pane until Dogsled records its close.
It also stops claiming the pane when its host confirmed a later launch in a different terminal of that pane.
The later start proves that another terminal ran there, also when the pane is now gone.
Without both terminals and both confirmation times, the earlier record keeps its claim, and a close of that pane refuses.
The refusal names each launch and the checkout it saved.
A close request names its item, so it acts on the checkout that this item's launch saved in the pane.
A later launch that took the pane never lends its checkout to that close.
After a Herdr restart, a restored pane keeps its ID and gets a new terminal, and Pi resumes its session in it.
A unit launch gives Pi a fresh `launches/<id>.sessions` directory.
When the agent in the new terminal has its session in that directory, the children pass records the new terminal on the open launch.
The owner can then close the child, and its custody and signals find it again.
Any other changed terminal still ends the launch's claim on the pane.
A lead has no such directory, so its record keeps the session last seen in its terminal.
When that session runs in the pane's new terminal, the lead record takes the new terminal and the agent stays a lead.
An open ask names its session too. It takes the new terminal in the same pass, so the owner's answer goes to the inbox that the agent reads.

When an unfinished close of another pane owns a checkout, a new close of that checkout refuses.
The refusal names the close that finishes the other one: `dogsled close <item>` on the host of the item's owner, or `dogsled close <pane>` on this host for a close without an item.
It also names the recovery and the `dogsled recovery show` command for it.
A close of the same pane whose terminal, checkout, or caller changed also refuses, names what changed, and names the same close.

The outer lock order is admission, preparation receipt, repository lifecycle, `done`, launch, then launch pane.
Short store locks come last. Callers skip unused levels.
Dogsled only tries a checkout's removal lock. The exceptions are a close, a prune, or a sweep that waits for a running teardown. It holds no lifecycle lock while it waits.
Callers release queue locks before they acquire admission locks or make peer requests.

Source: [`src/worktree.rs`](../src/worktree.rs), [`src/close.rs`](../src/close.rs), and [`src/cleanup.rs`](../src/cleanup.rs).

## Request validity

Preparation, placement, agent dispatch, and job execution retain one immutable request creation time.
The origin records validity once and sends the same evidence through admission and startup.
The execution host refuses missing, changed, unsupported, expired, or excessive future-dated validity before new side effects.
It rechecks validity at preparation and dispatch boundaries.
A host records the request's validity and owner when it grants a reservation.
A host that declines records nothing, so it holds nothing for that request.
An older host recorded the request before it declined, and the request then ran on another host.
The origin's finished admission names the host that ran the request, so the origin sends each other host that holds it an unstarted release.
A request that the origin cancelled before it saved a host and before it started ran on no host, so every host that holds it gets that release.
That host refuses the release while it holds any execution or preparation of the request.
A refusal does not release an unresolved preparation claim.
Request-scoped retirement remains a separate operation.

Each owner records `finished_ms` once when its own terminal evidence permits completion.
Startup confirmation is not a completion time.
Missing completion times and contradictory timestamps prevent retention proof.
These timestamps do not implement the pending R1, part 2 expiry rules.

Source: [`src/jobs.rs`](../src/jobs.rs), [`src/prepare.rs`](../src/prepare.rs), [`src/node.rs`](../src/node.rs), and [`src/launch.rs`](../src/launch.rs).

### A lead routed to another host

A lead that the origin routes to another host lives on that host, and that host owns it.
The origin keeps only the lead's validity, so that it refuses a replay of the lead's ID.
That validity holds nothing when the selected host has given a definite answer:

- The host holds the lead.
- The lead never started on the host, and the host refuses its delivery from now on.

A ready start receipt gives the first answer.
A lead that `dogsled lead` starts saves the host's answer when the host replies.
Otherwise, each pass of the children sweep sends `dogsled host lead-status` to the reachable selected host.
The pass skips a lead whose delivery is in progress, and a lead whose start receipt is not finished.
The host answers under the lock that every delivery of the lead holds there:

- A lead record with the same validity means that the host holds the lead.
- No lead record means that nothing started, because a lead saves its record before its first effect.
  The host saves the validity as released without a start, so that a later delivery is refused.

Age, observation, and a missing record at the origin are not answers.

Source: [`src/leads/deliveries.rs`](../src/leads/deliveries.rs).

## Job startup ownership

The execution host records ownership before job startup.
The job wrapper requires the exact pending claim before it starts a process.
A missing, corrupt, changed, started, ended, or uncertain claim cannot authorize another execution.
A host replay does not overwrite an existing claim.

Before process startup, the wrapper rechecks request validity, the preparation fence, and checkout identity.
For non-repository jobs, it rechecks the recorded directory scope.
Cleanup treats every job without conclusive terminal evidence as a hold.
A failed ticket or transport error alone does not release that hold.

Job requests retain their original creation time.
Requests older than 30 days cannot start new execution.
A persistent high-water clock prevents clock rollback from reopening expired requests.
A missing clock bootstraps from the wall clock and local record timestamps.
A corrupt or unwritable clock refuses execution.
A creation time more than five minutes ahead of the wall clock also refuses execution.
Read-only receipt replay does not authorize new execution.

Source: [`src/jobs.rs`](../src/jobs.rs) and [`src/work.rs`](../src/work.rs).

## Preparation dispositions and placement replay

For each preparation with an `origin/<branch>` base, Dogsled fetches that branch before it resolves the base.
If the fetch fails, Dogsled refuses preparation instead of using a cached ref.
A local branch or commit does not trigger a fetch.

The host records the preparation intent before it waits for the repository lifecycle lock.
If the lock wait fails, or the request is refused before setup, that failure is the recorded outcome.
If the lock wait after setup fails, that failure is the recorded outcome, and the worktree's claim stays until release settles it.
The command's deadline stops setup, but not the steps after it.
Those steps and every outcome record use only the limit of each lock wait and command.
So a request whose deadline passes during setup still removes or opens its worktree and records the outcome.
A later call for the same request replays the failure. It does not prepare the branch again.
A receipt with only its intent shows that the host stopped before it recorded an outcome.

A disposition records what happens to one preparation claim.
The versioned receipt binds the request, checkout identity, claim, policy, and execution outcome.
The host validates that identity before it writes a startup fence.
It then releases only the matching claim and returns a correlated acknowledgement.
A conflicting receipt or claim remains held.

The fence can transfer ownership to a recorded launch or prohibit future startup.
A cancelled request that never started, whether a job, an agent, or a placement, gets an unstarted release on its host.
That release prohibits future startup there and frees the host's validity for the request.
Its host is the admitted or selected host, else the host that the request named.
A request can reach the named host before its admission saves a host, for example when a reserve gets no answer.
Ownership release is not proof that execution never started.
A retained fence prevents an old request from starting after release.

Intake saves a request's validity before its ticket or admission.
If intake fails between them, for example on a busy store or an unavailable observation, only the validity remains.
An hour later, the origin's service checks the request under its admission lock.
If no admission, ticket, cancellation, lead, job, launch, or preparation names it, the request started nothing.
The origin then writes its own unstarted fence, which prohibits every later dispatch and settles the validity.

Placement retains the selected host and its durable capacity grant.
Grant replay uses the original decision rather than another capacity admission after the reservation TTL.
When the origin finishes the placement, it sends the host its terminal proof, and the host completes the grant.
The host keeps that grant for same-request replay until it expires, but the grant holds nothing.
The journal records preparation, the saved result, release acknowledgement, and completion.
Dogsled saves the result before release.

If a placement reply or acknowledgement is lost, resume the recorded request:

```sh
dogsled place --resume REQUEST_ID --json
```

A preparation failure that the host recorded is final, because a replay returns the same failure.
The placement settles it at once and completes its host grant, so no resume is needed.
A failure before the host claimed a checkout, such as an existing branch with `--base`, has nothing to release.

Resume uses the original request, host, grant, and preparation envelope.
It does not allocate another grant, repeat completed setup, or create another pane.
Completed replay only reads the saved result.
`--resume` cannot combine with `--host`, `--branch`, `--base`, or `--repo`.

Source: [`src/prepare/disposition.rs`](../src/prepare/disposition.rs), [`src/work/placement.rs`](../src/work/placement.rs), and [`src/work.rs`](../src/work.rs).

## Address a child or job

`spawn` and `run` return the request ID as `id`. A queued response also contains `ticket`.
On the issuing host, use either address with `read`, `send`, `transfer_send`, `close`, `drop`, or `cancel`. Omit `host`: the item names its execution host.
Before admission, `read` reports `queued` or `starting`. After admission, it reads the item. If the ticket fails, `read` returns the saved error.
For a message or transfer by ID or ticket, the execution host checks the live terminal against the confirmed launch record.
If the check fails, Dogsled refuses delivery and shows the pane-and-host form for addressing the current agent explicitly.

## Cancellation and retirement

```sh
dogsled cancel REQUEST_ID  # or TICKET
dogsled retire-preparation REQUEST_ID --host HOST --reason "Historical claim no longer has an owner."
```

Cancellation records intent under the admission lock. Dispatch rechecks that intent.
After admission, cancellation returns `status: "too_late"` with the saved result.
Cancellation never stops a process.
A placement cancelled before the origin selected a host holds nothing: no host holds a grant for it.
`dogsled place` admits a placement without a ticket, and only its caller replays it.
Cancel such a placement by its request ID before it saves a host grant. After that, retire its preparation and resume it.
You can also cancel a placement whose ticket failed before it saved a host grant. The queue never admits it again.
A placement cancelled while it was selecting a host may have reached that host.
So the service sends that host an unstarted release, as for a job. The host refuses it while it holds a grant for the request, and it grants nothing after it.
The placement settles when that host acknowledges the release.
An unreachable host leaves release pending.
The service retries a pending release after admission, outside the admission lock, at most 16 per pass.
Some releases cannot progress until an operator acts. The service holds these as `cancellation_held`, and their release stays pending:

- The cancellation saved no preparation identity.
- The host answers that the preparation was interrupted, and nothing is preparing it.
- The host answers that its preparation records do not match the request.

The service retries a held release only when its admission, preparation, or retirement records change.
An acknowledged `retire-preparation` for the same request releases it with `release: "retired"`.
If the cancellation saw no launch, the service then releases the job's ownership on its execution host.
A job that named a host the fleet does not have, and saved no host, reached no host. The service settles its ownership at the origin. If a host of that name later reports the job's validity, the service sends that host the release.
A ticket cancelled before its admission began saw no launch: every dispatch saves its admission before it prepares or launches anything.
The host refuses if it holds a job, a launch, or a pending claim for the request.
A saved launch remains possibly executed until durable evidence proves otherwise.
Only no-launch proof permits `not_started`.

A job or agent ticket can fail before its dispatch saved a launch, for example when its preparation failed or reached a deadline.
Every dispatch saves its launch before it starts anything, so that request never started.
This is also true for a request that failed before it saved an admission, for example when no host accepted its reservation.
The service cancels it as `dogsled cancel` does. For an agent, the release asks the host about the preparation.
A job or agent that `dogsled job` or `dogsled agent` started directly and that failed keeps a failed ticket, so the service settles it the same way.
A failure that the service retries is queued instead.
A direct dispatch holds the request's admission lock until it saves a launch or a ticket.
If its process stops before that, the request has an admission with no launch and no ticket, and its lock is free.
Nothing replays such a request, and it started nothing.
The service saves the failed ticket that the dispatch would have saved, and then settles it the same way.

A dispatch can fail after the origin saved its launch, for example when the host command fails or the transport reaches its deadline.
The origin then has a launch but no result.
The service asks the execution host to confirm that the launch never started.
It asks only when no dispatch holds the admission, and the ticket ended or the request had no ticket.
The host confirms only if it has no launch, job, or preparation claim for the request, or if its job claim ended before a wrapper started it.
A wrapper starts only a pending claim, so an ended claim can never run.
The host then prohibits future dispatch and frees its validity for the request.
The origin saves the host's completion as the admission's completion, and the request holds nothing more.
A host that ran the job refuses, and the launch stays possibly executed.
While a dispatch holds the admission, its launch is in flight, so the release pass does not read the host for it.

A job dispatch can also stop after the host ran the job, for example when the dispatcher stops before it saves the result.
The service then reads the host's terminal record of the job, under the same two conditions.
It sends the origin's saved launch with that read.
If the host has no receipt for the job, but the job's wrapper started and the job ended, the host records the receipt that the dispatch did not save.
A running job gets no receipt until it ends.
That receipt must match the host's own job record: the command, directory, owner, request validity, and pane.
A claim that no wrapper started proves no dispatch, so it gets no receipt.
When the job is terminal, the service releases its references, as for a job that its owner closed.
The admission's completion is the time when the job ended.

An agent dispatch can also stop after the host started the agent, for example when the reply was lost.
The origin then has no item for the agent, so nothing there sees its pane disappear.
The service reads the host's terminal record of the agent, under the same two conditions, with the origin's saved launch.
An agent that ended with a done mark has that closure.
If no pane on the host shows the agent's terminal, the agent has ended, and the host records its closure then.
A running agent has no terminal record, its host refuses no-start, and the launch stays possibly executed.
When the agent ended, the service releases its references, as for an agent that its owner closed.
The admission's completion is the time when the agent closed.

The references of a closed child item are released in the same way, from the host's terminal record.
The service sends the origin's saved launch with the read, so the host can record the end of an agent that left no done mark.
Thus a child closed before its done reply releases its references, and so does a child whose close saved a pinned recovery.
The pinned Git recovery ref is not one of the released references, so it stays.
A closed child releases its references only when its branch has nothing left to land: the branch landed, was dropped, or is gone locally and on origin.
The record of a gone branch retires after this release.
A child whose pane still shows its terminal has no terminal record, and it keeps its references.

`retire-preparation` prohibits future dispatch for one historical request claim.
You can also run it on the request's host, or on a third host. The origin's `retire-preparation` with the same reason then adopts that retirement.
The origin keeps the host that holds the retirement, and it sends its release to that host.
The audit can name that host differently: a retirement run on the host itself names it `local`.
It also retires a preparation that stopped before it claimed a checkout.
That retirement records a disposition with no claim, and it releases nothing.
An older release cannot read that disposition, so it refuses only that request.
A request can fail before the host prepares it, for example at reservation.
So the retirement query carries the preparation that the origin sent or would send, when the origin admitted the request.
If the host has no claim, receipt, or disposition for the request, it records the retirement for that preparation.
The disposition refuses a later preparation of the request.
An older host refuses a retirement query that carries a preparation.
After host acknowledgement, it reports `outcome: "unknown"`, `future_dispatch: "prohibited"`, and `ownership: "released"`.
It also reports `task: "unresolved"`.
Retirement never removes a checkout, kills a process, or settles a task.
Before hosts bound owners at grant time, a host saved some placement validity without its owner.
The host cannot match such a row to an origin's unstarted release.
When the host acknowledges a retirement, the retirement settles that row, unless the host holds a job or launch record for the request.
The row keeps no owner. An owned validity still waits for its owner's release.
An origin that kept the owner still sends its unstarted release for the row.
The host acknowledges it with the retirement's release time, and binds no owner to the row.
The origin never sends an acknowledged retirement again.
So the host's retention pass also settles each such row from the released retirement receipt, under the same rule.
This covers a retirement that a host released before it settled these rows.
An acknowledged retirement keeps fencing its request after the request's admission record expires.
Only an admission that names a different request is a conflict.
A placement that waits on a retired preparation settles when its owner runs `place --resume`.
This includes a placement that saved its result but whose release never reached the host: the retirement released that claim.
After the host acknowledged the retirement, the resumed placement fails with `preparation_held` and dispatches nothing.
Its host grant then completes in the same way as the grant of any failed preparation.
A failed job or agent dispatch that saved no launch never started, even when its preparation was retired.
After the host acknowledged the retirement, the dispatch settles as a `not_started` cancellation with `release: "retired"`.
A retirement that the host did not acknowledge yet leaves the dispatch waiting.
A unit's task stays unresolved: a retirement never settles a task.
Every preparation claim names its request. Status reports a claim without a request ID as `unreadable`.

For a separately authorized operator cleanup, the CLI accepts `--cleanup` with the required `--reason`.
This override records the actor and authority for a historical claim without owner provenance.
MCP does not expose the cleanup override.
Retirement still releases only the matching claim. Other claims on the same checkout remain independent.

Source: [`src/work.rs`](../src/work.rs) and [`src/preparation_retirement.rs`](../src/preparation_retirement.rs).

## Child-event custody and origin release

Child replies, questions, and blockers follow the current custodian.
A claim does not change the original owner or task.
Delivery captures the child identity and custody revision, then rechecks both through the inbox write.
A stable event ID removes duplicates. It does not grant delivery authority.

A missing child item, changed custody, or replacement recipient session does not authorize pane-only delivery.
Dogsled retains a diagnostic for an undelivered or superseded notification.
The diagnostic records when delivery last failed. It stays for one day, as a failed inbox record does.
A notification that fails again records a new time.
Receipt delivery and task acceptance remain separate operations.

The provider sends a release marker for the exact binding to `dogsled unit release` on the origin host.
The marker does not prove that the worker stopped. Dogsled builds a versioned certificate from its saved records.
The certificate names the origin host, execution, binding, launch, terminal evidence, and custody revision.
It must release all four reference classes: execution, recovery, task binding, and custody.
These protocol recovery references are not the pinned Git recovery refs.

The origin saves its release intent before it contacts the execution host.
The host compares the certificate with its retained launch and terminal evidence under the launch lock.
An identical retry returns the saved acknowledgement. A changed certificate refuses.
The command returns `pending` if terminal evidence or host acknowledgement is not available.
The provider keeps the marker until the command returns `acknowledged`. A lost reply leaves the saved certificate available for retry.
An inbox acknowledgement, settlement acknowledgement, silent owner, or offline origin does not prove reference release.
The owner's close of a lead, or of a vanished owner pane, is the one exception to the provider rule: its prune sends the marker for each task of the closed owner.
It still needs the host's terminal evidence. A lead or a pane that disappears without a close releases nothing.

The protocol commands are:

```sh
dogsled unit release --input '<Provider release marker JSON>'
dogsled unit release-references --input '<ReferenceRelease JSON>'
dogsled host release-references --input '<ReferenceRelease JSON>'
dogsled host reference-release-status --input '<ExecutionRef JSON>'
```

The `host` commands are internal peer operations, not placement commands.
Without a certificate, status reports `awaiting origin reference release` and a retry action.
The certificate does not itself remove records or complete a task.

Source: [`src/inbox.rs`](../src/inbox.rs), [`src/launch.rs`](../src/launch.rs), and [`src/unit_request.rs`](../src/unit_request.rs).

## Resource hold reports

`status`, the board, and MCP show retained resources separately from task states.
Each report names the resource, host, owner, reason, and next command.
JSON includes `code`, `command_host`, and `command_argv` as well as the quoted command text.
Remote commands name the host on which they must operate.
A command that needs the owner's records runs on the owner's host. For example, a child's item lives on its owner's host, so `dogsled drop <id>` for a branch that the child's host retains runs on the owner's host.
That command names no host. Each host's Herdr gives a machine its own ID, so the observer's ID for the child's host can be unknown on the owner's host. The item records the child's host by the owner's ID.
A terminal that runs no agent is never the owner. It drops a branch only when the custody evidence proves that the owner is gone.
An unavailable host retains its last observed ownership with an explicit warning.

The shared table covers preparation claims, capacity, admissions, cancellation, checkout ownership, retained branches, and origin references.
It also covers request-validity refusals, missing or inconsistent completion times, preservation blockers, and undelivered child events.
A teardown blocker can point to `recovery show` for the pinned snapshot.
Inspection commands do not grant release or retry authority.
A plausible completion time alone does not prove terminal execution or reference release.

Source: [`src/holds.rs`](../src/holds.rs), [`src/commands.rs`](../src/commands.rs), [`src/board.rs`](../src/board.rs), and [`src/mcp.rs`](../src/mcp.rs).

## Retention

The service timer runs job retention without a Stop event or a doctor pass.
Only authoritative terminal evidence on the execution host starts the retention period.
A transport error alone does not prove termination.

| Data                               | Retention                                                                                                                           |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| Job output and stop marker         | More than 24 hours after `ended_ms`. The Job record first gains `output_expired`. A small `output expired` marker replaces the log. |
| Terminal Job record                | More than 30 days after `ended_ms`. The pass removes the JSON record and the remaining log marker.                                  |
| Running, pending, or uncertain job | No age-based expiry without conclusive terminal evidence.                                                                           |
| Git recovery ref                   | No automatic expiry.                                                                                                                |

A stale owner item or unread result does not extend terminal-job retention.
The current reader reports `output expired` for expired output.
A retained job item can also produce this response after the Job record disappears.
Other lookups without retained evidence can report an unknown job.
Expiry does not recreate a deleted job or authorize execution.

Explicit `prune jobs` currently has a shorter window.
It can remove a conclusively terminal job record, output, and stop marker after more than 24 hours.
This manual path does not yet use the service timer's 30-day record window.

Source: [`src/jobs.rs`](../src/jobs.rs), [`src/runtime.rs`](../src/runtime.rs), and [`src/service.rs`](../src/service.rs).

## Migration

The current CLI can read legacy records for inspection.
The dismiss action upgrades the state database to schema version 19 on first open.
Older binaries cannot open the upgraded database.
Legacy records without execution-validity evidence do not authorize new job execution.
Old peers cannot safely accept unsupported preparation, placement, or job protocols.

The rollout plan requires compatible peers before callers use the new protocol actions.
After retirement fences exist, the plan prohibits downgrade to versions that ignore those fences.
Deployment and cleanup of existing host state require separate approval.
Rollback must retain receipts, fences, and recovery refs.

## Socket limits

At startup, `dogsled serve` raises its soft open file limit toward the hard limit, up to the macOS per-process ceiling. It caps observation and producer connections to leave file descriptors for other service work. The portal and gateway also cap their connections. If a socket cannot bind or a server exits before a stop request, the command exits with an error. Accept errors cause a retry, not an exit. The observation and producer lanes show accept failures, and the timing logs show connection and accept-error counts.

## Service timing

Each minute, `dogsled serve` logs one `dogsled serve timing:` line.
The line counts observation passes and the wake domains that started them.
`cpu process=` is the CPU time in milliseconds of every service thread, including threads that ended.
`cpu main=` is the CPU time of the main service thread, which runs the observation passes.
`heap allocated=` is the memory in MiB that the service holds through its allocator, jemalloc, when the window ends.
`heap resident=` is the memory in MiB of jemalloc's pages in physical memory at the same time.
Neither figure counts memory from the system allocator, which SQLite uses.
A `-` means that jemalloc could not report the figure.
Each `lane <name>=count/wall/cpu` entry counts the lane passes that finished in the window, with their wall and CPU time in milliseconds.
A `-` means that a CPU clock could not be read.
Its CPU time counts only the lane's own thread, not the threads or processes that the lane starts.
Each `phase <name>=count/total/max` entry gives the wall time of one observation step in milliseconds.

## In progress

Service retention expires eligible finished records after 30 days. It keeps records with unresolved references.

A retained branch is **gone** only if its execution host finds no local head and the configured origin confirms that the same head is absent. A **landed** branch has merge evidence.

The execution host probes the branch of each closed done mark, including a mark saved before items had IDs. For a closed item without a closed done mark, the origin host saves the matching branch observation. A mark that was never closed keeps the branch as its done turn saw it, so it never replaces that observation. A later observation of a present head clears the proof. A stale report or failed probe does not create proof. Retention waits until the item has no unresolved references or retained execution.

A landed or gone branch has nothing to land. The board, `dogsled status`, the portal and the stop gate do not report it, even while retention waits.

The retention pass retires only the matching branch record. It does not delete Git refs, worktrees, or recovery snapshots, and does not record a merge.

The plan also requires explicit prune to use the service retention windows. That alignment is not yet implemented.
R1, part 2 also includes the reader message `result unavailable: expired or unknown`.
That message is not the current reader behavior.
