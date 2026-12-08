# Unit P2-A1b: a typed key and an exact check for each resource hold

**Status.** Draft from the architect's brief at `d424af8d` (request `r-1796643408439-42524-0`). The lead pins the line numbers again at the commit where P2-A1a has landed, because both change `host_store.rs`.

**Outcome.** Each resource that `doctor` lists carries a typed key, and the store answers for one key whether a current claim exists, from the evidence that owns the claim. Nothing calls the check yet, and prune does not change.

**Cause.** `apps/dogsled/src/cleanup.rs` lines 890 to 895 turn each hold into display text and keep only that text as the resource ID. `commands.rs` lines 76 to 97 then report `ownership released` when the text is absent from a hold list.

**Edits.** Anchors at `d424af8d`. `holds.rs` (lines 9 to 23, 369 to 399, 859 to 950, 952 to 1503): give each hold a typed key at its source, before formatting: the checkout path on the holding host, the repository and branch, or the record family and ID. Keep `Hold` and its display unchanged. Add a reader that takes one key and returns the current claimant or a checked miss; it reads every claim source for that resource, including a later job or preparation on the same checkout, and it must not call `local(...)` and search the result. A source that cannot be read is an error, never a miss. Do not clear the owner-side claims of lines 1505 to 1553. `cleanup.rs` (lines 72 to 84, 720 to 731, 882 to 897): carry the key in an optional, serde-defaulted field of the plan entry; `id`, `detail`, and `removable` do not change. `host_store.rs` (near lines 2046, 2200, 2346, 2490) and `gate.rs` (line 625): set the field to `None` where an entry is rebuilt. An old plan without a key gets no release authority.

**Paths.** Owned: `apps/dogsled/src/holds.rs`, `apps/dogsled/src/cleanup.rs`, `apps/dogsled/src/gate.rs`, `apps/dogsled/src/host_store.rs`. Read: `apps/dogsled/src/`.

**Tests.** Named `p2_a1_…`, on real temporary stores, near `holds.rs` line 1591: a checkout taken by another owner is a current claim; a released one is a miss; an unreadable source is an error; a key from one hold family does not match another.

**Acceptance (the lead runs it).** `cargo test --locked -p dogsled --bin dogsled -- p2_a1_ holds cleanup`.

**Risk the architect named.** A bounded read may not exist for every hold family. If one family needs a whole-table read, the writer reports that family and stops.
