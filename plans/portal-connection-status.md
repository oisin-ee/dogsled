# Show connection delays on the existing host meters

![Single-row portal header: local has a solid green CPU bar. The netcup and momokaya-2 bars have diagonal stripes. All names and values stay in place.](/api/attachments/3ce2a31fd6afe23e2ff75c5e210c50ad.png)

**At a glance:** Solid means live. Static stripes mean the reading is stale. Bar length still shows CPU usage. No second row, badge, animation, or new text. The preview uses the portal’s own header at its original size: 48 px high with 64 × 5 px bars.

![The same header with netcup’s popover open. It shows the last update, the next check, which data is stale, and a Check now button.](/api/attachments/f9107f39f76f897f28b19f20312b5d28.png)

**On demand:** Open the host by mouse, touch or keyboard. **Check now** requests a new read of that host, not a page reload. The times and CPU values above are examples, not current fleet health.

## What the screenshot tells us

The portal treats missing background reads as separate alerts. It also shows the same board error in two places. `web/src/app.rs` joins inbox host gaps and ownership gaps into strings. `web/src/agent_view.rs` displays the board error again, alongside detail errors and review/question HTTP failures. `web/src/notice.rs` announces each `Alert` as an alert to assistive technology. The screenshot confirms the duplication. It does not tell us why either host stopped responding.

The review/question loader promises “Retrying shortly” on any non-success status. Its resource depends on selected-agent inbox IDs, not a scheduled retry. Recovery must work even when those IDs do not change.

## What the owner sees

| Situation | Presentation |
| --- | --- |
| Dogsled cannot reach two peers | Hatch the existing tracks and fills. Keep the last sampled fill length and numeric value. With no sample, show a striped track, no fill, and a dash. Give the host trigger an accessible name such as “netcup, updates delayed, last known CPU 8 of 16”. No extra count, toast, inbox error card or chat alert. |
| Owner selects a meter | Click, tap or use the keyboard to open details for that host. Give the last successful update when known. Show the next check only when the service has scheduled one. Put the original diagnostic under **Details**. Wire **Check now** to the host read that `dogsled retry HOST` requests. Coalesce repeated checks while one is in flight. |
| Browser loses its portal connection | Keep the meters in place. Use the existing **Live updates paused** header status once for the whole portal. Treat the displayed readings as last known; do not report a separate outage for each host. |
| A single feature fails on an otherwise reachable host | Explain the missing information in that feature. For example: **Questions unavailable · Try again**. Give a specific remedy for a known cause, such as updating a peer that does not support inbox summaries. Never classify `other` or all 502s as network loss. |
| An owner action fails | Show one message beside that action. Keep the draft or form. For a confirmed rejection, name the reason and remedy. For an ambiguous send, show **Delivery unknown. Check the chat before sending again.** Never replay a write on reconnect. |

A refresh updates the same status in place. No growing count of failures, repeat announcements, unsolicited popovers, or recovery toasts. Keep the indicator stable across a brief reconnect: an open socket alone cannot clear stale data. Clear each affected scope when fresh evidence returns. Do not steal focus or close details while the owner is reading them.

Keep the last confirmed conversation and rows for the **same host and session**. Mark them as last known. Keep healthy hosts usable. A partial inbox can say **1 known request · partial**, never **0 requests** as a fleet total. If no data is available, show a small empty state at the point of use: **Waiting for netcup to load this question.** Do not imply the question was answered. Do not enable actions that depend on stale ownership or a stale question revision.

## Implementation boundary

1. Keep the existing observation and live connection owners. Derive a portal status from structured reachability, connection state and domain gaps before formatting messages. `portal-types/src/lib.rs` already carries host reachability and optional retry timing. `src/observation/project/inbox.rs` distinguishes peer loss from a reachable peer with an unavailable, oversized or unsupported inbox. Preserve those distinctions. If a necessary host or reason is only in prose, carry it as optional structured data at its producer. Do not infer identity or cause from error text.
2. Give the app shell ownership of shared connection status. Correlate background failures by host and scope, not by matching message strings. Fold only failures explained by that status. Keep independent feature failures and owner actions visible. Extend `.console-host` in `web/src/app.rs` with a focusable trigger for that host’s details. Keep host order and the existing horizontally scrollable `.console-hosts` strip at narrow widths. Do not replace it with a summary. Use a polite announcement for meaningful state transitions, not every retry or timestamp change.
3. Refresh affected reads once on recovery, including pending questions and reviews with unchanged inbox IDs. Ignore responses from a previous selection or session. Preserve the service’s existing peer backoff. Do not add a per-panel poller or make reload the normal recovery path.

**Alternatives considered:** Rate-limited toasts still interrupt and disappear before someone can inspect them. Hiding every 502 makes missing data look current and can conceal a failed submission. A fleet-level delayed-host count also hides which meters are stale until the owner opens it. Mark the existing meters instead.

## What must pass before shipping

- A peer outage with repeated board, inbox, detail and pending-list failures changes only that peer’s meter. A second outage marks its own meter. All host names, bars and values keep their positions and dimensions. Delayed and live states remain distinguishable without color. A healthy local request remains visible. Retries do not move the chat or announce new alerts.
- Socket loss does not create one incident per host. A fresh publication from one peer does not clear another peer’s delay. Healthy recovery refreshes the selected form without a page reload or changed inbox IDs.
- Missing first-load data, stale data and confirmed empty results look different. Changing host or session cannot show another agent’s retained content. A reachable peer’s incompatible inbox remains actionable.
- An explicit failure during a host outage remains visible beside the action. An uncertain submission is not automatically repeated. Check collapsed and expanded states, focus, accessible announcements and narrow widths in the running portal against an isolated peer, without interrupting the working fleet.

This proposal changes error presentation and recovery of reads. It does not diagnose the network, redesign the fleet, or change agent lifecycle and delivery rules.
