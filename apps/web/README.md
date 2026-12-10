# Web

The Dioxus shell runs the `Dogsled` core in the page. The core owns admission, identity, the board and the live stream. The shell stores the device token and executes HTTP, WebSocket and Render effects.

`dx new` (dx 0.8.0-alpha.3, the `Bare-Bones` template with the router and Tailwind) generated this app. The template then adapted it.

## Runtime

- `src/shell.rs` owns `Core<Dogsled>`, the effect pump, one signal per view region, device restoration, and the identity fence of the HTTP requests. Browser callbacks post a job to the shell's mailbox; one task drains it.
- `src/live.rs` runs the core's live stream on `web_sys::WebSocket`: one socket number per dial, one write queue per socket, `Disconnected` from the `close` event only, bounds on the dial and on the first text, and one `RETRY_MS` timer.
- `src/http.rs` gives the core the status, the `x-observation-*` headers and the body. Each request has a bound and aborts when the core ends its identity.
- `src/pairing.rs` consumes a pairing fragment before the router sees the address. It removes the old GoTrue record without using it.
- `src/main.rs` shows the current entrance: loading, pairing, denied, unavailable with a retry, or the portal.

## Entrances

One release bundle serves both entrances. The answer to the first board read decides admission.

- **Loopback:** the shell reports no credential. The board answers 200 and the live socket sends no authentication frame.
- **Direct:** run `dogsled pair` on the host. Open its link or scan its QR code on the device. The shell removes the fragment and stores the token for this origin. It sends the token in the HTTP bearer header and in the first live frame. A 401 or live close 4401 requires pairing again. Forgetting the device clears browser storage but does not revoke the device on the host.

## Styles

`tailwind.css` imports Tailwind and the generated brand CSS. dx compiles it into `assets/tailwind.css` on every build. The `asset!` macro needs that file before Cargo compiles the app, so it stays in Git. Commit it with the change that altered it. Colors, spacing, radius, and the system font stack live in `brand/tokens/`. Run `moon run brand:tokens` from the workspace root after a token change. Never edit `brand/generated/`.

## Components

`src/components/` holds copies of the [official Dioxus components](https://github.com/DioxusLabs/components). Copy them from the revision that `Cargo.lock` pins for `dioxus-primitives`, so each copy matches the primitives it calls. Add a component only with the change that calls it.

`dx components add` cannot add a component to this workspace. It first runs `cargo add dioxus-primitives` without the pinned revision, in the default member `apps/dogsled`, and that fails before it copies a file. It would also replace `assets/dx-components-theme.css`. So copy each component as `dx` would:

1. Clone the components repository at the pinned revision.
2. Copy `preview/src/components/<name>/component.rs`, `mod.rs` and `style.css` to `src/components/<name>/`. Do not copy `variants/`, `docs.md` or `component.json`.
3. Add `pub mod <name>;` to `src/components/mod.rs`.
4. Add the `style.css` of the component to `COMPONENT_CSS` in `src/component_styles.rs`.
5. Run `moon run :format workspace:fix-template`. `:format` formats the Rust; `fix-template` formats the copied `style.css`, which the commit hook checks. Do not change `assets/dx-components-theme.css`.

## Services

A release build uses the page's origin without build-time values. Distribute only release builds.

For credentialless development reads, `WEB_API_URL` can override the page origin. A stored token is never sent to an override.

When the API is on another origin, its CORS must let the browser read the status of 401 and 403 replies and expose the `x-observation-version`, `x-observation-epoch` and `x-observation-revision` headers. A reply that the browser blocks is a transport failure.

## Tasks

- `moon run web:dev` serves the app with `dx serve`. Use `moon run dev` for the complete development stack.
- `moon run web:build` writes the release bundle to `target/dx/dogsled-web/release/web/public`. The `dogsled` binary embeds this directory for both listeners.
- `moon run web:clippy` checks the Wasm target.
- `moon run web:test` runs the shell's unit tests.

## Known limits

A browser cannot meet some duties of the core literally. A failed WebSocket upgrade has no `open` event and no HTTP status, so the shell reports a loss without a code. Timers do not fire at an exact time: every bound looks at the wall clock at least once a second and fires at the first chance after its deadline, also after a suspended tab resumes. The shell sees only the first text of a socket, not whether it is a valid publication; the core decides that. `close()` does not take back bytes that `send()` already gave to the browser.
