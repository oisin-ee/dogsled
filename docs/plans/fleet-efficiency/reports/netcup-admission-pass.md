# Where one admission pass on netcup spends its time at 0.48.0

**Architect report, saved as written.** Request `r-1796643409218-45306-0`, 7 December 2026, source base `d424af8d`. The report is the architect's claim; the lead checked only the citations that the plan names. **Status:** Adopted: the closed-item fix merged as #648. The service loop delay it measured is the next unit.

---

**Netcup’s admission worker ran for 17.38 s inside a 36.32 s gap between recorded completions.** The evidence supports the `reconcile_finished` hypothesis: before looking for a pending ticket, the worker spent **5.09 s taking 1,304 request locks** to revisit closed items. Cancellation repair also cost **3.83 s**, but almost all of that was seven unresolved releases, not scanning the other 242 cancellations.

> 🧠 **From Hindsight memory (Fleet efficiency: Dogsled overhead, admission, disk, and live-only publication)** — Wave 1 narrowed admission to pending and admitting tickets. The released code confirms that filter at `work.rs:3295–3302`; this pass found zero such tickets.

### One pass, in execution order

Netcup, 7 December 2026, 11:43 UTC. `/proc/492335/exe --version` reported `dogsled 0.48.0`. Source lines below are under `apps/dogsled/src/` at tag `v0.48.0` (`f166659a`). I matched monotonic `inotify` lock-file events to ordered request IDs from read-only SQLite queries, then correlated them with worker TID `1115565`, its SSH children, and `service_lanes.last_ms`. **Measured** means elapsed time between observed markers; **estimated** means a source step shares that interval with adjacent work.

| Step | Wall time | Source and observation |
|---|---:|---|
| Previous completion recorded → worker starts | **9.65 s measured** | `service.rs:824–838,368–381`. Outside the worker; publication precedes scheduled starts. |
| Construct fleet, list items, reach first request lock | **0.08 s estimated** | `hosts.rs:433–448`; `work.rs:3407–3416`. Thread birth to first matching lock open. |
| Reconcile closed items | **5.09 s measured** | `work.rs:3416–3444`. First open to last close across all 1,304 expected IDs, in order. |
| `release_owned`: settle failed jobs | **2.24 s measured** | `launch.rs:802`; `work.rs:3452–3467`. First of two sweeps of the same 80 failed-job IDs. |
| Rest of `release_owned`, read reports, reach global admission lock | **2.89 s measured together** | `launch.rs:803–805`; `work.rs:3904–3906`. Three SSH children on this worker. No separate timing for job-end refresh, release retries, or report decoding. |
| Recover preparation retirements | **0.08 s measured** | `preparation_retirement.rs:434–446`. Four request locks; the first opened in the same sampling interval as the global lock. |
| Recover units | **0.78 s estimated** | `unit_request.rs:493–519`. Includes reading all attempts and visiting 262 unit IDs. |
| Admit tickets; process notices | **≤0.004 s estimated** for admission; **0.05 s measured** for the notice window | `work.rs:3909–3912,3921–3957`. Zero pending/admitting tickets; one notice candidate. |
| Settle failed jobs again | **1.72 s measured** | `work.rs:3960,3452–3467`. Same 80 failed-job IDs, now outside the global lock. |
| Repair cancellations | **0.03 s estimated** to load records and queue; **3.83 s measured** across request locks | `work.rs:1267–1287,1343–1369`. First 242 records: **0.034 s measured**. Last seven: **3.79 s measured**, including four SSH children during remote preparation lookups (`prepare.rs:825–844`). |
| Final projection, release unstarted jobs, worker exits | **0.60 s estimated together** | `work.rs:1289–1303,3471–3483,3962`; `service.rs:369–381`. No separate marker between these calls. |
| Worker exits → completion recorded | **9.29 s measured** | `service.rs:881–884,68–71`. The service loop records the result, not the worker. |

The global admission lock was open for **0.91 s measured** (`work.rs:3906–3957`), not 36 s. Across both observation windows, completion gaps ranged from **26.1 to 38.9 s measured**. I did not reproduce the earlier 55 s sample or attribute all time outside the worker to publication.

### Writer brief — select only closed items that can still need reconciliation

**Why this unit first:** A read-only join found 1,096 matching ordinary admissions. All already had `finished_ms`. Of those, 1,026 had no local launch-progress row; the other 70 already held the matching close time. Today `execution_closed` still takes the launch lock and enters a write transaction even for a missing row (`launch.rs:186–212`; `launch_store.rs:92–104`). A conservative candidate-ID query returned **zero IDs in 10.7 ms measured**. That is a query measurement, not a predicted pass time.

- **Base and ownership:** `c2f1e37655a3e6c27f5597092615f1993ee35f66`; the relevant files are unchanged from the release. Own `work.rs`, `tables.rs`, and `work_tests/reconcile.rs`. No schema, generated files, scheduler, or cancellation changes.
- **Edit:** Select candidate item IDs in existing `seq` order. Keep ordinary launched admissions whose finish time is missing, **or** whose local progress row exists and has a missing or different close time. Retain the current closed-item, resource-close, and job-end eligibility rules. Do not query inside serialized messages.
- **Safety:** Treat the selection as a hint. Under the existing request lock, reread the item and attempt and retain the exact ID, host, pane, and launch checks. Keep the launch lock, first-write clock rule, and conflicting-close refusal. A missing progress row must not suppress a missing admission finish.
- **Acceptance:** On a real temporary ledger, show that unchanged history takes no per-request locks, a missing finish or close is repaired once, and a conflicting close still refuses. Lead runs `cargo test --locked -p dogsled --bin dogsled -- work_tests::reconcile`. After release, repeat the same netcup lock-count and timing measurement; report worker time **separately** from completion-record gaps.

No source or fleet state was changed. This unit targets the measured pre-admission history sweep; it does not claim to fix the separate retry or scheduling time.
