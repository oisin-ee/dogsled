# Dogsled

Proto owns the project tools, and `.prototools` pins their versions. The shell does not activate Proto, so a bare `moon`, `pnpm`, or `node` does not use the pinned version. Run a pinned tool with `proto run <tool> -- <arguments>`, for example `proto run moon -- run dev`. Every `moon run` in this file means `proto run moon -- run`. Run any other command that needs the pinned tools with `proto exec --tools-from-config -- <command>`. rustup owns Rust through `rust-toolchain.toml`, so run `cargo` directly. Use `cargo build --profile debugging` when you need full debug info for a debugger.

Keep application state, credentials, and API policy in crates/dogsled-core. Shells execute the core’s HTTP effects. Never put access tokens or server secrets in view models.

Use typed endpoint replies and the error model in [ADR 0001](docs/adr/0001-typed-errors-and-region-state.md). Preserve common and declared error cases through generated shell types. Match these cases exhaustively in each shell. Keep error copy and recovery actions in the core.

Both portal listeners serve the Dioxus shell in `apps/web`. The shell calls the core directly in Rust, without generated bindings. Read `apps/web/README.md` before you change it. Before you build the `dogsled` binary with Cargo, run `moon run workspace:portal-bundles`.

Use `moon run dev` for the supervised development stack. Use `moon run e2e:web` for the isolated Maestro flows in `apps/e2e/src`. Stop every process you start. Do not stop another checkout’s stack. Use `moon run dev-reset` only when you intend to delete this checkout’s stack data.

Brand colors, theme roles, radius, spacing, and the font stack live in `brand/tokens/` as DTCG files. `moon run brand:tokens` writes the git-ignored `brand/generated/` for the web, Android, and iOS. Every consumer task depends on it. Never edit `brand/generated/`, and never put a raw color in a shell. Android Material roles live in `brand/tokens/android-material*.tokens.json` and reach only the Android output; see [ADR 0003](docs/adr/0003-native-android-design-system.md). `moon run brand:test` checks the WCAG contrast of the theme roles.

The iOS shell targets iOS 26. Use native `Form`, `List`, `Section`, navigation, and button styles. Body text and controls use system text styles. Reserve `Font.brandDisplay` for content headings and numbers. The default is the system font; custom fonts belong to the project. See [ADR 0002](docs/adr/0002-native-ios-design-system.md).

Keep shared themes in `apps/ios/Sources/DesignSystem/Theme` and called components in `DesignSystem/Components`. Keep feature views beside their screen. Components accept plain values and actions, not core models or forwarding parameter bags. Add no component without a real caller. `BrandColors.swift` is the only generated-color bridge; expose only consumed roles. Use semantic system colors for ordinary content and brand colors for tint or brand content. Keep full-region failures in `RegionErrorView` and retained-content failures in `InlineErrorView`, through the typed adapters. Preserve core-owned copy, recovery, and session handling.

Run `moon run ios:lint` on macOS with SwiftLint 0.65.1. Its strict checks reject fixed heights, single-line limits, text shrinking, global appearance overrides, and lint suppressions. Wrap or stack text instead. Size non-text artwork with `@ScaledMetric`. `moon run workspace:duplicates` rejects Swift copies and runs with lint. Do not exclude handwritten sources to pass either check. Review actual Simulator captures in light, dark, Increase Contrast, the largest accessibility text size, and Bold Text.

Land ordinary PRs through the [machine-host landing command](README.md#landing-a-pull-request). Use the staged hook for cheap checks. Keep full suites and release acceptance at the release gate. Generated bindings belong to the generators. Do not edit them. Never commit `.env.dev` or copy its credentials into a report.
