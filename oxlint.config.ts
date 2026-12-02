import { strict } from "@oisin-ee/oxlint-config";
import { defineConfig } from "oxlint";
export default defineConfig({
  extends: [strict],
  categories: { correctness: "error" },
  plugins: ["react", "typescript"],
  ignorePatterns: [
    "target/**",
    "**/generated/**",
    "**/dist/**",
    "**/test-results/**",
  ],
});
