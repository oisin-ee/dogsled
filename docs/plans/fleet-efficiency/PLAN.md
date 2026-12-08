# Fleet efficiency: Dogsled's own overhead, admission, disk, and worktrees

**Plan, revision 8 · 7 December 2026.** Revision 8 records release 0.49.0 with the job-end notice and the lane scheduler, the first measurements on the hosts, two test defects, and the disk state that blocked work during the release.

**Revision 7.** Revision 7 parks the work on a smaller publication after two design checks, and puts the service loop delay and job-end notices next.

**Revision 6.** Revision 6 records two merges after the release, withdraws P2-A1b and P2-A2, and puts P2-B to P2-D on hold while a simpler P5 is evaluated.

**Revision 5.** Revision 5 records the 0.48.0 release and the host checks, and lifts the hold on P2.

**Revision 4.** Revision 4 records P1 as merged, adds the P2 design, and holds P2 until a release has run on the hosts.

**Revision 3.** Revision 3 records that wave 1 is merged, and splits P1 into three units.

**Revision 2.** Revision 2 adds the publication design below and records two brief corrections. Revision 1 was approved by autonomous mode, not by the owner.

**Revision 1.** Written by the lead from read-only measurements on local, netcup, and momokaya-2 at Dogsled 0.47.2. The owner asked for the plan and for agents on 4 December, then turned autonomous mode on. The lead's choices are recorded as decisions `r-1796399907895-98864-0` and `r-1796399907895-98864-1`. This plan is not owner-approved.

## Goal

1. A queued request starts within seconds of a host having room.
2. Dogsled's own service uses a small, bounded share of each host.
3. Disk does not reach the admission floor because of build output that nobody uses.
4. Every worktree that an agent makes has an owner that Dogsled can clean up after.

## Evidence

Trailing 7 days to 4 December 2026, from `state.db`, `metrics.db`, `ps`, `du`, `dogsled doctor`, and Pi transcripts.

| Measure | Mac | netcup | momokaya-2 |
| --- | --- | --- | --- |
| `dogsled serve` CPU, average since start | 1.57 cores | 2.04 cores | 1.03 cores |
| `dogsled serve` resident memory | 1.1 GiB | 3.4 GiB | 1.2 GiB |
| `dogsled observation current` | 49 MB | 49 MB | 28 MB |
| Time between admission passes (one sample) | 298 s | 80 s | 10 s |
| Retained tickets | 863 | 1,089 | 96 |
| Child: request to agent start, median / p90 | 254 s / 45 min | 161 s / 32 min | none issued |
| Job: request to command start, median / p90 | 7 s / 13 min | 59 s / 32 min | 63 s / 16 min |
| Tickets cancelled | 22% | 14% | 37% |
| Week share with disk under 15% | 17.7% | 11.6% | 17.7% |
| Rust `target` output | about 100 GiB | about 162 GiB | about 55 GiB |
| `git worktree add` by hand, in agent shells | 175 | 103 | not counted |

More facts: 878 of 918 `run` calls named a host. 1,346 build or test commands ran in agent shells and 93 through `run`. Agents slept 46 hours in shell `sleep` commands of 20 s or more. `unknown host netcup` failed 35 calls on netcup. `doctor` lists 55 netcup worktrees as landed with no hold; the sweep leaves them because they have no recorded child.

Limits: the lane times are single samples of 75 s to 270 s. Stage times are wall clock. Transcript counts are text matches on Pi sessions. The week spans several releases.

## Wave 1: merged

All three units are on `main`: unit 1 as `09d41b25` (#620), unit 3 as `a57b58bc` (#621), unit 2 as `40a76e65` (#622). They are not released. Unit 2 gained one rule in review: above the disk floor, build output of a landed worktree is removed only after 24 hours without a write (decision `r-1796403734298-98864-16`), because a worktree at `main` with no commits of its own also counts as landed. The final test run was on a tree equal to `main` at `40a76e65`: 276 unit tests passed; 332 of 333 CLI tests passed, and the one failure, `jobs::exec_waits_for_repository_gate_before_starting`, passed 6 of 6 times alone on the same commit (decision `r-1796406029976-98864-29`). That test is intermittent under load and is not fixed.

The text below is the dispatch record.

Three writer units at `origin/main` `980489fd`. They own different files. Each has its own tests.

| Unit | Outcome | Owned paths | Brief |
| --- | --- | --- | --- |
| 1 | The admission pass reads only due tickets; one ticket update touches one row | `apps/dogsled/src/work.rs`, `tables.rs`, `work_tests/` | [briefs/1-admission-due-tickets.md](briefs/1-admission-due-tickets.md) |
| 2 | The sweep reclaims build output of landed worktrees; a host resolves by its own hostname | `apps/dogsled/src/cleanup.rs`, `hosts.rs`, `docs/lifecycle.md`, `README.md` | [briefs/2-landed-cache-and-own-hostname.md](briefs/2-landed-cache-and-own-hostname.md) |
| 3 | Preservation normalization touches only paths that differ from HEAD | `apps/dogsled/src/preservation.rs` | [briefs/3-normalize-changed-paths.md](briefs/3-normalize-changed-paths.md) |

The lead runs each acceptance command at the unit's head, reviews the diff, and lands each pull request. No unit bumps a version.

Two briefs were corrected after their writers replied `blocked` with evidence. Unit 1 keeps the one-time job clock bootstrap and applies a saved cancellation before a ticket notice (decision `r-1796401568382-98864-7`). Unit 3 lets a resumed normalization write back HEAD files that are absent (decision `r-1796401754996-98864-9`). The briefs in `briefs/` hold the corrected text.

## Wave 2: needs a design before a writer

The lead writes each design as a revision of this plan. None is dispatched.

| Item | Why it needs a design |
| --- | --- |
| Publish open work only; serve finished tickets, items, jobs, and holds on request | Designed in revision 2: see "Publication: live work only" |
| Hold reports do not block a fresh host sample (`collect.host.holds` averaged 1.1 s) | Part of unit P2 below: prune must check a resource exactly before the hold list gets smaller |
| A light lane for inspections, and a wait that wakes an agent when a job or a log line finishes | New tool contract |
| A Dogsled command for a lead's own and verification worktrees, and the matching change in the skill's `references/review.md` | New ownership record; the sweep rule stays strict |
| Job outputs that return to the caller | New transfer contract |
| Sweep reports keep detail for 7 days (36 MiB of the Mac's 91 MiB `state.db`) | Readers of old reports are not yet listed |
| Worktree setup outside the repository-wide lifecycle lock | Crash recovery of a half-run setup hook |

## Publication: live work only

This is unit T2 and T3 of `plans/observation-transport.md` (lines 94 to 113), which was planned on 13 November and not built. T1 of that plan, the framed protocol version 2, is on `main`. This section replaces the T2 and T3 text with an order that is safe to land.

### Cause

`serve` loads every item and every ticket on each pass (`apps/dogsled/src/observation/collect.rs`, `status`, line 69) and every job on each sample (`apps/dogsled/src/node.rs`, lines 404 to 409). `observation/project.rs` then copies them into `jobs` (lines 820 to 841) and into one inventory and one job history for each owner (lines 873 to 928). A reader that selects fewer views gets a smaller reply, but `serve` still does all of that work.

### The constraint that sets the order

The same bulk lists are also evidence. Service lanes read them to decide that work ended:

- An item gets its job end time from a job in a host report (`items.rs`, lines 298 to 319).
- The sweep and the lifecycle read handoff marks from host reports (`sweep.rs`, `lifecycle.rs`).
- Owner holds are computed from every item, closed ones included (`holds.rs`, lines 1505 to 1553).
- A remote prune treats a resource that is absent from the reported hold list as released.

If the lists get shorter first, an absent row reads as "ended" or "released". So the readers that reconcile move to exact reads first, and the lists shrink last.

### Readers

From the architect's inventory at `21503dc2` (request `r-1796400191389-67306-0`). The lead checked the rows marked ✓ against the source; the other rows are the architect's claim.

| Reader | Needs ended work | Gets it from |
| --- | --- | --- |
| `status`, `status --json`, `status --all` (`main.rs` 568 to 594) | Counts; rows for `--all` | Live status with counts for each host; `--all` reads pages. The JSON shape is kept by an explicit full read or gets a version |
| `items`, `ps --all` (`runtime.rs` 1267 to 1306) | Yes | Pages from the issuing host's items and tickets, and from each execution host's jobs |
| Board, MCP `status` (`board.rs` 426 to 431, `mcp.rs` 545 to 562) | No. A closed branch that has not landed is live | Live board |
| Pi work panel, `board --watch` (`packages/pi-dogsled/pi/work-panel.ts`) | Only the Completed jobs list | Live board with a count; pages when the list opens. The producer and the parser change together |
| Sidebar, prompt context, stop gate (`sidebar/mod.rs`, `context.rs`, `gate.rs`) | No lists; a finding can need a closed item's custodian | Live board; `serve` resolves the custodian |
| Portal board and inbox (`web/mod.rs`, `web/inbox.rs`) | No | Live portal view |
| Portal lead team, receipts, branch decisions (`observation/project/lead_teams.rs`, `repository_decisions.rs`) | Yes | Pages from `lead_members` and `lead_receipts`, which exist. A page that is not loaded never makes a branch droppable |
| Peer export and import (`observation/peers.rs`) | Evidence for unsettled work only | Live host summary; exact reads over the held channel. An old or unreachable peer is unavailable, not empty |
| ✓ Watchdog and item reconciliation (`items.rs` 298 to 319, `launch.rs`) | Exact job end evidence | Exact reads by ID from the execution host |
| Sweep, lifecycle, retained branches (`sweep.rs`, `lifecycle.rs`) | Exact handoff marks | Exact reads for outstanding items, until imported |
| Target resolution, `read`, `logs`, `stop` (`inbox.rs` 606 to 631, `work.rs` 3959 to 3981) | Sometimes | Origin records first, then one exact lookup on the recording host |
| ✓ Doctor, prune, holds (`holds.rs` 1505 to 1553, `cleanup.rs`) | Current claims on ended work | Current holds with a detail page; prune checks one resource exactly |
| Placement, metrics, catalogues, todos, settings | No | Unchanged |

### Units

They land in this order. Each one depends on the one before it.

| Unit | Outcome | Proof |
| --- | --- | --- |
| P1 | `serve` answers read-only pages and exact reads of items, tickets, jobs, marks, team members, and receipts, locally and over the peer channel. Nothing leaves the publication yet | Every row is returned once across pages with tied timestamps and a page limit in bytes; an unreachable peer returns unavailable |
| P2 | The lanes that reconcile, and prune, use P1 for job ends, marks, and resource checks | An origin that was disconnected while a job ended imports the right result; a stale hold check never reports release |
| P3 | CLI, MCP, sidebar, hooks, and the Pi panel read the live board and page history | A board watch reads no history; opening Completed jobs reads only that owner's pages |
| P4 | The portal and the lead team views page history | A closed remote member stays readable and gets no live address |
| P5 | `serve` stops loading ended rows, and each fact is published once | With 10,000 settled records added, the publication and the peer export grow only by the width of the counters, and the history reads still return all 10,000 |

P1 is three units that land in order (decision `r-1796406655798-98864-31`): P1a reads the store in pages ([brief](briefs/p1a-history-store-reads.md)), P1b adds the operation to the local socket ([draft](briefs/p1b-history-local-socket.md)), and P1c carries it over the held peer channel ([draft](briefs/p1c-history-peer-channel.md)). The design comes from an architect brief at `40a76e65` (request `r-1796406141204-14742-0`); the lead checked 10 of its anchors. P1a is merged as `18a18916` (#626): 80 unit tests passed on a tree equal to `main`, 17 of them `history_` tests. P1b is merged as `36f9878e` (#639): 33 unit tests passed on a tree equal to `main`, 24 of them `history_` tests. P1c is merged as `fdda6611` (#641): 62 unit tests passed on a tree equal to `main`, 26 of them `history_` tests. P1 is complete and nothing calls it yet. Each pull request carries a research note. No store row is deleted by any unit, and retention does not change.

### P2: designed; the hold ended on 7 December

The six units shipped in 0.48.0 and the host checks ran (see "Results on 0.48.0"). The owner told the lead to run the release and to present the work; the lead presented the P2 design on 7 December. The text below is the record of the hold.

Six units of this plan are on `main`: wave 1 (three) and P1a, P1b, P1c. None has run on a host. P2 is the first unit that changes when Dogsled closes work, retires a branch, or reports a resource as released. **No P2 writer starts until a release with those six units is installed on the three hosts and the measurements under "Proof after release" are compared** (decision `r-1796429300756-98864-46`; that record says seven units, and the count is six). A release starts only when the owner asks.

[p2-evidence-inventory.md](p2-evidence-inventory.md) lists the 14 places where a host report row decides something, with the behavior that each must have on `NotFound` and on `Unavailable`.

The architect split P2 into five units that own different files and land in order. The lead pins each brief at the commit where its prerequisite has landed.

| Unit | Outcome | Decisive test |
| --- | --- | --- |
| P2-A | The recording host answers an exact check of a mark predicate, a resource, and a pending owner close. Prune prints a release only after that check | Remote held, released, taken again by another owner, unreachable, and older peer: only the released case prints success |
| P2-B | Job ends, handoffs, signals, and branch retirement inputs come from exact reads on the recording host | An origin is disconnected while a job ends, and the job is absent from the bulk report: after reconnection the exact end time is imported and its notice is sent once |
| P2-C | The sweep and the lifecycle use the pane-wide mark check and the pending owner close check | With an empty report, a mark on the peer stops a second capture and close; so does an unreachable peer |
| P2-D | Branch interest, branch result import, and lead receipts use a mark decision bound to the same observation | A mark that appears between the interest and the result stops the import |
| P2-E | Hold derivation leaves the host sample path | With a slow or failed hold read, the host sample advances and the hold time does not; an older prune cannot read the stale list as fresh |

Rules for every P2 unit: read another host outside the item, custody, watchdog, admission, and Git locks, and read the local subject again before a write; limit the work of one pass to outstanding subjects; a failed host does not stop the others. No unit removes a row from the publication. P2-A1a, exact mark and owner-close checks in the host store, is merged as `3e8c9a3b` (#649): 119 unit and 128 CLI tests passed on a tree equal to `main`. Its brief was corrected after the writer replied `blocked`: the lookup of a mark by item ranges over the host's own marks through the identity index, with no new index (decision `r-1796644800479-98864-70`); the [brief](briefs/p2-a1a-exact-marks.md) keeps the first wording. The admission fix for closed items is merged as `b93c31c1` (#648): 43 unit and 243 CLI tests passed. Neither is released.

**P2-A1b and P2-A2 are withdrawn** (decision `r-1796649608831-98864-83`). An architect listed all 37 hold codes at `3e8c9a3b` (request `r-1796646595125-70283-0`). An exact, bounded check for each needs three access paths that do not exist (a checkout by path across jobs, launches, and registered trees; a retained branch by repository and name; a settlement decision for one request), an additive store revision with backfill, and four writer units. The lead then read `prune` (`apps/dogsled/src/commands.rs`, lines 39 to 99 at `434041ca`): it deletes nothing; it retries the lifecycle owners, derives the complete hold list on the holding host, and reports for each claim, whose text names the claim and its request. The hazard in the inventory exists only if the hold list gets shorter. Holds are current claims, about 1 MB of the publication, so P5 keeps the list complete, and P2-E carries the guard that prune never reads a stale list as fresh. The drafts [p2-a1b](briefs/p2-a1b-exact-holds.md) and [p2-a2](briefs/p2-a2-exact-prune.md) stay as a record and are not dispatched.

**P2-B, P2-C, and P2-D are withdrawn**, and the work on a smaller publication is **designed and not started** (decision `r-1796653551468-98864-87`). Two architects checked a simpler route. Their reports are saved as written:

- [reports/settlement-filter.md](reports/settlement-filter.md): a filter where each host stops publishing a row once its own records show it is settled. With its guards it would keep 1,663 of 7,554 job, mark, ticket, and item rows on the three hosts. It is unsafe for handoff marks: handoff import, branch interest, branch import, branch retirement, and the branch-removed receipt can each be misled by a missing mark.
- [reports/thinner-publication-design.md](reports/thinner-publication-design.md): a check of the lead's design (keep marks and holds complete; drop certified jobs after 48 hours; thin items and tickets; derive holds on their own schedule). Three claims were tested.

| Claim | Verdict | Why |
|---|---|---|
| A. No deciding consumer reads published items or tickets | Holds | The 14 decisions read the local store. But the projection calls the hold assembly a second time for the fleet view, so thinning before projection can bring back a peer's retained-branch hold or hide an owner hold. |
| B. A certified job older than 48 hours is never needed | **Fails** | With a clock difference the origin's watchdog still owes the job a scan and finds no row. A third host that resolves a job ID searches other hosts' published jobs last and would report the result as unavailable. |
| C. Holds derived on their own schedule change no decision | **Fails** | The sweep treats the absence of `owner_close_pending` as permission to settle a stopped orphan. Remote prune prints `ownership released` when the resource string is absent. `host snapshot` prints gaps to stderr and exits 0 with the last value, and an old decoder reads a missing `holds` field as an empty list. |

A safe version needs seven units over about 60 files, in the order given in that report: current hold evidence for decisions; job end and location without a bulk row; owner-scoped history pages; CLI history and a strict `host snapshot`; board watch and the Pi Completed jobs list; portal team history; and the producer cutover with the 10,000-row proof. The benefit in bytes and CPU is not measured; only the row counts are. The lead does not start it without the owner, because it changes how the sweep, prune, and the watchdog decide.

Three of the four lookups merged in #649 (`mark_with_session_on_pane`, `native_done_mark`, `pending_owner_close`) were built for the withdrawn units and have no caller. They stay until the owner decides on the seven units, because the first two of them may use these lookups.

### Not decided here

- Whether `status --json` keeps its full shape through an explicit read or gets a new version. The lead decides in the P3 brief from the callers that parse it.
- How long a host keeps answering exact reads for an origin that never returns. Today's 30-day retention stays.

## Next: two measured problems

1. **The service loop delay.** On netcup at 0.48.0 the admission worker ran 17.4 s inside a 36.3 s gap ([reports/netcup-admission-pass.md](reports/netcup-admission-pass.md)). About 19 s is outside the worker: a lane starts only after the loop publishes, and its result is recorded only after the loop publishes again. `reconcile_finished` is fixed on `main` (#648). Still open inside the worker: `settle_failed_jobs` runs twice (4.0 s), and seven stuck releases make SSH calls on each pass (3.8 s).
2. **Job-end notices.** A caller of `dogsled run` learns that its job ended only from a check-in that arrives minutes late and carries no exit status. Agents work around it: 46 hours of shell `sleep` in the baseline week, and in this plan's own work the lead added a `dogsled send` to every job script. The owner of a job gets one message when it ends, with the exit status and the last lines of output.

Each gets a read-only design with pinned briefs before a writer starts.

**The loop delay is dispatched** as one unit ([brief](briefs/service-lane-scheduler.md)). On netcup a lane waited 9.65 s to start and 9.29 s to have its result recorded, around a 17.38 s admission pass; a second sample gave 12.28 s and 10.85 s around 26.51 s ([report](reports/service-loop-delay.md)). The same thread starts lanes, records results, and runs the publication, and it spent 121.6 of 127.7 s inside refresh steps: 73.6 s in local collection (36.9 s of that assembling holds), 22.5 s replacing the frame, and 19.0 s composing fleet views. In continuous mode a scheduler now owns the lanes; `serve --once` keeps the present loop. Those refresh numbers are the first wall-time measure of what a cheaper publication would save, and they are the case for the parked design. Not yet answered: why `settle_failed_jobs` runs twice, and which seven releases are stuck.

**Job-end notices are dispatched** as one unit in the watchdog ([brief](briefs/job-end-notice.md)). The architect measured 33 local jobs at 0.48.0: a median of 10.4 s from the saved end to the watchdog event, then 94.0 s to the check-in, because the send waits for a one-minute scan and for the owner's turn to end ([report](reports/job-end-notice.md)). The unit removes those two waits for a job end and adds the exit status and the last output lines. It adds no table and no command. The first brief sent the notice with `inbox::notify`, which applies no session check; the writer refused. The unit now adds one guarded send in `inbox.rs` that rechecks the item and its custodian and records no failure hold when the holder is gone (decision `r-1796655116038-98864-93`). A faster wake from the job wrapper is designed in the report and waits for a measurement on hosts.

## Results on 0.48.0

The lead ran the release on 7 December 2026 (decisions `r-1796638638111-98864-47` and `r-1796638689202-98864-48`): CI passed on `main` at `04aaebd9` (run 47798762773), release PR #604 merged as `f166659a`, the gate reused that proof, and `v0.48.0` was published at 11:11 UTC with 9 assets. Each host installed it through its own update check and restarted `serve`.

| Check | 4 December, 0.47.2 | 7 December, 0.48.0 | Verdict |
| --- | --- | --- | --- |
| Time between admission passes, one 60 s sample | Mac 298 s with 3 to 6 pending; netcup 80 s; momokaya-2 10 s | Mac 17 to 22 s; netcup 55 s; momokaya-2 8 to 19 s; none pending | Better on the Mac and netcup. Netcup is still far from "seconds" |
| Close: `normalizing` to `normalized` | Median 64 s on the Mac, 7 closes | 3.4 s, one close of the dogsled checkout (1,338 files) with one changed and one new file; whole close 22 s | Works. One sample |
| Recovery of that close | Not measured | The snapshot held both changes, and `recovery restore` rebuilt them in a new directory | Works |
| A host resolves its own name | `unknown host netcup`, 35 calls in a week | All three hosts resolve their own hostname | Works. The weekly count needs a week |
| History reads | Did not exist | A page, an exact miss, and an invalid query answer on each host's socket; the Mac read netcup's and momokaya-2's own tickets over the held channel; an unknown host is `unavailable` | Works |
| Build output in landed worktrees | Netcup 63.4 GiB, 40.4 GiB tagged | Netcup 56.3 GiB, 33.3 GiB tagged; the sweep removed none | **No gain yet** |
| `serve` CPU | 1.0 to 2.0 cores, average since start | 1.0 to 1.7 cores over 60 s | Unchanged, as expected: the publication is the same size until P5 |

Two results need follow-up work:

- **Netcup admission.** Measured later on 7 December by lock-file events (architect request `r-1796643409218-45306-0`): the worker ran 17.4 s inside a 36.3 s gap between recorded completions. `reconcile_finished` took 1,304 request locks in 5.1 s and changed nothing; the two sweeps of 80 failed jobs took 4.0 s; cancellation repair took 3.8 s, nearly all of it seven unresolved releases that call other hosts. About 19 s of the gap is outside the worker: the service loop publishes before it starts the lanes and records their results after. The lead's first guess, that cancellation repair scanned the queue, was wrong: 242 records took 0.03 s. A writer unit narrows `reconcile_finished` to the items that can still change (decision `r-1796644257351-98864-67`). The lead first wrote here that the 19 s is the publication cost and that P5 removes it. That was not supported: the 19 s is a lane waiting on the thread that also publishes, and the fix is to schedule lanes apart from the publication (see "Next: two measured problems").
- **Landed build output.** The lead's estimate of about 40 GiB was wrong: it counted tagged output and did not check whether anything used the checkouts. On netcup every tagged cache in a landed worktree is refused because something still sits in it: two idle shells in Herdr panes, 3 days old, and one dev-stack `node` process, 2 days old. The other 15 of 21 `target` directories have no tag. The 24-hour rule is live and reclaims nothing until those panes and processes end.

## Results on 0.49.0

The lead ran the release on 7 December 2026. CI run 47871648910 passed on `b9dd7220`. The release PR #646 merged as `ca12bb2b`; gate run 47876655181 and release run 47876727403 passed. `v0.49.0` was published at 17:49:52 UTC with 9 assets. By 17:59 UTC the three hosts ran 0.49.0 with a restarted `serve`.

It carries four changes of this plan: #648 (admission locks only actionable closed items), #649 (four exact lookups in the host store; three have no caller), #657 (job-end notice), and #658 (lane scheduler).

| Check | Before (0.48.0) | On 0.49.0 | Verdict |
|---|---|---|---|
| A remote job's end reaches its owner | Median 327 s from end to delivery (8 jobs); the note said `closed` | 7.7 s to the inbox record and 1.8 s more to delivery (one job); 13.5 s and 13.2 s to the record (two jobs) | Works. Three samples; each time includes the clock difference between two hosts |
| The notice text | No exit status, request ID, or output | `Job <id> (sh) on netcup ended: exit 7 after 1s.`, the last five of six lines marked as untrusted, and the `dogsled read` command | Works on netcup and momokaya-2 |
| A local job's end | Median 117 s from end to acknowledgement (33 jobs); 10.4 s of that to the watchdog event | 7.5 s from the saved end to the inbox record, on one clock (one job on the Mac, 8 December 08:31 UTC). Delivery followed 14.2 s later, when the owner's running tool call returned | Works. One sample |
| Netcup admission, gap between recorded completions | 36.3 s and 49.6 s (two passes) | Median 17.5 s, 10.9 to 26.6 s (14 completions in 240 s) | Better. The load was lower in this sample (13 to 21, against 45 in the afternoon) |
| Other lanes on netcup | Not measured | Watchdog 10.4 s, inbox 10.2 s, children 11.0 s, handoff 12.0 s, quota 10.0 s median; retention 83.2 s | The interval is 10 s. Retention runs about 80 s for one pass |

The first notice arrived while both services were restarting. The job's own `dogsled send` had failed with `observation unavailable` 7 seconds into netcup's restart; the notice still carried its exit status and output.

Not measured yet: the delivery time to an idle owner, and the admission worker's own run time on 0.49.0.

That local job waited 14.5 hours in the queue (52,268 s) before the Mac admitted it, because the Mac stayed under its disk floor overnight. On 8 December at 08:32 UTC the Mac and netcup each had 19% free.

### Test defects found during acceptance

Both are in tests, not in the product. Neither is fixed.

- `jobs::settled_remote_job_releases_holds_on_both_hosts` (`apps/dogsled/tests/cli/jobs.rs`) reads `host snapshot` for the peer and only afterwards waits for the peer's publication. It failed 1 of 22 runs on netcup at a load of 45, and passed 10 of 10 with and without #657.
- `watchdog::doctor_lists_all_classes_without_mutations_and_remote_uses_ssh` (`apps/dogsled/tests/cli/watchdog.rs`) names its fake peer `netcup`. On a machine whose hostname is `netcup`, `doctor --host netcup` resolves to the machine itself since #622, so the test fails there. It passes in CI.

### Disk blocked the fleet during this release

At 17:51 UTC no host admitted work: the Mac had 12.2% free disk and netcup 14.8% against the 15% floor, and momokaya-2 had 2.9 GiB of free memory against 3.0. The lead deleted its own 3.2 GiB test cache on netcup (decision `r-1796665923642-98864-123`), which reopened netcup; the Mac stayed closed. The warm build cache in the lead's check worktree on the Mac had been removed earlier in the day; the likely cause is the rule that reclaims build output of a landed worktree at once under the floor, and it was not traced. The 24-hour rule of 0.48.0 does not keep hosts above the floor: most caches are untagged or sit under idle panes. This is the largest open problem of the plan.

## Kept out

- Raising the disk watermark. It would delete caches of lead-made worktrees between commands.
- Removing an untagged `target` directory, and automatic removal of a worktree without a recorded child. Both are owner safety rules.
- A shared Cargo build directory. A probe on 4 November showed that it makes incorrect binaries.
- Everything in `docs/plans/subagent-lifecycle/PLAN.md`: close, one request ID, launch files, retry, orphans.

## Proof after release

Wave 1 and P1 are proven on the hosts only after a release is installed. Compare these with the table above:

- The gap between `admission` rows of `service_lanes` on netcup with no pending ticket.
- The median `normalizing` to `normalized` interval in `close_stage_times`.
- The tagged `target` output in landed worktrees that `dogsled doctor` lists.
- The count of `unknown host` causes in `dogsled metrics --tool mcp__dogsled__send --errors`.
- `dogsled serve` starts and publishes on each host, and a history read answers: P1 changed the observation socket and the peer channel hello.
- A close of a child with a large checkout finishes, and its recovery snapshot restores: unit 3 changed that path.
