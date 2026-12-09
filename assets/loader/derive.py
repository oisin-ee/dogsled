"""Make the Sled Run loader art: the master cutout and the copy that each shell ships.

    uv run --with pillow --with numpy assets/loader/derive.py key <edit.png>
    uv run --with pillow --with numpy assets/loader/derive.py

`key` removes the chroma-key green from a GPT Image edit of the README banner and
writes the master, `assets/loader/sled-duo.png`. Without arguments, the script writes
the shell copies from the master. Run it from the repository root.
"""

import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

MASTER = Path("assets/loader/sled-duo.png")
# 240 points wide at 3x: the widest that a shell shows the sled.
WIDTH = 720
WEB = Path("apps/web/assets/sled-duo.webp")
ANDROID = Path("apps/android/app/src/main/res/drawable-nodpi/sled_duo.webp")
IOS = Path("apps/ios/Sources/Assets.xcassets/SledDuo.imageset")


def key(edit: Path) -> None:
    rgb = np.asarray(Image.open(edit).convert("RGB")).astype(np.float32)
    red, green, blue = rgb[..., 0], rgb[..., 1], rgb[..., 2]
    # How far green rises above the other two channels: the key, not the fur.
    spill = green - np.maximum(red, blue)
    alpha = np.clip((120 - spill) / 90, 0, 1)
    green = np.where(spill > 0, np.maximum(red, blue), green)
    rgba = np.dstack([red, green, blue, alpha * 255]).clip(0, 255).astype(np.uint8)
    image = Image.fromarray(rgba, "RGBA")
    left, top, right, bottom = image.getchannel("A").point(lambda a: 255 if a > 8 else 0).getbbox()
    margin = 12
    image.crop(
        (
            max(0, left - margin),
            max(0, top - margin),
            min(image.width, right + margin),
            min(image.height, bottom + margin),
        )
    ).save(MASTER)


def shells() -> None:
    master = Image.open(MASTER)
    sled = master.resize((WIDTH, round(master.height * WIDTH / master.width)), Image.LANCZOS)
    for path in (WEB, ANDROID):
        path.parent.mkdir(parents=True, exist_ok=True)
        sled.save(path, "WEBP", quality=90, alpha_quality=100, method=6)
    IOS.mkdir(parents=True, exist_ok=True)
    sled.save(IOS / "sled-duo.png", optimize=True)
    contents = {
        "images": [{"filename": "sled-duo.png", "idiom": "universal"}],
        "info": {"author": "xcode", "version": 1},
    }
    (IOS / "Contents.json").write_text(json.dumps(contents, indent=2) + "\n")
    (IOS.parent / "Contents.json").write_text(
        json.dumps({"info": {"author": "xcode", "version": 1}}, indent=2) + "\n"
    )


if __name__ == "__main__":
    if sys.argv[1:2] == ["key"]:
        key(Path(sys.argv[2]))
    shells()
