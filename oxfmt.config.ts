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
  ],
});
