# Unit 1: the admission pass reads only the tickets that can change

**Outcome.** One admission pass decodes and locks only pending and admitting tickets, and one ticket update reads and writes one ticket row, apart from the one-time clock bootstrap.

**Corrected on 4 December 2026** after the writer's `blocked` reply (decision `r-1796401568382-98864-7`): the clock bootstrap is exempt, and a saved cancellation is projected before a ticket notice.

**Cause.** `apps/dogsled/src/work.rs`, `admit` (line 3273): the loop walks every retained ticket (`queue()`, line 3277). For each one it takes the admission lock and reads the whole queue again to find that ticket (line 3280). `update_ticket` (line 3215) calls `change_queue` (line 166), which reads every ticket, and `tables::sync_tickets` (`apps/dogsled/src/tables.rs`, line 249) reads and serializes every ticket again. `tick` (line 3875) walks the whole queue for notices (line 3888), and `settle_failed_jobs` (line 3430) walks it for failed jobs. Measured on 2026-12-04: netcup held 1,089 tickets with none pending, and one admission pass took 80 s; momokaya-2 held 96 and took 10 s.

**Edits.**

1. `tables.rs`: add `tickets_in_states(tx, states: &[&str])`, ordered by `seq`, decoded with `ticket_row`. It uses the index `tickets_state` (line 54). Add `unnotified_tickets(tx)`: `notified = 0 AND state IN ('admitted','failed')`, ordered by `seq`. Add `put_ticket(tx, &Ticket)`, which saves one row with `save_ticket` (line 312).
2. `work.rs`: add one private reader for each new table function. Each applies `end_expired_wait` to every ticket, as `queue` (line 580) does.
3. `admit`: iterate the tickets in `pending` and `admitting` only. Inside the admission lock, read the one ticket again with `queued(fleet.ledger, &ticket.id)` (line 589). Keep every later step of the closure, the `full` list, and the final `break` as they are. A finished ticket with a saved cancellation is no longer projected here: the notice loop projects an unnotified one, and `repair_cancellations` (line 1248) projects a notified one later in the same `tick`. Say so in a comment.
4. `update_ticket`: in one `store::write`, read the ticket with `tables::ticket`, apply `end_expired_wait` and the closure, keep the `jobs::clock_floor` call at the top and the `finish_once_in` and `ticket_completion_in` step unchanged, and call `put_ticket` only when the serialized ticket changed. `store::write` wakes the service on every changed row (`apps/dogsled/src/store.rs`, line 254), so an unchanged ticket must write nothing. Keep the error `unknown ticket {id}`.
5. `tick`: take the notice candidates from `unnotified_tickets`. For each one, under `admissions::lock` of its request, project a saved cancellation with `project_cancellation`; on an error call `report_admission_failure` and skip it. Release the lock, read the ticket again with `queued`, and notify only if it is still `admitted` or `failed`, not `waiting`, and not `notified`. `admit` projected every ticket before the notices (line 3289); this keeps that order for the tickets that can get a notice.
6. `settle_failed_jobs`: iterate the tickets in `failed` only.

Do not change `enqueue`, `expire_requests`, `project_cancellation`, `repair_cancellations`, `waits_behind`, or any other caller of `queue`.

**Paths.** Owned: `apps/dogsled/src/work.rs`, `apps/dogsled/src/tables.rs`, `apps/dogsled/src/work_tests/`. Read: `apps/dogsled/src/store.rs`, `apps/dogsled/src/ledger.rs`, `apps/dogsled/src/admissions.rs`, `apps/dogsled/src/job_store.rs`.

**Tests.** Add them beside the existing ones in `apps/dogsled/src/work_tests/` and in `tables.rs` (`targeted_read_tests`, line 557).

1. `tickets_in_states` and `unnotified_tickets` return only the matching rows, in insertion order.
2. With three finished tickets and one pending ticket, one `tick` admits the pending one. Afterwards the admissions lock file of each finished ticket does not exist. `admissions::lock` takes `ledger.child("admissions").with_lock(id, …)`; the file is `Ledger::lock_path(id)` (`ledger.rs`, line 102).
3. An unnotified `admitted` ticket with a saved cancellation whose release is not pending, and whose owner has an inbox reader, is `cancelled` after one `tick`, and the owner has no `ticket-<id>` notice. A `notified` finished ticket with such a cancellation is `cancelled` after one `tick`.
4. `update_ticket` with a closure that changes nothing leaves `total_changes` of the store unchanged. Record the job clock first.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- work tables` and `cargo test --locked -p dogsled --test cli -- placement:: jobs:: service_lanes:: unit_requests:: launch_retry::` pass at your head.

**Publication.** Commit on `perf/admission-due-tickets` with the title `perf(admission): read only due tickets in one pass`. Push the branch and open a draft pull request against `main`. Do not merge. Do not start agents.

**Checks.** Do not run `cargo test`, `cargo build`, a web build, or the binary. Commit through the intact pre-commit hook; its `cargo clippy -p dogsled --all-targets -- -D warnings` compiles the tests. In your reply, list the new tests by name and state that they were compiled but not run. The lead runs the acceptance command at your head.

**Finish.** Reply with the branch, the head SHA, the PR URL, the changed paths, and anything unverified. If a fact in this brief does not match the code, stop and reply `blocked` with the file and line. Do not widen scope.

**Base.** `origin/main` at `980489fdc33eb36c250f9c10b0f9becdeaf09bcc`.
