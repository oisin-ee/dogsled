# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

One owner: the developer who runs Dogsled. They start lead agents in Herdr, and the leads start worker agents (writers, reviewers, scouts, architects) on three hosts: `local`, `netcup` and `momokaya-2`. The owner opens the portal on a large desktop monitor beside Herdr, often after time away, and wants to know at once what needs them.

## Product Purpose

Dogsled places, tracks, messages and cleans up coding agents across hosts. The portal (`dogsled web`, `127.0.0.1:7465`) is one browser window that shows Herdr and Dogsled together, so the owner stops switching between Herdr tabs, Glimpse windows and stray browser tabs.

Success: in one glance the owner sees what waits for them, acts on it in place, and returns to their own work.

## Operating Context

The first screen serves five jobs:

1. Answer what needs the owner: agent questions (`interview`), plan reviews (`submit_plan`), and blocked agents (key prompts).
2. See what landed. Leads land their own work (owner, 2026-11-02), and a finished lead's merged pull requests are in its PRs tab. A thread holds only its conversation, with no receipt and no decision card (#510). A branch with commits and no lead is an error in the toolbar, not a card on the home screen: an error icon opens a list of these branches, each with a Drop button when Dogsled can drop it (owner, 2026-12-09; `plans/leftover-branches.md`).
3. Watch and steer running agents: read the conversation and send a message.
4. Follow each lead's todo progress per repository.
5. Check capacity. Machines are capacity, not places: a machine name appears only in the capacity panel and on a thread's "Herdr · <machine> ↗" control (owner, 2026-11-27).

Dogsled exists to remove cruft. A closed agent whose branch sits unlanded for days is a Dogsled failure, not history to keep. The portal never files these away in an archive section. The service removes records whose branch is gone. A lead lands or drops each child branch before it calls `done`. The few real leftovers show as an error in the toolbar, where the owner can drop each one. A hold of finished work is a diagnostic in `dogsled status`, never "needs you".

## Capabilities and Constraints

- The browser entrance binds `127.0.0.1` and keeps its `Host` and `Origin` checks. A separate loopback port for a trusted gateway is off by default. It requires the portal bearer token on every request, including WebSocket upgrades. The gateway requires browser sign-in for owner actions. The local desktop entrance needs no sign-in. SSO and push are deferred.
- The UI is Rust only: the `dogsled` binary embeds one Dioxus 0.8 WebAssembly shell for both entrances. No terminal emulator; conversations come from transcripts.
- Board data: `GET /api/board` and the `/api/live` WebSocket, one per tab (rows grouped `to_land`, `attention`, `running`, `waiting`; todos keyed by pane; host load). Agents: `/api/agents`, conversation, screen, prompt, keys, focus. Plans and questions appear in the existing portal inbox. Agents never open browser tabs for them.
- Herdr can be unavailable (`herdr socket is not available`). The board still works from the ledger; agent detail and messaging do not.
- Board rows carry unit IDs as names (`u-8234e2c…`); the task title lives in the todo for the same pane.

## Brand Commitments

- The portal's palette is not pinned to Herdr's theme (owner, 2026-11-02). The portal follows the dark agent console recorded in `.impeccable/surfaces/web.md`. The Herdr sidebar keeps `apps/dogsled/src/sidebar/palette.rs`.
- Dogsled vocabulary: to land, attention, running, waiting, needs you, unit, lead, worker, host, pane.

## Evidence on Hand

- Live board and API responses from the running service.
- `plans/web-portal.md`: the portal plan and its layout intent.
- No user research beyond the owner's own use.

## Product Principles

1. What needs the owner comes first and is counted honestly across rows, questions and reviews.
2. Show the task, not the identifier. IDs and panes are secondary detail.
3. Act where you look: answer, approve, message or land without leaving the item.
4. Degrade visibly: when Herdr or a stream is down, say what still works and disable what does not.
5. No cruft. Finished work is landed or removed; the screen never normalises leftovers with archive or "older" buckets.
6. A blocked agent's request is that agent's screen. A plan review (Plannotator style) or an interview (pi-interview style) fills the agent's main area while it waits; the conversation becomes a tab. The inbox is always on screen: it lists every waiting item, and selecting one opens its agent with the item in front.
7. The owner works with leads, not their workers. Every sidebar row shows a lead’s name and current state. A later service update will add the lead’s last reply. Workers and jobs sit in the Team tab of the lead that started them. The PRs tab shows pull requests attributed to the lead or its team. A worker that waits on the owner shows as Needs you under its lead. A command job shows status, not a chat. There is no "Repository unknown" group and no row for a worker or job without a lead (`plans/lead-work.md`).
