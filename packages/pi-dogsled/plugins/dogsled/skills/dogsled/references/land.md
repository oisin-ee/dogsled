# Land the change

1. Run the checks that the global rules require before landing, at the final revision. If one fails, fix its cause yourself on the same branch. Then run only the failed checks again.
2. Run `gh pr ready <n>`, then merge the PR. Then confirm that its state is `MERGED`.
3. Landing never bumps versions or creates tags. Use conventional commit titles for feature PRs because release-please builds the changelog from them. Release only when the user asks. If the repository README defines a check to run on the release PR head, run it first and wait for it to pass. Then merge the open release-please PR. Its workflow reuses the passing CI proof of the tree under the release commit, or runs the full CI suite on the release commit when no run proved that tree. Then it tags the release commit and dispatches publication. A failed release stays outstanding: retry it by dispatching `release-please.yml` before anything else lands on main, or abandon it by reverting its release commit with a `chore(release):` subject. Never auto-merge the release-please PR.
4. If GitHub Actions does not run because of billing, the local checks are the evidence. Say so once in the PR body.
5. Bring the local `main` up to date with `origin/main`. Leave the tree clean.
6. Report to the user what changed and what is live.
