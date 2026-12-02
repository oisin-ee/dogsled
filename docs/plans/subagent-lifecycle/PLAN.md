# One child reference for Dogsled subagents

**Proposal for review · 2 December 2026.** Keep Dogsled in charge of placement, execution, custody, and Git safety. Give the lead one reference it can use from queue admission through result inspection. Start with the existing CLI and MCP tools. No new scheduler, portal layout, or fleet service.

## What the lead gets

A lead on the Mac asks a worker to investigate a failure. Dogsled selects a Linux host. The lead sends a failing input and a correction without discovering the hostname, pane, or remote checkout. The worker sends a file back. After the worker closes, the lead can still inspect the reply and the received file. If cleanup stops, the lead sees what remains, why, and the next safe inspection command. If the lead wants more work, Dogsled distinguishes contacting that worker from starting another attempt.

**First useful milestone:** run that exchange on two hosts using Pi, without moving a live session or requiring all three harnesses to support instant steering. Apply the same addressing and receipt contract to standalone Claude and Codex children. Report their actual delivery capabilities.

## Research that changes the design

| Evidence | Decision for Dogsled |
| --- | --- |
| In Dogsled `2a410787`, [`enqueue`](../../../src/work.rs) allocates a ticket ID distinct from the request ID. The confirmed item uses **the request ID**. Standalone MCP spawn returns the ticket. Seeded spawn already returns the execution reference. [`read`](../../../src/runtime.rs) already recognizes an item ID and refuses to reinterpret an unknown execution ID. | Expose the existing request ID earlier. Do not invent a third ID or treat a ticket as a child. Extend the existing reader instead of creating a second lifecycle classifier. |
| [`inbox::send`](../../../src/inbox.rs) allocates a message ID, writes to the recipient, then records the sender’s outbox entry. A lost peer reply can precede that last write. AWS [documents why a caller request key must identify intent](https://aws.amazon.com/builders-library/making-retries-safe-with-idempotent-APIs/). Equal message text alone does not mean a retry. | Record the intended operation before contacting the peer. On retry, reconcile that operation instead of constructing a new message. Keep “stored” distinct from “reader acknowledged.” |
| [Claude subagents](https://code.claude.com/docs/en/sub-agents#resume-subagents) have session-scoped identities. Local `claude 2.1.326 --help` says `--bg --resume` can start a **copy** if the session already runs. `claude respawn --help` describes a restart to pick up the current binary. [Codex App Server](https://developers.openai.com/codex/app-server) uses `expectedTurnId` to steer a specific turn. The [Codex 0.165.0 resume handler](https://github.com/openai/codex/blob/360319d8dee62d87e2d59fc0c21805d79519cfed/codex-rs/core/src/tools/handlers/multi_agents/resume_agent.rs) addresses a thread by ID. | Do not implement `respawn` as a CLI alias. A native thread ID and a Dogsled attempt answer different questions. Native API support is not proof of safe control over a Dogsled-managed terminal. |
| [Buildkite artifacts](https://buildkite.com/docs/pipelines/configure/artifacts) identify the producing job and verify bytes. [Temporal](https://docs.temporal.io/workflow-execution/workflowid-runid) separates a workflow ID from each retry’s run ID. | Bind returned files to the producing attempt. Give a deliberate retry a new request ID and a link to its predecessor. Borrow the distinction, not either service. |
| [Kubernetes finalizers](https://kubernetes.io/docs/concepts/overview/working-with-objects/finalizers/) distinguish an accepted delete request from completed removal. Dogsled already persists [close stages](../../../src/preservation.rs) and [hold reasons and next commands](../../../src/holds.rs). | Expose those records together. Do not add a competing cleanup loop. |

> 🧠 **From Hindsight memory (Core concepts)** — A stopped terminal, a returned result, and released resources are separate facts. Missing evidence does not authorize cleanup.

The [classifier](../../../src/lifecycle.rs), [item record](../../../src/items.rs), and [custody contract](../../lifecycle.md#child-event-custody-and-origin-release) confirm that separation. During research, `dogsled status --brief` showed four orphaned items, one queued item, and zero stalls. It also named incomplete checkout preservation. Those are observations, not a diagnosis of the orphans or permission to remove anything.

**Alternatives considered.** Using Claude teams or Codex threads as the fleet owner would give same-harness sessions native control. Neither supplies Dogsled’s cross-harness custody or Git recovery contract. Fixing tool descriptions alone is cheaper, but leaves retries and pane reuse unchanged. A shared filesystem makes paths convenient but does not identify which attempt produced the bytes. Keep the existing transport and improve its addressing.

## Contract to approve

| Concept | Proposed rule |
| --- | --- |
| **Child reference** | An opaque, versioned reference to **one** origin-scoped request. It never advances to a later attempt. The origin resolves the ticket before launch and the item after launch. A host label, `local`, a path, or a pane is not a portable identity. Keep the existing ticket for admission and cancellation. |
| **Authority** | A reference is an address, not permission. Recheck the caller, current custody where required, selected execution host, and current terminal/session at the write boundary. A change of custodian does not transfer the original task binding. Ordinary peer messages do not confer permission to close, retry, or accept work. |
| **Inspection** | Return lifecycle state, result evidence, and resource state separately. Also return freshness, supported actions, and a reason for unavailable actions. Use the existing classifier. Never wait for a live tail to show a retained reply. After retention removes the evidence, report unavailable. Never resolve a reference to a similarly named agent. |
| **Input** | `send` targets this attempt. Before launch or reader registration, report `not_ready` and store no input. This version does not buffer pre-launch instructions. After storage, report the actual delivery boundary. Only a separate, supported operation can interrupt a turn. |
| **More work** | Continue an eligible live session in place. Retry a proven-ended, unresolved task as a **new attempt**. Start a **follow-up** for completed work. None of these operations silently applies a transfer, reopens a sealed unit, or frees the previous checkout. |

Example, **proposed** MCP shape: `spawn(...) → {ticket, child, ...}`; `read({child})`; `send({child, message, operationId})`; `transfer_send({child, files})`; `close({child})`. The CLI accepts the same reference. Existing name/pane forms remain explicit alternatives. A reference that fails validation never falls back to those forms.

## Implementation order and pass conditions

### 1. Return the reference and make it readable

Own the shared type, resolver, and CLI/MCP shapes in `src/work.rs`, `src/runtime.rs`, `src/mcp.rs`, and `src/cli.rs`. Return it from both standalone and [unit-bound spawn](../../unit-requests.md#seeded-launch-and-mcp). Preserve their existing response fields. Keep seeded prepare/commit replay. For standalone spawn, accept a caller operation key before enqueue. Persist its request mapping and payload so a lost first reply can recover the same child. Two intentional spawns with identical prompts but different keys stay independent. Without a key, do not claim safe resubmission. Do not create an item until launch is confirmed. Resolve reads from origin records, then use the recorded host route. Start with references issued and used on the origin. Do not claim that a host-local `r-…` string works fleet-wide.

**Pass:** inspect the same reference while queued, after launch, and after close. Restart the origin service between reads. Repeat a keyed spawn after losing the first response. No second launch, name lookup, or host argument. A retained result remains inspectable with the peer offline. A historical record without sufficient identity supports only reads backed by evidence.

### 2. Deliver instructions to the exact attempt

Extend `src/inbox.rs`, its host store, and the existing peer protocol. Bind the operation key to the caller, target attempt, delivery kind, and payload. Persist the intent before transport. At the receiver, validate the exact incarnation and store one matching record. Reuse an identical receipt. Reject a changed payload under the same key. Keep deduplication evidence for the advertised replay window. After expiry, refuse stale replay rather than minting a new send. Never promise that a model acted once merely because the inbox stored one record.

[Pi](../../../pi/inbox.ts) can wake an idle session or steer a running one. [Claude and Codex hooks](../../../src/inbox.rs) consume input at supported hook boundaries. Keep those adapters and expose that difference. For siblings, let the lead introduce a specific peer using an origin-routed child reference. Bind the return route at launch to the saved origin and an authenticated peer connection. Never interpret another host’s `local` as the origin. Validate both child identities on the origin and destination. If that route cannot be proven, refuse. The introduction grants messaging only.

**Pass:** a remote write followed by a lost reply and an identical retry produces one logical inbox record. Changed input conflicts. Reuse the pane with a new session: it gets nothing. Send a correction from one sibling to another without terminal injection. For each harness, distinguish stored, awaiting hook, acknowledged by reader, and refused where applicable.

### 3. Attach transfers to handoffs

The same-host-only description in `src/mcp.rs` can be corrected before step 1. The handoff work depends on steps 1 and 2. The [peer transport](../../../src/transfer/peer.rs) already exists. Extend it to address the exact child or, for a returned artifact, the verified recipient on the lead side. Associate a transfer receipt with its producing attempt, recipient, digest or Git source, and result. Keep bytes on the recipient host. Show a verified local path there, not the producer’s path. Add the link alongside the final reply rather than parsing message text. Make it available after pane closure without extending the transfer’s lifetime.

For an uncertain transfer, query the exact ingress receipt. Distinguish stored bytes from an accepted notice. Preserve that distinction across a crash between the two writes. Never recreate an explicitly dropped transfer from an old retry. Keep the [existing file limits, recipient checks, conflict checks, and explicit apply step](../../transfer.md). No shared mount, automatic branch push, or implicit copy of dirty work.

**Pass:** a child on a peer returns a file and an unpushed change transfer. After child close, the intended lead verifies the file digest and runs apply-check locally. One conflicting path causes no writes. A missing, dropped, or corrupt transfer has an explicit result. A replacement terminal cannot inherit it.

### 4. Explain and resume safe cleanup

This slice depends only on step 1. Use the reference with `close`. Join only identity-matched records from `src/close.rs`, `src/preservation.rs`, and `src/holds.rs`. Return the close operation, current stage, retained branch or recovery, blocker, and safe next action. Re-reading or repeating an authorized close resumes the recorded operation only where existing rules allow it. Unknown teardown still requires inspection and explicit authorization. An unattributable hold stays in diagnostics. Do not guess its owner.

**Pass:** demonstrate clean close and an interrupted close in a disposable repository. After service restart, the latter shows the same operation and recovery ID. Unknown teardown does not run twice. A changed checkout stays intact. If teardown remains held, its independently proven result remains readable.

### 5. Add deliberate retry; qualify native resume separately

Use steps 1–4 before exposing retry. The origin serializes retry against the predecessor and persists the successor request before dispatch. Include the expected predecessor revision in the operation. Competing retries cannot create two successors. Repeat the same operation key to get the same successor. Reuse the provider’s [revision and binding rules](../../todo-workflows.md#local-execution-gate-and-extension-capability): an eligible released unit needs a new revision. For completed work, create a follow-up unit. For standalone work, retain the predecessor link but do not claim provider acceptance. Reuse a writer checkout only with fresh exclusive ownership proof. Otherwise use a separately prepared checkout with explicit inputs. An offline peer, a failed ticket alone, or a timeout is not proof that the original writer stopped.

**Pass:** a retry after proven stop starts one successor. A repeated request returns it. Late input for the old reference cannot reach it. A sealed unit stays sealed. A partitioned writer does not acquire a replacement writer. A caller can distinguish “same conversation” from “new attempt with the previous result.”

**Separate decision gate:** run a disposable same-host trial for each native adapter. Require exact session/turn identity, one running process, unchanged permissions, usable Herdr observation, and correlated delivery after reconnect. Record the harness and plugin versions. If any requirement fails, keep the hook or Pi path and advertise native resume as unavailable. Do not move transcripts between hosts or launch a second session to simulate steering.

## Rollout, evidence, and stop conditions

1. **Baseline.** Before implementation, record a disposable cross-host exchange with current tools. Count manual host/pane lookups, distinct inbox records per send, and unresolved close reasons. Measure send-to-reader acknowledgement on one clock where available. Separate time waiting for a harness hook. The fleet snapshot above is not a performance baseline.
2. **Compatibility.** Add fields and negotiate new peer operations explicitly. Use additive host-store revisions if persistence changes. An old peer gets an unsupported response before any write. Existing commands remain usable. Do not backfill authority from a pane or host label.
3. **Pilot.** After focused checks on each slice, exercise the combined workflow on two authorized hosts with disposable children and a disposable Git repository. Include peer loss and pane reuse. Record both host versions, the source commit, the commands, IDs, receipts, and Git state. Do not experiment on the existing orphaned items.
4. **Promotion gate.** From spawn receipt to returned file: zero manual host/pane lookups, one logical delivery per retried operation, no input to a reused identity, and no removal of unverified work. Validate Pi end to end. Exercise real Claude and Codex hook delivery before claiming support for either. Release and fleet installation require separate authorization.
5. **Stop safely.** On a wrong-recipient delivery, duplicate writer, unverified removal, or ambiguous commit of an operation, stop expansion. Disable new mutations for the affected capability. Keep receipts, branches, recovery refs, and inspection available. Do not downgrade over an unreadable database or retry through a legacy path.

**Recommendation:** approve steps 1–4 as the first release scope. Use the pilot results to approve step 5 separately. A cleaner first interaction is valuable even if a particular harness never supports safe native resume.