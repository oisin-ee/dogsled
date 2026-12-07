# Unit P2-A2: route the exact check and report prune results for each entry

**Status.** Draft from the architect's brief at `d424af8d` (request `r-1796643408439-42524-0`). The lead pins the line numbers again at the commit where P2-A1b has landed.

**Outcome.** Prune prints `ownership released` for a resource only after the host that holds it answers, for that typed key, that no current claim exists.

**Edits.** Anchors at `d424af8d`. `observation/history.rs` (lines 82 to 135): add a check query and a typed answer for the P2-A1 checks, bound to the requested subject, run in one `store::history` transaction. Only a check that ran can answer a miss. `service.rs` (lines 509 to 524) and `observation/ipc.rs`: give the reader the recording host's reservation time limit and clock, never the caller's; keep SQLite off the socket runtime; remove the first-caller mark from `peer_history`. `observation/peer_channel.rs` (lines 27, 82 to 92, 663 to 696): advertise a separate `history_checks` capability and require it before a check is sent; a peer with `history` only gets no request and answers unavailable with an upgrade reason. `commands.rs` (lines 40 to 99): after the existing retries, check each selected resource on the local host or through the remote host's held channel. A current holder, a missing key, a stale or mismatched answer, a disconnect, a refusal, and an unreadable store each add a failure for that entry; the other entries continue. No fallback to `snapshot.holds`, to the origin's store, or to an empty list.

**Paths.** Owned: `apps/dogsled/src/observation/history.rs`, `observation/ipc.rs`, `observation/peer_channel.rs`, `service.rs`, `commands.rs`, `observation/tests/peer.rs`. Read: `apps/dogsled/src/`.

**Tests.** Named `p2_a2_…`, in `observation/tests/peer.rs`, with two stores, real sockets, and the held channel: held, released, taken again by another owner, disconnected, and a peer with `history` only. Exactly the released case prints success; the old peer receives no request; the publication and the export do not change.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- p2_a2_`.
