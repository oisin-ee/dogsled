# Trailhead: one design system for the web, iOS and Android shells

**Plan, revision 5 · 10 December 2026.** Every unit is on main. The owner made the approved mocks the acceptance spec, element by element, on every platform. So unit C2 (#760) added the core data that the shells lacked, and units W7 (#765), N9 (#764) and N10 (#766) filled each shell slot that waited for it. The release candidate still owes the heavy checks: the first iOS compile, `android:check` with Android Lint, `web:clippy` and `web:test`, the captures of every platform against the mocks, and the live proof (send, Start, Check now, Drop, the ask actions, the transcript). Since #769, a unit lands through `scripts/land-pr.py` as a machine-host job, not through a hosted `ci.yml` dispatch.

**Revision 4 · 10 December 2026.** B0, T0 and D1 are on main. Revision 4 records them, corrects two wrong statements of the approved text (a contrast row and the count of values outside the palette), names the package that ships the artwork, and adds the section "How a unit is proved". That section is new and the owner has not seen it: no unit that changes Rust, Swift or Kotlin can be compiled under the current rules, so those units wait for the owner's choice.

**Revision 3 · 9 December 2026.** The owner approved revision 2 on 9 December 2026. Revision 3 records that approval and two corrections that the lead made before the first brief: T0 keeps the role names of the template, and the `portal` roles leave in W1a, not in T0. W1 is now two units.

**Revision 2.** The owner answered the seven open decisions of revision 1. Revision 2 recorded the answers, added unit B0 for the brand artwork, added the `error` role, and gave Android the display face.

**Revision 1.** The owner compared three directions as mocks and chose direction A, "Trailhead", with the theme following the system setting. Revision 1 turned that choice into a design system, screens and units.

- Wireframes: `plans/trailhead-redesign.squig.json` (twelve frames, grouped by feature and then by size).
- Pictures of the chosen mock: `plans/trailhead-redesign/` (three captures of direction A).
- The mock itself was throwaway HTML and is not in the repository.

## Goal

1. The web shell, the iOS app and the Android app show one brand: the Momokaya Cool Alpine palette, the Momokaya type trio, and Momo and Kaya.
2. Every surface has the same four destinations: Inbox, Leads, New lead and Fleet.
3. Every control is a library component or a platform component. Dogsled owns tokens and compositions, not controls.
4. The theme follows the system setting on every surface.

## What is wrong today

| Finding | Evidence |
| --- | --- |
| The web console uses its own palette and type. | `brand/tokens/palette.tokens.json` (`color.console`: slate, indigo), `brand/tokens/font.tokens.json` (IBM Plex Sans, JetBrains Mono) |
| The native apps use a third look. | `brand/tokens/theme.tokens.json`: `primary` is `green.800`, the template default. `apps/ios/Sources/BrandColors.swift` exposes only that tint. |
| Neither look is the Momokaya brand. | `momokaya-brand/brand/GUIDELINES.md`: Cool Alpine palette; Nunito, Inter and Geist Mono |
| The console is dark in both appearances. | `theme.tokens.json`, `portal` description: "The console is dark in both appearances" |
| The web controls are already library components. The look is 4,346 lines of Dogsled CSS. | `apps/web/src/components/` (25 official Dioxus components); `apps/web/assets/*.css` (`console.css` is 2,108 lines) |
| Native rows are plain text. | `apps/ios/Sources/Home/NeedRow.swift`: four `Text` lines. `apps/android/.../shell/PortalScreen.kt`: stock `android.R.drawable` icons |
| The native apps have no thread, no todos, no team and no way to start a lead. | `apps/ios/Sources/Home/HomeStack.swift`: Needs you, Hosts, inbox detail and a message screen only |
| The core already serves those screens. | `crates/dogsled-core/src/app.rs`, `ViewModel`: `home`, `inbox`, `review`, `thread`, `team`, `lead` |
| On a phone, the web shell is the desktop layout folded. | Captures of the 0.51.0 portal at 390 px (9 December) |

## Decisions the owner made

All on 9 December 2026, in two forms.

1. Direction A, "Trailhead": inbox first, and each ask is a full page with one decision bar.
2. The theme follows the system setting.
3. The native apps get full parity: Inbox, Leads and thread, New lead, and Fleet on iOS and Android.
4. Android uses Nunito for headings. ADR 0003 is amended, with the limits that ADR 0002 sets for iOS.
5. The palette and the fonts come from `@oisin-ee/momokaya-brand`, as a dependency.
6. The missing artwork is released from `momokaya-brand`. The owner authorized that work in that repository.
7. The values that the palette does not have are Dogsled roles, each with a contrast test.
8. Shadows replace the Flat Console Rule. "The Inbox count is always visible" replaces the Needs You Never Folds Rule.
9. Dogsled keeps a red `error` role. The owner did not take the recommendation to follow the brand, which has no red.

## Design system

### Colour roles

The palette is the Cool Alpine palette of `momokaya-brand`. A role has one light value and one dark value. The names in brackets are palette names.

Three roles of this table keep the names that the template gives them in `brand/tokens/theme.tokens.json`: `ground` is `background`, `accent` is `primary`, and `on-accent` is `on-primary`. The template's `focus` role takes the `accent` values. The contrast test, the iOS colour bridge and the Android Material roles read those names, so a rename is not one unit.

| Role | Light | Dark | Use |
| --- | --- | --- | --- |
| `ground` | `#F8FBFF` (snow) | `#111318` (ink) | The page |
| `surface` | `#FFFFFF` (panel) | `#191C21` | Cards, the rail, the main pane |
| `sunken` | `#EAF4F8` (ice) | `#0B0D10` | Tracks, chips, inline code |
| `raised` | `#FFFFFF` | `#25282C` (charcoal) | Overlays and sheets |
| `selected` | `#E1EDF6` | `#2B3139` | The selected row and tab |
| `line` | `#D9E1E6` (mist) | `#2A2F36` | Decorative rules. Not a field border |
| `border` | `#708090` (slate) | `#708090` (slate) | Field and control edges |
| `text` | `#111318` (ink) | `#F8FBFF` (snow) | Primary text |
| `text-muted` | `#4B5764` | `#B3BDC8` | Secondary text |
| `text-dim` | `#5F6E7E` | `#8491A0` | Times and the faintest metadata |
| `accent` | `#2E6F9E` (alpine blue) | `#8CD7F5` (sky) | Selection, focus, the primary action, links |
| `on-accent` | `#FFFFFF` | `#111318` | Text on an accent fill |
| `waiting` | `#F2C64D` (butter) | `#F2C64D` (butter) | Only what waits on the owner |
| `on-waiting` | `#111318` (ink) | `#111318` (ink) | Text on a solid waiting fill |
| `waiting-text` | `#7A5600` | `#F2C64D` | Waiting text on a soft waiting fill |
| `running` | `#1F6B55` (pine) | `#7FD8B0` (mint) | Only running work |
| `on-running` | `#FFFFFF` | `#111318` (ink) | Text on a solid running fill |
| `error` | `#B3261E` | `#F2B8B5` | Error text and destructive actions |

Each state colour also has a soft fill: the colour at 14% in the dark theme, and a fixed tint in the light theme (`#E1EDF6`, `#FCF1CC`, `#DCEFE8`).

Measured WCAG contrast of the pairs that a reader sees together (computed 9 December 2026):

| Pair | Light | Dark | Need |
| --- | --- | --- | --- |
| `text` on `ground` | 17.9 | 17.9 | 4.5 |
| `text-muted` on `ground` / `surface` | 7.1 | 9.0 | 4.5 |
| `text-dim` on `sunken` / `raised` (the worst surface) | 4.7 | 4.6 | 4.5 |
| `accent` on `surface` | 5.4 | 10.7 | 4.5 |
| `on-accent` on `accent` | 5.4 | 11.6 | 4.5 |
| `accent` on its soft fill / on `sunken` | 4.5 / 4.8 | — | 4.5 |
| `waiting-text` on its soft fill, over `surface` / `raised` | 5.9 | 7.7 / 6.6 | 4.5 |
| `accent` and `running` on their soft fills, over `raised` (the worst surface) | — | 6.6 / 6.3 | 4.5 |
| `on-waiting` on `waiting` | 11.5 | 11.5 | 4.5 |
| `running` on `surface` | 6.4 | 10.1 | 4.5 |
| `border` on `ground` / `raised` (the worst surface) | 3.9 | 3.7 | 3.0 |
| `error` on `sunken` / `raised` (the worst surface) | 5.9 | 8.7 | 4.5 |
| `on-accent` on an `error` fill | 6.5 | 10.9 | 4.5 |

Revision 4 corrected two rows. The approved table said "`text` on `waiting`" at 11.5 in both themes. That figure is ink on butter; in the dark theme `text` is snow, and snow on butter is 1.56. The design puts ink on a butter fill through `on-waiting`, so the row now names that role. The dark figure for `waiting-text` was measured on plain `raised`, not on the soft fill; the row now gives the composited values. `brand/contrast.test.ts` measures every row (165 tests at `739832f1`).

Two palette colours fail as text and are not text roles: slate on white is 4.05, and ochre on white is 4.17. The mock used mist-grey field borders (1.9:1). The `border` role above replaces them.

Fourteen values are not in the palette. The approved text said seven; that count was wrong, and the owner's decision covers all of them the same way. Twelve are in `color.trailhead` of `palette.tokens.json`: `text-muted` and `text-dim` in both themes (four values); light `waiting-text`; the three light soft fills (the `accent` soft fill is also light `selected`, as one value); and dark `surface`, `sunken`, `selected` and `line`. The other two are the `error` values, which are the `red.700` and `red.200` that the file already had. The dark soft fills are palette colours at 14% opacity, so they are not in this count. All fourteen are Dogsled roles in `brand/tokens/`, each with a description and a contrast test (owner, 9 December 2026).

Red means only an error or a destructive action. It joins the One Meaning Rule.

### Type

| Role | Web | iOS | Android |
| --- | --- | --- | --- |
| Display: headings and large numbers | Nunito 800 | Nunito through `font.display` (ADR 0002) | Nunito, bundled with the app (amended ADR 0003) |
| Interface and prose | Inter | System font (ADR 0002) | System font (ADR 0003) |
| Machine text: code, branches, times | Geist Mono | System monospaced design | System monospace |

The web shell ships the three faces as files, as it ships IBM Plex Sans and JetBrains Mono today. Those two faces leave the repository.

### Shape and depth

- Radius: 7px for chips and small buttons, 10px for buttons and fields, 14px for cards and the composer.
- Two shadows, from the brand tokens: `sm` for the selected row and the composer, `md` for dialogs, sheets and menus.
- Spacing stays on the 4px grid of `size.tokens.json`.

### Rules of `DESIGN.md`

| Rule | Result |
| --- | --- |
| One Meaning Rule | Stays, with one more colour. Butter means waiting on the owner, pine or mint means running, alpine blue or sky means selected or primary, and red means an error or a destructive action. |
| Mono Means Machine Rule | Stays, with Geist Mono. |
| Fixed Viewport Rule | Stays for the web shell. |
| Sled Run loaders, and the end-state vocabulary | Stay. The glyphs become icons inside state pills. |
| No Pinned Theme Rule | Stays: the palette is the brand's, not Herdr's. |
| Flat Console Rule | Replaced by the two brand shadows (owner, 9 December 2026). |
| Needs You Never Folds Rule | Replaced: the Inbox count is visible on every screen, and the list column is the last column to fold (owner, 9 December 2026). |

### Component sets

No shell gets a new control. Each pattern maps to a component that the platform or the adopted library owns.

| Pattern | Web: official Dioxus component | iOS: SwiftUI | Android: Material 3 Compose |
| --- | --- | --- | --- |
| Destinations | `sidebar` as a rail; a tab bar below 800px | `TabView` (ADR 0002) | `NavigationSuiteScaffold` (ADR 0003) |
| List rows | `item` | `List`, `Section`, `NavigationLink` | List items in a lazy column |
| Filter (Needs you, Unread, All) | `toggle_group` (to add) | Segmented `Picker` | Segmented buttons |
| Buttons | `button` | System button styles | Material buttons |
| Single and multiple choice | `radio_group`, `checkbox` | `Form` with inline `Picker` and `Toggle` | Radio and checkbox rows |
| Text fields | `input`, `textarea`, `label` | `TextField`, `TextEditor` | Material text fields |
| Tabs of a lead | `tabs` | Segmented `Picker` | Tab row |
| Dialog and sheet | `dialog`, `sheet`, `alert_dialog` (to add) | `sheet`, confirmation dialog | Bottom sheet, alert dialog |
| Menus and pickers | `select`, `dropdown_menu` (to add), `combobox` (to add) | `Menu`, `Picker` | Menus |
| Avatar | `avatar` (to add) | `Image` | `Image` |
| Counts, meters, switches | `badge`, `progress`, `switch` | `Text` badge, `ProgressView`, `Toggle` | Badge, progress indicator, switch |
| Notices | `toast` (to add) | Inline error views (ADR 0002) | `RegionError` connectors (ADR 0003) |
| Icons | `dioxus-icons`, Lucide (in use) | SF Symbols | Unit N3 decides, in its research note |
| Loading | Sled Run (`sled.rs`) | `SledRunView`, `SledLabel` | `LoadingContent`, `LoadingLabel` |

The iOS and Android names that ADR 0002 and ADR 0003 do not already cite are candidates. Each native unit confirms them against the platform documentation in its research note.

### Why the web shell keeps the official Dioxus components

`PRODUCT.md` requires a Rust-only shell on Dioxus. `apps/web/Cargo.toml` pins `dioxus = "=0.8.0-alpha.3"`. Checked on 9 December 2026:

| Candidate | Version checked | Platform gate | Result |
| --- | --- | --- | --- |
| [DioxusLabs/dioxus-components](https://github.com/DioxusLabs/dioxus-components) (in use) | rev `9db1d9a8`, in `Cargo.lock` | Built against the pinned Dioxus today | Keep. MIT. [The catalog](https://github.com/DioxusLabs/dioxus-components/blob/9db1d9a8a60a7e05bc1284ad6bd1d16ea74bbed3/component.json) has 44 components; 25 are installed. |
| [freyr](https://crates.io/crates/freyr) | 0.2.10 | Requires `dioxus ^0.8.0-alpha.4` | Fails the pin. Also brings its own look. |
| [monoxus](https://crates.io/crates/monoxus) | 0.2.3 | Requires `dioxus ^0.8.0-alpha.4` | Fails the pin. |
| [dioxus-shadcn](https://crates.io/crates/dioxus-shadcn) | 0.8.0 | Requires `dioxus ^0.7` | Fails the pin. |
| DaisyUI through `@oisin-ee/momokaya-brand-theme` | 0.11.0 | CSS only | Rejected: it gives no behaviour, so it adds a second style layer on the same controls. |

The six components to add (`avatar`, `toggle_group`, `dropdown_menu`, `combobox`, `alert_dialog`, `toast`) are in the catalog at the pinned revision. A later Dioxus version does not change this choice. It only makes the two failed candidates eligible for a new comparison.

### Brand source

`@oisin-ee/momokaya-brand` 0.11.0 is released on GitHub Packages. It exports `tokens.json` (the palette, the fonts, the type scale, the shadows), the font files and `palette`. The Momokaya site uses it at 0.11.0. Dogsled already installs `@oisin-ee` packages from the same registry (`.npmrc`).

Decided and done in T0: `brand/` depends on that package, pinned at 0.12.0. Style Dictionary reads its `tokens.json` as an `include` file for references. `brand/tokens/theme*.tokens.json` map the roles above to it. `palette.tokens.json` holds the values that the brand does not have: twelve in `color.trailhead`, and the two reds.

The published packages do not contain five pieces of artwork that the screens need: `momo-head`, `kaya-head`, `momo-avatar-builder`, `kaya-avatar-reviewer` and `duo-rounded-square`. `momokaya-brand/authoring/catalog.json` has each one as `approved-unpublished` in the `core` package, with no consumer. Done in B0: brand release 0.12.0 (9 December 2026) publishes them from `@oisin-ee/momokaya-brand-illustrations`, not from the core package. Each mark ships as a 512px WebP for the web and Android and as a 256px PNG for iOS asset catalogs. The 1024px masters total 3.3 MB and the core package was at 3.24 MB of its 3.30 MB limit, so B0 added a deterministic exporter, as the paw marks have, and no budget changed. A shell that shows a mark depends on the illustrations package at 0.12.0.

## Screens

Every surface has the same four destinations. The frame names are the titles in the Squig canvas.

| Destination | Desktop web | Phone: iOS, Android and mobile web |
| --- | --- | --- |
| Inbox | `Inbox and ask / Plan review / desktop` | `Inbox and ask / Inbox`, `Answer a question`, `Plan review` |
| Leads | `Leads and thread / Lead thread / desktop`, and the folded frame at 1100px | `Leads and thread / Leads`, `Lead thread` |
| New lead | `New lead / New lead dialog / desktop` | `New lead / New lead sheet` |
| Fleet | `Fleet / Fleet / desktop` | `Fleet / Fleet` |

Metrics stays a web page in the rail. It gets the new tokens and no new layout.

Layout of the web shell:

- 1280px and wider: rail (76px), list column (384px), main pane, and a 348px side panel on a lead.
- 1100 to 1279px: the side panel becomes the tabs of the lead header. The Now strip sits above the composer.
- 800 to 1099px: the list column is 320px.
- Below 800px: the phone layout, with a tab bar. The list and the detail are separate screens.

Behaviour that stays as it is: the existing routes and bookmarks, read receipts, the composer's slash commands, background lead starts, dismissal without a reply, and every core-owned error text and recovery action (ADR 0001). `/` shows the Inbox. `/new` opens the dialog.

Fleet shows capacity, the fleet Autonomous switch and the leftover branches of `plans/leftover-branches.md`. It is the only screen that names machines, besides "Open in Herdr". On a paired device, it also shows "This device" with Forget. A list of all paired devices needs a new service endpoint, so it is not in this plan.

## How a unit is proved

This section is new in revision 4. The owner has not approved it.

**The rules in force.** Outside a release candidate, only a landing command starts a Rust build, and hosted CI runs only before a release (`~/.agents/rules/10-evidence-and-continuity.md`). This repository has no landing command. Project memory also records the owner's instruction not to run the full Rust build, the workspace Clippy or the full test suite on the local Mac, netcup or momokaya-2 without explicit permission.

**What that means for this plan.** `web:clippy`, `web:test`, `web:build` and `web:dev` are Cargo or `dx` builds (`apps/web/moon.yml`). An iOS or Android build compiles the app and the Rust core. So the acceptance lines of W1a to W5 and N1 to N4 below name checks that nobody may run today. The lead wrote those lines before it knew the rules; the approval of the plan is not permission to build.

| Work | Proved without a build | Needs a build |
| --- | --- | --- |
| Documents, and `brand/` | Yes: `moon run brand:tokens brand:test brand:check` are Node tasks | — |
| Web stylesheets (`apps/web/assets/*.css`) | A preview only: the changed stylesheets and the generated roles, loaded in a real browser over the running portal, at four widths in light and dark | The compiled `assets/tailwind.css`, which only `dx` writes |
| Web Rust: fonts in `styles.rs`, the six components, the frame, routes and screens | No | Yes |
| iOS and Android screens | SwiftLint only | Yes, and a Simulator or an emulator for the captures |

**Lead's decision, 10 December 2026, with the owner away.** The lead starts no Rust, Xcode or Gradle build and dispatches no hosted CI. W1a is split again. **W1a-css** changes only stylesheets and can proceed with a preview as its evidence. **W1a-rust** (the three brand faces, the artwork, the removal of the `portal` roles and the regenerated `assets/tailwind.css`) and every later unit wait.

**What the owner must choose** before those units start. One of:

1. Permit one package-scoped build per landing as a job on a named machine: `web:clippy` and `web:test` for a web unit, the iOS build on the Mac for N1 and N2, `android:check` for N3 and N4. A dev stack on that machine supplies the captures.
2. Permit a hosted `ci.yml` dispatch per unit.
3. Keep both rules. Then the remaining units land together on one branch and are first compiled as a release candidate.

**Two effects of T0 on main, found on 10 December.**

- `apps/web/assets/tailwind.css` is the compiled stylesheet. It stays in Git because `web:clippy` and `web:test` compile its `asset!` path without `dx`. Only `dx` writes it. Since #765, the checks job of `ci.yml` fails when the committed copy differs from what `dx` writes. (On 10 December the copy was stale: it still had the old role values and none of the new roles.)
- Android's Material scheme is mixed until N3: the roles that refer to shared roles have the new values, and the containers keep the old green and grey. The lead computed the 73 pairs of `AndroidThemeContrastTest` from the tokens for each theme: none fails. The tightest is the dark text-field outline at 3.06 against 3.0. That test reads its text-field, checkbox and radio colours from Material defaults. The lead mapped those to Material roles from memory, not from the pinned library, so the device test is still owed.

**Facts for every brief.** A worker receives only its unit contract, so the lead sends the brief as a task message after the worker starts. The writer profile forbids installs, builds and full suites: the lead produces a lockfile change and runs the acceptance. On netcup, the Herdr server was not started by its unit, so its panes lack `NPM_CONFIG_USERCONFIG`; a command that fetches an `@oisin-ee` package sets it to `$XDG_RUNTIME_DIR/herdr/npmrc`, or runs on another host.

## Units

Each unit lands on its own. A unit that changes the use of a framework writes the research note of the `research` skill in its pull request.

| Unit | Outcome | Owns | Acceptance |
| --- | --- | --- | --- |
| **B0 · Brand artwork** (in `momokaya-brand`) · **done**, PR #6 and #7, release 0.12.0 | The five pieces of artwork are `approved` in the catalog, with Dogsled as their consumer and stable published filenames. A brand release contains them. | `momokaya-brand`: `authoring/catalog.json`, the generated package payload, `docs/asset-catalog-contract.md` | `pnpm run check` in `momokaya-brand`, with its pack-budget proof. The release is published on GitHub. |
| **T0 · Tokens** · **done**, PR #728 | The roles above exist in light and dark for the web, iOS and Android, under the template's role names. `brand/` depends on `@oisin-ee/momokaya-brand` 0.12.0 for the palette and the fonts. The `portal` roles stay until W1a. | `brand/` | `moon run brand:tokens brand:test brand:check`. The contrast test covers each pair of the table above. |
| **W1a-css · Web theme, stylesheets** · **done**, #732 and #734 | The console stylesheets read the shared roles instead of the `portal` roles, in light and dark, with no layout change and no Rust change. | `apps/web/assets/*.css`, except `tailwind.css` | A preview: captures at 1440, 1100, 820 and 390px in light and dark, with the changed stylesheets loaded over the running portal. |
| **W1a-rust · Web theme, fonts and artwork** · **done**, #738 | The three brand faces and the artwork ship with the shell. The `portal` roles, the slate palette and the old faces are removed. `assets/tailwind.css` is regenerated. Waits for the owner's choice above. | `apps/web/src/styles.rs`, `apps/web/src/component_styles.rs`, `apps/web/tailwind.css`, `apps/web/assets/fonts/`, `apps/web/assets/tailwind.css`, `brand/tokens/` | `moon run web:test web:clippy brand:test`. Captures of the built shell in light and dark. |
| **W1b · Web components** · folded into W2, W4 and W5 | The six components are added with `dx components add`, each with a real caller. | `apps/web/src/components/`, `apps/web/src/component_styles.rs` | `moon run web:test web:clippy`. Captures of each new component in light and dark. |
| **W2 · Web frame** · **done**, #742 and #747 | The rail, the list column with Inbox and Leads, the folds at 1280, 1100 and 800px, and the phone tab bar. | `apps/web/src/frame.rs`, `routes.rs`, `home.rs`, `home/leads.rs`, `home/needs.rs`, `menus.rs`, `status.rs` | Old bookmarks still open the same item. Captures at 1440, 1100, 820 and 390px, in light and dark. |
| **W3 · Web ask page** · **done**, #741 | The plan review, the question form and the terminal prompt in the Trailhead layout, with one decision bar. | `apps/web/src/inbox.rs`, `inbox/`, `review.rs`, `review/` | Answer, approve, request changes and dismiss each reach the host on the real stack (`moon run dev`). |
| **W4 · Web lead** · **done**, #745 | The thread, the ask card, the Now card, and the Todos, Team, PRs, Files and Decisions panels. | `apps/web/src/thread.rs`, `thread/`, `team.rs`, `team/`, `lead/switches.rs` | A message sends and shows. The panels match the same lead in the old layout. |
| **W5 · Web New lead and Fleet** · **done**, #748 and #751 | The New lead dialog, the Fleet page, and Metrics on the new tokens. | `apps/web/src/lead.rs`, `lead/composer.rs`, `lead/picker.rs`, `lead/opening.rs`, `lead/metrics.rs`, `home/hosts.rs`, `home/leftovers.rs` | A lead starts from the dialog. Check now and Drop work on the real stack. |
| **D1 · Documents** · **done**, PR #723 | `DESIGN.md` describes Trailhead. `PRODUCT.md` names three platforms. ADR 0002 records Nunito as the display face. ADR 0003 is amended: Nunito for headings, the system font for body text and controls. | `DESIGN.md`, `PRODUCT.md`, `docs/adr/` | Each rule in this plan is in `DESIGN.md`, with the date of the owner's decision. |
| **N1 · iOS brand and Inbox** · **done**, #736 | Brand tint roles, Nunito as the display face, the artwork, a `TabView` with Inbox, Leads and Fleet, and the Inbox and ask screens. | `apps/ios/` | `moon run ios:lint`. Simulator captures in light, dark, Increase Contrast, the largest text size and Bold Text. |
| **N2 · iOS Leads, New lead and Fleet** · **done**, #739 | The lead list, the thread with its tabs, the New lead sheet and Fleet. | `apps/ios/` | The same captures. A message and a lead start reach the host from a paired Simulator. |
| **N3 · Android brand and Inbox** · **done**, #737 and #757 | The Material roles from the new palette, Nunito as the display face, the artwork, the three destinations in `NavigationSuiteScaffold`, and the Inbox and ask screens. | `apps/android/` | `moon run android:check`. Emulator captures in light and dark, at normal and 200% text. |
| **N4 · Android Leads, New lead and Fleet** · **done**, #740 | As N2, for Android. | `apps/android/` | As N3, and a message and a lead start reach the host. |
| **Mock parity** · **done**: transcript #752 and #753; web #755; iOS #754; Android #758; core C2 #760; slots W7 #765, N9 #764, N10 #766 | Each screen matches the approved mocks and wireframes element by element. The core projects every field and intent that the mocks show. | `crates/dogsled-core/`, `apps/web/`, `apps/ios/Sources/`, `apps/android/app/src/main/` | No shell slot waits for core data (`rg "// C[12]:" apps/web apps/ios apps/android` is empty). The captures of the release candidate match the mocks. |

Order: B0, T0 and D1 are done. W1a-css is next. W1a-rust, N1 and N3 use the artwork from the illustrations package at 0.12.0; they, and every later unit, wait for the owner's choice in "How a unit is proved". Then W1a-rust, W1b and W2, in that order. W3, W4 and W5 own different files and can run at the same time after W2. N1 and N3 can start after T0, beside the web units. N2 follows N1, and N4 follows N3. D1 lands with T0 for the tokens and is updated by the unit that changes a rule.

A unit that finds a missing core view (for example, an Unread filter that the core does not project) stops and reports it. The core owns state and policy; a shell does not rebuild them.

Heavy checks (full builds, the device matrix) run on the release candidate, before the release that contains the last unit.

## Left to the units

No decision of the owner is open. These facts are not known yet, and the named unit settles each one in its research note:

- N3: the icon set for Android, and how Compose loads the bundled Nunito.
- N1 to N4: each SwiftUI and Compose component of the table above that ADR 0002 and ADR 0003 do not already cite.
- W1a-rust, N1 and N3: how each shell receives the artwork of the illustrations package at build time.
- W3, N1 and N3: the unified Ask page landed on 10 December 2026 (PR #730, `5e06e07f`), after this plan was approved. An ask is now one page for a plan, its open questions, or both, on the web, iOS and Android. The lead checks the owned paths and the screens of these three units against that code before it briefs them. The W3 row above predates it.
- W1a-css: the status paragraph of `DESIGN.md` names W1a. The unit that makes the console stop being slate updates that paragraph.
- W2: whether the core already projects the Unread filter of the list column. If it does not, the unit stops and reports it.

## Out of scope

- The Herdr sidebar and its palette (`apps/dogsled/src/sidebar/palette.rs`).
- New service endpoints, including a list of paired devices.
- A Dioxus upgrade.
- The app icon and the store listing. The lead "N1: Build the iOS shell" works on them now.
