# Brand marks

The console ships one mark from `@oisin-ee/momokaya-brand-illustrations` 0.12.0, the version that `brand/package.json` pins. `asset!` reads only files inside `apps/web` and checks them when it compiles, so the file stays in Git, as the fonts in `../fonts/` do.

| File | Mark | Use |
| --- | --- | --- |
| `duo-rounded-square.webp` | Momo and Kaya in a rounded square, 512px | The Homepage link at the top of the rail (`frame.rs`) |

To copy the file again after the brand version changes, run this from the repository root after `pnpm install`:

```sh
cp "$(node -p 'require.resolve("@oisin-ee/momokaya-brand-illustrations/assets/duo-rounded-square.webp", { paths: ["brand"] })')" apps/web/assets/brand/
```
