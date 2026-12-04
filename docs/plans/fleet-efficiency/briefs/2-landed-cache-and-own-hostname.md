# Unit 2: reclaim build output of landed worktrees, and resolve a host by its own name

**Outcome.** The sweep removes tagged build output from an unused linked worktree whose branch has landed, at any disk level; and `--host <this machine's hostname>` resolves to the local host.

**Cause A.** `apps/dogsled/src/cleanup.rs`, `survey` (line 1104): the sweep considers build output only when free disk is below the admission floor (lines 1196 to 1201). Reclaiming therefore starts when admission is already refused. Measured on 2026-12-04: disk was below 15% for 11.6% to 17.7% of the week on each host, and on netcup 9 landed worktrees held 63.4 GiB of `target` output, 40.4 GiB of it tagged.

**Cause B.** `apps/dogsled/src/hosts.rs`, `Fleet::find` (line 582) matches a host by `id` or `label` only. The local host has both set to `local` (line 25). A brief written on the Mac names `netcup`; on netcup that name is unknown. `unknown host netcup` failed 35 tool calls on netcup in 7 days.

**Edits.**

1. `cleanup.rs`, `survey`: in the loop over `trees.iter().zip(found)` (from line 1126), collect the paths of the trees whose `Disposition.loss.landed()` is true (`Disposition`, line 2148) into a `BTreeSet<String>`. Read it before `found.detail` moves.
2. Replace the gate at lines 1196 to 1201. Keep the comment about an unreadable disk probe. Call `targets` when the scope is `Prune`, or the disk probe reads below `disk_free_min_percent`, or the landed set is not empty.
3. `targets` (line 1248): add one parameter that limits the linked worktrees it considers. In `Sweep` scope with disk at or above the floor, consider only the trees in the landed set. In `Prune` scope, and in `Sweep` scope below the floor, keep today's set. Do not change `cache_dir`, `checkout_users`, or `remove_target`: the tag check and the user check still decide removal, and an untagged directory is still never removed.
4. Update the doc comment above `targets` (line 1244), `docs/lifecycle.md` line 164, and `README.md` line 692 to state both rules.
5. `hosts.rs`, `Fleet::find`: when no host matches by `id` or `label`, and `host` equals `crate::inbox::hostname()` (`apps/dogsled/src/inbox.rs`, line 238), return the host for which `is_local()` is true. A peer whose label equals the name still wins. Keep `Error::UnknownMachine` for every other name.

**Paths.** Owned: `apps/dogsled/src/cleanup.rs`, `apps/dogsled/src/hosts.rs`, `docs/lifecycle.md`, `README.md`. Read: `apps/dogsled/src/loss.rs`, `apps/dogsled/src/probe.rs`, `apps/dogsled/src/inbox.rs`.

**Tests.** In `cleanup.rs` `mod tests` (line 2914), beside the existing `targets` tests, and in `hosts.rs` `mod tests` (line 1103).

1. Sweep scope, disk above the floor: a tagged `target` in an unused linked worktree whose branch is merged is a removable `targets` entry.
2. Same setup, branch not merged: no `targets` entry for it.
3. Sweep scope, disk below the floor: the unmerged worktree's tagged `target` is a removable entry, as today.
4. An untagged `target` in a merged worktree is never removable.
5. `find(&hostname())` returns the local host; `find("no-such-host")` returns `UnknownMachine`; a peer labelled with the local hostname is returned instead of the local host.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- cleanup hosts` and `cargo test --locked -p dogsled --test cli -- sweep:: stop_sweep:: sweep_ownership::` pass at your head.

Make two commits: `fix(cleanup): reclaim build output of landed worktrees at any disk level` and `fix(hosts): resolve this machine's own hostname to the local host`.

**Publication.** Commit on `fix/landed-cache-and-own-hostname` with the title `fix(dogsled): reclaim landed build output and resolve a host by its own name`. Push the branch and open a draft pull request against `main`. Do not merge. Do not start agents.

**Checks.** Do not run `cargo test`, `cargo build`, a web build, or the binary. Commit through the intact pre-commit hook; its `cargo clippy -p dogsled --all-targets -- -D warnings` compiles the tests. In your reply, list the new tests by name and state that they were compiled but not run. The lead runs the acceptance command at your head.

**Finish.** Reply with the branch, the head SHA, the PR URL, the changed paths, and anything unverified. If a fact in this brief does not match the code, stop and reply `blocked` with the file and line. Do not widen scope.

**Base.** `origin/main` at `980489fdc33eb36c250f9c10b0f9becdeaf09bcc`.
