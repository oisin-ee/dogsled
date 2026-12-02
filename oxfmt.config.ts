import { defineConfig } from "oxfmt";
import { match, P } from "ts-pattern";
import ultracite from "ultracite/oxfmt";
export default defineConfig({
  ...ultracite,
  ignorePatterns: [
    ...match(ultracite.ignorePatterns)
      .with(P.nullish, () => [])
      .otherwise((patterns) => patterns),
    // Release-please writes the changelog.
    "CHANGELOG.md",
    "target/**",
    "**/generated/**",
    "**/dist/**",
    "**/test-results/**",
    // dx writes the compiled Tailwind CSS on each build.
    "apps/web/assets/tailwind.css",
    // Copies of the old portal's web/assets, kept byte for byte (console.css
    // differs only in its token references) until web/ retires.
    "apps/web/assets/console.css",
    "apps/web/assets/dx-components-theme.css",
    "apps/web/assets/markdown.css",
    "apps/web/assets/metrics.css",
    "apps/web/assets/review.css",
    "apps/web/assets/unread.js",
  ],
});
