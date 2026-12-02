# One status for a host outage

**While you work:** Two hosts stop responding. Chat stays readable. One **2 hosts delayed** control replaces the repeated warnings.

![Chat remains visible during a host delay. The header shows “2 hosts delayed” and the inbox marks its request count as partial.](/api/attachments/cbea1b2e2c7caa4d7a7531cc9e9c3bf7.png)

**When you open the status:** Each host shows its last update and next check. If message delivery is uncertain, the composer keeps the draft and explains what to do.

![The open status lists netcup and momokaya-2. Beside the draft, a message says “Delivery unknown. Check the chat before sending again.”](/api/attachments/8bee3ab0495bdeceb297edc345edbc00.png)

The times and requests in these wireframes are examples.

## What the screenshot tells us

The portal treats missing background reads as separate alerts. It also shows the same board error in two places. `web/src/app.rs` joins inbox host gaps and ownership gaps into strings. `web/src/agent_view.rs` displays the board error again, alongside detail errors and review/question HTTP failures. `web/src/notice.rs` announces each `Alert` as an alert to assistive technology. The screenshot confirms the duplication. It does not tell us why either host stopped responding.

The review/question loader promises “Retrying shortly” on any non-success status. Its resource depends on selected-agent inbox IDs, not a scheduled retry. Recovery must work even when those IDs do not change.

## What the owner sees

| Situation | Presentation |
| --- | --- |
| Dogsled cannot reach two peers | One quiet **2 hosts delayed** control beside the fleet indicators. No toast, inbox error card, or repeated chat alert. |
| Owner opens the control | List each affected host, what is stale, and its last successful update when known. Show the next check only when the service has scheduled one. Put the original diagnostic under **Details**. For a persistent peer delay, offer the existing read-only probe command, e.g. `dogsled retry netcup`. |
| Browser loses its portal connection | Use the same slot: **Live updates paused**. Do not mark every host down. If the socket is retrying, say so. If the network cause is unknown, do not claim the internet is offline. |
| A single feature fails on an otherwise reachable host | Explain the missing information in that feature. For example: **Questions unavailable · Try again**. Give a specific remedy for a known cause, such as updating a peer that does not support inbox summaries. Never classify `other` or all 502s as network loss. |
| An owner action fails | Show one message beside that action. Keep the draft or form. For a confirmed rejection, name the reason and remedy. For an ambiguous send, show **Delivery unknown. Check the chat before sending again.** Never replay a write on reconnect. |

A refresh updates the same status in place. No growing count of failures, repeat announcements, unsolicited popovers, or recovery toasts. Keep the indicator stable across a brief reconnect: an open socket alone cannot clear stale data. Clear each affected scope when fresh evidence returns. Do not steal focus or close details while the owner is reading them.

Keep the last confirmed conversation and rows for the **same host and session**. Mark them as last known. Keep healthy hosts usable. A partial inbox can say **1 known request · partial**, never **0 requests** as a fleet total. If no data is available, show a small empty state at the point of use: **Waiting for netcup to load this question.** Do not imply the question was answered. Do not enable actions that depend on stale ownership or a stale question revision.

## Implementation boundary

1. Keep the existing observation and live connection owners. Derive a portal status from structured reachability, connection state and domain gaps before formatting messages. `portal-types/src/lib.rs` already carries host reachability and optional retry timing. `src/observation/project/inbox.rs` distinguishes peer loss from a reachable peer with an unavailable, oversized or unsupported inbox. Preserve those distinctions. If a necessary host or reason is only in prose, carry it as optional structured data at its producer. Do not infer identity or cause from error text.
2. Give the app shell ownership of shared connection status. Correlate background failures by host and scope, not by matching message strings. Fold only failures explained by that status. Keep independent feature failures and owner actions visible. Use the existing fleet area and popover; at narrow widths keep the status control reachable. Use a polite announcement for meaningful state transitions, not every retry or timestamp change.
3. Refresh affected reads once on recovery, including pending questions and reviews with unchanged inbox IDs. Ignore responses from a previous selection or session. Preserve the service’s existing peer backoff. Do not add a per-panel poller or make reload the normal recovery path.

**Alternatives considered:** Rate-limited toasts still interrupt and disappear before someone can inspect them. Hiding every 502 makes missing data look current and can conceal a failed submission. A single status plus contextual action errors avoids both problems.

## What must pass before shipping

- A peer outage with repeated board, inbox, detail and pending-list failures yields one host status. A second peer updates its count in place. A healthy local request remains visible. Repeated failures do not move the chat or announce new alerts.
- Socket loss does not create one incident per host. A fresh publication from one peer does not clear another peer’s delay. Healthy recovery refreshes the selected form without a page reload or changed inbox IDs.
- Missing first-load data, stale data and confirmed empty results look different. Changing host or session cannot show another agent’s retained content. A reachable peer’s incompatible inbox remains actionable.
- An explicit failure during a host outage remains visible beside the action. An uncertain submission is not automatically repeated. Check collapsed and expanded states, focus, accessible announcements and narrow widths in the running portal against an isolated peer, without interrupting the working fleet.

This proposal changes error presentation and recovery of reads. It does not diagnose the network, redesign the fleet, or change agent lifecycle and delivery rules.
