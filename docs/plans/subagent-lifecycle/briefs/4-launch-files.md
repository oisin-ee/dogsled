# Brief: local files reach a peer job or child at launch (step 4)

Plan: `docs/plans/subagent-lifecycle/PLAN.md`, step 4. Step 2 is merged (`8967aa2a`). Line numbers are at that commit.

**Outcome.** `run` and the plain `spawn` accept `files`, a list of local paths. Dogsled stores the files on the execution host before the job command or the first prompt starts. A job gets the environment variable `DOGSLED_FILES` with their directory. A child gets the directory in its task file. A lead stops using `scp` to get a script or a patch to a peer.

**Cause.** A transfer needs a live agent with an inbox reader. It cannot go to a job, and nothing can go with a launch. The `transfer_send` tool description says "another agent on this host" (`apps/dogsled/src/mcp.rs`, the `transfer_send` tool), but `apps/dogsled/src/transfer/peer.rs` delivers to peers. In 30 days, leads ran 735 `scp` commands and 3 `transfer_send` calls.

**Design.**

1. **At the call.** `run` and the plain `spawn` (the `LegacySpawn` arguments) take `files: [path]`. The CLI commands `run` and `agent` take a repeatable `--file`. After `runtime::request` makes the request (`apps/dogsled/src/runtime.rs`, line 147), and before `start` or `start_queued`, store the files under the request ID. Use the existing attachment rules:
   - `transfer::delivery::attach` (`apps/dogsled/src/transfer/delivery.rs`, line 126) refuses a symlink, a directory, a path inside `.git`, and a repeated name.
   - `MAX_ATTACHMENT_BYTES` (line 17) is the 10 MiB limit for each file.
   - Check the size from the file metadata before you copy anything. An 11 MiB file is refused, and nothing is written.
   - A refused file refuses the whole call. No ticket is made.
2. **Where.** Put the stored files in `<state>/launches/<request id>.files/`, next to the launch records, with a manifest that holds the name, the size, and the SHA-256 of each file. A request with no `files` makes no directory. Launch retention removes a launch's records in `remove_family` (`apps/dogsled/src/launch.rs`, line 1322). It checks `<id>.sessions` and the payloads `task.md`, `contract.md`, and `unit.json`. Add `<id>.files` there, with the same refusal of a symlink or an unexpected file type.
3. **Local launch.** The files are already on the execution host. The launch uses the stored directory.
4. **Peer launch.** In `work::finish` (`apps/dogsled/src/work.rs`, line 3043), before the remote `launch` command:
   - Send the stored files with a new host command `launch-files-put --request <id> --input -`.
   - Build the envelope with the transfer envelope code: `pack`, `checked`, and the digest check in `apps/dogsled/src/transfer/peer.rs` (lines 101 and 202). Make those functions `pub(crate)` or move a shared part into a new function. Do not change `TRANSFER_VERSION` or the `transfer-put` envelope.
   - The peer stores the files in its own `<state>/launches/<id>.files/` and checks each digest.
   - The same envelope again returns the same reply and writes nothing new. Another envelope for the same request ID is a conflict.
   - An older peer rejects the unknown subcommand. Then the launch fails before the `launch` command runs, with an error that says the peer runs an older dogsled. Nothing is written on the peer.
5. **The variable.**
   - A job: add `DOGSLED_FILES=<dir>` to the job command line in `work.rs` (line 1919, next to `DOGSLED_STATE`).
   - An agent: add one line at the end of the task text before `work::Files::write` (`apps/dogsled/src/work.rs`, line 2381) writes it: `Input files: <dir>`. Do not change the `agent start` arguments or `agent_args`.
   - Only a request with files sets the variable or the line.
6. **`transfer_send`.** Correct its description. It reaches an agent on any host, and it takes the ID from step 2.

**Rules.**

- A launch still copies no commits and no uncommitted work. `transfer_send --changes` and an explicit apply stay the only way for changes.
- Do not add a field to `work::Request`, `work::Launch`, `work::Ticket`, or `items::Item`. They are stored in tables and built in many files. The request ID is the only key.
- Do not add a store revision or a table.
- A launch retry sends the same envelope again, and the peer replies the same.
- The unit spawn (`spawn {unit}` through the Pi bridge) is not part of this step. Step 5 adds `files` to it.

**Owned paths.**

- `apps/dogsled/src/launch_files.rs` (new), and its `mod` line and the `launch-files-put` dispatch in `apps/dogsled/src/main.rs`.
- `apps/dogsled/src/cli.rs`: the new `HostCommand` variant, and `--file` on `run` and `agent`.
- `apps/dogsled/src/mcp.rs`: `RunArgs`, `LegacySpawn`, and the descriptions of `run`, `spawn`, and `transfer_send`.
- `apps/dogsled/src/runtime.rs`: the calls of `request` from `run`, `spawn`, and the CLI.
- `apps/dogsled/src/work.rs`: `finish`, the job command line, and the caller of `Files::write` only.
- `apps/dogsled/src/launch.rs`: `remove_family` only.
- `apps/dogsled/src/transfer/delivery.rs` and `apps/dogsled/src/transfer/peer.rs`: visibility, and shared functions only.
- `apps/dogsled/tests/cli/launch_files.rs` (new), and its `mod` lines in `apps/dogsled/tests/cli.rs`.
- `README.md`, `docs/transfer.md`, and `commands.md` under `packages/pi-dogsled/plugins/dogsled/skills/dogsled/references/`.

Do not change `apps/dogsled/src/unit_request.rs`, `inbox.rs`, `items.rs`, `store.rs`, `tables.rs`, `packages/pi-dogsled/pi/`, or `portal-types/`. If a type change forces an edit outside these paths, stop and send me the file and line before you make it.

**Tests.** Write them in `apps/dogsled/tests/cli/launch_files.rs` with the rig.

- For a peer, use the fake `ssh` script and the peer state of `peer_transfer_by_id_refuses_a_replacement_without_storing_files` (`apps/dogsled/tests/cli/address.rs`).
- For admission, use the CPU sample and the `serve --once` of `mcp_spawn_with_capacity_hands_startup_to_the_service` (`apps/dogsled/tests/cli/mcp.rs`, line 630). A rig without a CPU sample never admits.

1. A `run` with one file on a peer: the peer stores the file before the `launch` command, and the job command line has `DOGSLED_FILES`.
2. A `spawn` with one file on the local host: the file and the task-file line exist before `agent start`.
3. An 11 MiB file is refused, with no ticket and no directory.
4. A peer that rejects `launch-files-put` fails the launch before the `launch` command, and nothing is stored on the peer.
5. The same envelope twice gives the same reply, and another envelope for the same request ID is a conflict.
6. Launch retention removes `<id>.files` with the other records of the launch.

**Checks.** Do not run `cargo test`, `:web-build`, `workspace:portal-bundles`, or the binary. Commit through the intact pre-commit hook. Its `cargo clippy --all-targets` compiles the tests without the portal bundles. In your reply, list the tests by name and state that they were compiled but not run. I run `cargo test --locked -p dogsled --test cli launch_files::` and the tests of the changed modules at your head.

**Finish.** Close your unit with `todo` op `done` and its unit ID. Then call the `end_turn` tool with kind `done` and your final reply as its message. A text reply does not finish the handoff.

**Base.** `origin/main` at the commit that contains this brief.
