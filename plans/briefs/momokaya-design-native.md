# Design: the native cutover (N1, N2)

Status: design for units N1 and N2 of `plans/momokaya-app.md` (lines 542–560, decisions 4 and 8).
Base: `4129ffbf` (main after release 0.50.0). Template tag: `v1.10.1`. No build or test ran for this design.

## Owning cause

The web shell constructs `Core<Dogsled>`, but the native bridge and the type generator each select `Sample`
(`apps/web/src/shell.rs:121`; `crates/dogsled-core/src/ffi.rs:1–10`; `crates/dogsled-core/src/bin/codegen/main.rs:58–63`).
If only one selector changes, the native shells get the wrong wire contract.

## Dispatch order

| Unit | Depends on | Owned paths and acceptance |
|---|---|---|
| **N0: native contract** | Direct protocol, S4 and I1 (`plans/momokaya-app.md:542–545`) | Owns `crates/dogsled-core/src/{ffi.rs,bin/codegen/}` and any reflected type names in `app/` that must change. Selects `Dogsled` once for both platforms. Accepted when both generated APIs describe the same events, effects, results and view as the bridge. |
| **N1a, N2a: platform runtimes** | N0. The two platforms are independent. | N1a owns the iOS runtime, scanner, secure storage, project configuration and `.config/momokaya/ios/check-release.swift`. N2a owns the Android equivalents, manifest, resources and Gradle validator. Each supports its own pairing, fenced restoration, HTTP, live updates and local forget. |
| **N1b, N2b: screens** | The runtime of the same platform | Own the handwritten feature views, navigation, typed error adapters and binding examples under `apps/ios/` or `apps/android/`. If needed, split question and plan detail into separate writer sessions. Neither owns transport. Accepted against the screen contract below. |
| **N3: Copier and cleanup** | Both shell consumers migrated | Owns `.copier-answers.yml` through Copier, the affected managed configuration and the remaining Sample-only sources. Keeps the web app and the release chain. No second bridge, no hand-edited generated output, no template patch. |

Do not release a state that has only N0: the old consumers expect the Sample schema.
Keep the Sample dependencies until both consumers move.

## N0: bridge and effect contract

Keep the BoltFFI byte methods `update`, `resolve(id, bytes)` and `view`. Change `Bridge<Sample>` to `Bridge<Dogsled>`
and `register_app::<Sample>()` to `register_app::<Dogsled>()`. Keep the `RegionRendering` registration and the
shape-based companion generation. Move the production assertions from `GreetingRegion` to `BoardRegion` and
`BoardSummary` (`ffi.rs:24–64`; `bin/codegen/main.rs:38–62`; `bin/codegen/tests.rs:328–340,417–419,465–467`;
`app.rs:145–166`). These paths are under `crates/dogsled-core/src/`.

Check the **whole** reflected graph, not only the first five screens. The root and the slices declare different enums
named `Event`; thread and team both declare `Region`. Make sure that the generated names stay distinct and that each
public variant decodes with its Rust tag. Qualify colliding types at their Rust owner, not in generated Swift or Kotlin.
Keep skipped completion events private (`app.rs:38–117,170–193`; `app/home.rs:51–85`; `app/thread.rs:39–66`;
`app/team.rs:48–79`). `app/tests.rs:83–180` already sends repeated results on one stream ID of a real
`Bridge<Dogsled>`. It does not prove either generated consumer.

**Generated bindings are build inputs, not Git files.** `core:generate-swift` writes `apps/ios/Generated/types`, and
XcodeGen consumes `Generated/types/app`. SwiftPM selects the BoltFFI sources and an XCFramework by build variant.
The Android native-producer plugin consumes the `core:generate-kotlin` output and the matching debug or release
Kotlin/JNI pack. Keep both producer paths (`crates/dogsled-core/moon.yml:35–57,85–95,125–150`;
`apps/ios/project.yml:12–15,46–51`; `apps/ios/Packages/DogsledCore/Package.swift:8–29`;
`apps/android/app/build.gradle.kts:62–89`; the platform `.gitignore` files, iOS lines 4–5 and Android line 4).

There are exactly **three Crux effects**. There is no storage effect (`app.rs:113–118`).

- **Render.** Serialize the bridge calls. Read `view()` once before the other effects of that batch start. When
  `identity` changes, cancel the old HTTP work and discard the old callbacks. Do not acknowledge Render or a screen
  change as a network result. Reference: `apps/web/src/shell.rs:232–264`.
- **Http.** Execute the method, URL, headers and body of the core once. The core supplies the bearer. Return the
  status, the bytes, `Content-Type` and all three `x-observation-*` headers, also on a failure status. Limit the full
  exchange to 30 seconds. Do not retry writes. Do not change an HTTP status into a transport failure.
  Reference: `api_request.rs:43–74,84–110,371`; `apps/web/src/http.rs:13–42,50–76`.
- **Live.** Keep the `Open` effect ID for repeated results. Give each attempt a higher socket number. Report `Opened`,
  text, invalid binary and one terminal result. Send only the frames that the core emits, in order, on their named
  socket. The first paired write authenticates; selection waits for a valid publication. Resolve `Write` and
  `Reconnect` on their own IDs with `Sent`, and `Close` with `Closed`. Cancel retired queues, timers and callbacks.
  Keep 4401 and 4403 distinct. Never reconnect independently of the core. Reference: `live.rs:5–58,99–159`;
  `apps/web/src/live.rs:22–26` gives the dial, first-text and close limits.

**Shell duties, not effects.** Scan, store and forget the pair. Dispatch `Start { api_url }`. Answer the displayed
`restore` once with `Session { start, credential }`. Only a successful board read admits the device. Keep pairing
required, denied and unavailable distinct. Do not erase a valid pair because the network failed. Drive `Home::Clock`
before live delivery and on resume. Report the visible regions. When unread state shows, restore the receipts and
persist only `accepted_reply` (`app/session.rs:1–7,139–165,196–219`; `app/home.rs:18–36`).

## N1a, N2a: trust and transport

Use **one approved origin from protected release configuration**, not from the first QR scan. Derive the app endpoint
and its platform exception from that same input. If it is missing, the release fails. Do not put its value in Git,
in public build logs or in public build artifacts. Never put a device token in release configuration.

Each app scans its own `dogsled pair` QR code. Accept only the root URL that it emits, with one `#pair=` fragment, the
exact approved HTTP scheme, the canonical IPv4 literal and port, and a valid token that is not empty. Reject user
information, other hosts, paths and queries. Remove the fragment before any network call. Validate restored records
again. Limit HTTP and the WS upgrade to the approved endpoint, and disable redirects on both. Never log a QR code, a
request, a response or a frame. Local forget removes only the record of this device. Server revocation is a separate
action (`apps/dogsled/src/pairing.rs:59,179–185`; `apps/dogsled/src/web/direct.rs:107–141`; `app/session.rs:34–41`;
`plans/momokaya-app.md:583–587`).

- **iOS.** Store the pair in one non-synchronizing Keychain item that is accessible only on this device
  (`kSecAttrAccessibleWhenUnlockedThisDeviceOnly`). Ask for camera access only for the scan. Replace the callback
  scheme and the Auth settings. Render one `NSExceptionDomains` entry keyed by the exact IPv4 literal, **without a
  port**. Allow insecure HTTP only there. Validate the built plist against the approved origin, supplied
  independently. Reject extra exceptions and global allowances. Keep the signing, architecture and entitlement checks
  (`apps/ios/Info.plist:13–21`; `apps/ios/Config/Release.xcconfig:1–3`; `.config/momokaya/ios/check-release.swift:50–82`).
- **Android.** Encrypt the pair in app-private storage with a non-exportable Android Keystore key. Store the
  ciphertext and its nonce, with no plaintext fallback. Keep backup disabled. Remove the Auth intent filter. Reference a
  release Network Security Config with base cleartext false and one exact host exception, without subdomains.
  Enforce the port in the client. Check the merged manifest and the **contents of the resource that it references**.
  Today the verifier rejects a filename and requires public HTTPS and a Supabase key
  (`apps/android/app/src/main/AndroidManifest.xml:3–21`; `apps/android/app/build.gradle.kts:92–134,153–190`).

## N1b, N2b: screen contract

Paths in this table are relative to `crates/dogsled-core/src/app/`. Use `plans/momokaya-app.squig.json` and
decision 4. Start with Needs you. Do not add a fleet dashboard, settings or a full desktop thread. Keep machine names
in capacity, not as the main identity of a lead (`plans/north-star.md:14–27`).

| Screen | Read | Send |
|---|---|---|
| Needs you | `home.bar.live`, `home.list.{state,notices,needs_badge,needs}`; the kind, host, pane, ID and revision of each item. Unknown is not empty. | `Home::Observe { list_visible, detail_host }`; `Select` and typed `Inbox::Observe` for the item. Clear the demands on exit. `home.rs:12–36,54–79,157–185,209–219,306–347`. |
| Question | `inbox.generation`, `question.status`, `form.{fields,answered,total,writable,write,reason,stale}`, `attachments`. Keep retained content on failure. | `Observe(Question)`, `Choose`, `EditText`, `EditNote`, `EditReason`, `Submit` or `Reject` with the displayed generation. `Retry` reads and never submits again. For a terminal prompt, use its displayed `keys` and `allowed`, `EditReply`, `SendReply` and `SendKey`. `inbox.rs:75–130,237–260,293–362,478–501`. |
| Plan review | `review.{control,status,source,revision,tab,diff,notes,editor,general,actions,write,outcome}` and `review_list_error`. | `Inbox::Observe(Review)`; `Review::Act { control, intent }` for tabs, edits, approval or requested changes. Use only the displayed actions and the current editor instance. `RetryList` needs its host and request ID. `review.rs:52–131`; `review/project.rs:123–156`. |
| Message to an agent | `message_draft.{target,generation,text,revision}`, `thread.{availability,generation,composer}`; `composer.{writable,can_send,outbox,error}`. | `Select(target)`, `Thread::Observe` for the visible header and composer, `Thread::Act(EditDraft)`, then `Thread::Act(Send { revision })` with the current generation. Show the delivery state; do not claim delivery on tap. `draft.rs:44–59`; `thread.rs:39–93,128–137`; `thread/composer.rs:24–46`. |
| Host load | `home.hosts[].{id,label,reading,status}` and `home.host_details.{sampled,next_check,stale_warning,details,check}`. Missing load is not zero. | `Home::Observe { detail_host, … }`, then `CheckHost { id }` only when it is enabled. Clear the detail demand on dismissal. `home.rs:54–79,429–478`. |

iOS: replace `apps/ios/Sources/{SampleApp,SampleView}.swift`, adapt `CoreRuntime.swift`, and replace the greeting
assertions in `Tests/CoreBindingTests.swift`. Use native `NavigationStack`, `List`, `Form`, system text and the typed
full-region or inline errors (ADR 0002:5–15).

Android: under `apps/android/app/src/main/kotlin/android/`, replace `SampleApplication.kt`, the sample content in
`MainActivity.kt` and `shell/AccountMenu.kt`. Adapt `CoreRuntime.kt`, `RegionError.kt`, and `CoreBindingTest.kt` in the
test source set. Keep `BrandScaffold`, static Material 3, adaptive navigation and one inset owner (ADR 0003:5–25).

## N3: why Copier comes last

Run `copier update --vcs-ref=:current: --defaults --data sign_in=false`. Change no answer by hand. Keep `v1.10.1`,
Dioxus and `release_workflows: false`. The tag gates `openfga` on `sign_in`, so the inactive answer disappears. This is
expected and is not a second product choice (template `copier.yml:107–123`; template
`tests/sign_in_option_test.py:104–110`).

The update removes the managed Supabase dependencies, the Auth build inputs and the local Auth stack configuration.
It does **not** migrate the app. At this tag, template `copier.yml:11–53` excludes from update Android `app/src`, the
iOS configuration, plist, sources and tests, the web and crate sources, the scripts and the compose contents. An earlier
update would remove dependencies that the excluded runtimes still import (`apps/ios/Sources/CoreRuntime.swift:3–19`;
Android `CoreRuntime.kt:3–19`), and it would not save runtime or screen work. An early disposable preview can help
to size the work; apply the real update last.

Review the rendered diff against the Dogsled tree, not a fresh Sample render. Keep pairing, the typed unauthorized and
denied errors, authenticated HTTP, the native policy validators, and the absence of `apps/api` and `apps/e2e`. Remove
unused app-owned greeting and Auth code, and `scripts/generate-dev-keys.ts` with its task references
(`moon.yml:205–216,229–243`). The false variant of the template still has a greeting and removes `Authorization` from
its **sample** request builder. Neither is the Dogsled target (template `tests/sign_in_option_test.py:315–343,391–412`).

## Proof

**netcup, before release.** N0 can inspect the registration, the generated API if available, and the source diff.
`core:fmt` and `core:policy` are source checks. `core:generate-swift` and `core:generate-kotlin` invoke `cargo run`,
so they are not build-free checks. N1 can inspect Swift, the plist inputs and the validator logic;
`workspace:duplicates` is available. N2 can inspect Kotlin, the policy XML, the manifest and the validator logic. The
Android SDK does not make `android:check` cheap, because it depends on a build. N3 needs only the same-tag Copier diff
and a search for obsolete references. No build on the owner's Mac and no e2e suite
(`.moon/momokaya-tasks-codegen.yml:24–26`; `.moon/momokaya-tasks-rust.yml:100–109`; `apps/android/moon.yml:60–89`;
`apps/ios/moon.yml:7–20`).

**Release only.** Run the iOS generation, `ios:lint`, `ios:test` and `ios:release-check` on authorized macOS
infrastructure. The last task builds an **unsigned** device app; signing is separate. Run `android:test`,
`android:check` and `android:release-check` on the authorized Android release runner. Neither artifact proves device
pairing. On each real phone: scan a separate QR code, restart, read live Needs you, answer a question, review a plan,
send a message and read capacity. Revoke each device in turn while the other stays live. Record each direction
separately. Leave unobserved checks open (`plans/momokaya-app.md:558–561`; `apps/ios/moon.yml:207–260`;
`apps/android/moon.yml:91–138`).

## Open owner decision

Choose the protected release job that supplies the approved origin and keeps its artifacts private. Recommendation: a
release-only macOS job, not the owner's Mac. Today the macOS matrix runs Rust only; the template job runs Android on
Ubuntu and skips the Apple tasks (`.github/workflows/ci.yml:69–88,161–165,239–252`; `apps/ios/moon.yml:7–9`).
Native acceptance is not complete until that job and the device observations exist.
