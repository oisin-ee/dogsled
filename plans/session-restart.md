# Restart an agent session

Status: approved by the owner on 2026-12-11 with every recommended answer. R1 is in progress.

Decisions:

- Outside sessions: restart those whose start command has only flags the session keeps. Refuse others and name the flags.
- Entry points: all four (portal, CLI, MCP, Pi `/restart`).
- Mid-turn: restart when the turn ends.

## Goal

1. One action ends a Pi agent and starts it again in the same Herdr pane, on the same session file.
2. The conversation, the session name, the model, and the thinking level stay as they were.
3. A restart never interrupts a turn, never drops an inbox message, and never orphans the agent's children.
4. A failed relaunch is visible, keeps its cause, and can be retried with the same action.

Typical uses: load an updated Pi, Pi package, MCP server, or Dogsled release. Recover a session whose extensions are stuck.

## Evidence

Checked on 2026-12-11 at Dogsled `10411b37` (`v0.56.1`), Pi 1.7.0, Herdr 0.9.5.

| Finding | Evidence |
| Pi has a graceful shutdown for extensions. In interactive mode it waits until the agent is idle, after queued steering and follow-up messages. It emits `session_shutdown`. | Pi `docs/extensions.md` "ctx.shutdown()" |
| Pi's own resume command is `pi --session <id>`, plus `--agent-dir` and `--session-dir` when they are not the default, plus the restriction and resource flags as typed. The session keeps its model, thinking level, and name. | Pi `docs/terminal-setup.md` "Program resume" |
| `herdr agent start` starts an agent in an existing pane at its shell prompt. Success means the agent is detected in the same terminal and is ready. | `herdr agent start --help` |
| Probe: Pi in a test pane quit to its shell. The pane kept its terminal ID. `herdr agent start probe --kind pi --pane <p> -- --session <file>` started Pi on the same file. Herdr reported the same `agent_session` path, and the old messages showed. | Probe in pane `w2MM:pAQ`, closed after the probe |
| Herdr reports each Pi pane's session file and the argv of its foreground process. | `herdr agent get`, `herdr pane process-info` |
| A lead starts as `pi --name <n> [--model m] [--thinking t]`. The session keeps all three. | `apps/dogsled/src/leads.rs` `launch` |
| A child starts with its name, its profile's model, thinking, prompt files and `pi_args`, the contract as `--append-system-prompt`, its unit seed flags, and the task as `@file`. | `apps/dogsled/src/work.rs` `agent_argv`, `apps/dogsled/src/profiles.rs` `pi_flags` |
| A resumed unit worker does not need its seed flag. It reads the import from the session. | `packages/pi-dogsled/pi/unit-worker.ts` `imported` |
| Inbox records belong to the terminal, not the process. They wait while Pi is down. | `apps/dogsled/src/inbox.rs` module comment |
| A unit stops only when its pane is gone or its terminal changed. A restart changes neither. | `apps/dogsled/src/launch/recovery.rs` `lost_pane` |
| When the custodian pane runs no agent, custody reads the session as ended, and the child becomes an orphan. The sweep can close a stopped orphan. | `apps/dogsled/src/custody.rs` `evidence`, `classify`; `docs/lifecycle.md` "Stopped agents and orphans" |
| Serve already sends requests to a live Pi session and checks the session file and ID. Model changes use it. | `apps/dogsled/src/observation/settings.rs`, `packages/pi-dogsled/pi/settings.ts` |
| The owner kept native resume for Claude and Codex out of earlier work. The local Herdr lists only Pi agents and Dogsled jobs. | `docs/plans/subagent-lifecycle/PLAN.md` "Kept out"; `herdr agent list` |

## Design

### Scope

Restart is for Pi agents in Herdr that load the Dogsled Pi extension. Dogsled refuses Claude, Codex, and other harnesses, and names the harness.

### Who can restart whom

- The owner can restart any agent: from the portal, or with `dogsled restart` outside an agent pane.
- An agent can restart itself, or a child in its custody.
- Each restart runs on the agent's host. A remote target goes to its host's service, as `close` does.

### The restart operation

The agent's host keeps one durable operation for each restart, in a new host store table (an additive revision).
The operation records the pane, the terminal ID, the session file and ID, the agent name, the resume argv, the requester, and an optional message.
`serve` drives the operation. After a `serve` restart, it continues each open operation from its saved phase.

1. **Requested.** Dogsled checks the pane, the terminal, the harness, and the session file. It computes the resume argv. A second request for the same pane returns the open operation.
2. **Quitting.** Serve asks the session's Pi extension to quit, over the existing serve-to-Pi request stream. The extension checks the session file and ID, answers, and calls `ctx.shutdown()`. Pi quits when the current turn ends. If no extension answers, the restart fails and Pi keeps running.
3. **Exited.** Serve sees that the pane runs no agent, its shell is at its prompt, and the terminal ID did not change.
4. **Starting.** Serve runs `herdr agent start <name> --kind pi --pane <pane> -- <resume argv>`, with the existing busy-shell retry.
5. **Done.** Herdr reports Pi in the same terminal on the same session file. Dogsled puts the optional message in the agent's inbox and reports the result to the requester's inbox.

The operation ends as **abandoned** when the pane closes or its terminal changes, or when another session starts in the pane.
It ends as **failed** when Pi does not start. The failure keeps Pi's startup output and the exact resume command.
A new restart of the same pane retries the relaunch from the failed operation, so the owner can fix the cause and press Restart again.

### The resume argv

The session already keeps the name, the model, the thinking level, and the first prompt. The resume argv never repeats them.

| Agent | Resume argv |
| Lead started by Dogsled | `--session <file>` |
| Child started by Dogsled | `--session <file>`, the profile's prompt files and `pi_args`, and `--append-system-prompt <contract>` |
| Pi session that Dogsled did not start | See question `outside-sessions` |

`work::resume_argv` sits beside `agent_argv` and uses the same inputs, so launch and resume cannot drift apart.

### The children of a restarting agent

While an operation is open, custody reads the restarting pane's saved session as running.
The sweep then sees the children as owned, not orphaned. A failed or abandoned operation releases this hold.

### Entry points

- Portal: **Restart session** in the agent header, beside **Interrupt** and **Close session**. While the operation is open, the header shows "Restarts after this turn". A failure shows its cause and the resume command.
- CLI: `dogsled restart [AGENT] [--host HOST] [--message TEXT]`. Without `AGENT`, it restarts the caller's own pane.
- MCP: `restart {target?, host?, message?}`. Without a target, the caller restarts itself. The tool result tells the agent to end its turn.
- Pi: `/restart` in the Pi editor runs `dogsled restart` for its own pane.

### Out of scope

- Claude, Codex, and other harnesses.
- An immediate restart that interrupts a turn. The owner can press **Interrupt** first.
- A cancel action. Pi has no way to withdraw a requested shutdown.
- A restart into a different pane or host.

## Units

Each unit is one PR. R2 starts after R1 merges.

### R1. Restart operation, CLI, MCP, and Pi extension

- Owns: a new `apps/dogsled/src/restart.rs` and its table; `work::resume_argv`; the custody hold in `custody::evidence`; the `restart` CLI command and MCP tool; peer forwarding; the quit request in `packages/pi-dogsled/pi/settings.ts` or a sibling; the `/restart` command; `docs/lifecycle.md` "Restart a session"; the README command list.
- Tests: `resume_argv` for a lead, a profiled child, and a unit child; the custody hold; the start-flag rule for outside sessions.
- Acceptance on a real Herdr host, with disposable sessions:
  1. A lead with children restarts with `dogsled restart`. The same pane and terminal run Pi on the same session file. The conversation shows. `dogsled status` shows no orphan.
  2. A `scout` child restarts with its tool restriction and contract. `herdr pane process-info` shows the argv.
  3. An agent restarts itself through MCP with a message. After the restart, the message starts a turn.
  4. A relaunch fails. The operation keeps the startup output. A second `dogsled restart` succeeds after the cause is fixed.
  5. `serve` restarts while the operation is in **Quitting**. The operation still finishes.

### R2. Portal action

- Owns: `RestartAgent` in `crates/dogsled-contract`; `Action::Restart` in `crates/dogsled-core/src/app/thread/actions.rs`; the menu item in `apps/web/src/menus.rs`; `POST /api/agents/{host}/{pane}/restart` and its machine action in `apps/dogsled/src/web/agents.rs`.
- Acceptance: in the local dev stack, restart a local and a remote agent from the portal. Watch the pending state and the result.
- As built:
  - The pane's host publishes its open and failed restarts in the `restarts` extension of its `host` domain. The portal reads them as `AgentView.restart`, because `PortalSnapshot` denies unknown fields and `AgentView` does not.
  - A failed restart keeps its pane listed as `stopped`, so the owner can read the cause and retry.
  - A refusal is a typed 409 `RestartRefused`.
  - The model and effort picker reads Pi's settings again when serve stamps a new publication. Before this, it stayed hidden after a restart.
  - Acceptance ran on a disposable two-host rig (netcup and momokaya-2), because the dev stack has no peer.

## Questions

```question
{"id": "outside-sessions", "type": "single", "question": "Which Pi sessions that Dogsled did not start can restart?", "options": ["Those whose start command has only flags the session keeps (name, model, provider, thinking, session selection, first prompt). Refuse others and name the flags.", "None. Restart only leads and children that Dogsled started."], "recommended": "Those whose start command has only flags the session keeps (name, model, provider, thinking, session selection, first prompt). Refuse others and name the flags."}
```

```question
{"id": "entry-points", "type": "multi", "question": "Which entry points do you want?", "options": ["Portal: Restart session", "CLI: dogsled restart", "MCP: restart tool (self and own children)", "Pi: /restart command"], "recommended": ["Portal: Restart session", "CLI: dogsled restart", "MCP: restart tool (self and own children)", "Pi: /restart command"]}
```

```question
{"id": "mid-turn", "type": "single", "question": "What happens when the agent is in a turn?", "options": ["Restart when the turn ends", "Interrupt the turn and restart now"], "recommended": "Restart when the turn ends"}
```
