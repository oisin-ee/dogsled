# ADR 0002: Native iOS structure and one brand boundary

## Decision

The app targets iOS 26. Native `Form`, `List`, `Section`, and buttons own layout and interaction. There are no global UIKit appearance overrides.

The sample has one top-level destination, so it has no tab bar. Its existing core-owned note route and recovery actions remain unchanged. Future apps with multiple destinations use native tabs and keep a separate navigation history for each tab. Sign-out clears session-bound navigation.

Body text and controls use semantic system fonts. `Font.brandDisplay` applies the display token to selected headings and numbers, with Dynamic Type scaling. The template default, `system-ui`, uses the system font. For Trailhead, the owner chose Nunito on 2026-12-09. Dogsled sets `font.display` to Nunito's PostScript name. Unit N1 of the [Trailhead plan](../../plans/trailhead-redesign.md) bundles the licensed face from `@oisin-ee/momokaya-brand` by the steps below.

Shared themes live in `Sources/DesignSystem/Theme`. Shared components live in `Sources/DesignSystem/Components` and must have real callers. A loading state uses `SledRunView` or `SledLabel`, the Sled Run loaders of `DESIGN.md`, not an indeterminate `ProgressView` (owner, 2026-12-09). A determinate meter stays a `ProgressView`. Feature views stay beside their screen. Components accept plain values and actions, not domain models. The inline failure component serves request failures and shell failures; typed adapters retain the core's error policy.

`BrandColors.swift` alone converts generated colors into SwiftUI colors. It exposes only the consumed tint role. Ordinary text, backgrounds, and destructive controls use system colors. Brand tint retains its token value with Increase Contrast. `brand/contrast.test.ts` measures light and dark token pairs, including the native surfaces used with tint.

A failed read without content uses `ContentUnavailableView` through `RegionErrorView`. A failed submission or refresh uses the compact `InlineErrorView` beside retained content. The core still owns error text, recovery actions, and signed-out policy. The sample retains its keyboard-dismissal targets.

## Custom display fonts

1. Add licensed font files to your project's iOS resources through `apps/ios/project.yml`.
2. Register their filenames in `UIAppFonts` in `apps/ios/Info.plist`.
3. Set `font.display` in `brand/tokens/font.tokens.json` to the font's PostScript name, as one string.
4. Run `moon run brand:tokens ios:build`.
5. Review headings at the largest accessibility size and with Bold Text.

Do not change body or control fonts to match the display face. Do not edit generated Swift tokens.

## Enforcement and review

`moon run ios:lint` runs SwiftLint 0.65.1 with `lint --strict` and the Swift duplicate check. `moon run workspace:duplicates` runs jscpd 5.3.2 against handwritten Swift sources with zero allowed duplication. Generated sources are outside that scan.

Lint rejects fixed frame heights, one-line limits, text shrinking, direct generated-color access, and global appearance overrides. It also rejects lint suppressions. The fixed-height rule is deliberately conservative: use flexible text layout and scaled minimum dimensions for non-text artwork.

Review real Simulator captures in light, dark, Increase Contrast, the largest accessibility size, and Bold Text. Keep meaningful text visible and preserve VoiceOver order. Use stable accessibility identifiers for test targets. Scroll bottom-edge targets into view before tapping; do not center every row.

Acceptance generates both variants and runs their Maestro flows, including native Maestro on macOS. The template foundation adds no product screens, bundled font, custom controls, or core behavior. Trailhead's acceptance checks are in its plan.

## Primary references

- [SwiftUI view styles](https://developer.apple.com/documentation/swiftui/view-styles), [ButtonStyle](https://developer.apple.com/documentation/swiftui/buttonstyle), and [Form](https://developer.apple.com/documentation/swiftui/form).
- [TabView](https://developer.apple.com/documentation/swiftui/tabview), [Tab bars](https://developer.apple.com/design/human-interface-guidelines/tab-bars), and [sheet presentation](<https://developer.apple.com/documentation/swiftui/view/sheet(ispresented:ondismiss:content:)>).
- [Adopting Liquid Glass](https://developer.apple.com/documentation/technologyoverviews/adopting-liquid-glass).
- [Typography](https://developer.apple.com/design/human-interface-guidelines/typography), [custom fonts](https://developer.apple.com/documentation/swiftui/applying-custom-fonts-to-text), and [scaled custom fonts](<https://developer.apple.com/documentation/swiftui/font/custom(_:size:relativeto:)>).
- [Color](https://developer.apple.com/design/human-interface-guidelines/color), [brand identity on iOS](https://developer.apple.com/videos/play/wwdc2026/251/), and [ContentUnavailableView](https://developer.apple.com/documentation/swiftui/contentunavailableview).
