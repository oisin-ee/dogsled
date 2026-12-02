# End-turn states on the portal

Status: implemented in #521 (v0.46.0). The owner chose the design in form `r-1796054319648-2460663-28307`, and review `e8acd719` of revision 1 is recorded as approved on 2026-12-01.

Change, 2026-12-02: the owner removed the **Answer** button of a question card. Revision 1 had it in the wireframe, the glyph table and the web design. A click on the card opens the form.

## Problem

`end_turn` has five kinds: `reply`, `ask`, `blocked`, `waiting` and `done` ([end-turn.md](end-turn.md)). The portal shows only one of them in the UI: the unread dot for `reply`. For the other four, it shows a text badge on the pinned message ("Question", "Blocked", "Waiting", "Done"). Text does not replace UI.

`ask` also does not open the question form. `src/done.rs` records a lifecycle signal and the message. It never creates a portal question, so the owner has nothing to answer except the chat box.

## Decisions

From the owner (form `r-1796054319648-2460663-28307`):

1. **Design C: placement plus glyph.** `ask` and `blocked` move the agent to a Needs you card. A `waiting` lead shows one pip per child. `done` shows an indigo check, and done workers move to a Done group.
2. **`end_turn` `ask` takes a required `questions` field and posts the form itself.** The `interview` tool stays for questions in the middle of a turn.
3. **`reply` keeps the unread dot as it is now.**

The lead's decisions, open to review:

4. **A lead can end with `ask`.** It posts the form and records no lifecycle signal. Leads keep "no completion contract" (`leads::refuse_signal`), so `blocked` and `done` stay refused for leads. Its pending question already puts the lead in Needs you.
5. **The service sends the answer to the agent's inbox.** The Pi `interview` tool polls for answers in its own process, but Claude and Codex have no such process. The inbox works for every harness.
6. **A new turn withdraws an unanswered form.** The form belongs to the `ask` turn. If the agent gets a message from somewhere else and continues, the form is out of date.

## Wireframes

[end-turn-states.squig.json](end-turn-states.squig.json), feature "End-turn states", desktop 1440×900:

- **A · lead waiting.** The sidebar has an ask card and a blocked worker card. The waiting lead row shows a ring and child pips. The pinned reply shows the glyph instead of the text badge. The Workers tab groups members as Needs you, Working and Done.
- **B · ask card open.** The form that `end_turn` ask posted replaces the conversation, as questions do today.

Narrower widths change nothing new. The sidebar never folds, and the Workers tab moves into the header tabs as it does today.

## Glyphs

The glyphs keep the colour meanings in DESIGN.md: yellow for "waiting on you", green for running, indigo for done work. Each glyph has an `aria-label`, so screen readers still get the state.

| Kind | Glyph | Where it shows |
| --- | --- | --- |
| `reply` | Blue unread dot (unchanged) | Right edge of the row |
| `ask` | Yellow disc with `?` | Needs you card; the conversation's pinned reply |
| `blocked` | Yellow stop square with `!` | Needs you card; Workers tab Needs you group; pinned reply |
| `waiting` | Green ring with a centre dot, plus one pip per child | Lead row; Now panel; pinned reply |
| `done` | Indigo disc with a check | Workers tab Done group; indigo pip on the lead row; pinned reply |

Pips use the same colour meanings: green dot for running, yellow square for needs you, indigo ring for done, grey ring for idle.

## Design

### 1. `end_turn` ask posts the form (`src/done.rs`, `src/mcp.rs`, `src/cli.rs`, `pi/end-turn.ts`)

- `end_turn` gets an optional `questions` field, with the same schema as the `interview` form (`portal_types::questions`). `ask` requires it, and the other kinds refuse it. A refusal records nothing, as it does now.
- `done::end_turn` saves the question and the `Ask` signal in one store transaction (`web_store::questions` and the marks share the ledger). A failure leaves neither of them.
- The question record keeps its origin (`end_turn`) and the turn that asked it.
- If autonomy is on for the pane, `ask` is refused. The error tells the agent what `interview` tells it now: choose, record the decision, and continue.
- Image `media` paths are stored in the attachment store that `/api/attachments` uses, so the form shows them as it does for `interview`.
- The CLI gets `dogsled end-turn --kind ask --questions <JSON>`. The MCP `end_turn` schema and the Pi native tool get the same field.
- `pi/end-turn.ts` must show the refusal reason. With `--json`, the CLI writes the error to stdout, but the tool reads only stderr. Today the agent sees only "exit 2".
- The contract text changes in `done::CONTRACT`, `END_TURN_DESCRIPTION`, the MCP tool description and the Pi server description. The new rule is: "ask needs `questions`: the form your owner answers."

### 2. Answers go back through the inbox (`src/web/questions.rs`, `src/web/store.rs`)

- When the owner answers or rejects a question from `end_turn`, the store saves the outcome and puts one inbox message for that pane in the same transaction.
- The message is the same text the `interview` tool returns now ("User completed the interview form…", or the rejection). The text formatting moves to Rust, and `Responses` carries the text. `pi/interview.ts` then uses that text and drops `formatAnsweredResponses`, so the text has one owner.
- When the `Ask` signal clears on a proven next turn, the service withdraws the question if it has no answer.

### 3. Wire (`portal-types`)

- `AgentView.ending: Option<EndTurnKind>`: how the agent's last turn ended. The service sets it from the lifecycle state: `Asking`, `Blocked` from a signal, `Waiting`, or `Finishing`/`Done`. Otherwise it uses the kind of the pinned `end_turn` on the reply stamp, which covers a lead's `ask`. It is `None` while the agent works.
- `InboxKind::Blocked`: a blocked signal, with its message as the title. `Prompt` stays for terminal key prompts.
- Every new field has `#[serde(default)]`, so older peers still decode.

### 4. Portal (`web/src`)

- **`EndStateGlyph { kind }`:** one component that draws the five glyphs. The sidebar, the Workers tab, the Now panel, Needs you cards and the pinned reply all use it. It replaces the `end-turn-kind` text badge in `MessageRecord`.
- **Sidebar lead row (`board.rs` `NavigationAgent`):** the status dot becomes `EndStateGlyph` when `ending` is set. A waiting lead gets pips from its `LeadTeam` members and the inbox: Working is running, an inbox item is needs you, `Done` or `Closed` is done. `Dropped` and `Ended` members get no pip.
- **Needs you (`app.rs`):** the kind label text becomes the glyph. A click on a question card opens the form. A `Blocked` item gets a card.
- **Workers tab (`workers.rs`):** members are grouped as Needs you, Working, Done and Ended. Empty groups are hidden, as Todos sections are. The `Worker · Done` text becomes the glyph.
- **DESIGN.md:** add the glyph table to Components, and add the Done group to the Workers description.

## Tests

The fewest tests that prove the behaviour, on real store and transcript data:

- `src/done/tests.rs`: `ask` without `questions` is refused and saves nothing. `ask` with `questions` saves one pending question and the signal. A lead's `ask` saves the question and no signal. With autonomy on, `ask` is refused.
- `src/web/questions.rs`: answering an `end_turn` question puts one inbox message with the outcome text for the pane. A rejection does the same.
- `web/src/component_tests.rs`: a lead row draws the glyph for each `ending` and one pip per member. The Workers tab groups members by state.
- `pi/end-turn.test.ts`: a refused call shows the CLI's JSON error reason.

## Work split

I will make the change myself on `feat/end-turn-states`, in this order: core, CLI, MCP and Pi; then answer delivery; then wire; then portal; then docs. The parts share one wire field and one CLI flag, and together they fit in one session. The plan and canvas are on `plan/end-turn-states` and go into the same PR.

## Docs

`README.md`, `docs/lifecycle.md`, the skill's `references/commands.md` and `DESIGN.md`.

## Out of scope

- Worker profile prompts in the dotfiles that describe `ask`. They change only after the release is published, as the release gate requires.
- Mobile layouts. The minimum width stays 800px.

## Delivery

Run cheap checks on this host. Open one PR and merge it to `main`. The change ships with the next release.
