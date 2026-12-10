// The brand files that the native shells bundle: the Nunito display face from
// `@oisin-ee/momokaya-brand` and the five Momo and Kaya marks from
// `@oisin-ee/momokaya-brand-illustrations`, at the versions that
// `package.json` pins. The light build copies them into `generated/`, which
// the iOS project (`apps/ios/project.yml`) and the Android resources
// (`apps/android/app/build.gradle.kts`) already read. The web shell keeps its
// own subset files in `apps/web/assets/fonts/`.
import { copyFile, mkdir, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

import type { Action, PlatformConfig } from "style-dictionary/types";

import { androidPrefix } from "./style-dictionary.shared.ts";

const resolved = (specifier: string): string =>
  fileURLToPath(import.meta.resolve(specifier));

const nunito = resolved("@oisin-ee/momokaya-brand/fonts/nunito.ttf");

export const marks = [
  "momo-head",
  "kaya-head",
  "momo-avatar-builder",
  "kaya-avatar-reviewer",
  "duo-rounded-square",
] as const;

// The illustrations package ships each mark as a 512px WebP (the web and
// Android) and a 256px PNG (iOS asset catalogs).
const mark = (name: (typeof marks)[number], extension: "png" | "webp") =>
  resolved(
    `@oisin-ee/momokaya-brand-illustrations/assets/${name}.${extension}`
  );

const outputPath = (config: PlatformConfig): string => {
  if (config.buildPath === undefined) {
    throw new Error("A brand-file platform needs a buildPath.");
  }
  return config.buildPath;
};

const catalogInfo = { author: "xcode", version: 1 };

const json = (value: unknown): string => `${JSON.stringify(value, null, 2)}\n`;

// `Nunito.ttf`, which `Info.plist` lists in `UIAppFonts`, and
// `BrandMarks.xcassets`, with one single-scale image set per mark.
export const iosBrandFiles: Omit<Action, "name"> = {
  do: async (_dictionary, config) => {
    const root = outputPath(config);
    const catalog = join(root, "BrandMarks.xcassets");
    await mkdir(root, { recursive: true });
    await copyFile(nunito, join(root, "Nunito.ttf"));
    await rm(catalog, { force: true, recursive: true });
    await mkdir(catalog);
    await writeFile(
      join(catalog, "Contents.json"),
      json({ info: catalogInfo })
    );
    for (const name of marks) {
      const imageSet = join(catalog, `${name}.imageset`);
      await mkdir(imageSet);
      await copyFile(mark(name, "png"), join(imageSet, `${name}.png`));
      await writeFile(
        join(imageSet, "Contents.json"),
        json({
          images: [{ filename: `${name}.png`, idiom: "universal" }],
          info: catalogInfo,
        })
      );
    }
  },
  undo: async (_dictionary, config) => {
    const root = outputPath(config);
    await rm(join(root, "Nunito.ttf"), { force: true });
    await rm(join(root, "BrandMarks.xcassets"), {
      force: true,
      recursive: true,
    });
  },
};

// Android resource names allow only lowercase letters, digits and underscores.
const androidName = (name: string): string =>
  `${androidPrefix}_${name.replaceAll("-", "_")}`;

// `res/font/brand_nunito.ttf` and `res/drawable-nodpi/brand_<mark>.webp`.
export const androidBrandFiles: Omit<Action, "name"> = {
  do: async (_dictionary, config) => {
    const root = outputPath(config);
    await mkdir(join(root, "font"), { recursive: true });
    await copyFile(nunito, join(root, "font", `${androidName("nunito")}.ttf`));
    await mkdir(join(root, "drawable-nodpi"), { recursive: true });
    for (const name of marks) {
      await copyFile(
        mark(name, "webp"),
        join(root, "drawable-nodpi", `${androidName(name)}.webp`)
      );
    }
  },
  undo: async (_dictionary, config) => {
    const root = outputPath(config);
    await rm(join(root, "font"), { force: true, recursive: true });
    await rm(join(root, "drawable-nodpi"), { force: true, recursive: true });
  },
};
