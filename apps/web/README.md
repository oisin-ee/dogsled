# Web

The Dioxus shell runs the Rust core in the page. It sends the core's events, performs its Auth and HTTP effects, and renders its view model. Supabase Auth runs in Rust through the `supabase-client-auth` crate. The shell stores the session in `localStorage` and refreshes it before it expires.

`dx new` (dx 0.8.0-alpha.3, the `Bare-Bones` template with the router and Tailwind) generated this app. The template then adapted it.

## Styles

`tailwind.css` imports Tailwind and the generated brand CSS. dx compiles it into `assets/tailwind.css` on every build. The `asset!` macro needs that file before Cargo compiles the app, so it stays in Git. Commit it with the change that altered it. Colors, spacing, radius, and the system font stack live in `brand/tokens/`. Run `moon run brand:tokens` from the workspace root after a token change. Never edit `brand/generated/`.

## Services

dx reads the service addresses when it compiles the app:

| Variable                       | Use              | Unset             |
| ------------------------------ | ---------------- | ----------------- |
| `WEB_API_URL`                  | The API          | The page's origin |
| `WEB_AUTH_URL`                 | Supabase Auth    | The page's origin |
| `WEB_SUPABASE_PUBLISHABLE_KEY` | The Auth API key | Empty             |

The development stack sets all three. A deployment that serves the API and Auth on the page's origin can leave the addresses unset.

## Tasks

- `moon run web:dev` serves the app with `dx serve`. Use `moon run dev` for the complete development stack.
- `moon run web:build` writes the release bundle to `target/dx/`.
- `moon run web:clippy` checks the Wasm target.
- `moon run web:test` runs the shell's unit tests.

## Known limits

`supabase-client-auth` 0.2.2 sends no redirect address with the sign-in link. The link returns to the site address of the Auth configuration (`GOTRUE_SITE_URL`). The development stack sets that address to this app. Do not use the crate's automatic refresh: it reads `std::time::SystemTime`, which panics in the browser.
