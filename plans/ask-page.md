# Ask page: one page for a plan, its open questions, or both

Status: approved on 2026-12-09, in progress on the integration branch `feat/ask-page`. The owner settled the open questions in form `r-1796810135114-13987-0` (see [Decisions](#decisions)).

Wireframes: [ask-page.squig.json](ask-page.squig.json), feature "Ask page". The frames are desktop 1440×900 A, B and C, and phone 390×844 D. Renders of each frame are in [ask-page/](ask-page/): `a.png`, `b.png`, `c.png` and `d.png`.

## Problem

An agent has three ways to get a decision from its owner. Each way has its own record, its own page and its own way back.

| Action | Where it lives | How the answer gets back | Harnesses |
| --- | --- | --- | --- |
| `submit_plan` | `packages/pi-dogsled/pi/plan-mode.ts`, `apps/dogsled/src/web/reviews.rs` | A server-sent stream, `/api/sessions/{session}/decisions`, that only the Pi extension reads | Pi only |
| `interview` | `packages/pi-dogsled/pi/interview.ts`, `apps/dogsled/src/web/questions.rs` | The tool polls in its own process | Pi only |
| `end_turn` `ask` | `apps/dogsled/src/done.rs` `ask()` | One record in the agent's dogsled inbox | Pi, Claude, Codex |

The owner sees two pages: the plan review (`apps/web/src/review.rs`) and the question form (`apps/web/src/inbox/form.rs`). iOS and Android copy the split (`PlanReview.swift` and `QuestionForm.swift`; `PlanReviewScreen.kt` and `QuestionScreen.kt`). The core has two models for them: `app::review` and `app::inbox::form`.

These problems follow from the split:

1. A plan with open questions needs two calls and two inbox cards. The owner answers the questions on one page and approves the plan on another. Nothing ties the answers to the plan text they change.
2. `submit_plan` does not end the turn, and it records no lifecycle signal. The agent must remember to call `end_turn` afterwards.
3. Claude and Codex cannot submit a plan at all. The MCP server has `end_turn` but no plan tool (`apps/dogsled/src/mcp.rs`).
4. Autonomous mode treats the two differently. It approves a plan in the same request (`reviews::submit_plan`), but it refuses an `ask` (`done::ask`).

## Proposal

**`end_turn` `ask` becomes the only way an agent asks its owner.** It posts one document, called an *ask*. An ask has plan sections, open questions, or both, in the order the agent wrote them. The turn ends, and the agent is in the Asking state until the owner sends an outcome. The outcome comes back through the dogsled inbox, which every harness reads.

`submit_plan` and `interview` go away (decision 1).

### How the agent asks

```text
end_turn({ kind: "ask", message: "...", document: "docs/plans/sqlite-state/PLAN.md" })
end_turn({ kind: "ask", message: "...", questions: { title, description, questions: [...] } })
```

- `document` is the path of a Markdown file in the agent's working directory. Dogsled reads the file during the call and saves its text as a revision.
- An open question is a fenced block with the info string `question`. The block holds one question object in the form shape that `interview` uses now (`dogsled_contract::questions::Question`). The agent puts the block where its answer belongs in the plan.
- `questions` is the form that `end_turn` `ask` takes today. It makes an ask with no plan text.
- A call gives exactly one of `document` and `questions`.
- Dogsled refuses a block that does not parse, a repeated question id, or an empty document. A refusal records nothing, as it does now.

````markdown
3. Import the existing JSON files once, then stop writing them.

```question
{"id": "in-flight", "type": "single",
 "question": "A ticket is in flight during the import. How do we keep it from being written twice?",
 "options": ["Stop admission during the import, then resume it", "Write JSON and SQLite both until the import ends"],
 "recommended": "Stop admission during the import, then resume it"}
```
````

The plan file stays one committed Markdown file. GitHub shows each open question as a code block, so the repository copy stays readable.

**Revisions.** A new ask from the same session with the same `document` path continues the same ask as revision n + 1, unless the ask has an outcome or the owner dismissed it. This is the rule that plan reviews use now (`reviews::submit_locked`). Notes move with their text, as `reanchor` does now. A draft answer stays with its question id. When the agent turns an answered question into plan text, the Changes tab shows the block that went and the text that came (frame C).

### The page

One page replaces both pages (frames A, B and D). It opens where the plan review and the question form open now: in the lead's Chat slot, from a Needs you card or a link.

- **Header:** back, the title, the revision, the number of open questions, the lead and the file path. Tabs Document and Changes, from revision 2. Close.
- **Document column (680px):** the plan prose and the question cards, in the agent's order. Prose keeps line selection for notes. A question card is the field that the question form draws now: options, Recommended, Other, a note on an option, media.
- **Margin (300px):** an Open questions list with the answer state of each, which also moves the document to a question. Below it, Your notes, as the plan review has now. Below 1100px the margin becomes a Notes tab, as it does now.
- **Footer:** the note for the whole ask, "Answered n of m", and the outcome buttons.
- **Phone:** one column, with the decision bar docked at the bottom (frame D).

An ask with no plan text is the same page without notes. It has the buttons that the question form has now: Send answers and Reject (frame B).

### What the owner sends

| Outcome | When it is available | What the agent gets |
| --- | --- | --- |
| Approve | The ask has plan text, and every question has an answer. Pre-selected recommendations count. | Approval, every answer, the notes and the general note |
| Request changes | The ask has plan text | The answers so far, the notes and the general note. The agent changes the file and asks again. |
| Send answers | The ask has no plan text | Every answer and the general note |
| Reject | Always | The reason. The text says that this is not approval. |

An outcome and a dismissal name the revision the owner read. If the agent asked a newer revision in the meantime, the write is refused with 412 and the page shows the new revision; nothing reaches the agent. Draft notes and answers need no revision, because they carry over to the next revision.

The owner can also dismiss an ask from Needs you, as main allows for reviews and questions since #693. A dismissed ask is closed, and the agent gets nothing.

Dogsled writes the outcome text in Rust. It joins `questions::outcome_text` and `reviews::change_request`, so the text has one owner. The inbox record also carries the ask id, the revision, the path and the outcome kind. The Pi reader uses them to give an approved plan to pi-todo, as `PlanMode.decision` does now.

### The Asking state

- The `Ask` lifecycle signal, the `?` glyph and the Needs you placement from [end-turn-states.md](end-turn-states.md) stay as they are.
- `InboxKind::Review` and `InboxKind::Question` become one `InboxKind::Ask`. The card says what waits: "Plan · 2 open questions", "3 questions", or "Plan". `Prompt` and `Blocked` stay.
- The withdrawal rules of `end_turn` `ask` stay. A new ask from the same pane releases an older open ask with another path. A worker's proven next turn withdraws an unanswered ask. The owner's draft notes and answers stay with the withdrawn ask. The next revision of the same path takes them.
- A lead's ask records no signal, as now. Its pending ask puts the lead in Needs you.

### Autonomous mode

One rule applies to every ask (decision 2). In autonomous mode, `end_turn` `ask` closes the ask in the same call: a plan ask with Approve, and an ask with no plan text with Send answers. The outcome is marked autonomous. Each question takes its `recommended` answer. Each answer is saved as a decision record, as an autonomous plan approval is now (`reviews::plan_decision`). If a question has no `recommended` answer, the call is refused and records nothing. The agent then decides that question itself and records it with `decide`. The outcome goes to the inbox at once, so the agent's next turn starts with it.

### Plan mode in Pi

The Ctrl+Alt+P gate stays. Its opening message changes: write the plan as one Markdown file, put each open question in a `question` block, and end the turn with `end_turn` `ask` and `document`. Plan mode ends when an Approve outcome arrives through the inbox.

## Alternatives

**How the agent marks a question in the plan**

| Option | For | Against |
| --- | --- | --- |
| Fenced `question` blocks in the file (proposed) | One file. The question sits where its answer goes. The diff shows a question turn into a decision. | Dogsled must parse the blocks. The committed plan holds JSON blocks until they are answered. |
| The plan file plus a `questions` list with an `after: "<heading>"` anchor | The plan file stays plain prose. | Two artifacts. An anchor breaks when a heading changes. |
| A list of blocks in the tool call, with no file | No parsing. | The plan is not a committed file, and a revision has no text to compare. |

**The page**

| Option | For | Against |
| --- | --- | --- |
| One document with inline question cards (proposed) | The owner reads a question beside the text it changes. | A long plan puts a question below the fold, so the margin list must lead to it. |
| A Plan tab and a Questions tab on one page | Less work: both current pages stay as tabs. | The owner still answers away from the text, which is the problem we want to fix. |
| Questions first, then the plan | The open work is at the top. | The questions lose their context. |

## Changes by layer

| Layer | Change | Paths |
| --- | --- | --- |
| Contract | New `asks` module: `Ask`, `AskRevision`, `Block` (`Prose` or `Question`), `Outcome`, the question-block parser, outcome text, the ask endpoints. `InboxKind::Ask`. | `crates/dogsled-contract/src/{asks,endpoints,inbox}.rs` |
| Service | One ask store. A store migration moves `web_reviews`, `web_review_*`, `web_questions` and `web_answers` into ask tables, so recorded history stays readable. `end_turn` gets `document`; `ask` reads the file and checks it with the contract parser. The outcome goes to the inbox. The decisions stream and its ack go. | `apps/dogsled/src/{done,mcp,cli,web_store}.rs`, `apps/dogsled/src/web/{reviews,questions,inbox}.rs`, `apps/dogsled/src/observation/project/inbox.rs` |
| Core | `app::ask` replaces `app::review` and `app::inbox::form`. It reuses the note editor, the field reducer, media and the write fences. `Demand::Ask` replaces `Demand::Review` and `Demand::Question`. Prompts stay in `app::inbox`. | `crates/dogsled-core/src/app/{ask,review,inbox}/` |
| Web | `AskScreen` replaces `ReviewScreen` and `QuestionForm`. It reuses the field components and the review document and notes. One `Route::Ask`. | `apps/web/src/{ask,review,inbox}/`, `apps/web/src/routes.rs` |
| iOS | `AskScreen` replaces `PlanReview` and `QuestionForm`. It keeps `QuestionMedia`, `ReviewNotes` and `ReviewImageImport`. | `apps/ios/Sources/Inbox/` |
| Android | `AskScreen` replaces `PlanReviewScreen` and `QuestionScreen`. It keeps `PlanDocument`, `PlanNotes`, `QuestionField` and `FieldMedia`. | `apps/android/app/src/main/kotlin/android/{review,inbox}/` |
| Pi | `submit_plan`, the decisions stream and `interview` go. The plan-mode message changes. The inbox reader gives an approved ask to pi-todo. | `packages/pi-dogsled/pi/{plan-mode,end-turn,interview,inbox,index}.ts` |
| Docs | The contract text in `done::CONTRACT`, the MCP and Pi tool descriptions, `README.md`, `docs/lifecycle.md`, `DESIGN.md` and the skill's `references/commands.md`. | as named |

The one-shot `dogsled review` and `dogsled interview` commands (`README.md`, `apps/dogsled/src/web/oneshot.rs`) become one `dogsled ask` command with `--document` or `--questions`.

## Work split

The units share one contract, so the contract lands first. The first seven units add the ask beside the old review and question paths. The last unit removes the old paths.

1. **Contract** (lead): the `asks` module, the question-block parser, the outcome text, the ask endpoints, `InboxKind::Ask` and `NeedKind::Ask`. Check: the contract ask tests.
2. **Service** (writer, after 1): the ask store, `end_turn` `ask` with `document`, the ask endpoints, outcome delivery to the inbox, the autonomous rule, MCP and `dogsled ask`. Check: the service ask tests.
3. **Core** (writer, after 1, beside 2): `app::ask` and its view. Check: the core ask tests.
4. **Web**, **iOS** and **Android** (three writers, after 2 and 3, at the same time): the shells. Check: the shell's lint task, and the page in the real app with a real ask.
5. **Pi** (lead, after 2): plan mode through `end_turn` `ask`, and the approved plan to pi-todo.
6. **Retire** (lead, after 4 and 5): the store migration of recorded reviews and questions, and the removal of `submit_plan`, `interview`, the decisions stream, the review and question endpoints, contract modules and core apps, and `dogsled review` and `dogsled interview`. The docs change here.

## Tests

The fewest tests that prove behaviour, on real store data:

- A document with two `question` blocks becomes one ask with three prose blocks and two questions. A bad block is refused, and nothing is saved.
- A second ask with the same path is revision 2, and it keeps the notes and draft answers.
- Approve is refused while a question has no answer.
- Each outcome puts one inbox record with its text for the pane.
- The store migration reads a recorded review and an answered question back as asks.

## Decisions

From the owner (form `r-1796810135114-13987-0`, 2026-12-09):

1. **Retire `interview`.** `end_turn` `ask` is the only way to ask. This replaces decision 2 of [end-turn-states.md](end-turn-states.md), which kept `interview` for questions in the middle of a turn.
2. **Autonomous mode approves the ask with the recommended answers.** Each answer is saved as a decision record. A question with no recommendation refuses the call. See [Autonomous mode](#autonomous-mode).
3. **Fenced `question` blocks in the plan file.** Each block sits where its answer belongs.
4. **Approve needs every answer.** A pre-selected recommendation counts as an answer.
5. **One release for all shells.** Web, iOS and Android change together, with no compatibility view.

## Out of scope

- Terminal prompts. They answer a screen, not a document.
- Your global rules and worker profiles in the dotfiles. `40-communication.md` names `interview` for every question, so it must name `end_turn` `ask` instead. They change after the release is published, as the release gate requires.
- Writing plans into `docs/plans/<slug>/PLAN.md` by dogsled itself. That is the repository-records work.

## Delivery

Each unit merges into the integration branch `feat/ask-page` in its own pull request. A new variant such as `NeedKind::Ask` breaks a shell until that shell's unit lands, so main takes the whole change at once. The lead merges main into `feat/ask-page` as main moves. After the retire unit, one pull request merges `feat/ask-page` to main, after the checks in `AGENTS.md`. The change ships with the next release.
