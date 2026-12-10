# Unit P1c: history reads over the held peer channel

**Outcome.** An origin asks a peer's `serve` for a history page or one exact record over the existing held channel, and gets that peer's `Reply` or `Failure`. A peer that is unreachable, or that does not advertise `history`, gives `Failure::Unavailable` with the reason; never an empty page, and never an answer from the origin's own store.

**Cause.** P1b (#639, `36f9878e`) serves `history` on the local socket only. `Client::history` (`apps/dogsled/src/observation/ipc.rs`, line 1352) has no caller and carries `expect(dead_code)`. The held channel has no capability or operation for it (`observation/peer_channel.rs`, `CAPABILITIES`, line 27). Design: decision `r-1796406655798-98864-31`.

**Edits.** Paths are under `apps/dogsled/src/`. Anchors are at `36f9878e`.

1. `web/agents.rs`: add `History(crate::observation::history::Query)` to `PeerOperation` (line 70). In `peer_read` (line 245), answer it on the receiving host with `client.history(&query)` inside `tokio::task::spawn_blocking`, as the `Interactive` branch does (line 252). The body is the wire shape of P1b, `{"reply": …}` or `{"failure": …}`; make `HistoryReply` in `observation/ipc.rs` `pub(crate)` and reuse it. The receiving host answers only from its own local socket and never forwards to a third host.
2. `observation/peer_channel.rs`: add `"history"` to `CAPABILITIES` (line 27) and to `read_name` (line 82). In `Registry::read` (line 679), require the `history` capability for the new variant, as the `Metrics` variant requires `metrics` (line 688). `find` (line 661) then gives `Cause::Unsupported` with an upgrade text for an older peer and `Cause::Unavailable` for a missing link. Channel `VERSION` 1 stays.
3. `observation/ipc.rs`: remove `expect(dead_code)` from `Client::history`. Add `Client::peer_history(&self, host: &str, query: &history::Query) -> std::result::Result<history::Reply, history::Failure>`. It sends `PeerOperation::History` through `peer_read` (line 1428) and decodes the body. Every transport error, refusal, and non-success status is `Failure::Unavailable` with the cause text; it never returns `NotFound` or an empty page for one.
4. Size: one reply must fit in `peer_channel::MESSAGE_LIMIT` (line 33). In `observation/history.rs`, derive `EXACT_LIMIT_BYTES` from that constant with room for the envelope, so that a record over the limit is `Failure::TooLarge` on both the local and the peer path. Do not hard-code a second number.
5. `docs/design.md`: after the publication paragraph (line 167), describe history reads in at most 8 lines: read-only, paged by key, served by the recording host, `unavailable` is not `empty`.

Do not change the collectors, the projections, the peer export, or any reader of the publication. Add no caller of `peer_history` outside tests; mark it `expect(dead_code)` with the reason `the first caller is added in P2`.

**Paths.** Owned: `apps/dogsled/src/web/agents.rs`, `apps/dogsled/src/observation/peer_channel.rs`, `apps/dogsled/src/observation/ipc.rs`, `apps/dogsled/src/observation/history.rs`, `apps/dogsled/src/observation/tests/peer.rs`, `docs/design.md`. Read: `apps/dogsled/src/`.

**Tests.** In `observation/tests/peer.rs`, named `history_…`, with two stores, real sockets, and the held channel subprocess. Copy the setup of `held_channel_routes_reads_and_shared_follows_without_delaying_exports` (line 1511) and `older_peer_polls_base_export_and_refuses_routed_reads` (line 1979).

1. The same ticket ID holds different content on each host. A remote page walk and a remote exact read through `peer_history` equal the remote host's own `Client::history` answers, and differ from the origin's.
2. `NotFound`, `InvalidCursor`, and `InvalidQuery` from the peer arrive as the same typed values.
3. After the channel disconnects, `peer_history` returns `Unavailable`.
4. An older peer, and a peer whose hello has `read` but not `history`, return `Unavailable` with an upgrade text, and no request is sent to it.
5. An exact record over the limit is `TooLarge` through the peer.
6. The normal publication and the peer export still hold the seeded records.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- history_ observation::tests::peer observation::ipc` passes at your head.

**Publication.** One commit on `feat/history-peer` with the title `feat(observation): read a peer's history over the held channel`. Push, and open a draft pull request against `main`. Its body holds a research note: the question; how `Metrics` negotiates its capability and how an older peer is refused; the decision; the rejected choices (an SSH call for each read, a channel version change, a cached export); and the open risks. Do not merge. Do not start agents.

**Checks.** Do not run `cargo test`, `cargo build`, a web build, or the binary. Commit through the intact pre-commit hook. Its first Clippy run in a new worktree compiles every dependency and takes over 15 minutes, so run the commit as a `dogsled run` job from the start.

**Finish.** Reply with the branch, the head SHA, the PR URL, the changed paths, the test names, and anything unverified. If a fact in this brief does not match the code, stop and reply `blocked` with the file and line.

**Base.** `origin/main` at the commit that contains this brief; the source of the owned files is that of `36f9878ecdcbea668f9f77cc193f1cc8c91dd861`.
