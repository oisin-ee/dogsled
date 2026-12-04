# Fleet efficiency: Dogsled's own overhead, admission, disk, and worktrees

**Plan, revision 1 · 4 December 2026.** Written by the lead from read-only measurements on local, netcup, and momokaya-2 at Dogsled 0.47.2. The owner asked for the plan and for agents on 4 December, then turned autonomous mode on. The lead's choices are recorded as decisions `r-1796399907895-98864-0` and `r-1796399907895-98864-1`. This plan is not owner-approved.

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

## Wave 1: dispatched

Three writer units at `origin/main` `980489fd`. They own different files. Each has its own tests.

| Unit | Outcome | Owned paths | Brief |
| --- | --- | --- | --- |
| 1 | The admission pass reads only due tickets; one ticket update touches one row | `apps/dogsled/src/work.rs`, `tables.rs`, `work_tests/` | [briefs/1-admission-due-tickets.md](briefs/1-admission-due-tickets.md) |
| 2 | The sweep reclaims build output of landed worktrees; a host resolves by its own hostname | `apps/dogsled/src/cleanup.rs`, `hosts.rs`, `docs/lifecycle.md`, `README.md` | [briefs/2-landed-cache-and-own-hostname.md](briefs/2-landed-cache-and-own-hostname.md) |
| 3 | Preservation normalization touches only paths that differ from HEAD | `apps/dogsled/src/preservation.rs` | [briefs/3-normalize-changed-paths.md](briefs/3-normalize-changed-paths.md) |

The lead runs each acceptance command at the unit's head, reviews the diff, and lands each pull request. No unit bumps a version.

## Wave 2: needs a design before a writer

The lead writes each design as a revision of this plan. None is dispatched.

| Item | Why it needs a design |
| --- | --- |
| Publish open work only; serve finished tickets, items, jobs, and holds on request | It changes what the portal, sidebar, board, and peers read from the publication |
| Hold reports do not block a fresh host sample (`collect.host.holds` averaged 1.1 s) | The cached report must never authorize a release |
| A light lane for inspections, and a wait that wakes an agent when a job or a log line finishes | New tool contract |
| A Dogsled command for a lead's own and verification worktrees, and the matching change in the skill's `references/review.md` | New ownership record; the sweep rule stays strict |
| Job outputs that return to the caller | New transfer contract |
| Sweep reports keep detail for 7 days (36 MiB of the Mac's 91 MiB `state.db`) | Readers of old reports are not yet listed |
| Worktree setup outside the repository-wide lifecycle lock | Crash recovery of a half-run setup hook |

## Kept out

- Raising the disk watermark. It would delete caches of lead-made worktrees between commands.
- Removing an untagged `target` directory, and automatic removal of a worktree without a recorded child. Both are owner safety rules.
- A shared Cargo build directory. A probe on 4 November showed that it makes incorrect binaries.
- Everything in `docs/plans/subagent-lifecycle/PLAN.md`: close, one request ID, launch files, retry, orphans.

## Proof after release

Wave 1 is proven on the hosts only after a release is installed. Compare these with the table above:

- The gap between `admission` rows of `service_lanes` on netcup with no pending ticket.
- The median `normalizing` to `normalized` interval in `close_stage_times`.
- The tagged `target` output in landed worktrees that `dogsled doctor` lists.
- The count of `unknown host` causes in `dogsled metrics --tool mcp__dogsled__send --errors`.
