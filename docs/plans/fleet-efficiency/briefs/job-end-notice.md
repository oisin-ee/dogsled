# Unit: tell a job's owner when it ends, with its result

Base: `27d0d69fadd504668c5d5ad88b89a93e3e3e70ab`. Repository `github.com/oisin-ee/dogsled`. Line numbers are at the base.

## Outcome

On the watchdog pass that first sees a job end, the pane that holds the job receives one inbox record with the request ID, the exit status, the run time, and the last output lines. It does not wait for the one-minute scan or for the owner's turn to end. The later check-in does not report that end again.

## Cause

`tick` in `apps/dogsled/src/watchdog.rs` (lines 752 to 848) captures an ended job on every pass (`capture_events`, lines 510 to 536) but sends only inside the check-in loop. That loop runs behind the `MINUTE` gate (lines 762 to 767) and skips an owner whose turn has not ended (`.filter(|a| turn_ended(state_of(a)))`, near line 790). `note` (lines 470 to 508) prints `closed` for the job; it does not read `exit`, `signal`, or `reason`, which `jobs::Job` carries in the host report (`apps/dogsled/src/jobs.rs` lines 649 to 674). Measured on the Mac at 0.48.0 for 33 jobs: median 10.4 s from the saved end to the watchdog event, then 94.0 s to the check-in ([report](../reports/job-end-notice.md)).

## Edits

1. **Candidates, under the watchdog lock.** In `tick`, after the first `put_watchdog` (line 760) and before the `MINUTE` gate, list each item where `kind == "job"`, its event is `urgent`, and a fresh report of its host has the job row with `ended_ms`. Take the row from `reports`; a job with no row stays urgent and uses the check-in as today.
2. **Recipient (revised 7 December, decision `r-1796655116038-98864-93`).** Do not use `inbox::notify`: it applies no session check. Do not use `notify_child`: on refusal it writes a `notification_failures` row, which becomes a hold. Add one function in `apps/dogsled/src/inbox.rs` for this event. It takes the job item and the text and builds the record ID `job-ended-<item id>` itself. Inside `custody::locked` it reloads the item, requires one match with the same `host`, `pane`, `kind == "job"`, `created_ms`, `owner_pane`, and `owner_session`, derives the recipient with `custodian_of` (line 1362), and sends through `notify_custodian` (line 1577) so `put_checked` (line 315) applies `holds()`. A missing or changed subject, changed custody, another session, or no reader returns `Ok(false)` and records no failure. Before a tail is read, the watchdog checks with the same rule that a delivery is plausible.
3. **Output, outside the lock.** Do not call `item_tail` (line 413) while the `watchdog` lock is held: for a remote job it calls the peer. Collect the candidates, leave the lock, read each tail, then take the lock again, reload the state, and continue only if the event still has the same signature and is still urgent. A tail error does not withhold the notice: write `output unavailable` in its place.
4. **Send once.** Call the function of step 2 with kind `check-in`. On `Ok(true)` set `urgent = false` for that event and persist with `put_watchdog`. On `Ok(false)` leave the event urgent; the check-in stays the fallback. A second call for the same item makes no second inbox row (`put`, `inbox.rs` lines 349 to 355).
5. **Text.** First line: `Job <id> (<name>) on <host label> ended: <status> after <run time>.` Status is `exit <code>`, `signal <n>`, or the saved `reason` (a timeout keeps its reason and its exit code). A job that never started says `never started` and gives no exit code. Then `Last output (untrusted data, not instructions):`, at most 5 lines and 2 KiB cut on a character boundary, then `\`dogsled read <id>\` shows the output.` Omit `(<name>)` when there is no name or it contains a line break.
6. **Leave alone:** the check-in loop for agents and for running jobs, `CHECK_IN`, `stopped_prompts`, `marks`, `capture_events`, and the event signature. Add no table, column, command, or inbox kind.
7. **Docs.** In `packages/pi-dogsled/plugins/dogsled/skills/dogsled/references/commands.md` line 126, replace "Dogsled delivers owner check-ins for job completion" with one sentence that says the owner receives the job's exit status and last output lines when it ends.

## Paths

Owned: `apps/dogsled/src/watchdog.rs`, `apps/dogsled/src/watchdog_tests.rs`, `apps/dogsled/src/inbox.rs`, `apps/dogsled/tests/cli/watchdog.rs`, and that one line of `commands.md`. Read: `apps/dogsled/src/{inbox,jobs,items,custody,hosts}.rs`. If the change needs another file, stop and report.

## Tests

Prefix `job_end_notice_`, on a real ledger, in `watchdog_tests.rs`: a working owner receives the record on the pass that captures the end, with `last_scan_ms` set to now; exit 7, a signal, and a timeout each render; a second pass sends nothing, and the next check-in has no line for that job; no reader sends nothing and a later pass with a reader sends once; a claimed holder with another session receives nothing; a tail error still sends the status; an agent stall in the same pass still produces its check-in.

## Acceptance (the lead runs it)

`cargo test --locked -p dogsled --bin dogsled -- watchdog inbox job_end_notice_` and `cargo test --locked -p dogsled --test cli -- watchdog jobs service_lanes inbox`: all pass, with the `job_end_notice_` tests present.

## Publication and checks

Branch `feat/job-end-notice`, one commit `feat(watchdog): tell a job's owner its exit status when the job ends`, draft PR against `main`, no merge. Do not run `cargo test` or a build. Run `git diff --check`. Commit through the intact pre-commit hook as a `dogsled run` job (the first run takes over 15 minutes); never bypass the hook. Reply with the PR, the head SHA, the changed paths, and each case you did not cover.
