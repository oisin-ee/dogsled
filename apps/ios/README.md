# iOS

The SwiftUI shell executes the Dogsled Render, HTTP, and Live effects. The core owns admission and the board summary.

## Prerequisites

Install Xcode with an iOS 26 Simulator runtime, XcodeGen, and SwiftLint 0.65.1. Select Xcode with `xcode-select`. Complete the workspace setup in the root README.

## Development

The debug build uses `DOGSLED_STACK_API_URL`. `moon run dev-ios` sets it to the development stack's own entrance, `http://127.0.0.1:<DOGSLED_API_PORT>`, which the stack serves on loopback. To pair the Simulator:

1. While the stack runs, run `moon run dev-pair -- --name simulator`.
2. Paste the **iOS Simulator** link into **Pairing link**, and tap **Pair**.
3. After admission, check the host, repository, and row counts.

A simulator cannot prove camera pairing. For a device, set `DOGSLED_STACK_API_URL` to the host's direct HTTP origin, run `dogsled pair` on that host, tap **Scan**, and scan the QR code.

The Keychain keeps the pair on this device. **Forget this device** deletes the local pair. It does not revoke the credential on the server.

For hot reload, change a Swift method body in `Sources/DogsledView.swift`. The hot target links Inject 1.6.0 and InjectionLite 3.0.2. InjectionLite recompiles the changed body without restarting the app. Type or stored-property changes require a rebuild and restart. The standard target does not link the InjectionLite watcher.

The shared `dev-stack ios-hot` launcher installs the built app and opens the selected Xcode's Device Hub. Select the reported run-owned device there. Automatic presentation of that exact device remains unverified.

Press Ctrl-C to stop the stack. The launcher shuts down and deletes its simulator.

## Build configuration

`project.yml` includes `../../.config/momokaya/ios/base.yml` with `relativePaths: false`. The template manages generic Xcode policy. This app owns its deployment target, names, packages, resources, signing, and schemes.

Run `moon run ios:project` before opening Xcode. This task prepares the default package with device and simulator slices. `MOMOKAYA_APPLE_VARIANT` selects `default`, `simulator`, `device`, or `release`. Each variant selects matching Swift sources and its XCFramework. An unknown variant fails instead of selecting an existing output.

Moon owns separate app products under `target/ios/Products/{standard,hot,e2e,release}`. Xcode keeps worktree-local compiler state under `target/ios/DerivedData`. Moon never caches that compiler state. `ios:build-hot` is uncached because InjectionLite needs the local activity logs and compiler state.

The protected macOS release job supplies `DEPLOY_API_URL` and derives `DEPLOY_API_HOST` from its IPv4 host. Mask both values in job logs. Do not upload the build products.

`ios:release-check` builds an unsigned device app. The checker compares its origin and single ATS exception with the approved origin supplied through `--approved-origin`. It also checks device and simulator architectures, entitlements, and forbidden artifacts. This does not prove authorized signing or store acceptance.

`ios:build-release` retains the app's normal signing policy and separate products. To inspect an authorized signed product, invoke `.config/momokaya/ios/check-release.swift` with the same artifact options, `--signing-mode signed`, an explicit `--team-id`, and the exact resolved entitlement plist. Signing credentials stay outside this validator. Unsigned artifacts cannot prove nonempty signed entitlements.

## TestFlight

`ios:archive` signs the Release app with the Apple Distribution identity and the App Store profile. It uploads the app for internal TestFlight testing only. Run it only through `scripts/testflight.sh` in the `ios-testflight` workflow (see the root README). That script makes a temporary keychain and installs the profile through the App Store Connect API (`scripts/app-store-connect.mjs`). After the upload, it waits until the internal group can test the build.

The app icon in `Sources/Assets.xcassets/AppIcon.appiconset` shows Momo and Kaya from the Sled Run art, `brand/animation/sled-run/sled-rig.png` in momokaya-brand. It is 1024 by 1024 pixels and has no alpha channel, as App Store Connect requires.

## Theme

`BrandColors.swift` maps the generated `BrandLight` and `BrandDark` colors to SwiftUI colors. The trait collection selects the dark color while the device uses dark mode. Ordinary content uses system colors. `DesignSystem/Theme/BrandTypography.swift` provides `Font.brandDisplay` for selected headings and numbers. Its token defaults to the system font; no font is bundled. See [ADR 0002](../../docs/adr/0002-native-ios-design-system.md) for custom fonts and component boundaries. `project.yml` lists `brand/generated/ios` as a source directory, so `ios:project` depends on `brand:tokens`. Change the colors in `brand/tokens/`, not in Swift.

## Checks

The macOS release job runs `ios:lint`, `ios:test`, and `ios:release-check`. Verify camera pairing, restart, live updates, and revocation on a real device.

XcodeGen owns the Xcode project. Crux and BoltFFI own the generated types and native library. Do not edit their generated output.
