# Unit P1b: a history operation on the local observation socket

**Outcome.** A client asks `serve` on `observation.sock` for a history page or one exact record, and gets the `Reply` or `Failure` of `observation::history::read` for the server's own store.

**Cause.** P1a (#626, `18a18916`) added `observation::history::read` with no caller: `apps/dogsled/src/observation/history.rs`, line 113, still carries `expect(dead_code)`. The socket has no operation for it (`observation/ipc.rs`, `Operation`, line 36). Design: decision `r-1796406655798-98864-31`.

**Edits.** Paths are under `apps/dogsled/src/`. Anchors are at `18a18916`.

1. `observation/history.rs`: remove the `expect(dead_code)` attribute (line 112). Add `Failure::InvalidQuery` (enum at line 105) and return it, not `InvalidCursor`, for a kind, scope, and key combination that the reader does not support. `InvalidCursor` stays for a cursor of another kind or scope, or of another version. Add receipts for one lead: `Scope::Lead` with `Kind::Receipt`.
2. `lead_receipts.rs`: give `history_receipts` an optional lead filter, `WHERE lead_id = ?`, with the same key order `(lead_id, repository, number)`.
3. `observation/ipc.rs`:
   - Add `History` to `Operation` (line 36) and `"history"` to `name` (line 54). Add `history: Option<super::history::Query>` to `Request` (line 76), with the serde attributes of its neighbours.
   - Add the server's own `Ledger` to `Services` (line 404), set where `Services` is built (line 304). The server never reads a path from a request.
   - In `respond` (line 610), after the version check and before every branch that reads the publication, handle `Operation::History`: a missing query is `failure(&socket, "invalid", …)`. Run `history::read` with `tokio::task::spawn_blocking`, because the socket runtime has one thread (line 377). Finish the read before the first socket write.
   - Reply with one JSON value, `{"reply": …}` or `{"failure": …}`, written with the existing framing (`write_frames`, line 566), so that an exact record over `MAX_FRAME_BYTES` (line 27) arrives in several frames.
   - Add `Client::history(&self, query: &Query) -> std::result::Result<Reply, Failure>` in `impl Client` (line 1197). No running service, a timeout, or a broken reply is `Failure::Unavailable` with the cause. A generic failure with code `invalid` is `Failure::Unavailable` with the text `this dogsled serve does not support history; upgrade it`: an older server refuses the unknown operation that way (`connection`, line 584).
4. The observation protocol `VERSION` does not change.

Do not change `peer_channel.rs`, `web/agents.rs`, the collectors, the projections, or any reader of the publication.

**Paths.** Owned: `apps/dogsled/src/observation/ipc.rs`, `apps/dogsled/src/observation/ipc/tests.rs`, `apps/dogsled/src/observation/history.rs`, `apps/dogsled/src/lead_receipts.rs`. Read: `apps/dogsled/src/`.

**Tests.** Named `history_…`. In `observation/ipc/tests.rs`, with a real Unix socket and a real temporary store (see `a_publication_followed_by_an_immediate_close_is_delivered`, line 162, for a server in a test):

1. A paged walk of tickets through `Client::history` returns the same rows and cursors as `history::read` called directly.
2. An exact read, `NotFound`, `InvalidCursor`, and `InvalidQuery` each arrive as the same typed value.
3. A history request is answered before the first publication exists.
4. A server whose `state.db` is absent answers `Unavailable`, and the file is still absent.
5. An exact record larger than one frame arrives whole.
6. With no server, `Client::history` returns `Unavailable`.

In `observation/history.rs`: receipts of one lead page by key and exclude another lead's receipts; an unsupported combination is `InvalidQuery`.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- history_ observation::ipc lead_receipts` passes at your head.

**Publication.** One commit on `feat/history-socket` with the title `feat(observation): serve history reads on the local socket`. Push, and open a draft pull request against `main`. Its body holds a research note: the question; how the existing operations frame and bound a reply (`Interactive`, `Settings`, `Detail`); the decision; the rejected choices (a protocol version change, a history view inside the publication); and the open risks. Do not merge. Do not start agents.

**Checks.** Do not run `cargo test`, `cargo build`, a web build, or the binary. Commit through the intact pre-commit hook. Its first Clippy run in a new worktree compiles every dependency and takes over 15 minutes, so run the commit as a `dogsled run` job from the start.

**Finish.** Reply with the branch, the head SHA, the PR URL, the changed paths, the test names, and anything unverified. If a fact in this brief does not match the code, stop and reply `blocked` with the file and line.

**Base.** `origin/main` at the commit that contains this brief; the source of the owned files is that of `18a189160a5fc33041bb89171a3e636abba32784`.
