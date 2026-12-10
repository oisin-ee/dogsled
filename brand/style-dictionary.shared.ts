// Filters shared by the light and dark Style Dictionary builds. Each build
// reads the palette as an `include` file, for references only, and writes
// only the tokens of its `source` files.
import type { TransformedToken } from "style-dictionary/types";
import { isMatching, match, P } from "ts-pattern";

// The Material 3 color roles (`tokens/android-material*.tokens.json`) belong
// to the Android theme only. The web and iOS builds skip them, so their
// outputs do not change.
const androidMaterial = ["android-material", ...P.array(P.string)] as const;

// `font.display` is the iOS PostScript name of the display face, not a CSS
// font stack, so the web output leaves it out and uses `font.heading`.
export const isWebToken = isMatching({
  isSource: true,
  path: P.not(P.union(androidMaterial, ["font", "display"])),
});

export const isOwnedColor = isMatching({
  isSource: true,
  path: P.not(androidMaterial),
  $type: "color",
});

export const isOwnedDimension = isMatching({
  isSource: true,
  $type: "dimension",
});

export const isDisplayFont = isMatching({
  isSource: true,
  path: ["font", "display"],
  $type: "fontFamily",
});

// The display token is a single PostScript name, not a CSS font stack.
export const swiftFontName = (token: TransformedToken): string =>
  match(token.$value)
    .with(P.string, (name) => JSON.stringify(name))
    .otherwise(() => {
      throw new Error("font.display must be one PostScript name or system-ui.");
    });

// Android uses the system font, so its resources contain only colors
// and dimensions. They include the Material color roles.
export const isNativeResource = (token: TransformedToken): boolean =>
  isMatching({ isSource: true, $type: P.union("color", "dimension") }, token);

// Library resources share the app's resource namespace. The prefix keeps the
// brand names from overriding them.
export const androidPrefix = "brand";

export const buildPath = (platform: string): string => `generated/${platform}/`;
