# A producer-side settlement filter: predicates, row counts, and the 14 decisions

**Architect report, saved as written.** Request `r-1796649634931-89671-0`, 7 December 2026, source base `d455f06b`. The report is the architect's claim; the lead checked only the citations that the plan names. **Status:** Partly adopted: holds stay complete, and the measured row counts stand. Its recommendation to migrate every consumer was not adopted.

---

**Keep the consumer migration for job and handoff evidence. Do not use producer-side settlement as its replacement.** The guarded filter would remove 5,891 of 7,554 job, mark, ticket, and item rows (78%). But a release certificate proves that execution references were released—not that a watchdog recorded the end, or that a remote lead imported a later branch removal. Keep holds complete; do not revive the exact-hold/prune units.

> 🧠 **From Hindsight memory (Bounded observation transport)** — P1 added retained-history reads through the store, local socket, and negotiated peer channel without removing rows from the publication. Confirmed at `observation/history.rs:122–169`, `web/agents.rs:245–273`, and `docs/plans/fleet-efficiency/PLAN.md:119–127`.

### Predicates and measured counts

Source: `origin/main` at `d455f06b`; Rust paths below are under `apps/dogsled/src/`. Measurements: `dogsled observation current` on each host running **0.48.0**, 7 December 2026, 13:38 UTC. Mac publication **1621**, netcup **1244**, momokaya-2 **5505**. Each cell is **kept by settlement alone / kept with the additional guards / total**. These are each producer’s own rows, not peer-cache or per-owner copies.

| Published list | Mac | netcup | momokaya-2 |
|---|---:|---:|---:|
| Jobs | 23 / 64 / 848 | 15 / 37 / 897 | 0 / 3 / 137 |
| Handoff marks | 129 / 194 / 309 | 130 / 245 / 368 | 27 / 49 / 74 |
| Tickets | 302 / 307 / 1,007 | 280 / 281 / 1,173 | 27 / 27 / 135 |
| Items | 121 / 190 / 1,150 | 138 / 250 / 1,345 | 6 / 16 / 111 |
| Holding-host claims: keep all | 1,100 / 1,100 / 1,100 | 1,113 / 1,113 / 1,113 | 266 / 266 / 266 |

**Settlement alone:** omit only `Ok(Settled)` for `job.id`, `mark.item`, `ticket.request.id`, or `item.id`. Keep unknown identity, `Pending`, and errors. This is the existing per-request decision, recalculated from completion, release, custody, and outstanding references—not a terminal-state string (`work.rs:3791–3810,3822–3895`).

**How it was measured:** I used `local.host.{jobs,handoffs,holds}` and `local.status.{queue,items}`. Every named key had a `job_validity` row. For such a key the collector emits resource `job-validity/<id>` unless its settlement was positive, including when ownership is unreadable (`holds.rs:708–729,783–809,952–985`). I counted by resource, not by hold code. The validity IDs, ordinary certificates, and pending cancellations were unchanged in read-only SQLite checks bracketing each publication read. The host and status source times matched. The 59 Mac and 15 netcup marks without an item ID stayed in both counts. This reconstructs the decision **for measurement**; a production filter should consume the positive decision directly, never infer settlement from a missing hold.

**Additional guards tested.** Omit a row only when it is settled **and** the corresponding condition below holds. These are proposed publication predicates, not changes to stored history or its 30-day retention.

| List | Additional condition for omission | Source for the condition |
|---|---|---|
| Job | Terminal `idle` or `blocked`, valid end at or after start, end older than 24 h, and the execution host’s accepted ordinary certificate contains this exact job, ignoring only output expiry. | `jobs.rs:119–121,770–775`; `launch.rs:597–615,625–655,852–895`; `watchdog.rs:510–536` |
| Mark | Named item and session; pane absent from the same probe; `marked ≤ closed ≤ now`; sealed native done with a done reply; no signal or signal history; branch absent, landed, or explicitly dropped. | `done.rs:153–202,1123–1141`; `sweep.rs:774–791`. Even this guard loses evidence; see decisions 5 and 9–12. |
| Ticket | `admitted`, `failed`, or `cancelled`; `created ≤ finished ≤ now`; no pending cancellation release or waiter; admitted/failed notification recorded. Cancelled tickets do not require that notice. | `work.rs:561–585,3941–3985`; `tables.rs:247–251` |
| Item | `created ≤ closed ≤ now`; no resource-only close, recovery, signal, untold reply, or undropped unlanded branch. A job also needs its imported end ≤ close and a close older than 24 h. An agent needs a reported native done reply. | `items.rs:108–141,298–346`; `holds.rs:1505–1554`; `watchdog.rs:510–519` |
| Holds | Omit none. Derive claims and apply owner-side branch suppression **before** thinning display items or marks. Including owner claims and deduplication, local status kept **1,121 / 1,144 / 267** respectively. | `observation/collect.rs:48–63,86–108`; `holds.rs:859–877,1435–1450,1505–1554` |

### All 14 deciding consumers

Numbering follows `docs/plans/fleet-efficiency/p2-evidence-inventory.md:11–24`. A filtered miss is **not** `NotFound`. Only the recording host can establish that; stale, unsupported, or failed reads are `Unavailable`.

| # | Decision | Effect of the guarded predicate |
|---|---|---|
| 1 | Import a job end | **Covered for certified ordinary jobs.** The origin must already have matched host, ID, pane, owner, and end to issue the certificate. Until then the row stays, including across disconnection. `items.rs:298–321,1098–1115`; `launch.rs:852–885`. |
| 2 | Release, retention, admission | **Covered for the same path.** Execution accepts the certificate only after validating terminal evidence. A lost reply replays the saved acknowledgement; a missing job does not mint one. Keep legacy or uncertified jobs. `launch.rs:625–655,797–845,955–974`; `work.rs:3928–3938`. |
| 3 | Watchdog event and check-in | **Settlement alone fails.** It would hide **41 / 22 / 3** settled jobs still inside the 24-hour event window. The added guard protects that window, but the consumer uses the **origin item’s close** and its own event signature. The certificate does not acknowledge the event. Use exact end evidence for a due scan; retain delivery state. `watchdog.rs:301–315,510–536,752–760,794–810`. |
| 4 | Child signals | Signal-bearing marks, including clears, stay. This matters: bare settlement would omit **19 / 32 / 10** marks with a signal. A missing mark does not clear a signal, but missing a separate closing handoff can leave one stale. `items.rs:950–991,1012–1015,1031–1057`. |
| 5 | Handoff import | **Not covered.** Reply, native provenance, close, drop, and branch are imported separately. Ordinary agent evidence certifies pane, terminal, and close; seeded evidence certifies a return, stop, or refusal. Neither acknowledges the imported mark version. `items.rs:992–1027`; `launch.rs:240–252,1443–1452`; `sweep.rs:233–245`. |
| 6 | Owned child / done orphan legacy close | The guard keeps **all** marks on a present pane. That protects one coherent probe/report. A miss for one settled item is not the required whole-pane miss: the guard searches *any* mark with a session. Require complete same-sample pane evidence or the exact pane check before legacy capture/close. `sweep.rs:455–472,774–795`; `host_store.rs:2798–2799,2817–2821`. |
| 7 | Stopped orphan settlement | **Covered by complete, current holds.** `owner_close_pending` for this request still vetoes settlement. An unavailable hold source cannot stand for no pending close. `sweep.rs:440–453`; `holds.rs:1075–1106`. |
| 8 | Lifecycle without an observed agent | Safe **after** the item has imported native done and its reply. Before that, the host mark can be the sole witness; a sealed unit result is deliberately insufficient. `lifecycle.rs:398–408,418–434`. |
| 9 | Branch interest | An origin still holding an unlanded branch may request a no-mark check when the producer has merely omitted its landed/dropped mark. A fresh report does not make that negative true. `observation/peers.rs:320–339,353–388`. |
| 10 | Branch result import | The consumer rejects a result if the **same report** contains a matching mark. Filtering can reverse that decision; a point lookup at a different revision does not fix it. `observation/peers.rs:898–909`; `items.rs:915–939`. |
| 11 | Branch retirement | A hidden mark switches from the unique, fresh, session-qualified positive-proof arm to the no-mark arm, which can use an older `item.branch.gone`. Release checks still apply; the arms are not equivalent. `items.rs:388–451`; `done.rs:1008–1043`. |
| 12 | Lead receipt: branch removed | The guarded filter actually omits **8 / 13 / 2** marks carrying positive `branch.gone`. A receipt can first learn removal from exactly that remote member, pane, and head ref. Already-proven receipts stay true; a later receipt can miss its first proof. These are omitted witnesses, not 23 observed receipt failures. `lead_receipts.rs:80–100`; `done.rs:1158–1177`. |
| 13 | Prune reports release | **Covered only by a complete, current holding-host answer.** Remote prune reads `snapshot.holds`; no matching resource prints `ownership released`. Keep P2-E’s freshness guard if hold sampling moves. `commands.rs:76–97`; `node.rs:347–353`. |
| 14 | Hold derivation | **Covered only if its inputs stay complete.** The holding host reads jobs, tickets, releases and marks; the owner contributes claims from closed items too. On failure retain the last good claims with their source time and a gap. `holds.rs:859–877,933–949,1435–1450,1540–1554`; `observation/collect.rs:86–108,228–241`. |

**Implementation order:** keep P2-B/C/D for decisions that still need recording-host evidence; reuse the existing ordinary-job certificate where it already proves the exact end. Use P1 pages for history displays, not for negative decisions. Keep holds complete. Only then narrow the producer reads: filtering after `SettlementSnapshot::read` still loads full tables, and projection still copies rows into owner views (`work.rs:3641–3690`; `observation/project.rs:820–841,873–928`). The row savings are measured; CPU and byte savings are not.

**Condition for skipping a consumer migration:** prove that its exact fact was durably imported, or that the retained producer evidence answers the same predicate at the same observation—even across a disconnect. There is no such proof today for mark import or first-time branch-removal receipts. Keep those rows until the exact readers land, then apply the plan’s 10,000-settled-row publication **and peer-export** check (`docs/plans/fleet-efficiency/PLAN.md:119–125,139–151`).
