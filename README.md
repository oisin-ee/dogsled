# dogsled

![Momo and Kaya riding a sled downhill, tongues out](assets/header/dogsled-header-e3-banner.png)

Host status and placement for coding agents across [Herdr](https://herdr.dev) hosts.

Dogsled measures hosts, starts Pi, Claude, and Codex children and jobs on the host with room, queues work when every host is full, and carries every message between agents through an inbox. Nothing types into an agent's terminal.

## Install

Install the binary on each Herdr host. Each command installs the latest release, and Dogsled keeps every part on the newest release after that (see [Updates](#updates)).

Binary, for Linux x86_64 and macOS arm64:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/oisin-ee/dogsled/releases/latest/download/dogsled-installer.sh | sh
```

The installer writes `~/.local/bin/dogsled` and an install receipt at `~/.config/dogsled/dogsled-receipt.json`. It needs no `sudo`.
It adds `~/.local/bin` to `PATH` in your shell profile. Set `DOGSLED_NO_MODIFY_PATH=1` to keep the profile unchanged, and `DOGSLED_INSTALL_DIR` to install elsewhere.
A binary from another tool, such as `mise use -g github:oisin-ee/dogsled`, works too. That tool then owns its updates (see [Updates](#updates)).

Pi (extension, tools, the `todo` tool, and skill), from npm:

```sh
pi install npm:@oisin-ee/pi-dogsled
```

At session start the extension compares its version with `dogsled --version` and warns when they differ.

Claude Code (hooks, tools, and skill):

```sh
claude plugin marketplace add oisin-ee/dogsled#release
claude plugin install dogsled@dogsled
```

Codex (hooks, tools, and skill):

```sh
codex plugin marketplace add oisin-ee/dogsled --ref release
codex plugin add dogsled@dogsled
```

Codex requires review and trust before it runs plugin hooks. See the [Codex hooks documentation](https://developers.openai.com/codex/hooks#plugin-hooks).
The [Codex CLI reference](https://developers.openai.com/codex/cli/reference#codex-plugin) describes plugin installation.

Herdr (left-docked work board):

```sh
herdr plugin install oisin-ee/dogsled --ref release --yes
```

The `release` branch points at the newest published release. The release workflow moves it forward before it announces each release. Tags never move.

The Claude and Codex plugins use the binary on `PATH`. The Herdr plugin's build step (`plugin/fetch.sh`) installs its own binary at `bin/dogsled`: the release archive for the manifest version, checked against its published SHA-256. When that release has no archive for the platform, it builds from source instead. It builds the shell bundle before running `cargo build --release --locked`. That needs Rust at the crate's `rust-version` or newer, [proto](https://moonrepo.dev/docs/proto/install), and a GitHub token that can read packages, because pnpm installs the `@oisin-ee` brand packages from GitHub Packages. A checksum mismatch stops the install. `DOGSLED_RELEASES` replaces the download base, such as a mirror. `herdr plugin link` skips build steps, so run `sh plugin/fetch.sh` in a linked checkout. No plugin starts host services.

## Updates

Dogsled updates itself, as an ordinary app does. `dogsled serve` reads the GitHub release feed at start and every 15 minutes. That is 4 unauthenticated API requests an hour, below the limit of 60. When no newer release exists, it does nothing.

When a newer release exists, the tool that installed the binary installs it:

1. The `[update] command`, when you set one. `{version}` becomes the release version.
2. Else the installer's receipt, when the receipt is for the running binary. Dogsled runs the release's `dogsled-installer.sh`.
3. Else nothing. Dogsled prints `dogsled X is available; update it with the tool that installed it`.

After the binary, each harness updates its own dogsled plugin with its own command:

| Harness | Commands |
|---|---|
| Pi | `pi update npm:@oisin-ee/<package>`, for each unpinned dogsled package |
| Claude Code | `claude plugin marketplace update dogsled`, then `claude plugin update dogsled@dogsled` |
| Codex | `codex plugin marketplace upgrade dogsled` |
| Herdr | `herdr plugin update dogsled --yes` |

A harness that is not installed is skipped. A pinned plugin stays on its pin: a versioned Pi package, or a marketplace or Herdr plugin on a tag.
The plugins update once for each binary version. A failed step runs again at the next check.
npm can serve a release's Pi packages some minutes after the release is published. The Pi step fails until each unpinned package is at the binary's version, so the next check updates it again.

Then `serve` finishes its running lanes and exits. Its supervisor starts the new release (see [Build and development](#build-and-development) for the service templates). Queued work is in the ledger, so the new process takes it up.
When another installer, such as `dogsled update` or mise, puts a new file at the executable's path, `serve` and `dogsled web` see it within 30 seconds. `serve` finishes its running lanes and exits, `web` exits, and the supervisor starts each again on the new file.
The Herdr sidebar replaces its own process with the new build. The pane stays open, and the new build runs in its own installation's directory, as Herdr starts it.
Running Pi, Claude, and Codex sessions keep the plugin they started with until you restart them.

Herdr's running server keeps its version after you install a newer Herdr, because a restart ends every pane. At each check, Dogsled compares `herdr status client --json` (the `herdr` on `PATH`) with `herdr status server --json`. When the installed Herdr is newer and the server supports live handoff, Dogsled runs:

```sh
herdr server live-handoff --import-exe <installed herdr> --expected-version <version> --expected-protocol <protocol>
```

The new server takes over the panes, so shells and agents keep running. If the handoff fails, Herdr keeps the old server and its panes, and the next check tries again. Dogsled never stops or restarts a Herdr server. Dogsled never moves a server to an older Herdr. With `mode = "notify"`, Dogsled prints one line and changes nothing.

If a systemd unit runs `herdr server`, set `ExitType=cgroup` and `Restart=always` in the unit. With the default `ExitType=main`, the old server's exit after a handoff stops the unit, and systemd kills the new server and every pane. With `ExitType=cgroup`, the unit stays active while the new server runs, and `Restart=always` starts a server again after a crash. Add `ExecStop=herdr server stop`: after a handoff, the unit has no main process to signal.

On Linux, Dogsled reads the server's cgroup before a handoff. If the server runs in a systemd service whose `ExitType` is not `cgroup`, Dogsled does not hand off, and prints `herdr X is installed; the Y server stays, because its systemd unit herdr.service has ExitType=main, so a handoff would end its panes`.

Run an update by hand, or only check:

```sh
dogsled update
dogsled update --check
```

```toml
[update]
mode = "auto"           # "auto" installs; "notify" prints one line; "off" does not check
interval_minutes = 15
# For a binary from another tool, for example mise:
# command = ["mise", "use", "-g", "github:oisin-ee/dogsled@{version}"]
```

## Landing a pull request

Land ordinary Dogsled PRs through `scripts/land-pr.py`. Run it as a Dogsled job, not in the development checkout or hosted CI.
Use a machine with the toolchain for the change. Use a Mac for iOS. Use a new job branch for each attempt.

```sh
# From the repository root, with the reviewed PR number and its full head SHA:
dogsled run --branch land/pr-N-ATTEMPT --base BASE_SHA --cwd "$PWD" -- \
  proto run python -- scripts/land-pr.py N HEAD_SHA
```

Use the current `origin/main` commit for `BASE_SHA`. After admission, the job fetches main again. It stops if the landing command changed while queued.
To check a specific Pi or brand test on the candidate, append `--test path/to/file.test.ts`.
Inspect the job result with `dogsled read JOB`. For iOS, add `--host` with the Mac host label.
Use `dogsled prune worktrees --path PATH --yes` on the execution host to remove an eligible, finished job checkout.

The job merges the published PR head with the exact main commit in the job checkout. It runs the affected Moon compile, lint, and type checks.
If those checks and the selected tests pass, it marks the PR ready and requests a normal squash merge.
It checks the resulting tree on main against the tested tree. A stale input, conflicting merge, or failed check is not a successful landing.
If main changes during GitHub's final merge request, the job reports any unverified merged revision explicitly.
The landing command does not run release acceptance, publish packages, or deploy.

## Releasing

Ordinary merges to `main` do not bump versions or publish packages.
Release-please maintains one release PR with lockstep versions and a changelog from conventional commits.
Every commit subject that reaches `main` must use conventional commits. For a squash merge, that subject is the PR title.
The bot uses `GITHUB_TOKEN`, so its release-PR updates do not start CI.
Nothing auto-merges the release PR.

### Native release check

The `native-release` environment allows deployments only from `release-please--branches--main`.
Administrators cannot bypass that rule.
Its `DOGSLED_APPROVED_ORIGIN` environment secret holds the approved origin (`http://<IPv4>:<port>`).

1. When the user requests a release, dispatch `native-release.yml` at the head of the open release PR:

   ```sh
   gh workflow run native-release.yml --ref release-please--branches--main
   ```

2. Confirm that the run SHA matches the release PR head.
   Release-please rebuilds the release PR on every push to `main` (`always-update`), so its head always contains `main`.
   The check refuses a head that does not.
3. If the head changes, dispatch a new run for the new head.
4. Merge the release PR only after both native jobs pass for its current head.

A failed native check does not create a tag or start CLI publication.

### After the release PR merges

The release commit changes only version files and the changelog.
Every passing CI run records the tree it tested, so the release gate reuses the PR's proof when the release commit sits on a tree that a run already proved.
Only otherwise does the merge run the full CI suite on the release commit through the reusable CI workflow.
After that gate, the publish job creates `vX.Y.Z` at that release commit and dispatches dist.
Dist publishes the binaries and calls the existing npm publisher.
The publish job changes `autorelease: pending` to `autorelease: tagged` so release-please can prepare the next release.

Until its tag exists, the merged release PR stays the outstanding release.
Every run of `release-please.yml` settles it, and `scripts/release-prepare.sh` decides what the run owes.
The gate validates only the commit the run is for, so only a run for the release commit itself can tag it.

- If CI failed for a reason outside the release commit, and `main` has not moved on, dispatch `release-please.yml` on `main` to retry it.
- If `main` has moved past the release commit, the run fails and names the commit to revert.
  Revert it on `main` with a `chore(release):` subject.
  The next run marks its PR `autorelease: superseded`, and release-please opens a fresh release PR for the same version.
- If a tag exists but its PR still has `autorelease: pending`, the next run changes the label to `autorelease: tagged`.

If dispatch fails after tag creation, dispatch the existing tag manually:

```sh
gh workflow run release.yml --ref vX.Y.Z -f tag=vX.Y.Z
```

Never move an existing tag.
A partial publication can leave conflicting assets and requires review before a retry.

### Internal TestFlight

`ios-testflight.yml` uploads one signed iOS build to the internal TestFlight group `Momokaya`.
The build holds the private origin, so only internal testers can install it.
The `testflight` environment allows deployments only from `main` and `v*` tags.
Administrators cannot bypass that rule.
Its secrets hold the App Store Connect team key (`ASC_PRIVATE_KEY_P8`, `ASC_KEY_ID`, `ASC_ISSUER_ID`), the Apple Distribution certificate (`ASC_DISTRIBUTION_P12_B64`, `ASC_DISTRIBUTION_P12_PASSWORD`, `ASC_DISTRIBUTION_CERT_ID`), and `DOGSLED_APPROVED_ORIGIN`.

After dist publishes a release, dispatch the upload on its tag:

```sh
gh workflow run ios-testflight.yml --ref vX.Y.Z
```

The build gets the version in `.release-please-manifest.json` and the run number as its build number.
A rerun of a run verifies the build that the run uploaded.
The job uploads no artifacts.

## Web portal

Run the portal with `dogsled web`, then open `http://127.0.0.1:7465`.
The local browser entrance listens only on the loopback address and needs no sign-in.
The port defaults to 7465. Set `[web] port` in the Dogsled host config, or pass `dogsled web --port PORT`.
If the portal uses another port, set `DOGSLED_WEB_PORT` for Pi so its links open the correct portal.

Pi sessions send activity and model settings to their own host's `dogsled serve`.
They do not require `dogsled web` on that host.
`serve` answers them on `producer.sock` in the state directory on every host. The socket has mode 0600, so it needs no token.
The Mac portal reads each host through `serve` and shows pending asks in its inbox and agent views.
Owner actions include the owning host. The outcome of an ask comes to the agent through its dogsled inbox.
An unreachable host appears as an inbox gap, not an empty list.
Pi links keep their item id. The portal resolves the host from its aggregated inbox, never from the pane id.
If two hosts have the same item id, the portal shows an ambiguity error instead of choosing a host.
After an update, `serve` restarts itself before new Pi sessions need it. A running Pi session keeps the extension it started with.

The portal creates its token at `~/.local/state/dogsled/web/token`, or `$DOGSLED_STATE/web/token` with a custom state directory.
Only the owner can read the token file. Older Pi sessions still use the unqualified portal routes with this Bearer credential.
The private `serve` socket needs no token.

**Pair a phone.** Set `[web] direct_port` to a distinct port, such as 7467. In a private terminal, run `dogsled pair --name phone`.
The link and QR code contain the phone's credential. Keep both private. Use `dogsled pair --list` to find the device ID and `dogsled pair --revoke ID` to revoke it.
With `direct_port` set, `dogsled web` listens on the host’s tailnet IPv4 address. A paired device can use the owner API there.
The development stack also sets `direct_loopback = true`. Then the entrance listens on 127.0.0.1 for an iOS Simulator, which the Android emulator reaches as 10.0.2.2, and `dogsled pair` prints one link for each.

Release archives include `dev.dogsled.web.plist` for the macOS login service.
It runs `dogsled web`, and launchd starts it again after it exits.

An agent asks its owner with `end_turn` kind `ask`. The ask goes to the existing portal inbox and does not open a browser tab.

For a standalone ask, run `dogsled ask --document plan.md` or `dogsled ask --questions questions.json`.
The command prints a temporary URL to stderr. Open it manually in your existing tab.
After the owner decides, the command prints the outcome as JSON to stdout and closes its server.

## Commands

```sh
dogsled serve                     # local measurements every 10 seconds
dogsled serve --interval 20        # change the interval, in seconds
dogsled serve --once               # publish and run each action lane once
dogsled metrics --window week     # local tool calls, owner waits, and runs
dogsled metrics --json            # local metrics report for fleet aggregation
dogsled metrics --tool close --errors # masked causes and counts for one tool
dogsled metrics --children        # Pi child endings, refused done sessions, and orphans
dogsled status                    # hosts, agents, and reservations
dogsled status --json
dogsled status --line              # one line for the tab row
dogsled status --brief             # at most six lines for prompt hooks
dogsled status --watch             # refresh until interrupted
dogsled place --json               # reserve the host with the most headroom
dogsled place --host netcup --json # pin by host id or label
dogsled place --branch feat/unit-a --base main --repo /path/to/repo --json
dogsled place --resume REQUEST_ID --json # replay the original placement request
```

The two detail reports are local only and support `--json`. Do not use `--errors` and `--children` together.
The local index stores the first 240 characters of a failed result's first line in `error_text`.
It stores the kind of each recognized `end_turn` call in `end_kind`.

Exit codes: 0 success, 1 queued without waiting, 2 error. Job waits return the job's exit code.
When every host is full, `place`, `agent`, and `run` print `{"queued":true,"ticket":"…"}`.
`--wait --max 30m` waits for admission. A wait that reaches its deadline prints `still running` and exits 124.

## Jobs, agents, and owners

```sh
dogsled run --wait -- sh -c 'echo hi; exit 3'
dogsled run --host netcup --cwd /tmp --timeout 1h --idle-timeout 10m -- make test
dogsled run --branch feat/job --base main --cwd /path/to/repo -- cargo test
dogsled run --host netcup --file check.sh -- sh -c 'sh "$DOGSLED_FILES/check.sh"'
dogsled ps --all
dogsled logs JOB --follow
dogsled stop JOB
dogsled wait JOB --max 30m
dogsled agent --kind codex --name reviewer --message 'Review the change' --branch feat/review --base main
dogsled agent --profile general --name api-dups --message-file task.md --branch feat/api-dups
dogsled board
dogsled read api-dups
dogsled send api-dups --message 'Also cover the empty case.'
dogsled track netcup w1:p2 --name child
dogsled items --owner "$HERDR_PANE_ID" --json
dogsled cancel REQUEST_ID
```

Use repeatable `--file PATH` with `run` to carry local files to the execution host.
MCP `run` accepts a `files` list. Each file can be up to 10 MiB.
Dogsled stores the files before the command starts, and the job gets their directory in `DOGSLED_FILES`.
To give a child a file, name it in the brief or send it with a transfer.
See [files at launch](docs/transfer.md#carry-files-at-launch).

With `--branch`, an agent uses the pane of the worktree's new Herdr workspace.
Other work in a repository opens a new tab where that repository is shown: the workspace of its worktree, else the main checkout's workspace.
When no workspace shows the repository, dogsled opens a new workspace for it.
Work outside any repository uses a new tab in the caller's workspace. On a remote host, that is the workspace with the caller's workspace name, created when absent.
Without a branch, a remote non-repository `--cwd` must exist there.
Repository directories map to the same path relative to home. A linked-worktree caller needs `--branch` to preserve its branch remotely.

The pane runs `dogsled exec ID -- COMMAND`. Output goes to the pane and `jobs/ID.log` on that host.
A job runs only from its own durable claim in `jobs/ID.json`. `exec` refuses a job whose record is missing, unreadable, for another job, incomplete, for another command, already started, ended, or uncertain. A refusal starts no new process, log, or pane: a job that already started keeps the process and log it already has.
The launch publishes a non-executable intent before it allocates a pane, and an executable claim once the pane is known. An allocation that stops, or a dispatch that was never proved, stays uncertain and never runs again. `dogsled stop` ends a job whose dispatch failed, because no wrapper can start it; the job then no longer holds its checkout. An intent that is still claiming its pane stays while its launch holds the launch lock. The launch keeps that lock until it claims a pane or refuses, so `dogsled stop` also ends an intent whose launch stopped. A launch replays a saved receipt only when the receipt matches the request and the recorded job; a claim alone is not a receipt.
If the pane output closes, capture continues to the log and preserves the child exit code.
The atomic `jobs/ID.json` contains the command, directory, host, owner, exit code, signal, reason, and millisecond timestamps.
After the job ends, `exec` saves this final record, reports completion, then closes its own pane and tab.
`wait` reads the final record, and `logs` reads the saved output after the tab closes.
If the close fails, `exec` logs the error to stderr without changing the result. Prune can close the ended job tab later.
`host.json` includes job records. `ps --all` includes completed jobs and reads remote records through the snapshot cache.
`logs`, `stop`, and `wait` use the configured SSH transport for remote jobs.
`stop` requests a process-group kill. Timeouts and wrapper termination also kill the process group.
After the command starts, the wrapper records its own process ID and the command's process group.
A wrapper that is killed records no end. The job is then `lost`. The service ends a lost job as `blocked` with no exit code, and `stop` ends it at once.
The host proves a job lost in one of two ways: it restarted more than 5 minutes after the job started, or neither the wrapper nor any process of the group still exists.
A job without a process record, such as one started by an older release, is lost only after a restart. A live or reused process ID keeps the job running.
On the job's host, `dogsled end-lost-job ID` ends such a job as `blocked` with the reason `lost: no process record; ended by operator`.
Check the job's pane first: the command refuses only while another process has the job ID in its command line, and the job's command alone does not.
Both timeout defaults are unlimited. Durations accept integer `ms`, `s`, `m`, and `h` suffixes.
The sidebar shows `working`, then `idle` for success or `blocked` for failure, with a `dogsled` exit or timeout token.

`--max` sets one deadline from command startup, including discovery, placement, admission, and job completion. It defaults to 30 minutes.
Operations use the remaining command budget, capped at 30 seconds for routine calls and locks, or 10 minutes for setup.
Setup includes worktree creation and removal, `setup` and `teardown` commands, repository clones, mise trust checks, and agent startup, locally and through SSH.
A preparation whose deadline passes during `setup` still removes its new worktree and records the failure, with only the limit of each step.
A non-waiting action reports the operation that exceeded its deadline.
`logs --follow` can continue indefinitely, but each remote read has a 30-second limit.
Run long waits through the harness's background-task facility.
A wait deadline does not cancel its job or ticket.
`cancel` records intent under the admission lock. After admission, it returns `too_late` with the saved result.
Cancellation never stops a process. An unreachable host leaves preparation release pending.

### Agents and profiles

`dogsled agent` starts a child with `herdr agent start <name> --kind pi|claude|codex --pane <pane> -- <args>`. The task is a launch argument, so nothing is typed into the new pane.
Herdr types the launch as one terminal line of at most 1024 bytes, so no task text goes on it. The task is always `launches/<id>.task.md` on the host that runs the child; Pi reads it as `@<file>`, and Claude and Codex get a one-line pointer to it. Pi and Claude read the child contract from `launches/<id>.contract.md` (Codex has no file form, so its fixed contract stays inline). The host that runs the child refuses a name, profile or state path that makes the line over 960 bytes, before it creates a pane.
`--message-file PATH` (or `-` for stdin) reads the task from a file.
A failed `herdr agent start` is retried with backoff, three tries in all. After the last, the ticket fails and the owner's inbox says so. A refusal or a deadline fails at once.
Herdr refuses a start before it types into the pane, for example `agent_pane_busy` or `agent_name_taken`. That refusal is final: dogsled records it as the launch result, closes the empty pane it created, and does not retry. Any other failure leaves the outcome unknown, so dogsled keeps the pane and reconciles it on the next try.

`--profile NAME` (Pi only) reads `~/.config/dogsled/profiles/NAME/profile.json` on the host that runs the child:

```json
{
  "description": "Ordinary units",
  "model": "alias/sol",
  "thinking": "medium",
  "prompt": "prompt.md",
  "role": "writer",
  "pi_args": []
}
```

The child gets `--model`, `--thinking`, `--append-system-prompt <prompt>`, then `pi_args`. Unknown keys are ignored, so Shepherdr profiles load as they are.
`prompt` can also be a list, such as `["../_shared/lead.md", "prompt.md"]`. Each file becomes its own `--append-system-prompt`, in order, so profiles can share one prompt. A directory without `profile.json`, such as `_shared`, is not a profile. The profile panel edits the last file.
`role` is `reader` or `writer`. Without it, a child with `--branch` is a writer, and any other child a reader.
`dogsled profiles` lists them; a broken profile shows as `broken: <reason>`.

### Items and closing

The owner's host stores items and queue tickets in the SQLite database `state.db`.
Kernel locks still guard item and queue operations.
An item records its host, pane, owner pane, creation time, closure time, and for an agent its harness, profile, model, role, and captured final reply.
`items --json` returns `{items,queue}`. `--owner` filters both collections.
The service closes a job item after job completion, and any item after pane removal.

`done` hands the task back to the owner. The child host captures the final reply, closes the pane and agent worktree, and keeps the branch. The owner receives the reply and lands the branch without a live child. The sweep remains a backstop.

Call `done` during the final working turn, after committing changes. It refuses open children, queued tickets, closed children whose branches are not merged, gone or dropped, dirty agent worktrees, and removal that loses content under the shared loss rule. Retaining the local branch protects unlanded commits.

Marks in `done.json` use the launch/item id, pane, and `agent_session.value`, not the terminal id. Legacy marks migrate without deletion. The first `idle` or `done` observation ends the marked turn, including after restore without a completion counter. Working, blocked, and unknown states never authorize closure.

New inbox work accepted during that same working turn cancels its mark. After that turn ends, the mark is terminal. Senders receive `<name> finished; start a new child for more work`.

End each turn with the native `end_turn` tool: `end_turn({ kind, message })`. The message is the turn's final reply.
The portal, `read`, and the inbox show that message as the reply, even when a check-in, a reminder, or more work follows it. That later content folds under "N follow-ups". Only a new `end_turn` call replaces the message.
`kind` is `done`, `ask`, `blocked`, `waiting`, or `reply`. `ask` shows the owner a plan, questions, or both. `blocked` records an external blocker. Neither completes the task.
`ask` needs exactly one of `document` and `questions`. `document` is a Markdown plan file in the working directory. Each fenced `question` block in it holds one question. `questions` is a form with no plan. The other kinds refuse both. The ask and the ask signal are saved together, or none of them is saved.
`ask` is refused when the agent's terminal has no dogsled inbox reader. In autonomous mode, Dogsled approves the plan or sends the recommended answers itself, and records each choice as a decision. A lead can end with `ask`: the ask is posted with no signal.
The owner approves, requests changes, sends answers, rejects, or dismisses the ask. Each outcome except a dismissal comes to the agent's inbox. If the agent starts a new turn before the outcome, Dogsled withdraws the ask.
The portal shows each end as a glyph: `ask` a yellow `?`, `blocked` a yellow `!`, `waiting` a green ring with team pips, and `done` an indigo check. `reply` keeps the blue unread dot.
`waiting` is refused unless the caller owns open children or queued work. `reply` records no signal. A refused call returns an error and pins nothing.
Dogsled also derives `waiting` from open items and pending or admitting child tickets.
Identical same-turn signals replay successfully. Conflicting signals refuse without a change.
The next positively identified turn clears a visible question or blocker, but not its pending delivery.

Use `dogsled decide --title TITLE --decision CHOICE --why REASON` or the MCP tool `decide` to record a choice you made without your owner.
The title must fit on one line and take at most 200 bytes. Each other field has a 2000-byte limit.
Use `--question` for the question you settled and `--alternatives` for the options you did not choose.
`dogsled decisions [--pane PANE]` lists the newest decisions on this host. Each host retains 100 decisions.
Both commands accept `--json`.

Dogsled derives one agent state: `queued`, `starting`, `working`, `waiting`, `asking`, `blocked`, `finishing`, `done`, `stopped`, `lost`, or `unknown`.
Herdr `done` means that a turn ended, not that the task completed.
An accepted native `done` remains `finishing` until the required final handoff evidence exists.

A stopped child receives a recorded prompt to signal or wait for its children.
With a live owner, it remains under NEEDS YOU.
If its custodian is gone, the sweep records the last reply and can close a positively identified stopped orphan.
A unit-bound orphan receives resource-only closure. Its task binding remains unresolved until the owner closes the orphan's lead or its vanished owner pane.
Owner close and stopped-orphan close save supported uncommitted work in pinned recovery snapshots before checkout removal.
Unsupported content or an incomplete preservation keeps the checkout.
Automatic closure never closes the caller or a busy pane. Shared checkouts remain while other work uses them.

Closed children with retained branches appear under READY TO MERGE.
These rows describe results, not agent states. A missing branch does not prove a merge.

`dogsled board` groups work under NEEDS YOU, READY TO MERGE, WORKING, and QUEUED.
Each agent row names the harness and model. Each job row names its command.
`--json` supplies the Pi widget.
See [Agent lifecycle and recovery](docs/lifecycle.md) for the state signals and safety rules.
`dogsled read TARGET [--host H]` shows a child's or job's newest output and the captured final reply.

```sh
dogsled close w2:p1
dogsled close w9:p1 --host netcup --json
dogsled drop REQUEST_ID
dogsled end-turn --kind done --message "Merged in #12."  # managed agents use the native end_turn tool
dogsled end-turn --kind ask --message "I need one choice." --questions questions.json  # JSON text or a file
dogsled done                       # the same signals for scripts
dogsled ask "Which API owns this operation?"
dogsled blocked "The required host is unavailable."
```

`dogsled restart [AGENT] [--host H] [--message TEXT]` restarts a Pi session in its own pane, on its own session file. Pi quits when its current turn ends and starts again with the same conversation, name, model, thinking level, and launch flags. Its children and inbox stay. An agent restarts itself and its own children; a terminal that runs no agent restarts any Pi session. The MCP `restart` tool and `/restart` in Pi do the same. Run it again to retry a failed restart. See [Restart a session](docs/lifecycle.md#restart-a-session).

`drop` deletes a closed child's retained local and origin branches, including unmerged commits. Only the item's owner can use it, except on an orphan: when the origin's evidence proves the owner pane is gone or its session ended, any session can drop it. It refuses a branch checked out in a worktree. Already absent branches count as success. The item and its done mark stay settled and leave the board.

### Claim custody and accept a result

```sh
dogsled claim <item-id> --revision 0 --json
dogsled accept <item-id> --result <result-id> --evidence "Reviewed the exact returned result" --json
```

`claim` takes custody of an orphaned child recorded on this host. Dogsled uses the caller's live pane and harness session. The original owner, task, reply, and result do not change. `--revision` names the expected custody revision. Without it, Dogsled reads the current revision before the atomic claim. A repeated claim by the current custodian returns `held` without another transfer.

A claim refuses a wrong host, a live custodian, an unproven orphan, a stale revision, or custody that moved during the claim. Refusals include a typed reason.

After a claim, the custodian closes the child by its ID, ticket, or name, as the origin owner could. The custodian's live session must be the claimed session. The origin owner's pane no longer closes the child.

`accept` records the custodian's review of the exact saved result from a unit request. The caller must hold a custody claim. The receipt names the claim, revision, execution, result, reviewer, and review evidence. The original task stays open. Acceptance does not prove original task completion. An identical acceptance returns the same review without another write. A different review for the same claim is refused.

Both commands support `--json`. MCP exposes `claim` and `accept`, named `mcp__dogsled__claim` and `mcp__dogsled__accept` in Pi. Pi stores successful receipts with the custom type `dogsled.custody.v1`. These entries are audit receipts only. They do not call todo or its provider, and they do not change task state.

`dogsled close` waits for the result. `--host` defaults to the host of the pane's open item, or local if there is no open item.
If this host has no item for the child, `close --host` names the item that the child's host records for that pane. The result is the same as a `dogsled close` run on that host.

When you close a lead from the portal, the sidebar, or a terminal that runs no agent, Dogsled closes the lead's pane at once, also during a turn. It then closes all the lead's children and drops their branches, locally and on origin. A child in a turn finishes that turn first. An agent's close of a lead closes only its idle pane. See [Close a lead](docs/lifecycle.md#close-a-lead).

A session that is not a lead keeps the tasks it dispatched after its pane is gone, because only its pane can release them. Run `dogsled close PANE` with the gone pane, in a terminal that runs no agent, to release them. See [Close a vanished owner](docs/lifecycle.md#close-a-vanished-owner).

For an owned child, the `close` tool can return `closing` after 30 seconds. The service sends the result to your inbox. A `closing` child still counts as open for `done`.

If the owner closes the same child again by ID, name, or pane, Dogsled returns the saved pane, retained branch, and recovery.
The JSON result sets `already_closed`. Dogsled does not contact the execution host or run teardown again.
If a new open item uses the pane, the pane does not select the old result.

A held close names the holders and gives a command for each, also when the child is on a peer.
Close records when each preservation stage starts. A refusal from the operation shows the current stage and its age when known.

For an interrupted launch with no final receipt, explicit `close` can retire its exact idle shell under the request and pane locks. This closes **only the pane**, retaining the checkout, preparation holds, and unknown launch evidence. It does not report that the task never started. Competing launch records, a changed terminal, any agent, or incomplete foreground evidence refuse recovery. Automatic cleanup never uses this recovery path; normal cleanup can assess the retained checkout after its holds are resolved.
In an agent worktree (locked `agent:worktree`, as dogsled makes them), it runs the repository's `teardown` commands in the worktree (see [Repository configuration](#repository-configuration)).
Then it closes every pane that uses the worktree and the Herdr workspace that shows it, unlocks the worktree, and runs `git worktree remove` without force.
Normal handoff and cleanup require no unique checkout content and every commit held by the default branch or freshly fetched remote refs.
Explicit owner close and stopped-orphan close can save supported dirty content and local-only commits in pinned recovery snapshots.
They report `saved (recovery <id>)` and retain unmerged branches for integration or explicit drop.
These resource results do not settle the original task.
When `place` opened the main checkout's workspace as the anchor and no linked worktree is open in Herdr any more, close closes that anchor too. It does so only while the anchor is unfocused, is not the caller's, and has one pane with no agent.
A pane outside a worktree, or in an unlocked worktree (someone's own checkout), is closed alone; the checkout stays.
A pane in a checkout that another agent, an open item, or a busy pane still uses is closed alone too, even by an explicit close: close never closes agents it was not asked to close, and never removes a checkout they use. The last pane in the checkout takes the checkout with it.
A child tab in the caller's own workspace closes.
Close refuses the caller's pane, checkout, or workspace, a checkout outside the configured worktree directory, unsaved content, and foreign locks.
A clean detached checkout can close when the default branch or freshly fetched remote refs protect its HEAD.
Dogsled does not create a branch implicitly for a detached checkout.
The repository lifecycle lock protects the final identity decision through record reconciliation.
A replacement checkout at the same path stays. Verified prior removal permits record reconciliation.
It also refuses a busy target or a busy pane that uses the worktree: an agent that is not `idle` or `done`, or a shell with a foreground command.
Preservation saves initial content before teardown and saves changed content again after successful teardown.
It verifies the pinned snapshot before normalization and unforced removal.
A failed or unknown teardown keeps the checkout, its panes, its lock, and the item.
Dogsled does not automatically repeat an entered teardown with an unknown outcome.
After you inspect the checkout, `dogsled close --rerun-teardown <pane>` runs that teardown again. It does so only when the checkout still matches its initial snapshot.
A teardown that exited with a failure runs again on the next close, after the checkout matches its initial snapshot.
The next close resumes an interrupted normalization from its pinned snapshot.
It continues only when each live path holds its snapshot content, its HEAD content, or nothing.
Other content keeps the checkout for inspection.
After removal, close drops the worktree's registration, as prune does.
The JSON result includes `pane`, `worktree`, and `pane_closed`, with optional `retained_branch` and `recovery` metadata.
A remote host uses the same operations over SSH.

The service admits tickets in FIFO order using the same placement policy.
The order holds per host. A ticket waits only behind earlier tickets that could take one of its hosts. A full host does not hold back a ticket that is pinned to another host with room.
It records an admission error rather than silently choosing another host after a clone, prepare, or launch failure.
A service interruption during admission leaves an explicit failed ticket for inspection, not an automatic duplicate launch.
For non-waiting callers, admission tells the owner through its inbox. An owner without an inbox reader hears once it has one; nothing is typed into its terminal.
`status` lists open items per owner and pending tickets. `--brief` includes their counts.
Prompt context includes the caller's retained branches under `Ready to merge:`.

### Recovery and preparation holds

```sh
dogsled recovery list --repo /path/to/repo
dogsled recovery show RECOVERY_ID --repo /path/to/repo
dogsled recovery restore RECOVERY_ID --repo /path/to/repo --to /path/to/new-checkout --branch recovered/work
dogsled retire-preparation REQUEST_ID --host HOST --reason "Historical claim no longer has an owner."
```

Recovery refs stay local and do not expire.
Restore creates an independent checkout. It does not resume the original task, preparation, grant, or pane.
There is no separate snapshot-creation command.
Owner close and stopped-orphan close create snapshots through durable preservation operations.
Failed or unsupported preservation keeps the live checkout and reports its blocker.

Preparation dispositions validate the exact claim, persist a startup fence, then release only that claim.
Placement retains its host grant and saves its result before release.
`place --resume REQUEST_ID` replays the original journal without another grant, completed setup, or pane.

`retire-preparation` prohibits future dispatch for one historical request claim. It does not remove a checkout or settle a task.
A later `place --resume` of a placement with a retired preparation fails with `preparation_held`, dispatches nothing, and completes the host grant.
After acknowledgement, it reports unknown execution outcome and released ownership. Claims without request IDs are unsupported.
The separately authorized `--cleanup` override is CLI-only. MCP does not expose it.
A claim whose request has no owner item or custody record can only be retired with `--cleanup`, so its next command in `status` includes it.

Preparation, placement, agent dispatch, and jobs retain one immutable request creation time.
Missing, changed, unsupported, expired, or excessive future-dated validity refuses new execution.
A refusal does not release an unresolved preparation claim.
Owner-local completion times are write-once and require terminal evidence, not startup confirmation.

`status`, the board, and MCP show each retained resource, its owner, its reason, and an exact next command.
JSON also supplies `command_host` and `command_argv`.
Validity refusals, completion-time gaps, preservation blockers, and undelivered child events remain visible.
These reports do not change release decisions.

See [Agent lifecycle and recovery](docs/lifecycle.md) for command limits, custody, origin release certificates, and migration.

## Transfers

```sh
dogsled transfer send worker --files notes.md
dogsled transfer send worker --changes --include-worktree
dogsled transfer list
dogsled transfer show TRANSFER_ID
dogsled transfer apply TRANSFER_ID --check
dogsled transfer apply TRANSFER_ID
dogsled transfer drop TRANSFER_ID
```

A transfer stores files or changes for another agent and puts one notice in its inbox.
Nothing is applied until the recipient runs `apply`, which writes working files only.
See [Send files and changes to another agent](docs/transfer.md).

## Inbox

Every message to an agent goes through one inbox on the agent's host: a child's final reply, a blocked report, an admitted ticket, a launch failure, and a message from another agent.

```sh
dogsled send api-dups --message 'Also cover the empty case.'
dogsled send w9:p1 --host netcup --kind task --message-file note.md
dogsled inbox list
```

`send` resolves a name or pane on any host and writes the record there, over SSH for a peer. A target with no inbox reader fails at once, and the sender hears so; a record never waits where nothing reads it.
Records live in `inbox/<terminal>.json`, keyed by Herdr's terminal id, so a record follows the terminal and not a reused pane id.
A reader claims records with `inbox claim`, which is a lease. A claimed record is offered again with backoff until `inbox ack` marks it delivered. When the terminal is gone, the record fails and the sender's own inbox says so.

Readers:

- **Pi:** the extension watches its inbox file, injects each batch as one `dogsled` message (`steer` while the agent runs, a new turn when it is idle), and acknowledges it when Pi has written the message to the session.
- **Claude Code and Codex:** `dogsled hook inbox --harness claude|codex --event Stop|UserPromptSubmit`, registered by the plugin. The first hook run registers the reader. At `Stop`, records continue the turn as `{"decision":"block","reason":…}`; at `UserPromptSubmit`, they go beside the user's text as `additionalContext`. Records printed are acknowledged. At `Stop`, the same response also includes a new reminder about finished children with work to land. It prints nothing when neither is pending.

A hook runs only when its harness acts, so an idle Claude Code or Codex agent sees a record at its next prompt or stop. Pi has no such delay.

`inbox list --json` gives `{pane,terminal,received,sent,lines}`; `lines` is the display form the Pi panel shows.

### Backoff

One schedule is used for inbox leases, the sender's follow-up, peer reads, and launch retries: 10 seconds, doubling with jitter, capped at 5 minutes.
A host that cannot be read shows `retry in 40s` on the board. `dogsled retry HOST` reads it again now.

## Host service and status

Run `dogsled serve` on every host, as a launchd or systemd user service. Release archives include templates for both.
The measurement step uses no SSH. It reads CPU busy time, cores, memory, home disk space, Herdr agents, and Herdr panes.
When it has owned items or tickets, the service reads peers through the status cache and can launch admitted work through SSH.
Separate watchdog, admission, child-completion, inbox, and requested-cleanup workers keep slow actions independent from snapshot publication. Routine calls and lock waits have 30-second limits. Setup calls have a 10-minute limit.
An admission timeout records a failed ticket. The service continues publication and later actions.
It writes `~/.local/state/dogsled/host.json` through atomic replacement.
Each `probe.agent_panes` entry contains `pane`, `agent`, `state`, `name`, `transcript`, `transcript_modified`, `terminal_id`, `completion_seq`, `cwd`, the session's model and latest activity, and the worktree's branch, commits ahead, dirty state, and whether it landed.
Transcript paths come from Herdr path sessions. Exact Claude and Codex session IDs also resolve against their standard session directories.
Ambiguous, absent, or unreadable transcripts remain unstalled. Modification times use Unix milliseconds.
Each pane also has `stalled_since_ms` and `state_since_ms`. The latter records the start of the observed state.
The service stops with an error if a measurement fails. The last complete snapshot remains available.

On Linux, the smallest finite `memory.max` from the process cgroup through its ancestors governs memory.
The probe subtracts `inactive_file`, `active_file`, and `slab_reclaimable` from that scope's `memory.current`.
These [cgroup v2 counters](https://docs.kernel.org/admin-guide/cgroup-v2.html#memory-interface-files) estimate what the kernel can reclaim without swapping.
Without a finite limit, memory comes from `/proc/meminfo`: total minus `MemAvailable`.
With a finite limit, the probe measures both and reports the scope with less free memory.
On macOS, memory comes from `vm_stat` and `sysctl hw.memsize`, and `pressure_level` from `sysctl kern.memorystatus_vm_pressure_level` (1 normal, 2 warn, 4 critical).

CPU busy is the fraction of the last interval that the CPUs were not idle.
On Linux the probe records cumulative `/proc/stat` ticks (`cpu_ticks`); the service derives `busy` from the previous snapshot, so the first tick after start has no sample and admits nothing.
On macOS `busy` comes from a one-second `iostat -c 2 -w 1` window.
`load1` stays in the probe for display. It no longer takes part in admission.

Every tick appends one line to `~/.local/state/dogsled/samples.jsonl`: time, cores, busy, load1, memory, pressure level, disk, reservations, live agents, free cores, and the admission verdict. Lines older than seven days are dropped on append.

`status` reads the local snapshot and each enabled Herdr peer's snapshot.
Peer reads run in parallel through SSH and the configured `remote_command`.
A shared, locked cache permits at most one read per peer per ten seconds, including concurrent callers.
Status never probes peers itself.

`service: up` means a process holds the host's service lock. A free lock on a host that answers means `service: down`. A peer that SSH cannot read shows `unreachable: <category>` (for example `timeout` or `connection refused`, never the raw SSH text) instead, with the age of its last snapshot when one exists.
Status shows snapshot age separately, including when the service runs. Peers without the liveness field retain the 30-second age fallback during upgrades.
Admission still requires a snapshot no older than 30 seconds. Finished-child cleanup can use an older snapshot from a running service.
Close rechecks the live pane, the child's `done` mark, and the loss guard before it acts.
Each tick observes a shared checkout once. Independent checkout and shell-pane reads use at most one worker per available CPU.
The last peer measurement remains visible when available. Every discovered host stays in the output.
The JSON output contains `hosts`, with service state, reachability, sample time, probe, headroom, errors, and `retry_ms` while a peer read backs off.

```sh
dogsled machine list
dogsled machine rename ID LABEL
dogsled machine disable ID
dogsled machine reconnect ID   # a new tab, for SSH prompts
dogsled machine add user@host --label name
```

Hosts are Herdr's saved machines. `machine` runs the matching `herdr machine` command; `reconnect` and `add` run it in a new focused tab, so the user can answer SSH prompts.

Example tab-row output:

```text
local 11/12 ▲ · netcup 3/16 · momokaya-2 1/7
```

`▲` means not eligible, including a stale snapshot from a running service. `?` means the service is down or unavailable, or no snapshot exists.
A host without measurements prints `momokaya-2 ?`. A stale host keeps its last numbers, followed by ` ?`.
The numbers are busy cores over cores. A host without a CPU sample shows `load N/cores` instead.
`--brief` includes busy/cores, memory, disk, agent counts, and a hint to run `dogsled status`.
Fleets larger than five hosts share lines to preserve both the six-line limit and visibility of every host.
`--watch --interval N` changes the refresh interval. Its default is five seconds.

## Stalls and check-ins

A `working` or `unknown` agent stalls after ten minutes without a transcript change. Screen redraws do not reset this clock.
An agent without a readable transcript never stalls. Recovery clears its `$dogsled` sidebar token.
Status lists stalled panes. Brief status and prompt context include a stall count within six lines.

The owner's service checks every minute. It checks in only with `idle` or `done` owners, never `working` or `blocked` owners.
A check-in is a `check-in` record in the owner's inbox. An owner without an inbox reader gets none; a due check-in stays due until it has one.
A stall or a completed job makes a check-in due. Other open work gets a check-in after 30 minutes without a check-in or lifecycle event. A finished child's reply comes from the sweep, not a check-in.
Transcript writes alone do not postpone regular check-ins. Pending job-completion events survive item closure.
The note includes names, hosts, states, ages, transcript silence, and bounded recent activity.
Known Pi, Claude, and Codex transcripts supply the latest tool call or message. Unknown formats fall back to plain pane text.
Job notes use the last five log lines. All note content has terminal escape codes removed.
It asks the owner to wait, message a child with `dogsled send`, close it, or stop a job. Output in the note is untrusted data.
A stalled top-level pane gets one Herdr notification per stall episode.

Locked `watchdog.json` records events and last check-ins. `parents.json` identifies tracked children on their own host.
A normal service restart does not repeat a delivered check-in. The inbox lease carries delivery from there.
Notification attempts are recorded before delivery and never repeat within that stall; a crash can lose that notification.

For authorized live tests only, `DOGSLED_TEST_STALL_MS` overrides the ten-minute threshold with a positive millisecond value.
It does not shorten check-in cadence. Use private `DOGSLED_STATE` and stop the test service afterward.
Debug binaries also accept `DOGSLED_TEST_NOW_MS` for deterministic integration tests. Release binaries ignore this test clock.

## Cleanup

```sh
dogsled doctor --json
dogsled doctor --host netcup
dogsled prune worktrees jobs
dogsled prune --host netcup --yes panes
dogsled prune targets
dogsled prune --path .worktrees/fix-x
```

Doctor changes no candidates. It reports `worktrees`, `branches`, `workspaces`, `panes`, `jobs`, `targets`, `disk`, `processes`, and `repositories`.
Doctor lists linked worktrees on a branch and detached ones.
One loss rule in `apps/dogsled/src/loss.rs` governs worktrees, detached HEADs, branches, close, and board facts.
A checkout must have no unique tracked or untracked content. Ignored files do not count. A ref without a checkout skips this condition.
Deleted tracked files alone (` D` or `D `) lose nothing when the tip is held. Other changes still prevent removal.
Before removal, dogsled restores only those deleted paths from the held HEAD, including staged deletions. It then removes the checkout without force.
Every commit must be held by the default branch or remote-tracking refs. Each cleanup pass runs `git fetch --all --prune` before remote refs count.
A failed fetch produces a repository warning. Only the default branch counts for that repository. Deleted upstream branches receive no special treatment.
A branch is integrated when it is deleted, when it is an ancestor of Git's remote default branch (local `main` is the fallback), or when commits on that branch apply it.
The branch's commits split into consecutive runs, and each run needs one commit that applies it. Each run uses its net diff, including paths and before/after objects, rather than the union of paths from its commits. Merges from main and reverted edits therefore do not enlarge the whole branch's required path set. A candidate must change every net path. The exact three-way merge into its parent must reproduce its content on those paths.
One run is a merge, squash, or cherry-pick of the whole branch. Several runs are a stack: the branch holds an earlier branch's commits, and each branch landed as its own squash. Git alone decides this.
Each path merges on its own. An addition, deletion, or mode change on a path the base also changed differently is a conflict, and renames are not followed, so a doubtful run is not applied.
A tip also counts as integrated when a local or remote-tracking ref contains it and that ref is integrated. This proof names the containing ref. The search considers only containing refs and checks each directly, without recursive alias loops.
A squash-merged pull request can hold more than the branch, for example a lead's later commits. Its head branch is then usually deleted, so no ref holds the head that the squash applied.
When the portal's pull request check proves that a merged pull request's head contains the branch tip, `dogsled serve` keeps that head at `refs/dogsled/merged/<branch>`.
That ref is a containing ref like the others, so the branch is integrated when the squash applied that head. Deleting the branch deletes the ref.
Results use the remote-tracking branch, so `git fetch` keeps them current.
A local branch with no worktree is removable when it is integrated or every commit is on a remote branch. Other branches are report-only. The default branch is never a candidate. Prune deletes a branch with `git branch -D` after it rechecks the planned commit.
Prune and the sweep share the same holds: active panes or processes, the caller, an unreadable process table, and pending preparations or launches.
An unfinished launch holds its checkout before pane allocation completes, or while its attempted start has the matching agent. An empty shell from a final launch holds nothing.
An open agent item holds its checkout in prune and the sweep; `close` ends it and keeps the reply. Within `close`, a live owner holds the checkout until the default branch holds its work.
An agent without native `done` normally holds its checkout.
The sweep can close a clean stopped orphan after it proves that the custodian is gone.
Explicit `dogsled close` still requires the safety and loss checks. An idle shell, a done agent without an open item, and a workspace alone are not holds. The processes of an idle agent pane are not holds, but a background job that a shell started is. Foreign locks still prevent removal.
A dirty checkout whose commits are in the default branch gets a `landed_dirty` finding when no hold applies.
The finding includes the repository, checkout, branch or HEAD, dirty-path count, and up to ten paths. It is never removable.
Before it reads checkout changes, the loss rule requires the checkout's own `.git` and a matching Git top-level path.
A missing or mismatched identity refuses the check. It never counts as clean or inherits a parent checkout's dirt.
A registered worktree whose path is absent is a stale registration. Prune and the sweep remove the record only.
A planned worktree that something else removes before its removal runs is not a failure. When Git no longer lists it and its path is absent, the pass drops its registration and reports it as already removed. When Git no longer lists it but its path still exists, the removal is refused.
A worktree whose directory remains but that Git can no longer remove is an `unlinked` hold. This happens when Git does not list it (for example after `git worktree prune`), calls it prunable, or its `.git` file is gone.
Prune and the sweep never run `git worktree remove` on it, never delete it, and never fail on it. `close` refuses it before it closes or unlocks anything.
The hold names the reason and the path, for example `worktree unregistered by git; directory remains: <path>`. The owner checks the directory and moves or deletes it. The next pass then drops the registration as stale.
Prune and the sweep use one pane rule. Both keep the caller's pane and focused panes.
An empty shell closes when its job ended, its directory disappeared, its launch is final, or its agent item closed.
A final launch was refused, never attempted, or has an unknown outcome with no agent in its terminal. Cleanup preserves launch receipts and checks terminal ownership under the launch locks.
A shell without a Dogsled record closes after 15 minutes continuously at an empty prompt, based on service observations and a fresh check. Herdr reports no activity time, so a command that starts and ends between samples does not count.
A pane is an empty prompt only when its root process is a shell that waits there. A shell that runs a command, such as `sh -c "..."`, a shell that runs a script, and a shell with an unknown option all keep the pane. A report names the program of a running command, never its arguments.
An agent pane still needs more than 24 hours continuously idle or done and a `done` mark. An agent with open children stays open.
A workspace whose every pane is idle is one `workspaces` entry, and prune closes it whole. The caller's workspace stays, and so does a workspace that a worktree removal closes.
The service timer removes job output after more than 24 hours from `ended_ms`. The remaining log marker says `output expired`.
It removes conclusively terminal Job records and the remaining log marker after more than 30 days.
A stale owner item or unread result does not extend retention. Running, pending, and uncertain jobs stay.
Current readers report `output expired` for expired output, including deleted records with a retained job item.
Explicit `prune jobs` currently removes conclusively terminal records and output after more than 24 hours.
Alignment with the service record window remains pending.
The planned `result unavailable: expired or unknown` message is not yet released.
See [Retention](docs/lifecycle.md#retention) for the current rules and pending record expiry.
Disk usage above 90% lists the largest known Dogsled-owned paths.
A `targets` entry is build output: a directory with a `CACHEDIR.TAG` that starts with the cache-directory signature, directly under a main checkout or a linked worktree, such as Rust's `target/`.
It is removable when no Herdr workspace shows the checkout and no pane or process works in it. Work in a linked worktree inside the main checkout uses that worktree, not the main checkout.
Prune checks the tag again before removal. Doctor reports an untagged `target/`, but Dogsled never removes it as build output.
A worktree that the same plan removes takes its build output with it, so that output is not listed.
Processes above 100% CPU outside Herdr pane ancestry are report-only. Prune never kills processes or frees arbitrary disk paths.

Prune displays a plan and asks before removal. `--yes` skips that question, not safety checks.
`--path <checkout>` limits prune to one checkout. For a linked worktree, on a branch or detached, the plan has the worktree entry and its build output. For a main checkout, it has only the build output, because prune never removes a main checkout.
It selects from the repositories that doctor surveys, and the selected entries get the same holds and rechecks as a full prune. Class arguments still filter the selection. A path with no entry is an error. If doctor skips the checkout's repository (for example, because its lifecycle lock is busy), the error names the repository and the reason. On another host, give the absolute path on that host.
Each removal rechecks current state. Working or blocked panes, held worktrees, dirty worktrees, and local-only commits remain untouched.
Removal rechecks Git path, branch, HEAD, and repository against the approved plan. Any change stops removal. A changed repository, path, or branch is an identity change and a failure. A HEAD that moved because of a new commit is live work and a skip, on every check: the plan comparison, the removal recheck, and the branch-tip check.
Worktree removal is the same as `close`: `teardown`, the panes and workspace, unlock, `git worktree remove`, the branch when its commits are held, and the idle anchor. Dogsled checks that the worktree is gone afterwards.
Each entry is independent. A failed or refused entry does not stop the others.
A recheck can refuse an entry because its state changed after the plan: the worktree is now dirty, held, or not landed, the pane is now busy, or a new commit moved HEAD after the plan. Prune keeps that entry and reports it as `skipped:` with the reason. A skip is not a failure.
An identity change (repository, path, or branch), a missing entry, a command error, or unreadable evidence is a failure. Prune reports each failure, then exits with status 2.
`--json` returns `{results,skipped,failures}`. A result names the removed path and the closed panes. A failed `teardown` command's error includes its last lines of output.

Placement records repositories in `repositories.json`, independently of `worktrees.json`. Repository registrations survive the last worktree removal.
Doctor also discovers repositories from the caller, live pane directories, Herdr workspaces, and `cleanup.repositories`. It never scans the whole home directory.
An absent remembered repository produces a removable `repositories` entry. Prune and the sweep recheck absence under the registry locks, then remove only stale records.
Existing worktree records stay. Configured paths, discovered paths, unreadable paths, and dangling symlinks remain report-only. Doctor changes no registrations.

### The sweep in `serve`

The sweep closes finished children (see [Items and closing](#items-and-closing)), and a job closes its own tab. That closed loop ends most work.
The sweep catches what a broken loop leaves behind: a crashed owner or a killed process.
The Stop gate writes `sweep-request.json` and wakes the local service through `sweep.sock`. It never runs the survey inside the hook.
The service checks the durable request at startup, on notification, and on each publication iteration. No request means no survey.
The socket is optional. A bind failure produces a warning, and pending requests still reach the worker on the publication interval.
A Stop request failure produces a warning without preventing existing gate or inbox messages from reaching the agent.
Each requested pass builds the doctor plan in sweep scope. It applies only entries whose removal loses nothing:

- `panes` and `workspaces`: the shared pane rule above. A workspace closes whole only when every pane qualifies. Final launch panes close separately under their launch locks.
- `worktrees` and `branches`: the shared loss rule and holds described above. The sweep also needs ownership: it removes only the recorded checkout or branch of a child that has closed.
  A worktree that Dogsled did not record, such as a lead's own `git worktree add`, stays with the hold `not a recorded checkout or branch of a closed child; use dogsled prune`.
  Explicit `prune` has no ownership rule. It removes such a worktree when the removal loses nothing and no hold applies. Its commits are then on the default branch or a remote branch, so `git worktree add` recreates the checkout.
- `targets`: remove tagged build output from unused linked worktrees whose branches have landed, but only after 24 hours without a write. If free disk space is below the admission gate, remove tagged build output from every unused linked worktree without an age check.
- Stale repository and worktree registrations: remove only records whose paths are absent, with the same locked recheck as prune.
- Orphaned children: a child that called `done`, whose owner is gone, and whose checkout passes the shared loss rule. Close runs teardown and removes its workspace, checkout, and item.

The sweep runs the same checks as `close` and `prune`. It never closes the service's own pane or workspace, or a worktree that the service works in. It skips a worktree it cannot check, and a failure on one entry does not stop the others. An entry that its recheck refuses because live work changed it after the survey is a skip, not a failure: the pass lists it as `skipped:`, and the stop gate ignores it.
The service keeps seven days of completed passes in `sweeps.jsonl` and the latest pass in `sweep.json`.
Each history entry has a `ts_ms` timestamp; each new pass removes entries older than seven days.
The report includes start and finish times, removals, failures, repository warnings, landed-dirty findings, and `unlinked` holds.
`dogsled status` and `status --json` show the latest pass. Prompt context adds one summary line when that pass has errors or warnings.
The service also writes removals, failures, repository warnings, and holds to stderr.
Child completion and orphan checks remain independent of requested doctor cleanup.
An orphan that is dirty, unpushed, `working`, `blocked`, or on an unreachable host stays open. `dogsled status` lists each item once as `orphaned (unclaimed)`, `orphaned (claimed)`, or `unknown`. Check-ins no longer repeat orphan notices.
Prune also handles ended jobs and `targets`. Disk and process findings are report-only. Repository findings remain report-only except for absent remembered paths.

## Placement

Headroom is free cores, the smaller of the measured and the declared value:

```text
measured = cores × (1 − busy) − reservation_load × reservations
declared = cores − reservation_load × (active agents + reservations)
```

An active agent is a live agent that is not `idle`.
It holds its demand while it waits on its model, because its next build starts within minutes.
The measured value counts work that dogsled does not know about.

A host is eligible when all of these hold:

- a fresh service snapshot with a CPU sample;
- at least `disk_free_min_percent` free on the home filesystem;
- on macOS, memory pressure below critical;
- free memory of at least `memory_reserve_bytes × (reservations + 1)`;
- total memory of at least `memory_reserve_bytes × (active agents + reservations + 1)`;
- free cores of at least `free_core_fraction_min × cores`.

The host with most free cores wins. Ties use fewer live agents, then host id.
The reasons for each refusal appear in `status --json` under `headroom.reason`.
The thresholds come from the fleet measurements in `docs/research/2026-10-15-admission-metric.md`.
The selected host rechecks reservations under its own lock before it accepts the placement.

`place` writes a reservation with a default TTL of 90 seconds.
It returns the host id and label. JSON also includes the reservation id.
With `--branch`, it creates or reuses the branch's worktree on that host and returns its `path` and `pane_id` (see [Repository configuration](#repository-configuration)).
`place` does not start an agent. `run` and `agent` perform placement and launch together.

A reservation ends only at its TTL, which covers the time until the new agent appears in `herdr agent list`.
Until the TTL ends, the new agent counts twice: as its reservation and as an active agent.
Agent discovery and worktree failures do not end it early.

## Configuration

The optional host policy lives in `~/.config/dogsled/config.toml`.
`--config PATH` or `$DOGSLED_CONFIG` selects another file.
Unknown keys are errors.

```toml
free_core_fraction_min = 0.25
memory_reserve_bytes = 3221225472
disk_free_min_percent = 15
reservation_load = 1.0
reservation_ttl_ms = 90000
remote_command = ["mise", "x", "--", "dogsled"]

[cleanup]
repositories = []  # for example "~/src/app"; `~/` is the home directory

[update]  # see Updates
mode = "auto"
interval_minutes = 15
```

`dogsled serve` publishes every GitHub repository that your `gh` account can access, including forks.
Archived repositories are excluded. The catalogue refreshes at startup and at most once per hour.
A failed refresh retains the last good list and publishes the error.

```sh
dogsled repo list
dogsled repo list --json
```

The portal’s New picker searches repository names and descriptions, newest pushes first.
It receives catalogue updates through the existing portal stream, without another subscription or polling.
A successful hourly refresh clears the warning in the open picker without losing your draft or valid selection.
If the selected repository disappears, select a repository before sending. The picker never switches targets silently.
Portal snapshots use version 2; observation IPC remains version 1.
After a coordinated release rollout, restart `serve` and `web`, then reload existing portal tabs.
Older portal clients can report a decoding error until reloaded.
`GET /api/repos` and `repo list --json` return `{repos, error}` from the published catalogue.
Each repository contains `slug`, `description`, `pushed_at`, and `private`.
Without a publication, readers report that the catalogue is unavailable.
Repository registration and the `repo add` and `repo remove` commands no longer exist.

Host policy has no worktree hooks. A `[hooks]` table is an unknown key, so it is an error. Worktree setup and teardown belong to each repository.

### Quota snapshots

```toml
[quota]
management_url = "https://cliproxy-admin.tail10e7b9.ts.net"
```

The URL is an HTTPS origin, without a path or credentials. No management key belongs in configuration.
Only macOS collects quota, and only when this Keychain lookup succeeds:

```sh
security find-generic-password -s dogsled -a cliproxy-management -w
```

This command prints the key. Dogsled captures it internally and never logs it.
Create the generic-password item through Keychain Access, with service `dogsled` and account `cliproxy-management`.
The collector passes the key to curl through stdin, never command arguments or a file.
Linux hosts never read the key. A missing URL or unreadable Keychain item makes quota commands use the local cache.

```sh
dogsled quota
dogsled quota --json
dogsled quota --json --cached
dogsled quota --refresh
```

`--cached` reads only `$DOGSLED_STATE/quota.json`, even when it is older than 15 minutes.
Without `--cached`, the collector refreshes snapshots older than five minutes. `--refresh` forces collection.
The service also refreshes every five minutes. A shared lock prevents concurrent collection, and failed collection backs off.
Each successful collection pushes the snapshot to enabled Herdr peers over SSH. Failed pushes retry with backoff.
Peers need a dogsled version that supports quota storage. No management credential leaves the collector.

The version-1 contract contains `version`, `fetched_ms`, `source`, and `pools`.
`source` identifies the collector by hostname. Each row contains these fields:

- `pool`: the lowercase CLIProxy provider name, such as `claude`, `codex`, or a plugin provider. Consumers must accept any string.
- `account` and `window`: the account label and provider window name.
- `used_pct`: a number from 0 to 100.
- `resets_ms`: Unix milliseconds, or `null` when unavailable.
- `error`: a safe error description, or `null`.

Claude windows are `five_hour`, `seven_day`, `seven_day_opus`, and `seven_day_sonnet`.
Codex windows are `primary` and `secondary`.
Dogsled reads Claude and Codex through CLIProxy `api-call`. For every other enabled credential that CLIProxy marks `supports_quota`, it calls `POST /v0/management/quota/fetch` with the credential's `auth_index`. It needs no change for a new provider.
Each bucket becomes one row. The window is the bucket window. With more than one group, it is `<group>-<window>`, where the group is its lowercase `[a-z0-9_-]` display name.
`used_pct` is `(1 - remainingFraction) * 100`, limited to 0..100. `resets_ms` comes from `resetTime`.
Plugin account labels follow the same redaction as Claude and Codex labels. A failed fetch gives one error row with the window `quota`.
A failed account has error rows with zero usage and no reset time. Consumers must treat these rows as unknown, not available quota.
A pool is exhausted when every account has a window at 100% with a reset time in the future.
Human output shows each window, reset time, and snapshot age. No snapshot produces an empty version-1 snapshot with `fetched_ms: 0`.

The hidden `quota --store` command accepts one validated snapshot on stdin and writes it atomically.
Older pushed snapshots cannot replace newer snapshots. The SSH transport uses the same writer through `host quota-store`.

### Repository configuration

An optional `dogsled.toml` at the root of the repository's main checkout configures its worktrees. Without the file, the defaults apply.
Unknown keys are errors.

```toml
[worktree]
dir = ".worktrees"  # relative to the main checkout
setup = []          # run in a new worktree after creation, in order
teardown = []       # run in a worktree before removal, in order
```

Each command runs with `sh -c` in the worktree. `{main}` is the main checkout, `{path}` the worktree, and `{branch}` its branch (empty for a detached worktree).
Dogsled quotes each value as one shell word. Any other `{…}` is an error, so the command text cannot use braces for anything else.
Dogsled reads `dogsled.toml` from the main checkout, also for a worktree on an older branch.

With `--branch`, `place`, `agent`, and `run` use the branch's worktree on the selected host:

1. Dogsled refuses an invalid branch name, `--base` for a branch that exists, a branch checked out in the main checkout, and a worktree that has another lock. It needs a reachable Herdr server.
2. A branch that has a worktree reuses it without `setup`. Otherwise `git worktree add` makes `<dir>/<branch>` with each `/` as `-`. A new branch starts from `--base`, else the remote default branch's local name (else `main`).
   For each preparation with an `origin/<branch>` base, Dogsled fetches that branch before it resolves the base.
   If the fetch fails, Dogsled refuses preparation instead of using a cached ref.
3. The worktree is locked with the reason `agent:worktree`. The lock marks it as agent-owned, and `git worktree remove` refuses it until close or prune unlocks it.
4. `setup` runs in a new worktree. If a command fails, dogsled removes the new worktree and the branch it made, and placement fails. The reservation stays.
5. `herdr worktree open --no-focus` opens the worktree as a Herdr workspace linked to the repository. When the main checkout had no open workspace, Herdr opens one as the anchor, and dogsled records its id in the Git common directory as `agent-worktree-anchor`. A workspace that already showed the worktree may belong to a running child, so that is an error.

Before repository work, dogsled verifies the selected host's checkout against the caller's `git remote get-url origin`.
If the host has no checkout of the repository, dogsled clones it from the caller's origin into the same path relative to home first.
An existing path with a different origin, or a non-repository path, is an error. Dogsled does not overwrite it.
Clone errors identify the selected host and a safe cause. Dogsled does not show credential-bearing origins or command output.
Dogsled does not silently move the work elsewhere.

Remote preparation errors include a versioned `diagnostic` object in CLI JSON and MCP error results.
The object contains the operation, a stable cause code, validated context, and available status and request correlation.
Known causes include an unavailable base, an existing branch with `--base`, an occupied workspace, a checkout identity mismatch, and clone or setup failure.
Admission records, failed tickets, unit responses, and owner notifications retain the safe cause.
Unknown or malformed peer diagnostics state why Dogsled withheld the detail. Host-health summaries remain categorical.
After a fresh clone, dogsled checks mise configuration. If mise reports missing trust, dogsled trusts only that new checkout's configuration.
For peers, a checkout under the local home maps to the same relative path under the peer's home.
The peer reads its own host policy.
Checkouts outside the home keep their absolute path.
Hooks substitute `{branch}` and `{base}` literally, without interpreting placeholders inside their values.
When `--base` is absent, a word that is only `{base}` is omitted. Other placeholders produce an error that names them.
Prefer an argument list over shell interpolation.

The hook must print JSON with `pane_id`, `path`, or both. `workspace_id` is optional.
Progress text can precede a final JSON line.

State defaults to `$XDG_STATE_HOME/dogsled`, or `~/.local/state/dogsled`.
`$DOGSLED_STATE` selects a complete state-directory path.
Host snapshots use `host.json`. New placement reservations use `placements.json`.
Jobs use `jobs/`. Owner items and FIFO tickets use `state.db`.
The state directory must use a local disk.
Its full path must stay under about 500 bytes because of SQLite's path limit.
The removed lead ledger and event log are not read or migrated.

## Prompt context and integrations

`dogsled hook context --harness claude|codex|pi` leads with your own children and jobs, then shows the fleet totals from `status --brief`.
The owner summary separates retained results, attention, active work, and queued work.
The `Ready to merge:` line names retained branches that await integration.
Claude Code and Codex register `SessionStart` and `UserPromptSubmit` context hooks, and `UserPromptSubmit` and `Stop` inbox hooks (see [Inbox](#inbox)), in `packages/pi-dogsled/plugins/dogsled`.
Each registration supplies `--event`. The default context event is `UserPromptSubmit`.
The CLI never reads stdin. Claude Code and Codex receive `hookSpecificOutput` JSON with `hookEventName` and `additionalContext`.
Pi receives plain text through its `before_agent_start` extension. All three use the same snapshot reader and formatter.

Before an orchestrator stops, the stop gate checks its own children with retained results or unfinished work.
Pi calls `dogsled hook gate` from `agent_before_settle` on every completed stop, which also requests a cleanup pass. A reminder is added as a visible message that continues the run.
Claude Code and Codex include the reminder in their existing `Stop` inbox response.
The reminder requests a review, a commit from dirty children, and integration. It says that closing a child keeps its branch: the owner lands each branch or drops it with `dogsled drop <id>`.
It never commits, merges, closes, or discards work itself. Clean readers and working children do not trigger it.

The gate reports failures, `unlinked` holds, and landed-dirty findings from the latest completed pass, without waiting for the requested pass.
A finding reaches only the agent that created its work. That agent owns an open item whose pane holds the worktree or pane, or its launch record started a child in the worktree.
An agent that created nothing there hears nothing, whether Dogsled launched it or not. A research agent in the same repository gets no cleanup message.
Host-level failures and repository warnings have no creator. They stay in `dogsled status` and `status --brief` and reach no agent.
Prompt context shows the same owner-scoped counts. Successful removals remain in status and the journal; they do not continue an agent turn.
The message asks the owner to read and preserve wanted changes, or obtain user approval before discarding abandoned work.
It forbids forced worktree removal, `git clean`, and `rm -rf` on the checkout.
Cleanup reminders use separate, once-per-set histories in `gate.json`, so an unchanged warning cannot cause a continuation loop.

The gate records each set of child item IDs, commit counts, and dirty states in `gate.json`.
It continues once per distinct set, across process restarts. Row order and idle/done transitions do not cause another reminder.
New states can trigger another reminder. Closing all owner items clears the history.
Pi skips the gate on errors, aborts, and boundaries that already request continuation.
This is a bounded reminder, not a permanent prohibition on stopping.

Without `HERDR_ENV`, service snapshots, or a usable binary, the hooks add nothing.
A hook has a five-second command budget. Hook failures exit successfully without output.
Plugin commands end with `|| true`. Pi also leaves the prompt unchanged if the binary fails.

### Tools

`dogsled mcp` serves the dogsled commands as MCP tools over stdio: `status`, `spawn`, `run`, `send`, `inbox`, `read`, `close`, `drop`, `end_turn`, `decide`, `stop`, `cancel`, and `place`.
After an update, the next tool call uses the new build without reconnecting the harness.
Tools share the CLI action code. `spawn` and `run` return the request ID as `id`, plus a ticket when queued.
On the issuing host, use either address with `read`, `send`, `transfer_send`, `close`, `drop`, and `cancel`. No `host` argument is necessary.
Each command still requires the correct target type and state. For example, `send` requires an open agent, and `drop` requires a closed child with a retained branch.
Dogsled sends by ID or ticket only to the terminal that the execution host recorded for the launch.

For [todo units](docs/todo-workflows.md), `scope.repositoryId` is optional. Pi-todo derives it from the checkout origin if you omit it.
If a repeat `spawn` refuses a placement change for the same revision, follow the earlier request's state:

- Queued: `cancel` the named ticket, then call `todo update` and `spawn`.
- Running: `send` to the named child or `close` it.
- Ended: Call `todo update` for a new revision, then call `spawn`.
The service owns startup confirmation outside the MCP call budget. `dogsled agent` still starts synchronously under `--max`.
Startup errors include recent pane output in the launch record and ticket when the pane read succeeds.
A failed pane read preserves the original error. Native refusals and unknown startup outcomes keep their existing recovery rules.
`run` and `place` return the item or queued ticket without waiting for capacity.
Their worktree preparation has the 10-minute setup limit, as `close` and `lead` have, because setup can take minutes.
The bundled Pi and Codex configs wait 660 seconds for these tools.
The caller is the harness's `HERDR_PANE_ID`. Pi registers the server from its extension (tools `mcp__dogsled__*`); Claude Code reads `packages/pi-dogsled/plugins/dogsled/.mcp.json`; Codex reads `packages/pi-dogsled/plugins/dogsled/codex-mcp.json`, which forwards the Herdr and `DOGSLED_*` variables.

### Pi

The extension adds host status before each prompt, registers the tools, and draws:

- **The right-side board** shows cached quotas, agents, jobs, and todos when `HERDR_ENV=1` and `HERDR_SOCKET_PATH` accepts a connection. Pi opens or reuses the tab’s board, docked at the left edge beside Herdr’s own sidebar at 38 cells, and sets no above-editor widget. Without Herdr, the existing widget shows host meters, the current task, and work groups. Agent/job data refreshes every ten seconds. Compatible pi-todo snapshots update immediately in the widget.
- **Alt+W or `/work`** opens or reuses the Herdr split. Without Herdr, it expands or collapses the widget in place, without a popup or editor replacement. Alt+J/K moves selection, Alt+] changes views, and Alt+I shows inline details. Typing stays in the editor. Alt+S stops jobs, Alt+C cancels queued work, and Alt+M sends agent messages. Stop and cancel require confirmation. Completed job history starts collapsed.
- **`/dogsled`**, the control panel, with four tabs: Status (hosts with their retry state, then your rows; Enter on a host reads it again now), Hosts (reconnect, rename, enable, disable, add), Profiles (Enter edits `prompt.md`), and Inbox. The widget steps aside while the panel is open.
- **The inbox reader** and a renderer that shows each record's kind, sender, and text, folded past twelve lines.
- **`/restart [message]`** restarts this Pi in its pane on the same session, as `dogsled restart` does. Pi quits when its current turn ends and starts again; the message starts its next turn.

Without `HERDR_PANE_ID`, the extension starts no Dogsled polling or jobs. The shared display can still show todos and reports Dogsled unavailable. `$DOGSLED_BIN` selects the binary.

Todos follow the active Pi session branch. Agents and jobs follow the calling Herdr owner pane, including after a Pi session change. `/todos` and Alt+T open the Todos view when compatible pi-todo is active. `/todos list` remains a plain readout. The [display contract](docs/pi-work.md) keeps task state and reminders in pi-todo. Dogsled retains execution, logs, cancellation, and completion delivery.

The Jobs view joins retained records to the current owner's ledger by host and job ID. It does not show unrelated fleet jobs. Job inspection uses `dogsled read` for a bounded log tail and shows the `dogsled logs` command for full output. Expired records and unavailable hosts produce explicit errors. The panel never starts a new process manager, edits todos, or writes into an agent terminal.

The Herdr plugin docks the sidebar at the left edge of the tab, 38 cells wide. Its `toggle` action closes or reopens it:

```sh
dogsled board --open                     # open or reuse the caller’s docked sidebar (`--toggle` closes it)
dogsled sidebar --owner "$HERDR_PANE_ID" # run the app in this terminal
herdr plugin pane open --plugin dogsled --entrypoint sidebar --direction right --no-focus
```

`dogsled sidebar` is a ratatui app with three framed panels, top to bottom:

- **Hosts**: one card per host (local first, then config order). Line 1 is the label, `busy/cores`, and the `status --line` marker (`▲` without headroom, `?` unreachable). Line 2 is an eight-cell memory meter and free disk. Colours use the admission thresholds: memory turns yellow within 10% of the reserve and red past it; disk turns yellow below twice `disk_free_min_percent` and red below it. An unreachable host shows `?` and `no reply 2m` (the age of its last snapshot); its cards below stay, dimmed. Hosts folds to one line per host with `space`, and by itself when the pane is short.
- **Agents & Jobs**: three-line cards with a state pill.
- **Todos**: the owner's pi-todo v3 `display.sections` as progress, NOW, NEXT, and a fold for done and dropped.

It reads only cached state: the service snapshots, the peer caches, and the todo files. It never probes a host. `tab` cycles Hosts, Agents & Jobs, Todos; `space` collapses; `⏎` focuses; `m` opens a menu; the mouse clicks, double-clicks, and scrolls. Colours come from the `[theme]` in Herdr’s `config.toml` (`catppuccin`, `catppuccin-latte`, `[theme.custom]` overrides; other names use the terminal’s ANSI palette).

Pi atomically writes `{session, branch, revision, current, pane, sections}` (protocol v3) to `todo-lines/<pane-hash>.json` in Dogsled’s state directory.
The service reads files for live agent panes into `todo-sections.json`. Peers expose them through `dogsled host todos --json`. Missing presentations show as unavailable.
Session shutdown and provider release remove the pane’s publication. `/dogsled` remains the interactive control panel in both display modes.

Herdr 0.9.5 creates a new pane on every plugin open. Dogsled keeps a small `boards/<tab-hash>.json` registry keyed by Herdr tab ID.
It stores the board pane and terminal IDs, verifies them against live panes before reuse, and removes a stale entry before opening another split.
All three harness packages share `packages/pi-dogsled/plugins/dogsled/skills/dogsled/SKILL.md`. It describes delegation, jobs, messages, and the queue.

## Build and development

The shell does not activate Proto, so a bare `moon`, `pnpm`, or `node` does not use the version that `.prototools` pins. Run a pinned tool with `proto run <tool> -- <arguments>`. Every `moon run` and `moon ci` in this README means `proto run moon -- run` and `proto run moon -- ci`. Run any other command that needs the pinned tools with `proto exec --tools-from-config -- <command>`.

The binary embeds the shell in `apps/web` for both listeners. Build the shell before you run Cargo.
`workspace:portal-bundles` runs `web:build`, which writes `target/dx/dogsled-web/release/web/public`.
The shell's packages install from GitHub Packages, so pnpm needs a GitHub token that can read packages.
Build distributed bundles without service URL overrides. The shell uses the origin of the page.

```sh
proto run pnpm -- install --frozen-lockfile
proto run moon -- run workspace:portal-bundles
cargo build --release --locked
```

If the shell output lacks `index.html`, the binary build fails and names the missing file.
The dist plan job `build-portal-bundles` builds the shell once. Each binary build downloads `portal-shell-bundle`.

Proto and moon own the development tooling. `proto install` installs the versions in `.prototools`, and `moon run` runs the checks:

```sh
proto install
proto run moon -- run :fmt-check :lint :test :typecheck :test-shim
```

Clippy runs without the bundle. The `test` task builds the bundle because the asset tests serve its files.

The executable is `target/release/dogsled`.
Release archives include the binary and three service templates from `plugin/services/`: `dogsled.service`, `dev.dogsled.plist`, and `dev.dogsled.web.plist`.
Harness installers read their manifests and skill from Git, not the binary archive.
The first two templates run `dogsled serve`. The web template runs `dogsled web`.
All three run `~/.local/bin/dogsled`, the installer's path. They start the process again after every exit, and they log to the dogsled state directory.
Copy the systemd unit to `~/.config/systemd/user/`. Systemd creates the state directory through `StateDirectory`.
For launchd, replace `@HOME@` with the absolute, XML-escaped home path, create `~/.local/state/dogsled`, and load the agent from `~/Library/LaunchAgents/`.
The service runs git, Herdr, and the harness CLIs. Make sure that their directories are on the service's `PATH`.
If the binary is at a different path, change the executable path in the template.

The pre-commit hook runs `moon run :#precommit --affected --status staged`: Rust and oxfmt format checks, the ast-grep policy, oxlint, SwiftLint, and the Swift duplicate check. It builds no Rust, so Clippy and the Rust tests run in CI and in `moon run :check`, not at commit.
CLI behavior tests use private state and fake Herdr/SSH executables. Time-sensitive unit tests inject timestamps.
See [the design](docs/design.md) for watchdog delivery guarantees and cleanup scope.

## Template projects

Dogsled is a Copier project of [momokaya-template](https://github.com/oisin-ee/momokaya-template) (`.copier-answers.yml` records the version and the answers). The template supplies the projects below, including the shell that the `dogsled` binary serves.

| Project | Path | Contents |
| --- | --- | --- |
| `core` | `crates/dogsled-core` | Crux core: application state and the authenticated API request |
| `contract` | `crates/dogsled-contract` | API types that the core and the API share |
| `web` | `apps/web` | Dioxus 0.8 web shell |
| `ios` | `apps/ios` | SwiftUI shell (macOS only) |
| `android` | `apps/android` | Android Compose shell |
| `brand` | `brand` | Brand tokens for every shell |

The template's root tasks belong to the root project `workspace`. `dogsled:<task>` names the same project. Configure GitHub Packages authentication in `~/.npmrc` with `read:packages` access before `pnpm install`: the project `.npmrc` maps `@oisin-ee` to GitHub Packages, and the template's tools come from there. The Pi packages still publish to npmjs (`publishConfig.registry`).

Start the development stack:

```sh
proto run moon -- run workspace:bootstrap
proto run moon -- run dev
```

The stack runs a private Herdr server, `dogsled serve` and `dogsled web`. It does not need Docker.
Open the loopback address that `dogsled web` prints to use the embedded portal with live data.
Portless serves the separate hot-reload screen without a connection to the portal API.

The stack uses a private HOME, Herdr socket and ledger. It does not use the operator’s Herdr, SSH agent or Dogsled state.
Press Ctrl-C to stop the processes and remove their private files.

See [AGENTS.md](AGENTS.md) for workspace checks and [brand/README.md](brand/README.md) for the brand guide.
