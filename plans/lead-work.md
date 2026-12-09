# S6 lead work: every row belongs to a lead

Status: layout plan, from the approved north-star book (`docs/design/north-star/index.html`, screens F and G, decisions 3 and 4). It is unit S6 of `plans/portal-snappy.md`.
Wireframes: `plans/lead-work.squig.json` (open it with `pnpm squig serve <absolute path>` from a Squig checkout).

## What the owner sees

| Frame | Change | Data source |
|---|---|---|
| A. Working lead, desktop 1440 × 900 | The right panel's tabs are Todos, Team, PRs, Files and Decisions. Team replaces Workers and holds the lead's workers and jobs. PRs lists the pull requests of the lead and its workers, newest first, with the lead's own first. Each row shows the number, title, state (Draft, Open, Merged, Closed), checks and who opened it, and opens the pull request on GitHub. | `PortalSnapshot.pull_requests` (new, unit S6-P2) |
| A, B, C header | The icon button "Open in Herdr" becomes the text control **Herdr · \<machine\> ↗**. Its action does not change: focus the selected pane in Herdr. | `HostView.hostname` of the selected pane's host. "this Mac" when it is the portal service's own machine and that machine is macOS. |
| B. Finished lead | A **Landed in main** receipt in the thread, drawn by the portal from a service record, not agent prose: the merged pull request, whether the branch is removed, and how many workers and jobs closed. | Lead receipt record (new, unit S6-P1) |
| B. Branches with no lead | Superseded on 9 December 2026 (`plans/leftover-branches.md`): no card. An error icon in the toolbar opens a list of the branches that have commits and no lead: repository, branch, host, commit count and pull request state. Each row has **Drop** when Dogsled can drop the branch. | Repository decision (unit S6-P2). Drop revalidates custody and exact tips on the owning host. |
| C. Narrow, under 1400 px | As today, the right panel's tabs join Chat in the header. PRs is one more tab. | Same as A |
| D. Sidebar | Every row is a lead: its name and the last thing it said. No "Repository unknown" group, no "Branches to review" list, no job rows, no "Job · owner unavailable". A worker that asks shows as Needs you under its lead's row. A lead with no repository groups under "Other". | Lead-rooted team in the publication (unit S6-P2) |
| E. PRs tab states | A first read shows "Reading pull requests from GitHub…" only when nothing is known yet. A failed refresh keeps the last known rows and says how old they are. Unavailable is never an empty list. A reused branch name is a new row, and history keeps its own. | `pull_requests` availability and revision per repository |
| F. Worker header | "Lead host: …" goes away. The Herdr control names the worker's own machine. | As A |

## What goes away, and what removes it

1. **Holds as "needs you".** Unit S6-L1 puts a hold that matches no row in a `held` group: a diagnostic, never counted. Unit S6-L2 releases the holds of finished seeded work where the host already holds the proof.
2. **"Repository unknown".** The service removes a record with no lead and no checkout (unit S6-L3). The portal has no unknown bucket.
3. **"Branches to review".** It is replaced by the receipt, the PRs tab and the toolbar's leftover list (units S6-P1 to S6-P3, and `plans/leftover-branches.md`).
4. **Ownerless job rows.** The service resolves each worker and job to its root lead, and the portal draws them only in Team.

## Units, in order

1. **S6-L1** `fix/held-not-needs-you`: holds of finished work stop counting as needs you. Service and board only.
2. **S6-L2** `fix/release-finished-holds`: the release decision per request. It covers the host-only seeded arm, fails closed, and leaves the provider certificate gap for its own unit.
3. **S6-L3** dead records: the retention lane removes records with no lead, no custodian and no checkout. It retires a branch record only when the local branch is absent **and** GitHub reports no such head (`git ls-remote`, read-only, never `drop`). "Gone" is kept apart from "landed". It follows S5-A, because both change `src/service.rs` and `src/observation/peers.rs`.
4. **S6-P1** lead history: persist the attribution of each lead, its members and their branches, and the proven closure facts, before items expire. Write one idempotent receipt per landing.
5. **S6-P2** service and wire:
   - lead-rooted teams;
   - a cached pull-request index from `gh api graphql`, batched per repository, with one request in flight per repository and the last result kept with its age;
   - the receipt;
   - one decision per repository.
   All of these are published on the existing snapshot stream.
6. **S6-P3** portal: frames A to F. `BranchReview` and the standalone job fallback are removed, not hidden.

## Limits

- No GitHub call runs on a thread open or on each observation pass. The thread-open budget stays at zero requests and one frame.
- A failed GitHub read never shows as "no pull requests".
- No machine name appears in the owner's path except on the Herdr control and in the capacity panel.
