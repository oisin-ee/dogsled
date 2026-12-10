# Fonts

The console ships three variable faces from `@oisin-ee/momokaya-brand` 0.12.0, the version that `brand/package.json` pins. Each file is a latin subset in WOFF2, because the package ships only full TrueType files (Inter is 877 KB).

| File | Face | Use |
| --- | --- | --- |
| `nunito-latin.woff2` | Nunito, weight 200 to 1000 | Headings and large numbers, at 800 (`--font-heading`) |
| `inter-latin.woff2` | Inter, weight 100 to 900, optical size 14 to 32 | Interface and prose (`--font-body`) |
| `geist-mono-latin.woff2` | Geist Mono, weight 100 to 900 | Machine text (`--font-mono`) |

The licences (OFL 1.1) are the package's, beside each file.

To make the files again after the brand version changes, run this from the repository root for each of `nunito`, `inter` and `geist-mono`:

```sh
uvx --from 'fonttools[woff]==4.62.1' pyftsubset \
  "brand/node_modules/@oisin-ee/momokaya-brand/dist/fonts/<face>.ttf" \
  --unicodes="U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2190-21FF,U+2212,U+2215,U+FEFF,U+FFFD" \
  --layout-features='*' --flavor=woff2 \
  --output-file="apps/web/assets/fonts/<face>-latin.woff2"
```

The range is the Google Fonts latin range with the arrows block, which the console uses.
