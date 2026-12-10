// WCAG 2.2 contrast of the theme roles that a reader sees together, measured
// on the generated web output of each theme. WCAG 2.2 keeps the WCAG 2.1
// contrast formula, which Color.js names "WCAG21". Text needs 4.5:1
// (SC 1.4.3). The focus ring and field borders are non-text: 3:1 (SC 1.4.11).
import { readFileSync } from "node:fs";

import Color from "colorjs.io";
import { match, P } from "ts-pattern";
import { describe, expect, it } from "vitest";

const text = 4.5;
const nonText = 3;

const pairs = [
  { foreground: "text", background: "background", minimum: text },
  { foreground: "text", background: "surface", minimum: text },
  { foreground: "text-muted", background: "background", minimum: text },
  { foreground: "text-muted", background: "surface", minimum: text },
  { foreground: "on-primary", background: "primary", minimum: text },
  { foreground: "primary", background: "background", minimum: text },
  { foreground: "primary", background: "surface", minimum: text },
  { foreground: "focus", background: "background", minimum: nonText },
  { foreground: "focus", background: "surface", minimum: nonText },
  { foreground: "border", background: "background", minimum: nonText },
  { foreground: "border", background: "surface", minimum: nonText },
  ...["text-dim", "error"].flatMap((foreground) =>
    ["background", "surface", "sunken", "raised"].map((background) => ({
      foreground,
      background,
      minimum: text,
    }))
  ),
  // Every text role except `text-dim` can sit on the selected tone.
  // `text-dim` reaches 4.39 (light) and 4.08 (dark) there, so a selected
  // surface uses `text-muted` for its faint text (apps/web/assets/console.css).
  ...(
    [
      "text",
      "text-muted",
      "primary",
      "waiting-text",
      "running",
      "error",
    ] as const
  ).map((foreground) => ({
    foreground,
    background: "selected",
    minimum: text,
  })),
  { foreground: "primary", background: "sunken", minimum: text },
  { foreground: "on-waiting", background: "waiting", minimum: text },
  { foreground: "running", background: "surface", minimum: text },
  { foreground: "on-running", background: "running", minimum: text },
  { foreground: "on-primary", background: "error", minimum: text },
  { foreground: "border", background: "sunken", minimum: nonText },
  { foreground: "border", background: "raised", minimum: nonText },
] as const;

const softPairs = [
  { foreground: "primary", fill: "primary-soft" },
  { foreground: "running", fill: "running-soft" },
  { foreground: "waiting-text", fill: "waiting-soft" },
];

// The pairs that the Dogsled console uses (apps/web/assets/console.css, DESIGN.md).
// Its roles have one value in both themes. Text roles need 4.5:1, and the
// indigo focus ring 3:1. Three uses do not reach their minimum, so they are
// not here: dim text (times, faint metadata) reaches 3.0 to 3.76, and the
// hairline and strong hairline that edge the fields reach 1.04 to 1.53.
const consolePairs = [
  ...["portal-text", "portal-muted"].flatMap((foreground) =>
    ["portal-bg", "portal-panel", "portal-raised", "portal-selected"].map(
      (background) => ({ foreground, background, minimum: text })
    )
  ),
  ...["portal-accent", "portal-waiting"].flatMap((foreground) =>
    ["portal-bg", "portal-panel", "portal-raised"].map((background) => ({
      foreground,
      background,
      minimum: text,
    }))
  ),
  { foreground: "portal-running", background: "portal-bg", minimum: text },
  { foreground: "portal-running", background: "portal-panel", minimum: text },
  {
    foreground: "portal-on-accent",
    background: "portal-accent",
    minimum: text,
  },
  {
    foreground: "portal-on-waiting",
    background: "portal-waiting",
    minimum: text,
  },
  // A waiting count badge: ground-colored text on yellow.
  { foreground: "portal-bg", background: "portal-waiting", minimum: text },
  // The focus ring is indigo on every console surface.
  ...["portal-bg", "portal-panel", "portal-raised", "portal-selected"].map(
    (background) => ({
      foreground: "portal-accent",
      background,
      minimum: nonText,
    })
  ),
];

const variables = (file: string): Map<string, string> => {
  const css = readFileSync(
    new URL(`generated/web/${file}`, import.meta.url),
    "utf8"
  );
  return new Map(
    [...css.matchAll(/--(?<name>[\w-]+):\s*(?<value>[^;]+);/gu)].map(
      ({ groups }) =>
        match(groups)
          .with(
            { name: P.string, value: P.string },
            ({ name, value }): [string, string] => [name, value]
          )
          .otherwise(() => {
            throw new Error("A generated variable must have a name and value.");
          })
    )
  );
};

const light = variables("theme.css");
// Read the dark roles independently: a missing override must fail instead
// of silently testing the light value that Swift cannot fall back to.
const dark = variables("theme-dark.css");

// UIKit values resolved on the iOS 26.5 Simulator (23F77), with explicit
// userInterfaceStyle and accessibilityContrast traits. These are test
// fixtures, not shell colors. Re-measure when the minimum runtime changes.
const iosSurfaces = [
  { name: "light", theme: light, surfaces: ["#ffffff", "#f2f2f7"] },
  { name: "dark", theme: dark, surfaces: ["#000000", "#1c1c1e"] },
  { name: "light increased", theme: light, surfaces: ["#ffffff", "#ebebf0"] },
  { name: "dark increased", theme: dark, surfaces: ["#000000", "#242426"] },
];

const color = (theme: Map<string, string>, role: string): Color =>
  match(theme.get(role))
    .with(P.string, (value) => new Color(value))
    .otherwise(() => {
      throw new Error(`The theme has no ${role} role.`);
    });

describe.each(iosSurfaces)("iOS $name tint", ({ theme, surfaces }) => {
  it.each(surfaces)("primary on %s is at least 4.5:1", (surface) => {
    expect(
      color(theme, "primary").contrast(new Color(surface), "WCAG21")
    ).toBeGreaterThanOrEqual(text);
  });
});

describe.each([
  { name: "light", theme: light },
  { name: "dark", theme: dark },
  // BrandColors deliberately retains these custom values with Increase Contrast.
  { name: "light, Increase Contrast", theme: light },
  { name: "dark, Increase Contrast", theme: dark },
])("the $name theme", ({ theme }) => {
  it.each(pairs)(
    "$foreground on $background is at least $minimum:1",
    ({ foreground, background, minimum }) => {
      expect(
        color(theme, foreground).contrast(color(theme, background), "WCAG21")
      ).toBeGreaterThanOrEqual(minimum);
    }
  );
});

describe.each([
  { name: "light", theme: light, pairs: softPairs },
  { name: "dark", theme: dark, pairs: softPairs },
])("soft fills on the $name surface", ({ theme, pairs: fills }) => {
  it.each(fills)(
    "$foreground on $fill is at least 4.5:1",
    ({ foreground, fill }) => {
      // Composite the soft fill onto the opaque surface in sRGB.
      const tint = color(theme, fill);
      const opacity = tint.alpha;
      tint.alpha = 1;
      const background = color(theme, "surface").mix(tint, opacity, {
        space: "srgb",
      });
      expect(
        color(theme, foreground).contrast(background, "WCAG21")
      ).toBeGreaterThanOrEqual(text);
    }
  );
});

it("dark waiting on raised is at least 4.5:1", () => {
  expect(
    color(dark, "waiting").contrast(color(dark, "raised"), "WCAG21")
  ).toBeGreaterThanOrEqual(text);
});

// The console is dark in both appearances, so each theme file must carry it.
describe.each([
  { name: "light", theme: light },
  { name: "dark", theme: dark },
])("the console in the $name theme", ({ theme }) => {
  it.each(consolePairs)(
    "$foreground on $background is at least $minimum:1",
    ({ foreground, background, minimum }) => {
      expect(
        color(theme, foreground).contrast(color(theme, background), "WCAG21")
      ).toBeGreaterThanOrEqual(minimum);
    }
  );
});
