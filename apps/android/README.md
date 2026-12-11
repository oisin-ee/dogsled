# Android

The Compose shell pairs with the direct entrance and executes the core's Http, Live, and Render effects. The core owns the screen state. Crux and BoltFFI generate all wire types. Do not edit `generated/`.

## Theme

`BrandTheme` is a static Material 3 theme. Dynamic color is off, and the system light or dark setting selects the colors. `ColorScheme.kt` maps every Material role from the `brand_android_material_*` resources. The `brandTokens` Gradle task runs `moon run brand:tokens` before each build. It adds `brand/generated/android/res` as a resource directory. Android selects the `values-night` colors while the device uses the dark theme. Change the colors in `brand/tokens/`, not in Kotlin. `BrandTheme.screenGutter`, `sectionGap`, `contentGap`, and `compactGap` give the layout spacing.

## Shell and components

`shell/BrandScaffold` is the screen frame: a top bar with Back and the account menu, and a navigation bar or rail for the destinations that the caller passes from the core's view. The sample has one destination, so it shows none. `designsystem/components` has `SectionHeading`, `InlineFailure`, `LoadingContent`, and `EmptyContent`. `RegionError.kt` connects them to the core's typed errors. See [ADR 0003](../../docs/adr/0003-native-android-design-system.md).

## Setup

1. Install Android SDK platform 37, NDK 30.0.16248370, platform tools, and the emulator. Install the API 36 Google APIs system image for your host architecture.
2. Create the AVD with `avdmanager create avd --name dogsled-36 --package 'system-images;android-36;google_apis;arm64-v8a'` on Apple Silicon. Use `x86_64` instead of `arm64-v8a` on an Intel host. Accept the default hardware profile.
3. Configure GitHub Packages access with a classic token that has `read:packages`.
4. Set `gpr.user` and `gpr.key` in your private Gradle properties, or set `GITHUB_ACTOR` and `GITHUB_TOKEN`.
5. From the workspace root, run `moon run dev-android`.

The launcher boots an owned read-only AVD instance and stops it when the command exits. The dev stack sets `ANDROID_API_URL` to use `10.0.2.2` inside the emulator. Debug and release builds both generate their network policy from this setting. The stack serves that entrance on the host's loopback address, which the emulator reaches as `10.0.2.2`. To pair the emulator, run `moon run dev-pair -- --name emulator` while the stack runs, and scan the **Android emulator** code with the emulator's back camera.

## Snapshot baseline maintenance

Host provisioning owns the persistent AVD and its baseline snapshot. The launcher owns only disposable `-read-only` leases.

During exclusive host maintenance, create the baseline:

1. Boot the AVD writable, with `-no-snapshot-load`, on the current emulator, system image, and AVD configuration.
2. Wait until the AVD has fully booted.
3. Close it normally, with Quick Boot saving enabled.
4. Verify that a read-only lease loads the baseline.

Never use `-read-only`, `-no-snapshot`, or `-no-snapshot-save` to create the baseline. Recreate the baseline after each emulator, system image, or AVD change.

See Android's [snapshot documentation](https://developer.android.com/studio/run/emulator-snapshots) and [emulator command-line documentation](https://developer.android.com/studio/run/emulator-commandline).

## Hot swap

Save a Kotlin method-body change while `moon run dev-android` runs. Gradle's continuous build calls `ee.momokaya:android-deployer:9.4.1` after each build. The deployer uses Apply Changes for supported changes and preserves the process PID. Structural, manifest, and native changes can require a reinstall and restart. The template does not contain deployer source.

## Checks

Run `moon run android:check` for ktlint, lint, the debug build, and a compile of the device tests. Run `moon run android:device-test` for the contrast and navigation tests on the AVD `dogsled-36`. The launcher boots a read-only instance and stops it at the end. The task is not cached.

Run `moon run e2e:android` from the workspace root. It runs the Android flows in `apps/e2e/src` against a separate stack. Results go to `apps/e2e/test-results/android`.

For direct Gradle builds, set `dogsled.apiUrl` (or `ANDROID_API_URL`) to `http://<IPv4>:<port>`. Use a canonical IPv4 address and an explicit port, without a trailing slash. The network policy selects the host; the client enforces the full origin. On [Android 17 and later](https://developer.android.com/privacy-and-security/security-config#Localhost), the platform adds an implicit localhost allowance. The release client still rejects loopback for HTTP and live connections.

Release builds require a tailnet address. The release job supplies `dogsled.approvedOrigin` (or `DOGSLED_APPROVED_ORIGIN`) separately from a protected environment secret. The two origins must match exactly. Keep the approved origin, APK, and decoded policy out of Git, logs, and public artifacts.

The release verifier reads the compiled policy with [AAPT2](https://developer.android.com/tools/aapt2#dump). It checks the packaged `BuildConfig` with [apkanalyzer](https://developer.android.com/tools/apkanalyzer#commands). The release runner needs Android SDK Command-Line Tools in `cmdline-tools/latest`.

## Distribution

The `android-distribution` workflow uploads one signed release APK to [Firebase App Distribution](https://firebase.google.com/docs/app-distribution/android/distribute-cli), for the owner's tester group only. Dispatch it on `main` or on a release tag. `scripts/distribute.sh` takes the version name from `.release-please-manifest.json` and the version code from the workflow run number. It runs `android:release-check`, verifies the signature with `apksigner`, and uploads with the Firebase CLI. It prints no tool output that could hold the origin or a download link, because the repository's logs are public.

The protected `android-distribution` environment holds these values:

| Name | Kind | Value |
| --- | --- | --- |
| `DOGSLED_APPROVED_ORIGIN` | secret | The same tailnet origin as `native-release`. |
| `ANDROID_UPLOAD_KEYSTORE_B64` | secret | The upload keystore, base64-encoded. Keep the original outside GitHub: every later update must be signed with the same key. |
| `ANDROID_UPLOAD_KEYSTORE_PASSWORD`, `ANDROID_UPLOAD_KEY_ALIAS`, `ANDROID_UPLOAD_KEY_PASSWORD` | secret | The keystore password, key alias, and key password. |
| `FIREBASE_SERVICE_ACCOUNT_JSON` | secret | A service-account key with the Firebase App Distribution Admin role. |
| `FIREBASE_APP_ID` | secret | The Android app's Firebase App ID, for `ee.dogsled.android`. |
| `FIREBASE_TESTER_GROUPS` | variable | The tester group aliases, comma-separated. |

Without `DOGSLED_ANDROID_KEYSTORE`, a release build stays unsigned, as in the release proof.
