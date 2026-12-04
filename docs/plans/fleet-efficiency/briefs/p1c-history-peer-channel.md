# Unit P1c: history reads over the held peer channel

**Status.** Draft. The lead pins the line numbers again at the commit where P1b has landed, before dispatch.

**Outcome.** An origin asks a peer's `serve` for a `history` page or exact record over the existing held channel. A peer that is unreachable, or that does not advertise `history`, gives `Unavailable` with the reason, never an empty page and never a local answer.

**Edits.** Anchors at `40a76e65`. `apps/dogsled/src/web/agents.rs`: add `PeerOperation::History` (enum at line 70) and forward it to the receiving host's local history socket. `apps/dogsled/src/observation/peer_channel.rs`: add `"history"` to `CAPABILITIES` (line 27) and to `read_name` (line 82), and require the capability before the variant is sent; reuse the held request ID, deadline, and cancellation of `Client::peer_read`. Channel version 1 stays. A size refusal travels as a typed reply, so that a generic channel end does not read as `Unavailable`. No SSH call for each read, no cached export, no forwarding from a peer to a third host. `docs/design.md`: describe the three history units after the publication paragraph (line 167).

**Paths.** Owned: `apps/dogsled/src/web/agents.rs`, `apps/dogsled/src/observation/peer_channel.rs`, `apps/dogsled/src/observation/tests/peer.rs`, `docs/design.md`. Read: `apps/dogsled/src/observation/`.

**Tests.** In `observation/tests/peer.rs`, with two stores, real sockets, and the held channel subprocess, named `history_…`: the same ID holds different content on each host, and a remote page and exact read equal the remote host's local socket answer; after a disconnect the read is `Unavailable`; a channel with `read` but without `history` is `Unavailable` with an upgrade reason; the normal publication and peer export still hold the seeded records.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- history_ observation::tests::peer`.
