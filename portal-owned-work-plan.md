# Fix the Rondo hierarchy in the portal — implementation plan, revision 2

**Ship condition:** On the Mac, `rondo-have-redone-marketing` is the only top-level entry for this launch. Its three screen writers open as subagents. Its dev commands appear as **Jobs** under the same owner. Clicking a job never opens an agent chat. The independent Tolgee session remains top-level.

**Baseline:** `cd3a643d3f226e198b710eb4093c39820083b730`. In the incident, Netcup recorded owner pane `w2DT:pD`. The Mac advertised iOS worker `w18T:p1`, Android `w18V:p1`, web `w18W:p1`, and web job `w18W:p2`. The Mac served **no Rondo rows** in `/api/board`. That is the failing case. Putting pre-populated rows into a web component test alone does not reproduce it.

## 1. Make the ownership evidence cross the host boundary

**Deliverable:** A receiving `dogsled serve` can tell which request an agent or job executed and which agent asked for it. No browser polling or new database.

**Change:** Add `src/observation/owned_work.rs`. In `src/observation/collect.rs::Collector::refresh`, build an optional `owned_work` extension inside the existing serialized `host` report, after capturing the local status, jobs, panes and todos. Do **not** add a top-level peer domain: the existing `Export::validate` rejects unrecognized domain names. Keep the ordinary host report independently decodable if the extension is absent or invalid.

| Proposed v1 data | Authoritative input |
|---|---|
| `hostname`, `version: 1` | `inbox::hostname()` and a format constant. The receiving observer, **not** the sender, assigns the host’s portal address. |
| `owned[]`: `request_id`, `kind` (`agent` or `job`), `owner_pane`, optional `owner_session`, recorded child pane, phase (`pending`, `admitted`, `retained`), display name, repository when known | Origin’s `Status.items` and `Status.queue`. Factor out the visibility predicate in `src/board.rs::build` so closed/dropped branches do not acquire a second retention policy. For queues use `ticket.request.id`, **not** `ticket.id`; for items use `item.id`. An admitted item supersedes its pending ticket. Never include holds or `place`. |
| `executions[]`: `request_id`, `kind`, `owner_hostname`, `owner_pane`, execution pane, display title, optional job label | Execution host only. For workers, read the indexed launch candidates underlying `src/launch.rs::progress`; require a unique matching launch and terminal identity before advertising a live pane. Use the execution pane’s current todo title, then its recorded name. For jobs use `Job.id`, `Job.pane` and `job_store::owners` keyed by ID. Use program basename plus checkout branch for a label, e.g. `bash · feat/web-brand-screens`. No shell parsing or raw `bash -lc` script. |

Use the existing host report’s job states, exit codes and agent states; do not copy logs, transcripts or full briefs into this extension. Serialize entries in key order. Emit `ready` with both arrays, including empty arrays, or `unavailable` with a fixed reason. A capture failure must not fail the host sample. Enforce the actual peer reply byte budget before transmission: if the extension would exceed it, replace it with the unavailable marker, not a partial list. Do not raise the transport limit.

**Receiver changes:** In `src/observation/peers.rs::Ingestion::accept`, decode the extension separately from `SnapshotReport`. Pass it through `peers_runtime.rs::poll` → `State` → `Observers::compose` to `project::derive`, alongside the source host ID, epoch, revision and availability. Pass the local extension through the same projection interface. Do not add it to SQLite `Cached` or feed imported facts back into `Collector::refresh`. The existing `host` export participates in `Publisher::replace` local revision comparison, so a changed relationship wakes peers without a second subscription.

**Gate:** Add `owned_work_wire_*` tests in `src/observation/tests/peer.rs`. Exercise real temporary ledger records and the production exporter/decoder. Prove ticket → item has one identity, a job is not an agent, and a second observer cannot re-export the first observer’s rows. Missing, unknown-version, malformed and oversized extensions must leave the underlying host report readable. Run `cargo test -p dogsled --bin dogsled owned_work_wire_`; require a nonzero test count and zero failures.

## 2. Produce the same parent on either host (depends on 1)

**Deliverable:** The Mac’s `/api/board` and its streamed portal snapshot contain the missing rows. Netcup does not get duplicate rows. The CLI board and inbox do not change.

**Change:** In `src/observation/project.rs::portal`, build the local board and inbox as today. Then call a portal-only merge in `src/web/board.rs` on the board returned to the browser. `derive` already uses that result for `portal_board` and `portal`. Do not merge into `Status.items` or use imported rows for authorization, cleanup, or inbox actions.

1. Index origin records by **(source host ID, request ID)**. Populate existing local rows first, mapping pending ticket IDs through `ticket.request.id` internally. Keep local enrichment and the existing public row IDs. Import foreign rows once per origin key.
2. Resolve `owner_host` from the origin’s address **in this viewer**. On the Mac, the owner is `netcup:w2DT:pD`; on Netcup, it is `local:w2DT:pD`. Compare `owner_session` to the observed owner session when recorded. A mismatch is not a parent match.
3. Match an execution by `(origin hostname, owner pane, request ID, kind)` plus the recorded child pane when present. Require one match from one source. Take the child’s routable host from **that execution source**. A missing proof, duplicate claimant, or ambiguous hostname gives a non-routable status row, not a guessed link. Pending/retained rows still belong to their known owner; they do not need a live terminal. Do not look up a remote row’s title in the viewer’s todos by bare pane ID.
4. Replace each source’s set on a complete new revision, including an explicitly empty one. On disconnect or invalid data, keep the last good set marked stale and disable its live links. On cold start with an old peer, show `Ownership unavailable: <host>`; standalone job evidence still identifies a job. Recover without a page reload. Add `ownership_stale: bool` (serde default `false`) to `portal-types/src/lib.rs::RowView`; set it on retained stale rows and clear it on recovery;  carry source-level failures in the existing snapshot gaps. Leave unrelated rows usable.

For example, the web worker’s row on the Mac must contain `{kind: "agent", host: "local", pane: "w18W:p1", owner_host: "netcup", owner_pane: "w2DT:pD"}`. The dev server has the same owner and `kind: "job", pane: "w18W:p2"`. It does not belong to `w18W:p1` simply because they share a worktree.

**Gate:** Add `owned_work_projection_*` tests in `src/observation/tests/projection_import.rs`. Use a Netcup origin and a Mac execution with the pane IDs above, an unrelated Mac agent, and a colliding owner pane on a third host. Project from each viewer. Assert **one row per request**, correct `owner_host`, `owner_pane`, kind and execution address; no new CLI board/inbox rows. Apply loss, recovery and an empty replacement to the same projector. Run `cargo test -p dogsled --bin dogsled owned_work_projection_`; require nonzero tests and zero failures.

## 3. Put the two kinds in the right place (depends on 2)

> 🧠 **From Hindsight memory (Lead page Workers tab)** — The existing design puts workers on the lead’s Workers tab and a compact summary in the sidebar. Keep that layout; fix its contents.

| Change site | Required edit |
|---|---|
| `web/src/board.rs::navigation_groups`, `NavigationRow`, `WorkerSummary` | Index direct children by host-qualified owner address before building sidebar roots. Split `workers` and `jobs`. Preserve lifecycle state instead of replacing it with the string `job`. Check `agent == "dogsled-job"` before the unlisted-lead fallback. Never count a job as a lead or worker. A known job without a parent stays visible as **Job · owner unavailable**, not a conversation. |
| `web/src/workers.rs::owned_rows`, `Workers` | In the existing panel, render **Workers** and **Jobs** separately. Worker rows keep their full assignment titles and chat links. Job rows show program/branch, execution host and state (`queued`, `working`, `done`, or exit status); no chat button. Count active jobs separately from finished jobs. Exclude holds from both lists. |
| `web/src/app.rs` selected-owner lookup; `web/src/agent_view.rs` at the `owned_rows` call | Resolve the selected agent’s direct children, not always the root lead’s children. If the web worker launches another job, show it under the web worker, not beside that worker. Keep the worker’s back link. Guard restored/deep-linked job pane URLs before mounting `AgentView`; a job must not expose the message composer or agent-close action. Surface ownership gaps even when a board was successfully received. |

**Gate:** Update `navigation_counts_only_leads_without_removing_jobs` (it currently asserts the job is in `.workers`). Add `owned_work_ui_*` component cases for three workers plus two jobs, an unmatched job pane, and a worker-owned job. Assert counts, platform titles, direct owner, worker navigation, and no composer for the job. Run `cargo test -p web --bin web navigation_counts_only_leads_without_removing_jobs` and `cargo test -p web --bin web owned_work_ui_`; both must run tests and pass. Update `PRODUCT.md` rule 7 to distinguish jobs from workers.

## 4. Prove the original failure is gone (depends on 3)

Use an authorized two-host candidate. Do not redeploy over the user’s current work. On the **origin**, run `dogsled --json board --owner <lead-pane>` and record the visible agent/job IDs. On the **viewing host**, run:

```sh
curl -fsS http://127.0.0.1:7465/api/board | jq --arg p '<lead-pane>' --arg h '<origin-label-on-viewer>' \
  '[.repos[].rows[] | select(.owner_host == $h and .owner_pane == $p) | {id,kind,host,pane,state}]'
```

Compare request IDs for admitted rows, not historical counts or branch names. Then open the lead in the portal: verify the same children, worker breadcrumb, separate Jobs list, and no job in the lead count. If the Rondo items have finished, repeat with a disposable lead on A, one worker and one harmless timed job on B. Record the tested SHA, both API outputs, and the portal view. A web-only test or an origin-only check is not acceptance.

**Stop here:** No changes to `spawn`, `run`, custody, launch policy, or job retention. No new dashboard, job controls, release or fleet rollout. This submission is the plan only; none of the proposed tests or changes has been run.