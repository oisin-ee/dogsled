# Unit: start and record lanes without waiting for a publication

Base: `db89a1d39d864b9b120a0c8042823c93d7a81408`. Repository `github.com/oisin-ee/dogsled`. Line numbers are at the base.

## Outcome

In continuous `dogsled serve`, a due lane starts, and a finished lane's result is recorded, while a publication refresh is still running. `serve --once` behaves exactly as today.

## Cause

`run` in `apps/dogsled/src/service.rs` (lines 796 to 905) is one thread. Each turn calls `observation.timed_refresh` (lines 824 to 830) before `workers.start` (lines 836 to 839), so a due lane waits for the refresh. `Event::Finished` is handled only in the inner receive loop (lines 883 to 897), and `Event::Observe` can leave that loop first (lines 873 to 878), so a finished lane keeps its handle (lines 349 to 390) and its result waits for one or two refreshes. Measured on netcup at 0.48.0: 9.65 s before dispatch and 9.29 s after exit around a 17.38 s admission pass; the thread spent 121.6 of 127.7 s inside refresh steps ([report](../reports/service-loop-delay.md)).

## Edits

1. **A scheduler for continuous mode.** When `once` is false, one scheduler (a thread, in `service.rs` or a new `apps/dogsled/src/service/scheduler.rs`) owns `Workers`: the lane deadline, the handles, `finished`, and the call to `LaneDiagnostics::action`. It receives lane completions directly and starts due lanes on the `interval` clock. It never waits for a refresh.
2. **Publication input.** For each dispatch take one `Arc<Published>` from the latest complete frame (`Publisher::current`, `apps/dogsled/src/observation.rs` lines 291 to 297, or a receiver from `subscribe`, line 287) and release the watch borrow before any work. Before the first frame exists, start nothing; the first frame starts the first pass.
3. **Keep these rules.** One worker for each lane; no catch-up burst after a slow pass (the next start is not earlier than one interval after the previous start); a dirty wake does not start a routine pass; a quota request still starts the quota lane at once when it is not running (`requests`, lines 327 to 347); `dirty.mark(wake::LEDGER)` still follows each completion (line 886).
4. **Restart drain.** `Event::Restart` (lines 868 to 871) still stops new starts, and `serve` still exits only when the lanes, the lead worker, and the sweep have finished (lines 846 to 850).
5. **Lane status in the publication.** `LaneDiagnostics` is used by both threads (`sockets` at line 823, `action` at line 885, and the note at line 119). Share it safely; a lane failure must still appear in the next publication.
6. **`--once` is unchanged.** Keep the present single loop and the order in `ready` (lines 269 to 275) and lines 887 to 895. Do not route `--once` through the scheduler.
7. **Leave alone:** the sweep thread, the lead worker, `updates`, the listener, lane bodies in `actions`, and everything under `observation/`. A lane must not treat an old or failed publication as fresher than it is: change no freshness check.

## Paths

Owned: `apps/dogsled/src/service.rs`, a new `apps/dogsled/src/service/scheduler.rs`, `apps/dogsled/tests/cli/service_lanes.rs`. Read: `apps/dogsled/src/observation.rs`, `apps/dogsled/src/observation/wake.rs`, `apps/dogsled/src/work.rs` lines 3933 to 3938, `apps/dogsled/tests/cli/place.rs` lines 774 to 805. If the change needs another file, stop and report.

## Tests

In `service_lanes.rs`, prefix `lane_scheduler_`, with the real service rig (lines 276 to 319 and `start_rig` at 297) and the in-flight observation gate used at lines 614 to 646. After a first frame, hold a later refresh across a lane deadline. Assert that a lane starts, and that its row in `service_lanes` is written (the checks at lines 682 to 716), **before** the refresh is released and while the published revision is unchanged. Use bounded barriers, not a sleep. Add one test that a held refresh does not cause two passes of one lane at once, and one that a restart request still drains.

## Acceptance (the lead runs it)

`cargo test --locked -p dogsled --bin dogsled -- service` and `cargo test --locked -p dogsled --test cli -- service_lanes quota sweep stop_sweep observation placement jobs watchdog`: all pass, with the `lane_scheduler_` tests present. The lead also runs the new test on the base, where it must fail.

## Publication and checks

Branch `fix/service-lane-scheduler`, one commit `fix(service): start and record lanes without waiting for a publication`, draft PR against `main`, no merge. Do not run `cargo test` or a build. Run `git diff --check`. Commit through the intact pre-commit hook as a `dogsled run` job (the first run takes over 15 minutes); never bypass the hook. Reply with the PR, the head SHA, the changed paths, the test names, and each case you did not cover.
