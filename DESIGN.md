---
name: Dogsled
description: Trailhead, the shared design system for the Dogsled web, iOS, and Android shells.
colors:
  background: "#F8FBFF"
  surface: "#FFFFFF"
  sunken: "#EAF4F8"
  raised: "#FFFFFF"
  selected: "#E1EDF6"
  line: "#D9E1E6"
  border: "#708090"
  text: "#111318"
  text-muted: "#4B5764"
  text-dim: "#5F6E7E"
  primary: "#2E6F9E"
  on-primary: "#FFFFFF"
  focus: "#2E6F9E"
  primary-soft: "#E1EDF6"
  waiting: "#F2C64D"
  on-waiting: "#111318"
  waiting-text: "#7A5600"
  waiting-soft: "#FCF1CC"
  running: "#1F6B55"
  running-soft: "#DCEFE8"
  error: "#B3261E"
colors-dark:
  background: "#111318"
  surface: "#191C21"
  sunken: "#0B0D10"
  raised: "#25282C"
  selected: "#2B3139"
  line: "#2A2F36"
  border: "#708090"
  text: "#F8FBFF"
  text-muted: "#B3BDC8"
  text-dim: "#8491A0"
  primary: "#8CD7F5"
  on-primary: "#111318"
  focus: "#8CD7F5"
  primary-soft: "rgb(140 215 245 / 14%)"
  waiting: "#F2C64D"
  on-waiting: "#111318"
  waiting-text: "#F2C64D"
  waiting-soft: "rgb(242 198 77 / 14%)"
  running: "#7FD8B0"
  running-soft: "rgb(127 216 176 / 14%)"
  error: "#F2B8B5"
typography:
  headline:
    fontFamily: "Nunito, system-ui, sans-serif"
    fontSize: "24px"
    fontWeight: 800
    lineHeight: 1.5
  title:
    fontFamily: "Nunito, system-ui, sans-serif"
    fontSize: "18px"
    fontWeight: 800
    lineHeight: 1.5
  body:
    fontFamily: "Inter, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.5
    fontFeature: "tnum"
  prose:
    fontFamily: "Inter, system-ui, sans-serif"
    fontSize: "15px"
    fontWeight: 400
    lineHeight: 1.6
  label:
    fontFamily: "Inter, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 500
    lineHeight: 1.5
  code:
    fontFamily: "Geist Mono, ui-monospace, monospace"
    fontSize: "0.875em"
    fontWeight: 400
    lineHeight: 1.6
rounded:
  sm: "7px"
  md: "10px"
  lg: "14px"
  pill: "9px"
spacing:
  xxs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.on-primary}"
    rounded: "{rounded.md}"
    padding: "0 16px"
    height: "40px"
  button-outline:
    textColor: "{colors.text}"
    rounded: "{rounded.md}"
    padding: "0 16px"
    height: "40px"
  button-primary-disabled:
    backgroundColor: "{colors.raised}"
    textColor: "{colors.text-dim}"
  button-icon:
    textColor: "{colors.text-muted}"
    rounded: "{rounded.sm}"
    size: "30px"
  segmented-tabs:
    backgroundColor: "{colors.sunken}"
    textColor: "{colors.text-muted}"
    typography: "{typography.label}"
    rounded: "{rounded.sm}"
    padding: "2px"
  segmented-tab-active:
    backgroundColor: "{colors.selected}"
    textColor: "{colors.text}"
    height: "24px"
  badge-count:
    backgroundColor: "{colors.sunken}"
    textColor: "{colors.text}"
    rounded: "{rounded.pill}"
    padding: "0 7px"
    height: "18px"
  badge-count-waiting:
    backgroundColor: "{colors.waiting}"
    textColor: "{colors.on-waiting}"
  composer:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.lg}"
    padding: "10px 10px 8px 14px"
  waiting-card:
    backgroundColor: "{colors.waiting-soft}"
    textColor: "{colors.waiting-text}"
    rounded: "{rounded.lg}"
    padding: "10px 12px"
  owner-message:
    backgroundColor: "{colors.raised}"
    textColor: "{colors.text}"
    rounded: "{rounded.lg}"
    padding: "10px 14px"
  work-fold:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.lg}"
    padding: "9px 14px"
  review-note:
    backgroundColor: "{colors.raised}"
    rounded: "{rounded.lg}"
    padding: "10px 12px"
---

# Trailhead design system

**Status.** The web console uses the shared Trailhead color roles and the three brand faces. The layout of the rail, the list column and the screens follows unit by unit ([plan](plans/trailhead-redesign.md)).

## Overview

**Creative North Star: Trailhead.** The owner chose direction A on 2026-12-09. Dogsled opens to the Inbox. The same four destinations, brand, and system appearance apply on desktop web, mobile web, iOS, and Android. The [wireframes](plans/trailhead-redesign.squig.json) and [mock captures](plans/trailhead-redesign/) show the layouts.

## Design rules

The owner approved these rules on **2026-12-09**:

| Rule | Trailhead |
| --- | --- |
| Inbox first | The Inbox opens first. Each ask gets a full page and one decision bar. |
| Inbox count is always visible | Every screen shows the Inbox count. On the web, the list column is the last column to fold. This replaces the Needs You Never Folds Rule. |
| One Meaning Rule | Butter means waiting on the owner. Pine or mint means running. Alpine blue or sky means selection, focus, links, or the primary action. Red means an error or a destructive action. State colors are not decoration. |
| Mono Means Machine Rule | Use Geist Mono on the web and system monospace on native platforms for machine text: code, diffs, paths, commands, branches, IDs, hosts, and times. Interface labels and prose are not monospaced. |
| Fixed Viewport Rule | The web document never scrolls. Persistent controls stay in place, and content scrolls in bounded regions without clipping. |
| No Pinned Theme Rule | Every shell follows the system light or dark setting. The palette comes from Momokaya, not from Herdr's terminal theme. |
| Two brand shadows | Use `sm` for the selected row and composer. Use `md` for dialogs, sheets, and menus. This replaces the Flat Console Rule. |
| Sled Run and end states | Sled Run remains the loading treatment. End-state glyphs become icons in labeled state pills. |
| Platform controls | Dogsled owns tokens and compositions. Every control comes from the platform or the adopted component library. |
| Native parity | Inbox, Leads and thread, New lead, and Fleet are available on the web, iOS, and Android. |

## Colors

Trailhead uses the Momokaya Cool Alpine palette. Each role has a light and dark value. The shared tokens keep the template names `background`, `primary`, and `on-primary` for the plan's ground, accent, and on-accent roles. The `focus` role uses the `primary` values.

| Token role | Light | Dark | Use |
| --- | --- | --- | --- |
| `background` | `#F8FBFF` (snow) | `#111318` (ink) | The page |
| `surface` | `#FFFFFF` (panel) | `#191C21` | Cards, the rail, and the main pane |
| `sunken` | `#EAF4F8` (ice) | `#0B0D10` | Tracks, chips, and inline code |
| `raised` | `#FFFFFF` | `#25282C` (charcoal) | Overlays and sheets |
| `selected` | `#E1EDF6` | `#2B3139` | Selected rows and tabs |
| `line` | `#D9E1E6` (mist) | `#2A2F36` | Decorative rules only |
| `border` | `#708090` (slate) | `#708090` (slate) | Field and control edges |
| `text` | `#111318` (ink) | `#F8FBFF` (snow) | Primary text |
| `text-muted` | `#4B5764` | `#B3BDC8` | Secondary text |
| `text-dim` | `#5F6E7E` | `#8491A0` | Times and the faintest metadata |
| `primary` | `#2E6F9E` (alpine blue) | `#8CD7F5` (sky) | Selection, focus, the primary action, and links |
| `on-primary` | `#FFFFFF` | `#111318` (ink) | Text on a primary fill |
| `focus` | `#2E6F9E` (alpine blue) | `#8CD7F5` (sky) | Visible keyboard focus |
| `waiting` | `#F2C64D` (butter) | `#F2C64D` (butter) | Items that wait on the owner |
| `on-waiting` | `#111318` (ink) | `#111318` (ink) | Text on a solid waiting fill |
| `waiting-text` | `#7A5600` | `#F2C64D` (butter) | Waiting text on a soft waiting fill |
| `running` | `#1F6B55` (pine) | `#7FD8B0` (mint) | Running work only |
| `error` | `#B3261E` | `#F2B8B5` | Error text and destructive actions |

Primary, waiting, and running have soft fills. In light mode the fills are `#E1EDF6`, `#FCF1CC`, and `#DCEFE8`, respectively. In dark mode each state color uses 14% opacity for its soft fill. Text on solid butter uses ink in both modes.

The owner approved keeping Dogsled values outside the palette on 2026-12-09. These are `text-muted` and `text-dim` in both themes, light `waiting-text`, the three light soft fills (the `primary-soft` value is also light `selected`), dark `surface`, dark `sunken`, dark `selected`, dark `line`, and both `error` colors. The dark soft fills are palette colors at 14% opacity. Each has a description and a contrast test in `brand/`.

The plan records these contrast measurements on 2026-12-09. Each text pair must reach 4.5:1. Field and control edges must reach 3:1 against the adjacent surface.

| Pair | Light | Dark | Minimum |
| --- | --- | --- | --- |
| `text` on `background` | 17.9 | 17.9 | 4.5 |
| `text-muted` on `background` / `surface` | 7.1 | 9.0 | 4.5 |
| `text-dim` on `sunken` / `raised` | 4.7 | 4.6 | 4.5 |
| `primary` on `surface` | 5.4 | 10.7 | 4.5 |
| `on-primary` on `primary` | 5.4 | 11.6 | 4.5 |
| `primary` on `primary-soft` / `sunken` | 4.5 / 4.8 | — | 4.5 |
| `waiting-text` on `waiting-soft` | 5.9 | 9.1 on `raised` | 4.5 |
| `on-waiting` on `waiting` | 11.5 | 11.5 | 4.5 |
| `running` on `surface` | 6.4 | 10.1 | 4.5 |
| `border` on `background` / `raised` | 3.9 | 3.7 | 3.0 |
| `error` on `sunken` / `raised` | 5.9 | 8.7 | 4.5 |
| `on-primary` on `error` | 6.5 | 10.9 | 4.5 |

Slate and ochre do not meet the text threshold on white. `line` is not a substitute for `border`.

## Typography

| Role | Web | iOS | Android |
| --- | --- | --- | --- |
| Display: headings and large numbers | Nunito 800 | Nunito through `Font.brandDisplay` | Bundled Nunito |
| Interface and prose | Inter | Semantic system fonts | System font and Material type scale |
| Machine text | Geist Mono | System monospaced design | System monospace |

The web shell bundles the three web faces. The native apps do not use the display face for body text or controls. The native rules are in [ADR 0002](docs/adr/0002-native-ios-design-system.md) and [ADR 0003](docs/adr/0003-native-android-design-system.md).

## Elevation and depth

The `sm` shadow marks the selected row and composer. The `md` shadow lifts dialogs, sheets, and menus. Both come from the brand tokens.

## Shapes and spacing

The Trailhead radius is 7 px for chips and small buttons, 10 px for buttons and fields, and 14 px for cards and the composer. Count badges use a pill. Spacing follows the 4 px grid in `brand/tokens/size.tokens.json`. Native controls keep their platform geometry.

## Brand source

On 2026-12-09 the owner chose `@oisin-ee/momokaya-brand` as the source for the palette and fonts. The token rollout starts with version 0.11.0. The `brand/` package uses `tokens.json` from that dependency as a Style Dictionary include. The shared theme maps those tokens to Dogsled roles. Shells use the generated outputs instead of raw colors.

Momo and Kaya appear in the artwork and the Sled Run loaders. The screens use `momo-head`, `kaya-head`, `momo-avatar-builder`, `kaya-avatar-reviewer`, and `duo-rounded-square`. The owner approved releasing those assets from `momokaya-brand` on 2026-12-09. No shell uses the artwork package version before its GitHub release is public.

## Layout

| Destination | Content |
| --- | --- |
| Inbox | The list of asks, with Needs you, Unread, and All filters. An ask (a plan, its open questions, or both) or a terminal prompt opens as a full page. Its single decision bar holds the actions for that ask. Dismiss sends no reply. |
| Leads | The lead list and thread. The thread contains the conversation, composer, ask card, and Now card. Todos, Team, PRs, Files, and Decisions have their own panels or tabs. |
| New lead | A desktop dialog or a phone sheet that starts a lead in the background. On phones, New lead is an action beside the Inbox, Leads, and Fleet tabs. |
| Fleet | Capacity, the fleet Autonomous switch, and [leftover branches](plans/leftover-branches.md). A paired device also has This device and Forget. There is no list of all paired devices. |

Fleet is the only screen that names machines, apart from Open in Herdr. Metrics stays a web page in the rail. It gets the Trailhead tokens without a new layout. Existing routes, bookmarks, read receipts, and composer slash commands stay. On the web, `/` opens Inbox and `/new` opens the New lead dialog.

| Web viewport | Layout |
| --- | --- |
| 1280 px and wider | 76 px rail, 384 px list column, main pane, and a 348 px side panel on a lead. |
| 1100–1279 px | The side panel folds into tabs in the lead header. The Now strip sits above the composer. |
| 800–1099 px | The list column narrows to 320 px. The lead tabs and Now strip stay. |
| Below 800 px | The tab bar replaces the rail. The list and detail are separate screens. The Inbox count stays visible. |

The core owns state, error text, and recovery actions under [ADR 0001](docs/adr/0001-typed-errors-and-region-state.md). Shells render those values. If a screen lacks a core view, the shell does not reconstruct the missing state or policy.

## Components

Use one theme layer over the official Dioxus components on the web. Keep their behavior and semantics. On native platforms use SwiftUI or Material 3 Compose. The plan identifies component candidates where the native ADRs do not already set the choice.

| Pattern | Web | iOS | Android |
| --- | --- | --- | --- |
| Navigation | `sidebar` rail or phone tab bar | `TabView` | `NavigationSuiteScaffold` |
| Rows | `item` | `List`, `Section`, `NavigationLink` | List items in a lazy column |
| Filters | `toggle_group` | Segmented `Picker` | Segmented buttons |
| Buttons | `button` | System button styles | Material buttons |
| Choices | `radio_group`, `checkbox` | `Form` with `Picker` and `Toggle` | Radio and checkbox rows |
| Fields | `input`, `textarea`, `label` | `TextField`, `TextEditor` | Material text fields |
| Lead tabs | `tabs` | Segmented `Picker` | Tab row |
| Overlays | `dialog`, `sheet`, `alert_dialog` | `sheet`, confirmation dialog | Bottom sheet, alert dialog |
| Menus and pickers | `select`, `dropdown_menu`, `combobox` | `Menu`, `Picker` | Menus |
| Avatars | `avatar` | `Image` | `Image` |
| Counts, meters, switches | `badge`, `progress`, `switch` | `Text` badge, `ProgressView`, `Toggle` | Badge, progress indicator, switch |
| Notices | `toast` | Inline error views | `RegionError` connectors |
| Icons | Lucide through `dioxus-icons` | SF Symbols | Choice belongs to unit N3 |

### Autonomous switch

The official Switch shows the current setting. Fleet mode locks the lead switch on. A worker switch is read-only. Beside the fleet switch, a note names each host whose release ignores the switches.

### End states

Each end state has a 12 px icon inside a state pill, except `reply`. The pill has an accessible text label. The lead row, Inbox row, Now card, Team tab, and pinned reply use the same icon for the same state.

| End | Icon | Where it shows |
| --- | --- | --- |
| `reply` | No end-state icon. The unread dot stays at the right edge of the row. | Lead and worker rows |
| `ask` | Butter disc with an ink `?`. | Inbox row, lead row, pinned reply |
| `blocked` | Butter square with an ink `!` when the owner must act. | Inbox row, Team tab in Needs you, pinned reply |
| `waiting` | Neutral ring with a center dot and team pips. | Lead row, Now card, pinned reply |
| `done` | Neutral disc with a check. | Team tab in Done, lead row, pinned reply |

Team pips are 7 px. Each pip shows one worker of a waiting lead, in record order. A running worker has a pine or mint dot. A worker that needs the owner has a butter square. Done has a `text-muted` ring. Idle has a `text-dim` ring. Dropped and ended workers have no pip. The group has one accessible label with the counts, such as “Workers: 1 needs you, 2 running.”

### Message timeline

The conversation has 16 px side padding. Each record has a 46 px time column and a message body. The time column shows the recorded time in 11.5 px Geist Mono, or “—” when no time exists. There is no marker track. Each message starts with its author (600 weight) and its source in `text-dim`.

An owner message has a raised bubble. An unsent message has a dashed outline and its status: Sending (with the sled track), Queued, or Sent. Thoughts use italics and `text-muted`. A finished turn folds its thoughts and tool calls into one bordered row, such as “Worked for 4m 10s · 3 thoughts · 12 tool calls.” The row opens to those records.

### Ask card and Now card

When a lead needs the owner, the thread shows an ask card that opens the full ask page. Dismiss sends no reply. On a wide lead screen, Now sits at the top of the side panel. After the panel folds, Now sits above the composer. It shows the live phase, current todo, and the turn's counts for thoughts and tool calls. When live detail is unavailable, the card shows the coarse agent state and says that the detail is unavailable.

### Loaders

The owner chose Sled Run on 2026-12-09. No loading state uses words alone. The words have no ellipsis and serve as the status that a screen reader announces:

- **Sled run:** Momo (left, blue eyes) and Kaya (right, brown eyes) ride their sled past the mountains above the words. The sled faces left. The `line` ridge, `border` pines, and `text-dim` snow dashes move right. The sled bobs and tilts over bumps. The heads nod at different rates, and the ears flap. Kaya's scarf tails stream and her tail wags. The runners throw up snow puffs in `text`.
- **Sled rig:** The rig lives in momokaya-brand, in `brand/animation/sled-run/`. GPT Image drew the duo in the Momokaya sticker style from the README picture (`rig-prompt.txt`). `rig.toml` defines the pieces, pivots, and sine waves. `derive.py`, run from the root of this repository, writes the pieces and rig code for all three shells. The rig file, not the generated files, owns changes to the movement. `brand/animation/README.md` in momokaya-brand explains the whole process.
- **Sled track:** Inline progress such as Saving, Uploading image, Sending, or Requesting. A 20 px sled in `text-muted` moves left along a 34 px `sunken` track. The dogs do not appear in the small loader.
- **Reduced motion:** The web honors `prefers-reduced-motion`. iOS honors Reduce Motion, and Android honors Remove animations. The scene stays still, and the small sled rests in the center of the track.
- **Skeletons:** Known shapes such as the lead list and Metrics can still use skeletons. A determinate meter is not a loader.

The web uses `sled.rs`. iOS uses `SledRunView` and `SledLabel`. Android uses `LoadingContent` and `LoadingLabel`.
