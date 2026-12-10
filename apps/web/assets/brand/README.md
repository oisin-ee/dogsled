# Brand marks

The console ships marks from `@oisin-ee/momokaya-brand-illustrations` 0.12.0, the version that `brand/package.json` pins. `asset!` reads files inside `apps/web`, so these WebPs stay in Git with the fonts in `../fonts/`.

| File | Mark | Use |
| --- | --- | --- |
| `duo-rounded-square.webp` | Momo and Kaya in a rounded square, 512px | The Homepage link at the top of the rail (`frame.rs`) |
| `momo-avatar-builder.webp` | Momo builder portrait, 512px | Thread and Ask lead avatar. Writer role artwork (C1) |
| `kaya-avatar-reviewer.webp` | Kaya reviewer portrait, 512px | Reviewer role artwork (C1) |

After installing a new pinned brand version, run this from the repository root:

```sh
for mark in duo-rounded-square momo-avatar-builder kaya-avatar-reviewer; do
  cp "$(node -p 'require.resolve(`@oisin-ee/momokaya-brand-illustrations/assets/${process.argv[1]}.webp`, { paths: ["brand"] })' "$mark")" apps/web/assets/brand/
done
```
