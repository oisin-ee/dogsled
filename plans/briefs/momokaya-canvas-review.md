Verdict: REJECT (P1: 5, P2: 39)

W1 source audit of `plans/momokaya-app.squig.json` against `origin/main`, under decision 19. The fetch returned portal `1c17e3ba` and canvas `2d526c4c`. During the review the refs advanced to `d8afcfe2` (#538) and `e2e062cc`; the portal tree and canvas blob, respectively, were identical. The findings apply to the canvas now on main as well.

> 🧠 **From Hindsight memory (Dogsled north star: Herdr-fast portal for working with leads)** — Decision 19 gives later portal decisions priority. #510 moved the repository decision out of the thread and left merged PRs in the PRs tab. I verified the removals in `492f960e` and the current placement in `web/src/app.rs:1093–1095` and `web/src/agent_view.rs:1345–1347`.

> 🧠 **From Hindsight memory (S6-P3 portal lead work)** — The historical summary still describes the Answer action and names three Team groups. Current source supersedes it: #542 removed Answer, and Team has a fourth group, **Ended**. See `web/src/app.rs:1168–1187` and `web/src/workers.rs:18–46`.

> 🧠 **From Hindsight memory (Style Dogsled events in the portal conversation)** — The wide Now panel moves above the composer in the existing narrow portal. Verified in `web/src/agent_view.rs:1174–1180,1313–1319`; the phone's proposed one-line treatment is not itself a defect.

The rejected **Landed in main** receipt, in-thread **repository decision card**, and **Answer** button are all absent from this canvas. Exact-label history finds the first two removed by #510 (`492f960e`), and the last by #542 (`95c62901`). No finding asks to restore them.

**Reading the tables:** `—` means the needed node is absent. Rust paths below are relative to `web/src/`; CSS and JS paths are spelled out. Counts are of drawn UI nodes judged correct, not prose notes, decorative separators, legend stand-ins, or excluded Home content. A group can have correct children even if its order or container is wrong. Phone counts mean no scoped conflict, not that main implements that placement. P1/P2 counts deduplicate repeated findings and group related defects with one fix. Where history below says no removal found, exact-label `git log -S` did not show a removed equivalent in `web/src`.

**Repeated desktop findings** (the corresponding node IDs are listed in each frame):

- **S1 — repository order.** The `rondo` group precedes `dogsled`; repo groups are sorted alphabetically by short name, including after a start is inserted (`board.rs:183–199,219–224,379–386`). This is about group order, not the sample repo names.
- **S2 — card ages.** The question and review ages sit beside the lead title; main puts age in the kind/metadata row (`app.rs:1154–1165`, `web/assets/console.css:392–409`).
- **S3 — card metadata/actions.** Main adds the ask glyph to a Questions card, and has room for a reply-unread dot. It can show `Worker ·`, `Auto`, `+{more}`, buttons for additional items, and inline key choices for **Prompt** cards only (`app.rs:292–309,1139–1165,1187–1219`; `unread.rs:19–30`). These are not a second **Answer** action.
- **S4 — shell states.** No alternate for partial inbox, paused stream, loading/error states, or unsupported autonomy hosts. Main can replace the sidebar count with `Partial` / `{n} known · partial`, suppress the top-bar count, show `Live updates paused`, and show `not on {hosts}` next to the fleet switch (`app.rs:963–980,1041–1049,1121–1136`; `decisions.rs:23–37`). Lead rows can also show `Auto` and the `Other` repo group (`board.rs:379–384,425–455`).

**Repeated conversation findings:** **T1** — `Message this agent` was once a visible placeholder, removed by `425d2935`; today it is the accessible name and ordinary lead chat has no visible placeholder (`agent_view.rs:1033,2468–2469`). **T2** — `Attach` is a paperclip with title/accessible name `Attach images`, not a visible text button; no exact `"Attach"` button removal found (`agent_view.rs:2503–2519`). **T3** — conversation records show author and source (`You` and harness, or agent and harness/model/provider), with time in a left timeline column, not under the owner bubble. The smallest fix is to add the record header and restore the timeline column (`agent_view.rs:1887–1943,2036–2054`; `web/assets/console.css:726–751`). **T4** — a lead's header can include its branch and an inherited/locked `Autonomous · fleet` or `Autonomous · from lead` state; the wireframes only show the plain version (`agent_view.rs:968,1196–1201`; `decisions.rs:44–61`). **T5** — the line in Now, if present, is the **current todo**, not the lead name (`agent_view.rs:953,1129–1133,2250–2256`). **T6** — the normal thread has conditional earlier-history controls, delivery rows and attachment previews/removal (`agent_view.rs:1752–1768,206–223,2450–2466`). Those alternate states are not depicted. **I** — a bound lead's header includes a separate square **Interrupt** button, wired to Ctrl+C (`agent_view.rs:869–881,1241–1245`); it is not Close session.

### d2 — Home · 59 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `d2-l-rondo`, `d2-l-dogsled`; `d2-ny0-a`, `d2-ny1-a` | Reversed repository groups; ages beside lead titles | S1, S2 | placement differs |
| `d2-ny0`, `d2-ny1`; `d2-bar`, `d2-list` | Only the simple card and healthy shell variants | S3, S4 | missing from canvas |
| `d2-repo` | Selected repository looks like a button | New uses a searchable **GitHub repository** combobox, with slugs, descriptions and `No matching repositories` (`new_lead.rs:278–308,512–520`) | missing from canvas |
| `d2-attach` | `Attach` | T2 | wording differs |
| `d2-on` | `Likely host` and the host only | New also shows `{busy} of {cores} cores busy`; a chosen host changes `Likely host` to `Starts on` (`new_lead.rs:544–550`) | missing from canvas |
| — near `d2-on` | No list of leads already in the chosen repo | `Already running in {repository}` shows each title, state and host when that repo has leads (`app.rs:921–926`; `new_lead.rs:474–480,554–567`) | missing from canvas |
| `d2-dc`, `d2-note` | `Decision · {repository}` and its real actions are mixed into a compose view | The title, branch rows, `Have a lead land them`, and conditionally `Drop both` match. The card belongs to the no-selection body, not the New view; the two are separate match arms. Keep Decision 19's Home exception, but don't claim this composition is on main (`app.rs:1082–1095`; `lead_work.rs:298–320,337–385`). The in-thread placement was removed by #510, not this card. | placement differs |

### d3 — After Send · 51 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `d3-l-rondo`, `d3-l-dogsled`; `d3-ny0-a`, `d3-ny1-a` | Reversed groups; ages beside titles | S1, S2. The starting row **does** go first within its own repo (`board.rs:386–406`). | placement differs |
| `d3-ny0`, `d3-ny1`; `d3-bar`, `d3-list` | Only simple cards and healthy shell | S3, S4 | missing from canvas |
| `d3-comp`, `d3-comp-ph`, `d3-comp-model`, `d3-comp-effort`, `d3-comp-att`, `d3-comp-send`; `d3-panel`, `d3-now-l`, `d3-now` | At `Starting`, can send a second message, change model/effort, attach, and see a Now panel | `LeadOpening` only renders the title, opening message, launch status and conditional reports. The composer, settings and Now belong to the bound agent view. The pending view never had these controls in `LeadOpening` history, including its introduction in `1bc998d4` (#465) and the sidebar/host change in `207d84dc` (#540) (`app.rs:1071–1082`; `new_lead.rs:103–141,224–254`; `agent_view.rs:1094–1101,1174–1180,1313–1319`). | not on main |
| `d3-m-w`, `d3-st`, `d3-st-s` | Timestamped prompt, then standalone `Starting` and `The service will start the lead.` | `You` and `Starting` appear **on the pending record**; there is no visible timestamp. `The service will start the lead.` is the status title, not a paragraph. `Launch phase: …` can be a separate status (`new_lead.rs:197–212,234–249`; `agent_view.rs:308–319`). | placement differs |
| — in `d3-note` | `As on main…` with no failed/uncertain launch treatment | Include the distinct `Saving`, `Start not confirmed`, `Start failed` and `Start uncertain` cases. The last two can show `Pane: …`; errors are visible, and uncertain does not silently retry. `Ready` binds to the transcript (`new_lead.rs:122–141,197–250`). | missing from canvas |

### d4 — Lead at work · 67 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `d4-l-rondo`, `d4-l-dogsled`; `d4-ny0-a`, `d4-ny1-a` | Reversed groups; ages beside titles | S1, S2 | placement differs |
| `d4-ny0`, `d4-ny1`; `d4-bar`, `d4-list` | Only simple cards and healthy shell | S3, S4 | missing from canvas |
| — between `d4-h-auto` and `d4-h-herdr` | No Interrupt | I | missing from canvas |
| `d4-h-meta`, `d4-h-auto`; `d4-m-bg`, `d4-s-b`; `d4-comp` | No branch/inherited-autonomy alternative, author/source, or alternate history/delivery/attachment controls | T3, T4, T6. A running tool also can have a live thought before it; Dogsled-specific tools use a structured call panel (`agent_view.rs:2111–2133`). | missing from canvas |
| `d4-m-w` | Owner timestamp below bubble | T3 | placement differs |
| `d4-fold` | `{n} steps · {duration}` | `Worked for {duration} · {n} thoughts · {n} tool calls`, with separate context/check-in/post-reply cases. No prior `steps` fold label found (`agent_view.rs:1800–1824,1854–1884`). | wording differs |
| `d4-fold` | One folded stretch in the active turn before its running tool | Main doesn't fold the newest turn while active; older turns can fold each stretch, with its own timeline time and disclosure (`agent_view.rs:1690–1693,1712–1745,1953–1965`). The fold can stay if explicitly shown as an earlier turn. | placement differs |
| `d4-comp-ph`; `d4-comp-att` | Visible `Message this agent`; `Attach` | T1, T2, respectively | removed by `425d2935` (`d4-comp-ph`); wording differs (`d4-comp-att`) |
| `d4-now-s` | Repeats lead title | T5 | not on main |
| `d4-td-h`, `d4-td0`–`d4-td4` | `Todos`, then a flat, completed-first list | Body header adds `{completed} of {total}`. Collapsible groups are `In progress`, `Pending`, `Completed`, `Abandoned`, in that order; active items can show worker, description and children (`agent_view.rs:2624–2669,2701–2707`). | placement differs |

### d5 — Question · 65 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `d5-l-rondo`, `d5-l-dogsled`; `d5-ny0-a`, `d5-ny1-a` | Reversed groups; ages beside titles | S1, S2 | placement differs |
| `d5-ny0`, `d5-ny1`; `d5-bar`, `d5-list` | Only simple cards and healthy shell | S3, S4. The selected question card correctly opens the form with no **Answer** button. | missing from canvas |
| — beside `d5-h-close` | Only × Close session | Separate × **Show conversation** switches away from the form without closing the agent. **Interrupt** also remains in this header. Keep both distinct from **Close session** (`agent_view.rs:1233–1259`). | missing from canvas |
| `d5-h-meta`, `d5-h-auto` | No alternate branch or inherited-autonomy state | T4 | missing from canvas |
| `d5-fa` | Form age `{n} m` | Form age `{n}m`; **sidebar** age uses the space (`question_form.rs:137–145,199–203`; `app.rs:1235–1241`). | wording differs |
| `d5-o1-r`, `d5-count`; — after choices | `Recommended` option unselected; `0 of 1 answered`; no choice detail | A recommendation preselects unless marked `slight`; the ordinary initial count is `1 of 1 answered` here. A selected named choice opens `More context (optional)`; **Other** opens required `Your answer`. Label this as slight if zero is intended (`question_form.rs:250–268,293–316,731–759`). | missing from canvas |
| — in `d5-dec` and question body | No stale-form variant or slots for supplied context | Footer shows `Last known question. Answers are disabled until it is confirmed.` and disables both decisions. Description, weight, context, content and media render when supplied (`question_form.rs:198–229,250–255,552–583`). | missing from canvas |
| `d5-td0`, `d5-td1` | Flat todo panel for the pictured remote lead | Todos come from the board only for a `local` owner; otherwise the pane says `No todos are recorded for this agent.` When populated, use the accordion structure from d4 (`agent_view.rs:897–912,2624–2647`). | not on main |

### d6 — Plan review · 61 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `d6-l-rondo`, `d6-l-dogsled`; `d6-ny0-a`, `d6-ny1-a` | Reversed groups; ages beside titles | S1, S2 | placement differs |
| `d6-ny0`, `d6-ny1`; `d6-bar`, `d6-list` | Only simple cards and healthy shell | S3, S4 | missing from canvas |
| `d6-h-rev`, `d6-tabs`; — under title | `Revision 1` as a trailing badge, `Plan` on a second row, no lead context | Revision is plain metadata under the title, followed by lead, role and repository. The Plan/Changes tab list is alongside the heading, before Close (`review_view.rs:899–925`; `web/assets/review.css:25–59`). Revision 1 correctly has no Changes tab. | placement differs |
| `d6-nt`, `d6-nt-b` | Saved note contains just the comment | The note card shows the exact selected quote, comment, optional images, **Edit note** and **Delete note**. Selecting text opens an editor with Save, Quote in message and image attachment (`review_view.rs:793–809,866–890,973–989,1096–1136`). | missing from canvas |
| `d6-dec` | Only `Request changes` and `Approve plan` | The same pinned footer has a visible textarea, accessible name **Note for the whole plan**. The simpler change-request path is typing there: **Request changes** requires a nonblank general note **or** an annotation. The field is not an approval-only note (`review_view.rs:594–603,825–826,956–970`). `12d63ff9` removed its visible label, not the field. | missing from canvas |

### d7 — Team · 77 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `d7-l-rondo`, `d7-l-dogsled`; `d7-ny0-a`, `d7-ny1-a` | Reversed groups; ages beside titles | S1, S2 | placement differs |
| `d7-ny0`, `d7-ny1`; `d7-bar`, `d7-list` | Only simple cards and healthy shell | S3, S4 | missing from canvas |
| — by `d7-h-close` | No Interrupt | I | missing from canvas |
| `d7-h-meta` | `waiting on its workers · lead · pi` | Header uses coarse agent state; the end-state wording **Waiting on its workers** belongs in Now, where the canvas already uses it (`agent_view.rs:1005–1014,1196–1201,2208–2213`; `end_state.rs:11–18`). No header equivalent/removal found. | placement differs |
| `d7-h-auto`, `d7-m-bg`, `d7-s-b`, `d7-comp`; `d7-m-w` | Plain header and unattributed chat; owner time below bubble | T3, T4, T6 | placement differs |
| `d7-comp-ph`; `d7-comp-att` | Visible `Message this agent`; `Attach` | T1, T2 | removed by `425d2935` (`d7-comp-ph`); wording differs (`d7-comp-att`) |
| `d7-now-s`; — at `d7-now` and selected sidebar row | Lead name in Now and no member pips | T5. A waiting lead also shows per-member pips in **both** Now and its sidebar row (`agent_view.rs:1121–1133,2247–2256`; `board.rs:228–242,425–436`; `end_state.rs:95–130`). | missing from canvas |
| `d7-g0-0-k`, `d7-g1-0-k`, `d7-g1-1-k`, `d7-g2-0-k`, `d7-g2-1-k`; `d7-g1-1-s` | Kind in a right-hand column; `Running · {duration}` below a job | Main stacks title, `Worker`/`Job` phase line (optional `· closed` / live clock), optional branch and fresh board activity. It doesn't render a dedicated job outcome/duration line. Preserve actual row buttons for eligible workers, not jobs or closed/dropped/ended workers (`workers.rs:93–128,145–154`; `web/assets/console.css:1255–1267`). No prior `Passed ·` Team renderer found. | placement differs |
| `d7-g2-1`, `d7-g2-1-n`, `d7-g2-1-s`, `d7-note` | Successful command under `Done`, with `Passed · …`; “grouped as Needs you, Working and Done” | #521 also added **Ended** as a group. A recorded ended command belongs there even when exit is zero; `Done` is for Done/Closed. The Team card is status-only, not an exit-result view (`workers.rs:18–46,81–90,104–128`; `src/observation/project/lead_teams.rs:214–224`, `src/board.rs:818–827`). | not on main |

### d8 — Finished lead · 64 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `d8-l-rondo`, `d8-l-dogsled`; `d8-ny0-a`, `d8-ny1-a` | Reversed groups; ages beside titles | S1, S2 | placement differs |
| `d8-ny0`, `d8-ny1`; `d8-bar`, `d8-list` | Only simple cards and healthy shell | S3, S4 | missing from canvas |
| — by `d8-h-close` | No Interrupt | I; idle alone doesn't remove the control | missing from canvas |
| `d8-h-meta`, `d8-h-auto`, `d8-m-bg`, `d8-s1-b`, `d8-comp`; `d8-m-w` | Plain header and unattributed chat; owner time below bubble | T3, T4, T6. If “finished” means an explicit `end_turn(done)` rather than an idle lead that replied, main also draws its **Done** glyph/label in Now and the pinned reply (`agent_view.rs:1827–1836,1937–1943,2208–2252`; `end_state.rs:11–18`). | placement differs |
| `d8-comp-ph`; `d8-comp-att` | Visible `Message this agent`; `Attach` | T1, T2 | removed by `425d2935` (`d8-comp-ph`); wording differs (`d8-comp-att`) |
| `d8-now-s` | Lead name in Now | T5 | not on main |
| `d8-pr0-s`, `d8-pr1-s`, `d8-pr2-s` | `Merged · {member}` as one subtitle | **Merged** is a separate state beside number/title. Secondary line is `{member} · {checks}`, with optional `· {author}`; check labels include `Checks pass` and `Checks unknown` (`lead_work.rs:227–262`; `web/assets/console.css:1423–1445`). | placement differs |
| `d8-pr0-t`, `d8-pr1-t`, `d8-pr2-t` | Plain rows; no link affordance or stated action | The entire GitHub PR row opens the PR in a new tab; main also has reading, stale, unavailable and empty notices (`lead_work.rs:136–158,215–223,264–272`). | missing from canvas |

### d9 — One delayed host · 56 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `d9-l-rondo`, `d9-l-dogsled`; `d9-ny0-a`, `d9-ny1-a` | Reversed groups; ages beside titles | S1, S2 | placement differs |
| `d9-ny0`, `d9-ny1`; `d9-bar`, `d9-list`, `d9-bar-need` | Only simple cards and complete inbox tally | S3, S4. A delayed host can have an inbox gap; then omit the top need-you count and show the partial count in the list. Delay alone doesn't prove the inbox is partial (`app.rs:369–399,844–869,1041–1049,1124–1134`). | missing from canvas |
| `d9-hd`, `d9-hd-t`, `d9-hd-a` | Floating panel down in the transcript with `{host} · Updates delayed` and age `{n} m ago` | Native popover attached to the clicked **meter button**, immediately below the bar (`top: 44px`); header has separate host and state fields, no `·`, and the age format is `{n}m ago` (`host_meter.rs:25–65,96–101`; `web/assets/console.css:247–275`). “Its details open under it” in `d9-note` is not what the drawing shows. | placement differs |
| — between `d9-hd-c` and `d9-hd-d` | No diagnostics disclosure or check feedback | A supplied host reason or diagnostics adds **Details**. Button reads `Requesting…` during the check, then shows `Check requested.` or `Could not check {host}: …`; it is unavailable when paused and absent for local (`app.rs:1052–1056`; `host_meter.rs:67–90`). | missing from canvas |
| `d9-now`, `d9-now-c`, `d9-now-e`, `d9-h-auto`, `d9-h-herdr`, `d9-h-close`, `d9-comp` and children | The lead **on the delayed host** has live `Idle` activity, counts, clock and apparently usable writes | Reachability fences this lead. Show `Last known conversation` or `Waiting for {host} to load this conversation.` Now is `Disconnected` / `Agent state unavailable`, without live counts/clock. Disable composer, Pi settings, agent autonomy, Herdr, Interrupt and Close for that host (`app.rs:44–52,933–945`; `agent_view.rs:1015–1033,1095–1100,1129–1133,1163–1180,1241–1259,2250–2282`). Don't make the meter the only place that signals stale work. | not on main |
| `d9-now-s`, `d9-td-h`, `d9-td0`–`d9-td2`, `d9-l-rondo-3-r` | Lead name as current step and local-style todo progress for a remote owner | T5. Both sidebar progress and the Todos body use local-owner data; the no-todo text is `No todos are recorded for this agent.` (`board.rs:159–179`; `agent_view.rs:897–912,2624–2628`). | not on main |
| `d9-m1-w`; `d9-comp-ph`; `d9-comp-att` | Time below owner bubble; visible `Message this agent`; `Attach` | T3, T1, T2, respectively | placement differs (`d9-m1-w`); removed by `425d2935` (`d9-comp-ph`); wording differs (`d9-comp-att`) |

**Phone convention:** I accept proposed one-column layouts, back navigation, the Hosts sheet, Chat/detail tabs and abbreviated names. **M** below is a repeated frame-note gap: no place named in the frame note for the fleet **Metrics** and fleet **Autonomous** controls (`app.rs:1020–1039`; Metrics opens a real screen with window/group/filter controls, `metrics.rs:45–65`). The plan says to put both in a menu (`plans/momokaya-app.md:239–242` on main), but no frame note maps them; the p4 note maps **agent** autonomy, not fleet autonomy. No reportable defect just because there is no Metrics screen among these frames.

### p2 — Home · 30 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `p2-l-rondo`, `p2-l-dogsled` | Repository groups in reverse order | S1; the phone proposal otherwise keeps the desktop's grouping. | placement differs |
| `p2-ny` | No count for the Needs you group | The desktop group has its own count, including partial state; the fleet badge isn't a substitute when the fleet count is suppressed (`app.rs:1041–1047,1124–1134`). | missing from canvas |
| `p2-comp`, `p2-comp-repo`, `p2-note` | Docked composer has repo, model and Send, but no destination for image attachment, effort, location or repo search | New has all four (`new_lead.rs:286–307,512–542`; `agent_view.rs:2503–2519`; `model_picker.rs:162–173,200–216`). The note names repository decisions below the fold and the New alternative, so neither of those is counted as dropped. | missing from canvas |
| `p2-bar`, `p2-note` | No named menu path | M | missing from canvas |

### p3 — After Send · 9 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `p3-comp`, `p3-comp-ph`, `p3-comp-model`, `p3-comp-effort`, `p3-comp-att`, `p3-comp-send`, `p3-more` | `Starting` with a live session composer and an unexplained session menu | Same pending-vs-bound split as d3; nothing session-specific to operate until the bound view opens (`app.rs:1071–1082`; `new_lead.rs:224–254`). | not on main |
| `p3-meta`, `p3-m-w`, `p3-st`, `p3-st-s`, `p3-note` | `Starting · {repo}`, timestamped prompt, standalone launch paragraph; note only covers Saving/Starting/Ready and failed | The opening header is title only; `You` and launch status are on the pending record, with no timestamp. The service sentence is the status title. The distinct unconfirmed and uncertain cases are missing (`new_lead.rs:197–250`; `agent_view.rs:308–319`). | placement differs |
| `p3-bar`, `p3-note` | No named fleet menu path | M | missing from canvas |

### p4 — Lead at work · 25 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `p4-fold` | `steps` fold immediately before current live tool | Same fold behavior as d4: show a closed past stretch, not folded work from the active turn (`agent_view.rs:1690–1745,1800–1824`). | placement differs |
| `p4-comp-ph` | Visible `Message this agent` | T1; same removed placeholder | removed by `425d2935` |
| `p4-more`, `p4-note`; `p4-bar` | Menu accounts for agent Autonomous, Herdr and Close only | **Interrupt** has no named destination (I). Fleet actions have no named destination (M). | missing from canvas |

### p5 — Question · 19 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `p5-tabs`, `p5-note` | Persistent `Question` and `Chat` tabs | The pending form occupies Chat; **Show conversation** is the dedicated toggle. There was a `Questions {count}` pending tab; `425d2935` removed that tab. No exact singular **Question** tab removal found (`agent_view.rs:1139–1182,1209–1238`). | removed by `425d2935` |
| `p5-o1-r`, `p5-count`, `p5-note` | Unselected `Recommended` option, zero answered; no place for choice text fields | Same as d5: normal recommendations preselect; `slight` doesn't. Preserve optional context after selection and the required **Other** answer field (`question_form.rs:263–268,293–316,731–759`). | missing from canvas |
| `p5-more`, `p5-note`; `p5-bar` | Menu contents unspecified | Name a destination for agent **Autonomous**, **Herdr**, **Interrupt**, and **Close session**. Unlike p4, this note names none. Fleet actions are also unplaced (M; `agent_view.rs:1221–1272`). | missing from canvas |

### p6 — Plan review · 19 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `p6-tabs`, `p6-c2-n`, `p6-nt`, `p6-nt-k`, `p6-note` | `Your notes {n}` plus inline `Your note` and a line count badge; “the review of main” | Main's narrow tab says `Notes {n}` and contains the note cards. Main marks text in Plan, but doesn't insert note cards or comment-count buttons into the document. Inline notes are a proposed behavior here, not a port of main (`review_view.rs:787–792,866–890,914–953`). No exact prior inline `Your note` found. | not on main |
| — at `p6-dec` | No whole-plan note field | The pinned **Note for the whole plan** textarea is part of review and can enable **Request changes** even without a text annotation (`review_view.rs:594–603,825–826,956–970`). | missing from canvas |
| `p6-back`, `p6-tabs`, `p6-note`; `p6-bar` | Back and Plan/notes only; no named mapping for exiting review or revising it | Map Back explicitly to **Close plan review** (returns to the same conversation), and name **Changes** for later revisions. Fleet actions are also unplaced (M; `agent_view.rs:1299–1309`; `review_view.rs:835–849,914–923`). | missing from canvas |

### p7 — Team · 28 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `p7-g2-1`, `p7-g2-1-n`, `p7-g2-1-s`, `p7-note` | Passed job under Done; “A job shows a result, not a chat.” | Jobs don't open chat, but this tab also doesn't show a job result panel or synthesize `Passed`. Ended commands and dropped members go in **Ended**, separately from **Done** (`workers.rs:18–46,104–128`; `src/board.rs:818–827`). | not on main |
| `p7-g1-1-s` | `Running · {duration}` as a dedicated job summary | Team uses kind, optional board clock, branch and fresh activity, not that result/status field (`workers.rs:104–117`). | not on main |
| `p7-more`, `p7-note`; `p7-bar` | Worker navigation named, but no named agent/fleet menu contents | Map the existing agent autonomy, Herdr, Interrupt and Close controls; fleet actions M (`agent_view.rs:1221–1272`). **Back to lead** for an eligible worker is correct (`workers.rs:168–188`). | missing from canvas |

### p8 — Finished lead · 12 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `p8-pr0`, `p8-pr1`, `p8-pr2`; `p8-pr0-s`, `p8-pr1-s`, `p8-pr2-s` | Lists merged PRs, without a named link action or checks | GitHub rows are links; row metadata includes attribution and checks, with optional author (`lead_work.rs:236–267`). The absent receipt and decision card are correct. | missing from canvas |
| `p8-more`, `p8-note`; `p8-bar` | No named agent/fleet menu contents | Map agent autonomy, Herdr, Interrupt and Close; fleet actions M (`agent_view.rs:1221–1272`). | missing from canvas |

### p9 — One delayed host · 31 correct

| Element (node id) | Canvas says | Main says (file:line) | Verdict |
|---|---|---|---|
| `p9-hd`, `p9-note` | Host-delay details only; no stale state in the selected lead's visible transcript | Preserve `Last known conversation` or the waiting state, and fence write actions to the delayed host. The sheet can move the host UI, not replace the lead's stale state (`app.rs:44–52,933–945`; `agent_view.rs:1015–1033,1163–1180,1241–1259`). | missing from canvas |
| — behind `p9-sheet`; `p9-more`, `p9-note`; `p9-bar` | Note never locates composer or agent/fleet actions when the sheet closes | Preserve the Chat composer in its disabled state during the outage, and name the agent menu destinations. Fleet actions M (`agent_view.rs:1174–1180,1221–1272`). | missing from canvas |
| `p9-hd`, `p9-hd-d` | `Check now` with no map for diagnostic disclosure or check feedback | Keep the conditional **Details** control and the requesting/result states in the sheet (`host_meter.rs:67–90`). The separate meters, last-known reading and retry action themselves are supported. | missing from canvas |

### Five findings most likely to anger the owner

1. **d3/p3 invent a writable session before it exists.** “As on main” hides the distinction between the pending opening record and the bound lead. No second Send or session settings during Starting.
2. **d6/p6 remove the simplest way to ask for changes.** Restore the whole-plan note field in the pinned footer, with the actual eligibility rule for **Request changes**.
3. **d5/p5 misroute the way back to chat.** Keep **Show conversation** separate from **Close session**; don't revive the old pending tab under a new label.
4. **d7/p7 repeat an incomplete #521 rule and invent job results.** Add **Ended** and move successful ended jobs there. A Team row is not a result viewer.
5. **d9/p9 show host delay without carrying it through to the lead.** Preserve read-only last-known history, mark the lead disconnected, and disable its actions until it is reachable.

### Not checked

Sign-in, the approved Home-as-composer / “Since you left” exception, sample values, and the legend's stand-ins were excluded. I read the selected render paths and their conditional states; I did not audit unrelated Metrics, Files or Decisions screen designs, backend effects beyond the relevant state mapping, browser interactions, pixel fidelity or accessibility behavior at runtime. No builds, tests, repository edits, commits, or delegation.

done