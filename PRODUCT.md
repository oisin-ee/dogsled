# Product

<!-- impeccable:product-schema 1 -->

## Platform

Web, iOS, and Android.

## Users

One owner: the developer who runs Dogsled. They start lead agents in Herdr, and the leads start worker agents (writers, reviewers, scouts, architects) on three hosts: `local`, `netcup` and `momokaya-2`. The owner opens the portal beside Herdr or acts from a phone. After time away, they want to see at once what needs them.

## Product Purpose

Dogsled places, tracks, messages and cleans up coding agents across hosts. The portal (`dogsled web`, `127.0.0.1:7465`) is one browser window that shows Herdr and Dogsled together, so the owner stops switching between Herdr tabs, Glimpse windows and stray browser tabs.

Success: in one glance the owner sees what waits for them, acts on it in place, and returns to their own work.

## Operating Context

The Inbox opens first. The owner uses Dogsled for these jobs:

1. Answer what needs the owner: agent questions (`interview`), plan reviews (`submit_plan`), and blocked agents (key prompts).
2. See what landed. Leads land their own work (owner, 2026-11-02), and a finished lead's merged pull requests are in its PRs tab. A thread does not show a landing receipt or landing decision card (#510). A branch with commits and no lead is an error, not an Inbox item. In Trailhead, Fleet lists these branches with a Drop button when Dogsled can drop them (owner, 2026-12-09; `plans/leftover-branches.md`).
3. Watch and steer running agents: read the conversation and send a message.
4. Follow each lead's todo progress per repository.
5. Check capacity. Machines are capacity, not places: a machine name appears only in Fleet and on a thread's Open in Herdr control (owner, 2026-12-09).

Dogsled exists to remove cruft. A closed agent whose branch sits unlanded for days is a Dogsled failure, not history to keep. The portal never files these away in an archive section. The service removes records whose branch is gone. A lead lands or drops each child branch before it calls `done`. A hold of finished work is a diagnostic in `dogsled status`, never "needs you".

## Capabilities and Constraints

- The local browser entrance binds `127.0.0.1`, keeps its `Host` and `Origin` checks, and needs no sign-in. The direct tailnet entrance requires device pairing. SSO and push are deferred.
- The web UI is Rust only: the `dogsled` binary embeds one Dioxus WebAssembly shell for both entrances. Conversations come from transcripts, not a terminal emulator.
- Board data: `GET /api/board` and the `/api/live` WebSocket, one per tab (rows grouped `to_land`, `attention`, `running`, `waiting`; todos keyed by pane; host load). Agents: `/api/agents`, conversation, screen, prompt, keys, focus. Plans and questions appear in the existing portal inbox. Agents never open browser tabs for them.
- Herdr can be unavailable (`herdr socket is not available`). The board still works from the ledger; agent detail and messaging do not.
- Board rows carry unit IDs as names (`u-8234e2c…`); the task title lives in the todo for the same pane.

## Brand Commitments

- [Trailhead](DESIGN.md) uses the Momokaya Cool Alpine palette on web, iOS, and Android (owner, 2026-12-09). Each shell follows the system light or dark setting, not Herdr's theme. The Herdr sidebar keeps `apps/dogsled/src/sidebar/palette.rs`.
- Dogsled vocabulary: to land, attention, running, waiting, needs you, unit, lead, worker, host, pane.

## Evidence on Hand

- Live board and API responses from the running service.
- [Approved Trailhead plan](plans/trailhead-redesign.md) and [mock captures](plans/trailhead-redesign/).
- No user research beyond the owner's own use.

## Product Principles

1. What needs the owner comes first and is counted honestly across rows, questions and reviews.
2. Show the task, not the identifier. IDs and panes are secondary detail.
3. Act where you look: answer, approve, message or land without leaving the item.
4. Degrade visibly: when Herdr or a stream is down, say what still works and disable what does not.
5. No cruft. Finished work is landed or removed; the screen never normalises leftovers with archive or "older" buckets.
6. An ask fills the main area of its lead and uses one decision bar. The Inbox count stays visible on every screen (owner, 2026-12-09).
7. The owner works with leads, not their workers. Each row in Leads shows a lead’s name and current state. A later service update will add the lead’s last reply. Workers and jobs sit in the Team tab of the lead that started them. The PRs tab shows pull requests attributed to the lead or its team. A worker that waits on the owner shows as Needs you under its lead. A command job shows status, not a chat. There is no "Repository unknown" group and no row for a worker or job without a lead (`plans/lead-work.md`).
