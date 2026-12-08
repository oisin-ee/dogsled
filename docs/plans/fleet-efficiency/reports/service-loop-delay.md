# The service loop delays its lanes: a measured breakdown

**Architect report, saved as written.** Request `r-1796653793605-69819-0`, 7 December 2026, source base `db89a1d3`. The report is the architect's claim; the lead checked the loop, the worker handles, and the test anchors it cites. **Status:** adopted as one unit ([brief](../briefs/service-lane-scheduler.md), decision `r-1796655426288-98864-95`). It did not answer why `settle_failed_jobs` runs twice or name the seven stuck releases.

---

**Netcup’s 18.94 s outside the admission worker split into 9.65 s before dispatch and 9.29 s after exit.** The same thread that starts due lanes and records their results also runs observation synchronously. A busy observation pass delays both operations; making the admission worker faster does not remove either dependency.

### What was measured

| Netcup, `dogsled serve` 0.48.0, PID 492335 | Previous completion → worker starts | Worker runs | Worker exits → completion recorded | Completion gap |
|---|---:|---:|---:|---:|
| 11:43 UTC, original lock/thread trace | 9.65 s | 17.38 s | 9.29 s | 36.32 s |
| 14:51 UTC, independent bounded sample | ≈12.28 s | ≈26.51 s | ≈10.85 s | 49.636 s |

The first row is from `docs/plans/fleet-efficiency/reports/netcup-admission-pass.md:13–30`. For the second, I correlated read-only `service_lanes.last_ms` and `samples.ts_ms`, selected observation revision headers, and `/proc/492335/task`. TID 737995 issued the preparation lookup. Thread and frame edges are sampled; the largest polling interval was 0.45 s. The completion timestamps are ledger values.

The second sample shows **what the loop did during the wait**:

- **Before dispatch:** admission was recorded at `14:51:09.370`. The next publication started at `:09.378`. Its capacity sample became visible at `:11.514` and revision 1876 at `:21.466`. That is about **2.14 s** from publication entry through sample append and **9.95 s** from there through the remaining collection, composition and frame replacement. The timing summary flushed at `:21.571`; the worker was seen at `:21.647`. This was not a ten-second sleep before dispatch.
- **After exit:** the worker disappeared at `:48.160` during a publication. Revision 1879 was visible at `:50.548`, about **2.39 s** later. Another sampled publication started at `:50.812`; the loop recorded admission at `:59.006`, **8.19 s** later. A finished worker can wait through the rest of one pass **and another pass**: `Event::Observe` can break out of the receive loop before it handles `Event::Finished`.

> 🧠 **From Hindsight memory (One held observation channel per machine)** — `serve` already records monotonic publication-phase totals. I verified their units and reset behavior at `apps/dogsled/src/observation/timing.rs:63–100` and read the netcup journal for the original sample.

The two complete timing windows from **11:42:28.421 to 11:44:36.108 UTC** covered 22 passes, 13 scheduled. These are disjoint outer-phase totals, not CPU estimates:

| Named loop step | Wall time in 127.687 s |
|---|---:|
| Local collection | **73.631 s**, including **36.896 s** assembling local holds and **14.766 s** capturing snapshots |
| `publish.replace` — diagnostics and frame replacement | **22.538 s** |
| `peers.compose` — compose fleet views | **19.037 s** |
| Branch observation / peer discovery / detail refresh | **3.267 / 2.730 / 0.395 s** |
| Outside those timers, including scheduling, result handling and waits | **≈6.089 s** |

Thus **121.598 s of 127.687 s** was inside named refresh steps. This does **not** make the original 18.94 s a frame-serialization measurement. The journal stores count, total and maximum, not individual pass spans. It cannot say exactly how much of that worker’s 9.29 s overlapped `collect` versus `publish.replace`. The claim in `docs/plans/fleet-efficiency/PLAN.md:196` that publication thinning removes all 19 s is not supported. Reproduce the phase totals with `journalctl --utc _PID=492335 --since '2026-12-07 11:42:25 UTC' --until '2026-12-07 11:44:38 UTC' -g 'serve timing:' -o short-iso-precise --no-pager` on netcup.

### Pinned writer briefs

Both briefs use `github.com/oisin-ee/dogsled` at **`db89a1d39d864b9b120a0c8042823c93d7a81408`**. I checked the anchors at that commit; `apps/dogsled/src/service.rs` is unchanged from the measured release. Paths below are relative to `apps/dogsled/`.

**A — Decouple continuous lane scheduling from observation.** Branch `fix/service-lane-scheduler`; own `src/service.rs` and a new `src/service/scheduler.rs` if needed. No prerequisite beyond the pinned base. At `service.rs:819–843`, refresh precedes scheduled starts; at `:349–390,872–897`, a sent result leaves the lane handle occupied until the loop receives and joins it. Give one scheduler ownership of deadlines, handles and result recording. Deliver completion, request and drain events directly to it, not through the busy observer. After cold start, take one `Arc<Published>` from the latest complete frame per dispatch (`src/observation.rs:154–155,288–297`); release the watch borrow before doing work. Keep one worker per lane, no catch-up burst, and no routine redispatch on a dirty wake. Preserve freshness and effect-side checks: an old or failed observation must not turn a missing hold into permission. Preserve `--once` handoff → refresh → children, quota/sweep request recovery, and restart drain. **Acceptance:** B passes while observation remains blocked. Moving `workers.start` above refresh or recording an earlier timestamp alone fails this contract.

**B — Prove both sides of the delay.** Branch `test/service-lane-publication-gate`; own only `tests/cli/service_lanes.rs`. Same base; no dependency on A to write the regression. Use the real service/temporary ledger rig at `:276–319`, the in-flight observation gate at `:614–646`, and the lane-row checks at `:682–716`. After a usable first frame, hold a later refresh across a due deadline. Use an action that does not need the held resource. Assert that the action **starts and its result reaches SQLite before releasing the refresh**, while the published revision is still unchanged. Use bounded barriers, not a sleep or a timestamp rewritten after release. For admission, the existing independent ready/go barrier is at `src/work.rs:3933–3938` and `tests/cli/place.rs:774–805`. **Acceptance:** the new test fails on the pinned base at the blocked start or record and passes with A; existing no-feedback and `--once` behavior stays green.

**Delivery:** pair A and B in one landing; do not land a red regression alone. Proposed writers may make scoped commits through intact hooks; no generated paths, push, merge, deployment, or heavy checks. The lead owns the combined check from repo root: `cargo test --locked -p dogsled --test cli -- service_lanes::`, with the repository’s portal-bundle prerequisite. After release, repeat the three-clock measurement; compare dispatch and record lag separately from worker runtime. No source or service state was changed in this investigation.
