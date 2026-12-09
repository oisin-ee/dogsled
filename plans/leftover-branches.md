# Leftover branches: why they pile up, and the fix

**Plan, revision 4 · 9 December 2026.** Revision 4 records the owner's answers for Unit 6: the lead's pane closes first, and a child in a turn finishes that turn before Dogsled closes it.

**Revision 3.** Revision 3 adds Unit 6: when the owner closes a lead, Dogsled closes and prunes all of the lead's work. The owner decided this after the lead found that leads never use `done`.

**Revision 2.** The owner approved the plan and answered its questions. Revision 2 records the answers.

**Revision 1.** The lead wrote this from the netcup board, `state.db` on netcup, GitHub, the branch refs on local-mac, and Pi transcripts.

## Goal

1. Dogsled reports a branch as "to land" only when it has work that is not on main.
2. A lead cannot finish while a branch of one of its children is still open.
3. The portal has no Decision cards.

## Diagnosis

### 1. Dogsled shows merged work as unlanded

19 of the 26 "to land" rows on the board are merged. Their pull request is merged and the branch is deleted on origin. Example: `feat/android-fcm-push` merged as #2422 on 26 November. Today the board still shows it as "+4 to land".

There are four causes:

- **A. The import drops the proof.** The execution host checks the branch and records `gone` on its mark. The import into the item removes it: `items.rs`, `retained.gone = None` ("Only retention consumes the proof"). Retirement needs a proof less than 30 s old (`node::STALE_MS`), plus `references_released` and no `retained_execution`. Those fences do not release for hundreds of requests. `dogsled status` shows "awaiting origin reference release: missing provider release certificate". Example: the netcup mark for `refactor/api-post-feed-reads` shows the branch gone at 08:45Z today. The item still shows "+4".
- **B. Some items are never checked.** All 15 closed, unlanded agent items on netcup have `branch_checked_ms = NULL`. For 5 of them, the mark on the execution host never got `closed_ms`. `peers::missing` checks only items that have no mark. `Branches::observe` refreshes only closed marks. These items get neither check.
- **C. Two readers ignore what is known.** `repository_decisions::candidates` ignores `gone`. `done.rs` `branch_candidates` skips marks that have no item, so `rt100k` `research/records-api` and `research/watchlist-api` are never checked.
- **D. One failure hides its cause.** Branch observation on local-mac fails. The gap shows only "peer branch observation failed" (`peers_runtime.rs:467`) and drops the real error.

### 2. Agents learn that the reminders are wrong

When most leftover reminders are false, agents stop acting on the true ones. Transcripts:

- 27 November, rondo lead: "The repeating check-in is a Dogsled defect, not unfinished work." The item was `feat/android-fcm-push`. It is still on the board.
- 8 December, rondo lead: "Two finished worker sessions on the Mac still cannot be closed, and I have stopped trying … Dogsled keeps reminding me about them until they close." The refusal was "pane has conflicting checkout identities".
- 30 November, rondo lead: the agent reported a merged branch instead of dropping it. The owner had to tell it again.

### 3. The stop gate allows deferral and confuses close with drop

`gate.rs:400` says: "Close a clean child only when you intend to drop its work … If work must wait, report the blocker or deferral to the user. This reminder appears once …". But closing keeps the branch. The `end_turn` text says "dogsled closes you … and keeps your branch". So a lead closes a superseded child and thinks that the work is dropped. Then the lead ends, and the branch has no owner.

Example: the lead closed PRs #2185 and #2184 (`feat/calendar-timetable-web` and `-ios`) on 24 November as superseded. Both branches are still on origin.

### 4. Real leftovers lose their owner

23 of the 26 rows are `ownership_stale`. The lead-teams gap says "2191 workers or jobs have no provable lead". Only the owner can run `dogsled drop` until Dogsled proves that the owner is gone.

### 5. Some refusals give no next step

"pane has conflicting checkout identities" (`launch.rs:2241`) and "another unfinished preservation operation owns this checkout" (`preservation.rs:317`) refuse without a next step. The rules forbid a forced cleanup, so the agent can only report the refusal. The leftover stays, and the reminder repeats.

### Real leftovers today

| Branch | State | Owner |
|---|---|---|
| rondo `feat/android-post-page` | draft #2881, in progress | live lead `w197:pJ9` |
| rondo `feat/calendar-timetable-web`, `-ios` | PRs closed as superseded on 24 November | lead gone |
| rondo `fix/canvas-kept-board-identity` | 38 commits on origin, no PR | lead gone |
| dogsled `feat/records-decisions`, `feat/records-event-store` | only on local-mac, not pushed | dogsled lead `w1GK:p1` |
| dogsled `fix/prune-path-skipped-repo` | open PR #581 | lead gone |

## Fix

### Unit 1: truthful leftover state (bug fixes)

- Keep `gone` on the item when a mark is imported. Every reader of "unlanded" treats `landed || gone` as nothing to land:
  - the board's to-land row
  - `repository_decisions::candidates`
  - the gate's `land_names`
  - the watchdog line "Still open with work to land"
  - `dogsled status`

  Retirement keeps its own fences.
- Check a closed item when the execution host has no closed mark for it. This changes `peers::missing` and the local guard in `items::checked`. A mark import never replaces a newer item check.
- Check marks that have no item (`done.rs` `branch_candidates`).
- Put the real error in the peer branch gap.
- Add one test for each rule, in the existing test modules.

### Unit 2: a lead cannot finish with an open child branch (behavior change)

- `end_turn` with kind `done` refuses while the caller owns a child whose branch is not landed, not gone and not dropped. The refusal names each branch and gives the two commands: merge it, or `dogsled drop <id>`. The kinds `reply`, `ask` and `blocked` still work, so the lead can still ask the owner.
- Gate text: remove "report the blocker or deferral". Say: "Closing keeps the branch. Land it, or run `dogsled drop <id>`."
- Add one test for the refusal and one for the gate text.

Finding during Unit 2: a lead never uses `done`. Dogsled refuses `done` for a lead, and a lead ends only when it is closed. The portal's Close closes only the lead's terminal (`web/agents.rs` `close`). The lead's children, queued work, worktrees and branches stay, and they lose their owner. This is the main source of the real leftovers. Unit 6 fixes it.

### Unit 3: portal

- Remove the Decision cards from Home and `/new`:
  - core: `HomeList.decisions`, `navigation::decisions` and `team::repository`, with their tests
  - web: `Decisions` and `HomeDecisions`
- Toolbar: add one error-icon button. It shows only when a leftover with no owner exists. Its dropdown lists repository · branch · commits · last owner. Each row has a Drop button when Dogsled can drop that branch, which reuses the existing drop action in `team::repository`. The rule lives in `dogsled-core`, and the web shell only renders it.
- Update `PRODUCT.md` (line 24 and the "one decision per repository" sentence), `plans/lead-work.md` frame B and `.impeccable/surfaces/web.md:28`.

### Unit 4: refusals with no next step (bug fixes)

- Find and fix the cause of "pane has conflicting checkout identities" for `w1HF:p1` and `w1HG:p1` on local-mac.
- Give each refusal in Diagnosis 5 the command that resolves it.

This unit first collects the facts on local-mac, so it lands as a separate PR.

### Unit 6: the owner's close of a lead closes and prunes all of its work (owner decision, 9 December 2026)

The owner said: "if I close a lead by myself, then it should close and prune everything."

- When the owner closes a lead in the portal, the sidebar, or with `dogsled close <lead>` from a terminal that runs no agent, Dogsled first closes the lead's pane, also during a turn, so that the lead cannot start new work. It records the prune durably, so a restart resumes it.
- It cancels the queued work of the lead and its children.
- Each children-sweep pass then settles the rest, on every host:
  - It closes each open child whose turn has ended and removes its worktree. Uncommitted work is saved as a pinned recovery, as `close` does now. It stops each running job.
  - It drops each retained branch of a closed child, locally and on origin, as `dogsled drop` does now.
- A child in a turn finishes that turn first. Dogsled then closes it and drops its branch with no action from the owner. (Owner answer, 9 December 2026. The rejected alternative interrupted the child.)
- A lead that disappears without a close (a crash or a host restart) is not pruned. Its leftovers appear in the toolbar list with Drop.
- An agent's close of a lead does not change.
- This unit lands in its own PR after Units 1 to 3.

### Unit 5: clear today's real leftovers

Do this after Units 1 to 3 are released. Unit 1 removes the 19 false rows by itself. For the real leftovers:

- Drop the two calendar-timetable branches, because their PRs were closed as superseded.
- `fix/canvas-kept-board-identity`: a rondo lead opens a PR and lands it.
- Leave `feat/records-*` with their live lead.
- Review #581, then land it or close it and drop the branch.

## Delivery

The lead does Units 1 to 3 in worktree `.worktrees/home-branch-decisions` on branch `fix/home-branch-decisions`. Each unit is one commit with its tests. All three land in one PR through the repository's landing command. Unit 4 lands in a second PR.

## Owner answers (9 December 2026)

1. Toolbar: a list plus a Drop button when the owner is proven gone.
2. The Unit 2 refusal of `done` is approved.
4. Closing a lead: no refusal. The owner's close closes and prunes all of the lead's work (Unit 6).
3. `fix/canvas-kept-board-identity`: a lead opens a PR and lands it.
