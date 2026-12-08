# iOS

The SwiftUI shell executes the Crux Auth, HTTP, and Render effects. Supabase owns session storage and refresh.

## Prerequisites

Install Xcode with an iOS 26 Simulator runtime, XcodeGen, and SwiftLint 0.65.1. Select Xcode with `xcode-select`. Complete the workspace setup in the root README.

## Development

Run `moon run dev-ios` from the workspace root. The stack builds the API and the hot-reload app. The device launcher creates an isolated simulator. The app uses this checkout's API, Auth gateway, and generated public key.

Enter an email address. Open its Mailpit verification URL on the host, then open the redirect URL on the simulator. The core requests the authenticated greeting after the SDK supplies a session.

Save a Swift method-body change in `Sources/SampleView.swift`. The hot target links Inject 1.6.0 and InjectionLite 3.0.2. InjectionLite recompiles the changed body without restarting the app. Type or stored-property changes require a rebuild and restart. The standard target does not link the InjectionLite watcher.

The shared `dev-stack ios-hot` launcher installs the built app and opens the selected Xcode's Device Hub. Select the reported run-owned device there. Automatic presentation of that exact device remains unverified.

Press Ctrl-C to stop the stack. The launcher shuts down and deletes its simulator.

## Build configuration

`project.yml` includes `../../.config/momokaya/ios/base.yml` with `relativePaths: false`. The template manages generic Xcode policy. This app owns its deployment target, names, packages, resources, signing, and schemes.

Run `moon run ios:project` before opening Xcode. This task prepares the default package with device and simulator slices. `MOMOKAYA_APPLE_VARIANT` selects `default`, `simulator`, `device`, or `release`. Each variant selects matching Swift sources and its XCFramework. An unknown variant fails instead of selecting an existing output.

Moon owns separate app products under `target/ios/Products/{standard,hot,e2e,release}`. Xcode keeps worktree-local compiler state under `target/ios/DerivedData`. Moon never caches that compiler state. `ios:build-hot` is uncached because InjectionLite needs the local activity logs and compiler state.

`ios:build-e2e` builds the standard app with the E2E stack's compiled endpoints. It does not build an invented XCTest suite. Maestro owns the generated app's device tests.

Run `moon run ios:release-check` with `DEPLOY_API_URL`, `DEPLOY_AUTH_URL`, and `SUPABASE_PUBLISHABLE_KEY`. Its separate `build-release-check` owner builds an unsigned Release device app and the release Rust pack. The pure managed validator checks public HTTPS configuration, device/simulator architectures, entitlements, and forbidden hot artifacts. It never builds or launches an app. This check does not prove authorized signing or store acceptance.

`ios:build-release` retains the app's normal signing policy and separate products. To inspect an authorized signed product, invoke `.config/momokaya/ios/check-release.swift` with the same artifact options, `--signing-mode signed`, an explicit `--team-id`, and the exact resolved entitlement plist. Signing credentials stay outside this validator. Unsigned artifacts cannot prove nonempty signed entitlements.

## Theme

`BrandColors.swift` maps the generated `BrandLight` and `BrandDark` colors to SwiftUI colors. The trait collection selects the dark color while the device uses dark mode. Ordinary content uses system colors. `DesignSystem/Theme/BrandTypography.swift` provides `Font.brandDisplay` for selected headings and numbers. Its token defaults to the system font; no font is bundled. See [ADR 0002](../../docs/adr/0002-native-ios-design-system.md) for custom fonts and component boundaries. `project.yml` lists `brand/generated/ios` as a source directory, so `ios:project` depends on `brand:tokens`. Change the colors in `brand/tokens/`, not in Swift.

## Checks

Run `moon run ios:lint` for strict layout rules and Swift duplicate detection. Run `moon run e2e:ios` from the workspace root. It runs the iOS flows in `apps/e2e/src` against an isolated stack. Reports are in `apps/e2e/test-results/ios`.

XcodeGen owns the Xcode project. Crux and BoltFFI own the generated types and native library. Do not edit their generated output.
