# Unit P1b: a history operation on the local observation socket

**Status.** Draft. The lead pins the line numbers again at the commit where P1a has landed, before dispatch.

**Outcome.** A client asks `serve` on `observation.sock` for a `history` page or exact record and gets the `Reply` or `Failure` of `observation::history::read` for the server's own store.

**Edits.** In `apps/dogsled/src/observation/ipc.rs` (anchors at `40a76e65`): add `History` to `Operation` (line 35), with the query as an optional request field; dispatch it before publication selection, because history does not need a first publication; run the SQLite read off the single-thread socket runtime (line 377) and finish it before any socket write; reply in frames of at most `MAX_FRAME_BYTES` (line 27); add a typed `Client` method. The server reads its own ledger and never a path from the request. Observation protocol version 2 stays; an older server answers an unknown operation, and the client reports that as `Unavailable` with an upgrade reason.

**Paths.** Owned: `apps/dogsled/src/observation/ipc.rs`, `apps/dogsled/src/observation/ipc/tests.rs`. Read: `apps/dogsled/src/observation/`.

**Tests.** In `observation/ipc/tests.rs`, on a real Unix socket and a real temporary store, named `history_…`: a paged walk through the socket equals `history::read` called directly; an exact read; `NotFound`; an invalid cursor; an unreadable store gives `Unavailable`, not an empty page; a history request before the first publication is answered.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- history_ observation::ipc`.
