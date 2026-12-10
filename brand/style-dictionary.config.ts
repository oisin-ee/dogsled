// The Style Dictionary build of the light theme, the sizes, and the font
// stack. The dark theme is a second build (`style-dictionary.dark.config.ts`).
// The display-font transform writes a Swift string; other transforms and
// all formats are predefined by Style Dictionary.
import { fileURLToPath } from "node:url";

import {
  formats,
  transformGroups,
  transforms,
  transformTypes,
} from "style-dictionary/enums";
import type { Config } from "style-dictionary/types";

import { androidBrandFiles, iosBrandFiles } from "./brand-files.ts";
import {
  androidPrefix,
  buildPath,
  isDisplayFont,
  isNativeResource,
  isOwnedColor,
  isOwnedDimension,
  isWebToken,
  swiftFontName,
} from "./style-dictionary.shared.ts";

const styleDictionary: Config = {
  include: [
    fileURLToPath(import.meta.resolve("@oisin-ee/momokaya-brand/tokens.json")),
    "tokens/palette.tokens.json",
  ],
  source: [
    "tokens/theme.tokens.json",
    "tokens/size.tokens.json",
    "tokens/font.tokens.json",
    "tokens/android-material.tokens.json",
  ],
  hooks: {
    actions: {
      "dogsled/ios-brand-files": iosBrandFiles,
      "dogsled/android-brand-files": androidBrandFiles,
    },
    transforms: {
      "font/swift-name": {
        type: transformTypes.value,
        filter: isDisplayFont,
        transform: swiftFontName,
      },
    },
  },
  platforms: {
    // The bundled font and marks. These platforms write no token file.
    iosBrandFiles: {
      buildPath: buildPath("ios"),
      files: [],
      actions: ["dogsled/ios-brand-files"],
    },
    androidBrandFiles: {
      buildPath: buildPath("android/res"),
      files: [],
      actions: ["dogsled/android-brand-files"],
    },
    iosFonts: {
      transforms: [transforms.nameCamel, "font/swift-name"],
      buildPath: buildPath("ios"),
      files: [
        {
          destination: "BrandFonts.swift",
          format: formats.iosSwiftEnumSwift,
          filter: isDisplayFont,
          options: { className: "BrandFonts", import: ["Foundation"] },
        },
      ],
    },
    web: {
      transformGroup: transformGroups.css,
      buildPath: buildPath("web"),
      files: [
        {
          destination: "theme.css",
          format: formats.cssVariables,
          filter: isWebToken,
          options: { selector: ":root" },
        },
      ],
    },
    android: {
      transformGroup: transformGroups.android,
      prefix: androidPrefix,
      buildPath: buildPath("android/res/values"),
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
          destination: "BrandLight.swift",
          format: formats.iosSwiftEnumSwift,
          filter: isOwnedColor,
          options: { className: "BrandLight", import: ["UIKit"] },
        },
        {
          destination: "BrandMetrics.swift",
          format: formats.iosSwiftEnumSwift,
          filter: isOwnedDimension,
          options: { className: "BrandMetrics", import: ["UIKit"] },
        },
      ],
    },
  },
};

export default styleDictionary;
