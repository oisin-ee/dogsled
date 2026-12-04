# Web

The Dioxus shell runs the `Dogsled` core (`dogsled_core::app`) in the page. The core owns admission, identity, the board, the live stream and every error state. The shell only executes the core's effects: Auth, HTTP, the live WebSocket and Render. Supabase Auth runs in Rust through the `supabase-client-auth` crate. The SDK keeps the session in `localStorage` and the shell renews it before it expires.

`dx new` (dx 0.8.0-alpha.3, the `Bare-Bones` template with the router and Tailwind) generated this app. The template then adapted it.

## Runtime

- `src/shell.rs` owns `Core<Dogsled>`, the effect pump, one signal per view region, the session's restore and renewal tasks, and the identity fence of the HTTP requests. Browser callbacks post a job to the shell's mailbox; one task drains it.
- `src/live.rs` runs the core's live stream on `web_sys::WebSocket`: one socket number per dial, one write queue per socket, `Disconnected` from the `close` event only, bounds on the dial and on the first text, and one `RETRY_MS` timer.
- `src/http.rs` gives the core the status, the `x-observation-*` headers and the body. Each request has a bound and aborts when the core ends its identity.
- `src/auth.rs` restores, stores, renews and ends the SDK session. It removes a sign-in callback from the address before the router reads it.
- `src/main.rs` gates the router on the core's entrance: loading, sign-in (`src/sign_in.rs`), denied, unavailable with a retry, or the admitted frame.

## Entrances

One release bundle serves two entrances. The shell does not choose between them; the answer to `GET /api/board` does.

- **Loopback** (`dogsled web` on 127.0.0.1): the origin has no stored session, so the shell reports none and makes no Auth request. The board answers 200 without a token, and the frame opens. The live socket sends no `Authenticate` frame.
- **Gateway** (the signed-in entrance): the board answers 401 without a token, so the shell shows sign-in. The email link returns to the gateway with the session in the address fragment. The shell removes the fragment, keeps the path and query, and restores the session. The board then answers 200 with the owner's token, and the live socket authenticates with the core's `Authenticate` frame.

## Styles

`tailwind.css` imports Tailwind and the generated brand CSS. dx compiles it into `assets/tailwind.css` on every build. The `asset!` macro needs that file before Cargo compiles the app, so it stays in Git. Commit it with the change that altered it. Colors, spacing, radius, and the system font stack live in `brand/tokens/`. Run `moon run brand:tokens` from the workspace root after a token change. Never edit `brand/generated/`.

## Services

A release build (`moon run web:build`) has no build-time values. The API and Auth are on the page's own origin, and the Auth key is empty. Distribute only release builds.

A development build (`dx serve`, `moon run web:dev`) reads these overrides when dx compiles it:

| Variable                       | Use              | Unset             |
| ------------------------------ | ---------------- | ----------------- |
| `WEB_API_URL`                  | The API          | The page's origin |
| `WEB_AUTH_URL`                 | Supabase Auth    | The page's origin |
| `WEB_SUPABASE_PUBLISHABLE_KEY` | The Auth API key | Empty             |

The development stack sets all three. A release build ignores them.

When the API is on another origin, its CORS must let the browser read the status of 401 and 403 replies and expose the `x-observation-version`, `x-observation-epoch` and `x-observation-revision` headers. A reply that the browser blocks is a transport failure.

## Tasks

- `moon run web:dev` serves the app with `dx serve`. Use `moon run dev` for the complete development stack.
- `moon run web:build` writes the release bundle to `target/dx/dogsled-web/release/web/public`. The `dogsled` binary embeds this directory for both listeners.
- `moon run web:clippy` checks the Wasm target.
- `moon run web:test` runs the shell's unit tests.

## Known limits

`supabase-client-auth` 0.2.2 sends no redirect address with the sign-in link. The link returns to the site address of the Auth configuration (`GOTRUE_SITE_URL`). The development stack sets that address to this app. Do not use the crate's automatic refresh: it reads `std::time::SystemTime`, which panics in the browser.

A browser cannot meet some duties of the core literally. A failed WebSocket upgrade has no `open` event and no HTTP status, so the shell reports a loss without a code. Timers do not fire at an exact time: every bound looks at the wall clock at least once a second and fires at the first chance after its deadline, also after a suspended tab resumes. The shell sees only the first text of a socket, not whether it is a valid publication; the core decides that. `close()` does not take back bytes that `send()` already gave to the browser.
