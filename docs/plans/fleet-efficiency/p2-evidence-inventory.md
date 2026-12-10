# P2 evidence inventory: where a host report row decides something

From the architect's audit at `a7415da9` (request `r-1796428534810-99705-0`). Paths are under `apps/dogsled/src/`. The lead checked the rows marked ✓ against the source; the other rows are the architect's claim. The last two columns are the behavior that P2 must have. They are not built.

A host report carries `jobs`, `handoffs` (marks), and `holds`. The same lists both display a host and decide whether to close work, retire a branch, or report a release. A row that is missing from a display list cannot answer those questions.

`NotFound` means the recording host checked the exact identity and has no such record. `Unavailable` means a missing link, an unsupported peer, an unreadable store, or stale evidence. `Unavailable` never authorizes a completion, a release, or a removal.

| Decision | Where | On `NotFound` | On `Unavailable` |
| --- | --- | --- | --- |
| ✓ A job item gets its end time | `items.rs` 298 to 321, 1098 to 1135 | Leave the end and close times unchanged | The same, and keep the lookup due |
| Release, retention, and admission after a job end | `launch.rs` 797 to 895; `work.rs` `tick` | Mint no end, release intent, or acknowledgement | Keep the references; retry that host only |
| Watchdog event and owner check-in | `watchdog.rs` 301 to 315, 468 to 536 | No new terminal event | Keep event and delivery state; one end notice after reconnection |
| Child signals | `items.rs` 950 to 1057 | Clear nothing | Clear, replace, and deliver nothing |
| Handoff import | `sweep.rs` 233 to 241; `items.rs` 945 to 1027 | Import nothing new; keep earlier proof | The same; retry |
| ✓ Owned child and done orphan: a mark with a session on the pane stops a legacy capture and close | `sweep.rs` 455 to 472, 774 to 825 | Only a successful miss for the whole pane permits the guarded legacy path | Keep the child and record why |
| Stopped orphan: a pending owner close stops settlement | `sweep.rs` 440 to 507; `holds.rs` 1075 to 1106 | Continue the existing checks | Keep the orphan and its resources |
| ✓ Lifecycle with no observed agent | `lifecycle.rs` 398 to 433 | Use the imported native reply, else other evidence | Show the gap; infer neither done nor a missing pane |
| ✓ Branch interest for an item with no mark | `observation/peers.rs` 320 to 419 | Request a check only if the other gates pass | No new interest; keep the last measurement |
| Branch result import for an item with no mark | `observation/peers.rs` 484 to 494, 898 to 909; `items.rs` 915 to 939 | Import only a result bound to the same observation as the miss | Import nothing |
| Branch retirement | `items.rs` 359 to 451; `done.rs` 1008 to 1043 | Absence alone never retires | Never take the no-mark path because a peer failed |
| ✓ Lead receipt: branch removed | `lead_receipts.rs` 80 to 100, which reads `host_peer_handoffs` in SQL | Leave `branch_removed` unchanged | Keep the receipt; never clear a proven removal |
| ✓ Prune prints `ownership released` when a resource is absent from the hold list | `commands.rs` 76 to 99 | Only a current check on the holding host permits "no longer held" | Record a failure for that entry; print no release |
| ✓ Hold derivation runs inside the host sample | `observation/collect.rs` 35 to 63 | An exact miss does not erase an owner-side claim | Keep the last good claims with their time and a gap |

Readers that must keep working but decide nothing: target resolution (`inbox.rs` 598 to 632, `work.rs` `job_host`), the board and lead team views, and the history and status displays. They move in P3 and P4.
