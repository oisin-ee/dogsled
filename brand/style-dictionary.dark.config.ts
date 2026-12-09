// The Style Dictionary build of the dark theme. Each platform applies it
// while the device uses dark mode: CSS through `prefers-color-scheme`,
// Android through `values-night`, and iOS through the trait collection. The
// Material color roles are only in the Android output.
import { fileURLToPath } from "node:url";

import { formats, transformGroups } from "style-dictionary/enums";
import type { Config } from "style-dictionary/types";

import {
  androidPrefix,
  buildPath,
  isNativeResource,
  isOwnedColor,
} from "./style-dictionary.shared.ts";

const styleDictionary: Config = {
  include: [
    fileURLToPath(import.meta.resolve("@oisin-ee/momokaya-brand/tokens.json")),
    "tokens/palette.tokens.json",
  ],
  source: [
    "tokens/theme.dark.tokens.json",
    "tokens/android-material.dark.tokens.json",
  ],
  platforms: {
    web: {
      transformGroup: transformGroups.css,
      buildPath: buildPath("web"),
      files: [
        {
          destination: "theme-dark.css",
          format: formats.cssVariables,
          filter: isOwnedColor,
          options: {
            selector: ["@media (prefers-color-scheme: dark)", ":root"],
          },
        },
      ],
    },
    android: {
      transformGroup: transformGroups.android,
      prefix: androidPrefix,
      buildPath: buildPath("android/res/values-night"),
      files: [
        {
          destination: "brand.xml",
          format: formats.androidResources,
          filter: isNativeResource,
        },
      ],
    },
    ios: {
      transformGroup: transformGroups.iosSwift,
      buildPath: buildPath("ios"),
      files: [
        {
          destination: "BrandDark.swift",
          format: formats.iosSwiftEnumSwift,
          filter: isOwnedColor,
          options: { className: "BrandDark", import: ["UIKit"] },
        },
      ],
    },
  },
};

export default styleDictionary;
