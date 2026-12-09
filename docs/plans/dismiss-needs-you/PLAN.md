# Dismiss items from Needs you

## Problem

The owner often answers a question or a plan directly in the agent's Herdr pane.
The portal item stays in Needs you. The only ways to close it send something to the agent:
answer, reject, approve, or request changes.

## Cause

Needs you has five sources, built in `apps/dogsled/src/observation/project/inbox.rs`
(`summaries` and `add_blocked`):

| Kind | Source | How it leaves today |
| --- | --- | --- |
| Question | `web_questions` row in state `pending` | Answer, reject, agent withdraw, a later `end_turn ask` from the same pane, autonomy release, pane gone |
| Plan review | `web_reviews` row with `decision IS NULL` | Approve, request changes, pane gone |
| Blocked | agent `ending == Blocked` (end-turn signal) | The agent starts a new turn |
| Idle (unseen worker) | newest worker→lead message still open | The lead reads it |
| Prompt | live terminal prompt on the screen | The prompt leaves the screen |

Questions and reviews are records that only an owner response can close.
No owner action closes a record without a response.

Automatic cleanup on "the agent started a new turn" is not safe.
A lead's `end_turn ask` records no signal, and any inbox message wakes an asking agent.
That rule would close questions the owner never saw. So the fix is an explicit owner action.

## Change

One new owner action, **Dismiss**. It closes the item and sends nothing to the agent.

### 1. Questions (`dismissed` state)

- Add state `dismissed` to `web_questions` (migration of the CHECK in `apps/dogsled/src/web_store.rs`).
- `QuestionStore::dismiss` goes through the same lock as `resolve`.
  It puts **no** `answer` inbox record for an `end_turn ask` question. It wakes the long poll.
- `Poll::Dismissed` answers the poll with `{ "id", "dismissed": true }`.
- Owner route `POST /api/questions/{id}/dismiss`.
  Typed endpoint `DismissQuestion` at `/api/hosts/{host}/questions/{id}/dismiss` in `dogsled-contract`, routed to peers like `RejectQuestion`.
- Pi `interview` tool (`packages/pi-dogsled/pi/interview.ts`):
  - Sync call: returns status `dismissed` with the text "The owner dismissed this interview without an answer. Do not ask it again."
  - Async call: delivers no message.

### 2. Plan reviews (`dismissed_ms`)

- Add `dismissed_ms` to `web_reviews`. `decision` stays `NULL`, so no `DecisionEvent` is made or replayed.
- The inbox filter and the `web_reviews_open` index exclude dismissed reviews.
  A later `submit_plan` of the same path opens a new review, not a revision of the dismissed one.
- Owner route `POST /api/reviews/{id}/dismiss` and typed endpoint `DismissReview`.
- Plan mode in the agent does not change. The owner toggles it in the pane.

### 3. Blocked and Idle (owner acknowledgement)

These are derived facts, not records. Dismiss records an owner acknowledgement of one occurrence:

- Blocked: keyed by host, pane, and the blocked signal's record.
- Idle: keyed by host and the worker message id.

A new table `owner_dismissals(kind, host, key, dismissed_ms)` holds them.
The projection skips acknowledged occurrences. A new block or a new worker message shows again.
The agent state does not change. The Workers tab still shows Blocked.

### 4. Prompt: no Dismiss

A prompt is the live screen. It leaves when the prompt leaves.
A stale prompt is a detector bug, and the fix goes to the detector.

### 5. Core and shells

- `dogsled-core`: `inbox::Event::Dismiss { item: ItemKey }`, with a typed reply per ADR 0001.
  `Gone` and `Already` mean the item is already closed: refresh, show no error. Copy lives in the core.
- Web (`apps/web/src/home/needs.rs`, question form, plan review): a Dismiss button on each card item,
  and Dismiss beside Reject and Request changes. Its title says "No reply is sent".
- iOS (`apps/ios/Sources/Home/NeedRow.swift`): a native swipe action.
- Android (`NeedsYouScreen.kt`): the same action through the core.
- No confirmation dialog: Dismiss sends nothing to the agent.

### 6. Docs

`docs/lifecycle.md`: the form stays open until the owner answers, rejects, or dismisses it.
Add the Dismiss rows to the Needs you section.

## Tests

The fewest that prove the behaviour, on the real store:

1. A dismissed `end_turn ask` question puts no `answer` record, and its poll returns `dismissed`.
2. A dismissed review emits no decision, and a resubmit of the same path opens a new review.
3. An acknowledged Blocked occurrence leaves the inbox, and a new block of the same pane returns.

## Delivery

One branch, landed through the landing command. Order: store and routes, contract and core, web, native, Pi tool, docs.

## Open decision

Section 3 (Blocked and Idle) is the only part that hides a fact instead of closing a record.
If you want Dismiss only for questions and plans, drop section 3.
