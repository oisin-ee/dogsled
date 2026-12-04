# Unit 3: preservation normalization touches only the paths that differ from HEAD

**Outcome.** Normalizing a preserved checkout clears and rewrites only the paths whose captured entry differs from the HEAD entry, and directory checks scale with the path being written.

**Corrected on 4 December 2026** after the writer's `blocked` reply (decision `r-1796401754996-98864-9`): a resumed normalization also writes the HEAD entries that are absent.

**Cause.** `apps/dogsled/src/preservation.rs`, `VerifiedRemoval::normalize` (line 1561) loads every blob of the captured tree and of HEAD (`manifest`, line 2010). `clear_captured` (line 1624) reads and removes every captured file. `materialize_head` (line 1682) writes every HEAD file again, and for each file it validates every directory pin made so far, twice (lines 1693 to 1695 and 1712 to 1714). rondo has 9,255 files in 2,756 directories, which gives about 25 million pin checks in one close. Measured on 2026-12-04: the stage from `normalizing` to `normalized` had a median of 64 s in the 7 retained operations on the Mac.

**Edits.** All in `preservation.rs`.

1. In `normalize`, list both trees with `listing` (line 1961), which returns path, mode, and object ID without blob bytes. Keep the gitlink refusal (mode `160000`) over both full listings.
2. Compute the changed set: every path whose (mode, object ID) differs between the two listings, or that exists in only one. Load blobs only for the changed entries of each side. Split `manifest` so that one function reads the blobs of a given entry list; `manifest` keeps its present behavior for its other callers.
3. Pass only the changed captured entries to `clear_captured` and only the changed HEAD entries to `materialize_head`. On a first run, a path with the same mode and object ID on both sides is not read, removed, or written. On a resumed run (`self.resumed`), the rewrite set also holds every unchanged HEAD entry whose path is absent (`worktree_metadata` returns `None`), because the code before this change removed every captured file; a present unchanged path stays untouched.
4. `materialize_head`: for each file, validate `pin`, `root`, and the pins of that file's own ancestor directories. After the loop, validate every pin once.
5. Keep, in this order and unchanged: the tree and identity checks, `partially_normalized` or `verify` before the first write, `pin.validate` around each step, `recheck_ref`, `read-tree`, the HEAD comparison, and the final `dirty_paths` check. That final check is what proves an untouched path still equals HEAD; do not weaken it or the refusals.

**Paths.** Owned: `apps/dogsled/src/preservation.rs`. Read: `apps/dogsled/src/worktree.rs`, `apps/dogsled/src/loss.rs`, `apps/dogsled/src/close.rs`.

**Tests.** In `preservation.rs` `mod tests` (line 2419), with real Git repositories as the existing tests use.

1. Three tracked files in two directories; change one, add one untracked file; capture and normalize. The checkout equals HEAD, and the two unchanged files keep their inode numbers.
2. A file deleted in the worktree is written again; an unchanged sibling keeps its inode.
3. A file that is unchanged in the snapshot but is edited after the capture makes `normalize` return a refusal, and the edited content is still on disk.
4. A directory replaced by a symlink between two writes is refused, as the existing pin tests expect.
5. The existing interrupted-normalization tests pass without edits to their assertions, including the `cleared` case of `apps/dogsled/tests/cli/preservation.rs:515`, which removes an unchanged `.gitignore`.
6. On a resumed normalization, a removed unchanged file is written again and a present unchanged file keeps its inode.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- preservation loss` and `cargo test --locked -p dogsled --test cli -- preservation:: close::` pass at your head.

**Publication.** Commit on `perf/normalize-changed-paths` with the title `perf(preservation): normalize only the paths that differ from HEAD`. Push the branch and open a draft pull request against `main`. Do not merge. Do not start agents.

**Checks.** Do not run `cargo test`, `cargo build`, a web build, or the binary. Commit through the intact pre-commit hook; its `cargo clippy -p dogsled --all-targets -- -D warnings` compiles the tests. In your reply, list the new tests by name and state that they were compiled but not run. The lead runs the acceptance command at your head.

**Finish.** Reply with the branch, the head SHA, the PR URL, the changed paths, and anything unverified. If a fact in this brief does not match the code, stop and reply `blocked` with the file and line. Do not widen scope.

**Base.** `origin/main` at `980489fdc33eb36c250f9c10b0f9becdeaf09bcc`.
