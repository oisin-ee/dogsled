# Brief: a new worktree starts from the current remote base (step 8)

Plan: `docs/plans/subagent-lifecycle/PLAN.md`, step 8. The owner added this step on 2 December 2026.

**Outcome.** A branch that Dogsled prepares from an `origin/<branch>` base starts at the commit that the remote has now, on every host.

**Cause.** `local_guarded` in `apps/dogsled/src/prepare.rs` (line 1446) fetches the base only when the ref does not resolve (lines 1499 to 1516). A ref from an earlier fetch resolves, so the host uses it as it is. On 2 December a worktree on one host started one commit behind `origin/main` and did not contain its brief. The agent read a missing file and its harness stopped.

**Edits.**

- `apps/dogsled/src/prepare.rs`, the preflight at line 1499: when `remote_branch(base)` (line 1829) gives a branch, run the bounded fetch of that one branch before `resolve_base`, also when the ref resolves. Keep the refspec, `check_effect`, and the order after the existing-branch refusal. For a base that is not `origin/<branch>`, do what the code does today.
- A fetch that cannot run, or that reaches its deadline, is reported as itself, as today.
- A fetch that runs and exits with an error refuses the preparation with `Cause::BaseUnavailable`, also when an older ref resolves. Do not use the older ref.
- Update the comment block at lines 1496 to 1507 so it states the new rule.
- `README.md` and `docs/lifecycle.md`: state that an `origin/<branch>` base is fetched for each preparation, and that a failed fetch refuses the preparation.

**Owned paths.** `apps/dogsled/src/prepare.rs`, `apps/dogsled/tests/cli/remote_diagnostics.rs` or one new file under `apps/dogsled/tests/cli/` with its `mod` line in `apps/dogsled/tests/cli.rs`, `README.md` (delegation section), `docs/lifecycle.md`. Do not change `worktree.rs`, `work.rs`, or the lead start path.

If a type change forces an edit outside these paths, stop and send me the file and line before you make it.

**Tests.** Use real Git repositories, as `child` in `apps/dogsled/tests/cli/sweep_ownership.rs` does with `host prepare`.

1. A clone has `origin/main` at commit A. The remote gets commit B. `host prepare --base origin/main` makes the branch at B.
2. The remote cannot be reached and `origin/main` resolves at A: the preparation is refused, and no branch and no worktree exist after it.
3. A base that is a local branch name makes no fetch.

Keep `a_base_fetch_that_hits_the_deadline_reports_the_deadline` (line 2050) and `only_an_origin_branch_base_names_a_fetchable_branch` (line 2115) green.

**Checks.** Do not run `cargo test`, `:web-build`, or the binary. Your profile forbids builds, and the tests of this crate need the portal bundle. Commit through the intact pre-commit hook. Its `cargo clippy --all-targets` compiles the tests. In your reply, list the tests by name and state that they were compiled but not run. I run `cargo test --locked -p dogsled --bin dogsled prepare::` and the new `--test cli` tests at your head.

**Start.** Before you read any other file, run `git fetch origin` and `git merge --ff-only origin/main` in your worktree. This brief exists because a host can start a worktree from an old base.

**Finish.** Close your unit with `todo` op `done` and its unit ID. Then call the `end_turn` tool with kind `done` and your final reply as its message. A text reply does not finish the handoff.

**Base.** `origin/main` at the commit that contains this brief.
