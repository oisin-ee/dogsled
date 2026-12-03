# Fourth, limited review of F1, the core foundation (pull request #555)

A reviewer child wrote this on 2026-12-03 from source at `5b289b97`. It ran no build and no test. Its scope was the rows N1 to N8 of the third review and P1 defects only.

Verdict: REJECT (P1: 5, P2: 1)

Reviewed `5b289b97` against `6c7e0d53` and checked the whole F1 diff against `origin/main`. The read-only remote check found `972515be`; its core and contract sources match the pinned revision. No fetch, edits, builds, or tests. Paths below are relative to `crates/dogsled-core/src/`.

| ID | Status | Result |
|---|---|---|
| N1 | **Partly closed** | No free replacement event remains. `Start` sets origin and generation together; old and duplicate restores lose, even at the same origin. Sign-out success before restore consumes it; restore before success makes success lose its epoch fence. A same-origin `Start` can also restore the same SDK session while its sign-out is pending. `app.rs:35–56`, `app/session.rs:228–258,378–414`. |
| N2 | **Partly closed** | `E1 live → reconnect → E2 GET → E1 on the current socket` retains E2. E1 also loses over HTTP, and a never-seen E2 may start at revision 1. Within E2, a lower read loses to live and a lower live board loses to a read. After nine replacements, the first retired epoch wins again over either transport. `live/publication.rs:43–44,88–121,141–149`. |
| N3 | **Closed** | `GET E/7 → failed or pending refresh / stale lane → live E/6` preserves the board, its freshness, and its refresh state while applying the catalogue. A matching, valid HTTP 200 instead completes its own read and shows the retained board if its payload loses. `live/publication.rs:95–115,141–175`, `live.rs:709–729`, `app/session.rs:325–339`, `app.rs:247–251`. |
| N4 | **Closed** | `T1 probe 200 → reconnect → 4401` probes again, including when that probe cannot release another reconnect. T2 directly reopens `Refused` or `Unverified`; it does not reopen `Stopped`. `live.rs:447–498,653–670`. |
| N5 | **Closed** | After T1 spends its budget, T2 resets it. A 4401, 4403, or silent pre-publication loss on the T1 socket probes T2. The current read fence rejects any superseded T1 answer. `app/session.rs:279–289,325–330`, `live.rs:449–456,631–670`. |
| N6 | **Partly closed** | Restore timeout reports `None`; a parked probe offers `Retry(Board)` and accepts a replacement read. A silent socket times out, but the written deadline stops at the first `Text`, not the first publication. A non-publishing text followed by silence can leave selection waiting indefinitely. `app/session.rs:35–38,49–54,429–435`, `live.rs:62–64,330–338,511–517,695–732`, `messages.rs:204–209`. |
| N7 | **Closed for the specified arbitration** | A generic error or failed send no longer wins ahead of a close code under the shell contract. A rejected frame retires the socket immediately; its later close cannot decide again. This is a contract change, not new rejection logic. Recovery on the *next* attempt is not guaranteed. `live.rs:58–73,631–679,695–712`. |
| N8 | **Closed** | Missing expiry is accepted. An empty token or subject, or a current refresh for another subject, goes to sign-in without a bearer or an SDK call. `app/session.rs:115–119,202–225,245–258,267–281`. |

**Writer’s two gaps**

- **(i) P1.** Put the check in `restore`, after matching `start` at `app/session.rs:245–247` and before `clear` at line 248. **Do not just drop the reply.** If sign-out fails, the shell has already delivered its one restore result. Defer that result for the owning operation, discard it on success, and resume or request a fresh restore on failure. A pending flag alone also misses a same-SDK-session `Start`, which resets the flag.
- **(ii) P1.** Repeated frame rejection shows `Reconnecting` between attempts, with no recovery action. `Retry(Live)` does nothing until `Ended`; a public event that the view does not offer is not an exit. `live.rs:330–338,435–445,673–679`.

**P1 findings**

1. **Sign-out loses ownership** — `app/session.rs:188–198,228–258,378–414`; `lib.rs:27–38`. `Start → SignOut → restore A → AuthDone(Ok)` leaves A installed; the next board retry can send A after SDK sign-out. Likewise, a new same-origin start can read A while the old sign-out is pending. The SDK operation itself is not fenced by discarding its result. **Fix:** bind sign-out to the SDK session it ends and arbitrate restores against that operation before installing credentials, including across `Start`.
2. **Retired epoch rolls back the board** — `live/publication.rs:43–44,95–110`. Admit E0 through E9, then deliver E0 by the current socket or the current GET: E0 was evicted and replaces E9. **Fix:** retain retired epoch membership for the identity lifetime, or use an authoritative monotonic publisher generation.
3. **Live can fail indefinitely with no offered exit** — `live.rs:62–64,330–338,431–445,631–679,695–732`. Repeated invalid first frames or pre-open losses bypass the probe budget; a detail-only first text followed by silence can also leave the first-publication gate waiting. **Fix:** make the core own a bounded first-publication phase, charge each failed admission to that phase, and end with an actionable recovery when the budget is spent.
4. **A reused pane exposes its previous conversation** — `live/selection.rs:41–57,74–80,104–109`; `live.rs:304–327`. Cache A’s history, select elsewhere, replace A with B at the same host/pane, then select that pane again. The new selection has no confirmed session, yet the root view projects A’s turn count, revision, and truncation as its history. **Fix:** keep the cached cursor private and project the history only after the new subscription confirms the session or supplies a fresh reset.
5. **The read fence protects responses, not transmission** — `app/session.rs:49–54,188–206,295–328,429–435`; `api_request.rs:152–169`. Queue an A board effect, then process `Start` or let a newer read return 401 before the queued effect starts. The shell can still send the queued A bearer while meeting the deadline contract; only its result is rejected. **Fix:** carry identity ownership through HTTP dispatch and cancel queued or abortable work on teardown, without claiming to retract bytes already sent.

Outside those traces, normal teardown clears the board, inbox, agents, selection, and history, and fences old results. I found no direct token, raw frame, turn text, or server error string path into the Dogsled root view or its logs (`app.rs:168–185,231–243`, `app/session.rs:416–424`, `api_request.rs:80–93,189–193`, `messages.rs:111–150`, `request_failure.rs:53–70`).

**P2 introduced this round**

- `live.rs:51–64` requires `Opened` before *any* socket result, yet duties 3–4 require reporting failed and timed-out dials that never opened. Restrict that ordering rule to deliveries on an opened socket.

**Lines that hide the cause**

- `let command = clear(model);` (`app/session.rs:248`) advances the epoch before resolving ownership of the pending sign-out.
- `self.replaced.pop_front();` (`live/publication.rs:103`) turns an epoch known to be retired into an apparently new one.
- “A refusal that the gateway sent after that frame is lost this way, but it is found again” (`live.rs:20–22`) assumes the next attempt reaches a classifiable refusal. Another rejected frame need not do so.
- `None => true,` (`live/selection.rs:79`) treats a missing session confirmation as a match.

**Browser contract duties it cannot meet literally**

- `live.rs:51–64`: a failed upgrade has no `open` event. Report its terminal result without `Opened`; do not infer an HTTP status or an unobserved close code ([WebSocket events](https://websockets.spec.whatwg.org/#feedback-from-the-protocol)).
- `app/session.rs:35–38,46–51`; `live.rs:62–77`: JavaScript cannot guarantee wall-clock deadlines or fire exactly on resume. Settle once at the first runnable opportunity and recheck overdue work ([HTML timers](https://html.spec.whatwg.org/multipage/timers.html#timers)).
- `live.rs:54–64`: an opaque transport can detect first text, not first **valid publication**, without a signal from the core.
- `live.rs:65–75`: the browser can cancel shell queues and callbacks, not retract bytes already accepted by `send()` or guarantee the old socket has finished closing ([WebSocket `close()`](https://websockets.spec.whatwg.org/#dom-websocket-close)).

Session duty 6’s status and header requirements are feasible with same-origin HTTP or the stated [CORS configuration](https://fetch.spec.whatwg.org/#http-cors-protocol). A blocked reply must remain a transport error.
