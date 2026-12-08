# Third, limited security review of G1a, the gateway (pull request #554)

A reviewer child wrote this on 2026-12-03 from source at `32d0d519`. It ran no build and no test. Its scope was the rows of the second review, the rewritten relay, and P1 defects only.

Verdict: REJECT (P1: 1, P2: 5)

Reviewed `a5e01d10..32d0d519` from source. Both commits were already local. `git ls-remote` confirmed the later branch tip `868192ab` without updating refs. No builds or tests ran. Below, `API` means `apps/api/src` and `WEB` means `apps/dogsled/src/web`.

### Second review rows

| Row | Status | Evidence |
|---|---|---|
| 1 — `Open` bytes | **Partly closed** | Re-serialization removes unknown nested fields and caps the encoded frame at 1,024 bytes. The gateway still does not validate the values of the allowed address or cursor fields. `API/gateway/live.rs:266–285`; `WEB/live.rs:90–95,134–139,277–294`. |
| 2 — deadline | **Partly closed** | Relay polls now have explicit clock checks. Teardown can still flush queued data, and renewal checks and extends the deadline using different clock samples. `API/gateway/live.rs:390–423,442–519,525–565`. |
| 3 — one entrance | **Partly closed** | The old DNS ambiguity is gone. A scoped IPv6 address still passes startup but fails HTTP URL parsing. `API/gateway/mod.rs:152–172`; `API/gateway/http.rs:73–84`. |
| 5 — fairness and disconnect | **Closed for the reported starvation** | Each normal round services both directions. The browser remains readable during verification, connect, and blocked writes. The new read path has a separate write-buffer defect below. `API/gateway/live.rs:136–159,293–324,401–519`. |
| 6 — Auth classification | **Closed** | A verified token must be unexpired and, for renewal, match the subject before the owner decision. `/user` 408 and 429 produce HTTP 503 or a socket close without an auth code. `API/auth.rs:78–105,176–204`; `API/gateway/live.rs:194–213`; `API/reply.rs:175–179`. |
| 7 — decimal zero length | **Closed** | Zero with leading zeroes passes. Transfer encoding, nonzero length, or a body not known to be empty still fails before dialing. `API/gateway/mod.rs:323–340,346–366`. |
| Confirmation | **Closed** | Only a nonblank current email with a parseable RFC 3339 confirmation timestamp can satisfy the owner check. `API/auth.rs:93–105,189–203`. |

### Relay and admission

**(a) Before admission:** No bytes go to the Dogsled live entrance. `connect` is reached only after the first `Authenticate` passes owner admission and has time remaining. The upstream handshake uses the configured portal bearer. `API/gateway/live.rs:136–149,165–192,216–222`.

**(b) Credentials:** No first or later `Authenticate` frame, or bytes copied from its JWT, reach upstream. Renewal tokens and serialized `Open` frames occupy separate slots. A write already in progress contains only the `Open` it started with. Canonicalization does not prevent an admitted sender from putting arbitrary text in an allowed `Open` string field. `API/gateway/live.rs:175–179,225–234,266–285,432–469`; `crates/dogsled-contract/src/live.rs:79–85`.

**(c) Deadline and renewal:** Normal relay polls stop when the clock check sees equality or expiry. A refusal or other non-expiry exit can still flush pending frames, including after the deadline. Bytes already accepted by TCP cannot be recalled. Failed, foreign-subject, and observably late renewal results do not extend the session. A successful result can cross the old deadline between the fence and the second clock sample. Expiry sends 4401 if no browser publication was cut; otherwise it drops the browser without 4401. `API/gateway/live.rs:194–213,390–423,442–519,525–565`.

**(d) Reads during waits:** Every queued application frame goes through the same parser. The application stores one serialized `Open` and one waiting token, and does not send them before owner admission. But the browser transport has no write-buffer cap for automatic pongs under backpressure. The admission timeout limits time, not buffered bytes. `API/gateway/live.rs:83–88,225–285,293–324`.

**(e) `Open` collapse:** The final valid selection is the same. Intermediate selections can lose publications or a deselection; an invalid address can disappear instead of making Dogsled close the socket. An `Open` already started is not replaced. `API/gateway/live.rs:274–283,442–469`; `WEB/live.rs:81–109,134–155`.

**(f) Both sockets:** Every relay exit reaches `finish`; both sockets are dropped, with bounded best-effort close writes where applicable. Verification and connect run inline and are canceled when the browser exit is observed. Cleanup may outlive the browser by up to the two one-second close waits. No relay task is detached. `API/gateway/live.rs:130–160,299–324,525–565`.

**(g) Reset:** Dogsled exits on a read error or failed bounded write. Dropping its selection aborts its async interests; inbox and local blocking workers notice receiver closure. This releases the subscription, but not necessarily immediately. The reset discards unsent gateway-to-Dogsled TCP bytes. It does not erase a publication already read into the gateway; exiting the relay drops that publication if still queued, and expiry can cut a browser write even while the browser is connected. Reset is attempted for `Left` and `Expired` with an established upstream. `Left` includes browser read and sink errors, not just departure. A canceled connect has no returned socket to reset, and `let _ = stream.set_zero_linger();` silently falls back to ordinary drop on error. `API/gateway/live.rs:146–150,248–258,374–375,476–565`; `WEB/live.rs:68–155,600–652`; `WEB/inbox.rs:40–60`; [Tokio 1.53.3](https://docs.rs/tokio/1.53.3/tokio/net/struct.TcpStream.html#method.set_zero_linger).

**Owner gate and routes:** HTTP, first admission, and renewal all use the same signature, live-user, expiry, confirmed-email, and allowlist checks. Unavailable Auth never admits. The owner route table, pre-auth HEAD and encoded-separator refusals, and the HTTP forwarder are unchanged. Only the public body-framing check changed in fallback. `API/auth.rs:41–111,176–214`; `API/gateway/live.rs:175–201`; `API/gateway/mod.rs:62–120,265–366`; `API/gateway/http.rs:26–85`.

### P1

- **Owner data can flush after an explicit non-owner verdict.** `API/gateway/live.rs:411–416,493–517,539–565`. A previously admitted session has an owner publication blocked in the browser sink. A same-subject renewal returns forbidden because the current confirmed email is no longer allow-listed. When the still-connected browser can read again, `close_client(&mut browser.socket, code).await;` drains the pending publication before 4403. The terminal auth path must stop application writes immediately and drop a dirty sink rather than flushing it to send a close. [Tungstenite 0.29.0 write and close behavior](https://docs.rs/crate/tungstenite/0.29.0/source/src/protocol/mod.rs).

### New P2s for the dev-stack unit

- `API/gateway/live.rs:194–200,415–423` — Renewal adds a sampled lifetime to a later clock reading, after checking the old expiry with a separate reading. Carry an absolute monotonic deadline from verification and use one timestamp to decide whether to commit.
- `API/gateway/live.rs:86–88,248–256,314–319,426–430` — Continued reads can queue automatic pongs in Tungstenite’s unlimited write buffer while the peer cannot receive. Set a transport write-buffer limit with a bounded failure policy. [Tungstenite 0.29.0 configuration and read behavior](https://docs.rs/crate/tungstenite/0.29.0/source/src/protocol/mod.rs).
- `API/gateway/mod.rs:158–172` — Startup accepts nonzero IPv6 scope IDs that [URL 2.5.8 rejects](https://docs.rs/crate/url/2.5.8/source/src/host.rs). Reject unsupported scopes at startup or require an address both transports can dial. [Rust socket parser](https://github.com/rust-lang/rust/blob/58cf8f9c3/library/core/src/net/parser.rs#L249-L274).
- `API/gateway/live.rs:269–283` — `self.open = Some(open);` can erase an invalid address before the upstream can reject it. Validate each `Open` before coalescing valid selections.
- `API/gateway/live.rs:268,432–435` — `self.renewal = Some((self.renew)(token));` discards a pending verification, so a later valid token can suppress a refusal that would have ended the old relay. Preserve renewal verdict order or reject overlap explicitly.
