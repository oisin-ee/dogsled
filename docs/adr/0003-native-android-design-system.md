# ADR 0003: Native Android structure and one brand boundary

## Decision

The theme is static Material 3. Dynamic color is off. The theme follows the system light or dark setting through Android resources. There is no `MaterialExpressiveTheme`.

On 2026-12-09 the owner chose Nunito as the Trailhead display face for headings, with the limits in [ADR 0002](0002-native-ios-design-system.md). Body text and controls keep the system font and the Material type scale. Unit N3 of the [Trailhead plan](../../plans/trailhead-redesign.md) bundles Nunito from `@oisin-ee/momokaya-brand`.

`brand/tokens/android-material.tokens.json` and `android-material.dark.tokens.json` hold the 47 Material color roles. The roles that the shared theme already has (primary, text, background, border, error) refer to it, so one change moves web, iOS, and Android. The Style Dictionary filters write these roles only into the Android `values` and `values-night` `brand.xml` files. The web and iOS outputs do not change.

`designsystem/theme/ColorScheme.kt` is the only file that turns these resources into a `ColorScheme`. Spacing has four layout roles: `screenGutter`, `sectionGap`, `contentGap`, and `compactGap`. Material controls keep their own internal geometry.

## Shell

`BrandScaffold` owns the frame: a top bar with Back and the caller's actions, and `NavigationSuiteScaffold` for the destinations. The layout is a bar on compact widths and a rail from the expanded width (`WindowSizeClass.WIDTH_DP_EXPANDED_LOWER_BOUND`). The caller emits the destinations from the core's view, and the core owns which one is selected and what Back does. The scaffold holds no navigation state.

The sample has one destination, so it shows no bar or rail. An app with several destinations passes the `destinations` slot.

The activity calls `enableEdgeToEdge()`. The top bar and the navigation suite own the system insets. Content consumes the padding it receives once.

The account action opens a menu with Sign out and its status. A failed sign-out stays visible there with its recovery actions.

## Components and connectors

`designsystem/components` has five pieces: `SectionHeading`, `InlineFailure`, `LoadingContent`, `LoadingLabel`, and `EmptyContent`. The two loading pieces draw the Sled Run loaders of `DESIGN.md` (`Sled.kt`) instead of a Material progress indicator (owner, 2026-12-09). They take plain values and slots, never core types. A component earns a place only when it owns layout or content policy; there are no aliases over Material controls.

`RegionError.kt` holds the connectors that know the core: `RegionError`, `RegionFailure`, `RefreshNotice`, and `SubmissionStatus`. They follow [ADR 0001](0001-typed-errors-and-region-state.md). The core supplies the title, the description, and the recovery actions. `RegionFailure` picks a mark from the `RequestError` case with an exhaustive `when`.

## Enforcement and review

- `moon run brand:test` measures the contrast of the shared theme roles.
- `AndroidThemeContrastTest` measures the resolved Material scheme in light and dark: 4.5:1 for text, and 3:1 for the boundaries of text fields, checkboxes, radio buttons, and the checkmark (WCAG 1.4.11).
- `NavigationTest` mounts the real scaffold on a compact and an expanded width, at normal and 200% text. It checks the selected destination, Back, the account action, and that the content abuts the navigation edge.
- `moon run android:check` compiles these tests. `moon run android:device-test` runs them on the AVD `<project>-36`. The launcher boots a read-only instance for the run.

## Primary references

- [Material 3 in Compose](https://developer.android.com/develop/ui/compose/designsystems/material3) and [color scheme](https://developer.android.com/develop/ui/compose/designsystems/material3#color-scheme).
- [Navigation suite scaffold](https://developer.android.com/develop/ui/compose/layouts/adaptive/build-adaptive-navigation) and [window size classes](https://developer.android.com/develop/ui/compose/layouts/adaptive/use-window-size-classes).
- [Edge-to-edge](https://developer.android.com/develop/ui/compose/system/system-bars) and [WCAG 1.4.11](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html).
