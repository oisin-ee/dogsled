# Record plans and decisions in the repository

Dogsled already stores plan reviews and agent decisions. The missing step is to commit those records, with their supporting files, to the repository where the work belongs.

## What the repository contains

```text
docs/
├── plans/
│   └── repository-records/
│       ├── PLAN.md
│       └── images/folder-layout.png
└── decisions/
    └── keep-supporting-files-with-each-record/
        ├── DECISION.md
        └── research.md
```

Each record gets its own folder, even when it contains only Markdown. Supporting files are optional and can include research, screenshots, diagrams, or editable design files. Use relative links so the record also works in a plain Git checkout. Do not create empty folders or a hand-maintained index.

## When Dogsled writes

| Event | Repository record |
| --- | --- |
| An agent submits or resubmits a plan | Commit the exact submitted text as `PLAN.md` with the supporting files for that revision. Update the same folder on resubmission. |
| A review closes | Write a linked `DECISION.md` naming the outcome, actor, and exact plan revision. A request for changes stays a request for changes. Autonomous approval never appears as owner approval. |
| An owner or agent settles a project choice | Write a `DECISION.md` with the choice, who made it, when, and the reason and alternatives if recorded. Link the plan if there is one. Standalone decisions need no plan. |
| A later choice replaces an earlier one | Keep both folders. Link the replacement from the old decision and link back from the new one. Do not rewrite the original rationale. |

Capture explicit choices, not conversations. For example, “use `PLAN.md` and `DECISION.md`” is an owner choice. A filename the agent merely recommends is not. For a choice made in chat, let the agent cite the owner's specific message. For an interview, cite the particular answer. Do not export transcripts, unrelated answers, private uploads, or credentials.

## Implementation order

1. **Give each record a stable identity and destination.** Bind the source event to the repository, work branch, and record folder at capture time. Use a readable slug. Keep it when the title changes. If another record owns the name, add a short ID instead of overwriting it. A new review round can belong to the same plan even when its review ID changes.
2. **Capture the exact revision and its files.** Extend the plan submission in `pi/plan-mode.ts` and `portal-types/src/reviews.rs` to name the supporting files explicitly. Snapshot their bytes with the text at submission, before they can change. Apply the same rule to decision attachments. Accept only declared regular files within the record boundary, or identified portal attachments deliberately included in the record. Never follow links outside the folder or collect everything in the working directory.
3. **Record events where Dogsled accepts them.** Use `src/web/reviews.rs` for submissions and outcomes, and `src/autonomy.rs` for agent decisions. Add source-linked owner choices without relabeling them as agent decisions. Tie a review outcome to its content revision. Count automatic approval once, even though it also creates an autonomy entry. Save pending Git work with the accepted event so a service restart cannot lose it.
4. **Commit on the host that owns the checkout.** Check the repository and branch again before writing. Make one local commit per event, including its declared files. Preserve unrelated staged and unstaged work. If the branch changes, a record file has conflicting edits, or no writable branch belongs to the task, keep the event pending with a reason. Do not silently use `main`. Record the commit SHA. On retry, recognize an existing commit for the event before creating another. Do not push or merge as part of recording.
5. **Prove the result in a real repository.** Submit a plan with an image, request changes, resubmit with a changed image, and approve it. Inspect both revisions in Git: each must contain the reviewed bytes. Record one owner choice and one agent choice and inspect their attribution. Repeat an event after a restart: no duplicate folder or commit. Stage an unrelated change and cause a record conflict: the user's changes must remain intact, and Dogsled must not report a successful save.

## Scope

Start with new records. Do not move existing plans or infer decisions from past conversations. Keep the existing review and decision flows: Git preserves the project record; a commit does not grant approval or prove implementation. This proposal does not add a per-repository setting.
