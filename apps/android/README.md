# Android

The Compose shell executes the core's Auth, Http, and Render effects. Supabase Auth stores and refreshes the session. The core owns the greeting and screen state. Crux and BoltFFI generate all wire types. Do not edit `generated/`.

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

The launcher boots an owned read-only AVD instance and stops it when the command exits. The API and Auth use `10.0.2.2` inside the emulator. The canonical JWT issuer stays on the host URL. Open the canonical email verification URL on the host. Then open its callback URL on the emulator.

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

For direct Gradle builds, provide `-Pdogsled.apiUrl`, `-Pdogsled.supabaseUrl`, and `-Pdogsled.supabaseKey`. The corresponding environment variables are `ANDROID_API_URL`, `ANDROID_SUPABASE_URL`, and `SUPABASE_PUBLISHABLE_KEY`. `moon run dev-android` and the end-to-end launcher provide these values from the generated stack configuration.
