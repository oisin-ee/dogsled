# Brand

The brand tokens are the only source of the app colors, the corner radius, the spacing steps, and the font stack. They are DTCG files in `tokens/`:

| File | Contents |
| --- | --- |
| `palette.tokens.json` | The palette. The theme roles and the Android Material roles refer to it. |
| `theme.tokens.json` | The light Trailhead roles: `background`, `surface`, `sunken`, `raised`, `selected`, `line`, `border`, `text`, `text-muted`, `text-dim`, `primary`, `on-primary`, `primary-soft`, `focus`, `waiting`, `on-waiting`, `waiting-text`, `waiting-soft`, `running`, `on-running`, `running-soft`, and `error`. |
| `theme.dark.tokens.json` | The dark value of each role. |
| `android-material.tokens.json` | The Material 3 color roles of the Android light theme. Only Android uses them. |
| `android-material.dark.tokens.json` | The same roles for the Android dark theme. |
| `size.tokens.json` | The radius and the spacing steps. |
| `font.tokens.json` | The web faces (`heading` Nunito, `body` Inter, `mono` Geist Mono) and the iOS display-font name (`display`). |

`moon run brand:tokens` runs Style Dictionary. It writes the git-ignored `generated/` directory. Never edit `generated/`. Change a token, then run the task again.

| Output | Consumer |
| --- | --- |
| `generated/web/theme.css` | The web app and the site. Light roles, sizes, and the font. |
| `generated/web/theme-dark.css` | The dark roles, inside `prefers-color-scheme: dark`. |
| `generated/android/res/values/` | The Android light colors, the Material roles, and the dimensions. |
| `generated/android/res/values-night/` | The Android dark colors and Material roles. |
| `generated/android/res/font/`, `generated/android/res/drawable-nodpi/` | The Nunito display face and the five Momo and Kaya marks, from the brand packages. |
| `generated/ios/` | `BrandLight`, `BrandDark`, `BrandMetrics`, and `BrandFonts` for SwiftUI, the Nunito display face (`Nunito.ttf`), and the five marks (`BrandMarks.xcassets`). |

Style Dictionary 5 has no themes, so the dark theme is a second build: `style-dictionary.dark.config.ts`. Every consumer task depends on `brand:tokens`. The Android Gradle build also runs it.

## Checks

- `moon run brand:test` measures the WCAG 2.2 contrast of each role pair that a reader sees together, in both themes. Text needs 4.5:1. The focus ring and the border need 3:1.
- `moon run brand:check` type-checks the Style Dictionary configurations and the test.

Run `moon run brand:test` after you change a color. The test includes native tint on iOS system surfaces in light, dark, and Increase Contrast.

The iOS display font is Nunito ExtraBold (`font.display`); body text and controls always use system styles ([ADR 0002](../docs/adr/0002-native-ios-design-system.md)).

The font file and the marks come from `@oisin-ee/momokaya-brand` and `@oisin-ee/momokaya-brand-illustrations` at the versions in `package.json`. The light build copies them with the actions in `brand-files.ts`.
