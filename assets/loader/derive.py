"""Make the Sled Run rig: the pieces of Momo and Kaya on the sled, and the code that
moves them in each shell.

    uv run --with pillow --with numpy assets/loader/derive.py key <edit.png>
    uv run --with pillow --with numpy assets/loader/derive.py
    uv run --with pillow --with numpy assets/loader/derive.py preview <out.png>

`key` removes the chroma-key green from the GPT Image picture that `rig-prompt.txt`
asks for, and writes the master, `assets/loader/sled-rig.png`. Without arguments, the
script cuts the master into the pieces of `rig.toml` and writes each shell's copy of
them, with the rig as code. `preview` draws the cuts over the master. Run it from the
repository root.
"""

import json
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

LOADER = Path("assets/loader")
MASTER = LOADER / "sled-rig.png"
RIG = LOADER / "rig.toml"
WEB_ART = Path("apps/web/assets/sled")
WEB_CODE = Path("apps/web/src/sled/rig.rs")
ANDROID_ART = Path("apps/android/app/src/main/res/drawable-nodpi")
ANDROID_CODE = Path("apps/android/app/src/main/kotlin/android/designsystem/components/SledRig.kt")
IOS_ART = Path("apps/ios/Sources/Assets.xcassets/Sled")
IOS_CODE = Path("apps/ios/Sources/DesignSystem/Components/SledRig.swift")
NOTICE = "assets/loader/derive.py writes this file from assets/loader/rig.toml. Edit those, not this file."


def key(edit: Path) -> None:
    rgb = np.asarray(Image.open(edit).convert("RGB")).astype(np.float32)
    red, green, blue = rgb[..., 0], rgb[..., 1], rgb[..., 2]
    # How far green rises above the other two channels: the key, not the fur.
    spill = green - np.maximum(red, blue)
    alpha = np.clip((120 - spill) / 90, 0, 1)
    green = np.where(spill > 0, np.maximum(red, blue), green)
    rgba = np.dstack([red, green, blue, alpha * 255]).clip(0, 255).astype(np.uint8)
    Image.fromarray(rgba, "RGBA").save(MASTER)


def polygon(points: list, size: tuple[int, int]) -> np.ndarray:
    mask = Image.new("L", size, 0)
    ImageDraw.Draw(mask).polygon([tuple(point) for point in points], fill=255)
    return np.asarray(mask) > 0


def scarf(rgba: np.ndarray, region: np.ndarray) -> np.ndarray:
    """The yellow scarf in the region, with its outline."""
    red, green, blue = (rgba[..., channel].astype(np.int16) for channel in range(3))
    yellow = region & (red > 170) & (green > 120) & (red - blue > 90) & (green - blue > 60)
    grown = Image.fromarray((yellow * 255).astype(np.uint8)).filter(ImageFilter.MaxFilter(13))
    return region & (np.asarray(grown) > 0)


def cut(rig: dict, master: Image.Image) -> dict[str, np.ndarray]:
    """Each piece as a full-size RGBA array, and the body that keeps the rest."""
    rgba = np.asarray(master).copy()
    size = master.size
    claimed = np.zeros(rgba.shape[:2], bool)
    kept = np.zeros(rgba.shape[:2], bool)
    pieces = {}
    for piece in rig["piece"]:
        region = polygon(piece["region"], size)
        if piece.get("scarf"):
            region = scarf(rgba, region)
        own = region & ~claimed
        art = np.zeros_like(rgba)
        art[own] = rgba[own]
        if "tab" in piece:
            tab = polygon(piece["tab"], size) & ~own
            if piece.get("scarf"):
                tab = scarf(rgba, tab)
            if "tab_fill" in piece:
                colour = [int(piece["tab_fill"][index : index + 2], 16) for index in (1, 3, 5)]
                tab &= rgba[..., 3] == 255
                art[tab] = [*colour, 255]
            else:
                art[tab] = rgba[tab]
        keep = piece.get("keep")
        if keep is True:
            kept |= own
        elif keep:
            kept |= own & polygon(keep, size)
        claimed |= own
        pieces[piece["name"]] = art
    body = np.zeros_like(rgba)
    rest = ~claimed | kept
    body[rest] = rgba[rest]
    pieces["body"] = body
    return pieces


def bounds(rgba: np.ndarray) -> tuple[int, int, int, int]:
    return Image.fromarray(rgba[..., 3]).point(lambda alpha: 255 if alpha > 8 else 0).getbbox()


def round_to(value: float) -> float:
    return round(value, 2)


def layout(rig: dict, pieces: dict[str, np.ndarray]) -> dict:
    """The rig in scene units, from the top left corner of the duo."""
    left, top, right, bottom = bounds(np.asarray(Image.open(MASTER)))
    unit = rig["scene"]["width"] / (right - left)
    pixels = rig["scene"]["pixels"] / (right - left)

    def point(x: float, y: float) -> list[float]:
        return [round_to((x - left) * unit), round_to((y - top) * unit)]

    arts = {}
    for name, art in pieces.items():
        box = Image.fromarray(art[..., 3]).getbbox()
        image = Image.fromarray(art, "RGBA").crop(box)
        width = max(1, round(image.width * pixels))
        height = max(1, round(image.height * pixels))
        arts[name] = {
            "image": image.resize((width, height), Image.LANCZOS),
            "frame": [*point(box[0], box[1]), round_to(image.width * unit), round_to(image.height * unit)],
        }
    names = [node["name"] for node in rig["node"]]
    nodes = []
    for node in rig["node"]:
        nodes.append(
            {
                "name": node["name"],
                "parent": names.index(node["parent"]) if "parent" in node else None,
                "piece": node.get("piece"),
                "frame": arts[node["piece"]]["frame"] if "piece" in node else None,
                "pivot": point(*node.get("pivot", [left, top])),
                "turn": node.get("turn"),
                "lift": {**node["lift"], "amplitude": round_to(node["lift"]["amplitude"] * unit)}
                if "lift" in node
                else None,
            }
        )
    spray = rig["spray"]
    return {
        "size": [rig["scene"]["width"], round_to((bottom - top) * unit)],
        "ground": rig["scene"]["ground"],
        "spray": {**spray, "at": point(*spray["at"])},
        "nodes": nodes,
        "arts": arts,
    }


def camel(name: str) -> str:
    return "".join(word.capitalize() for word in name.split("-"))


def write_art(arts: dict) -> None:
    for folder in (WEB_ART, IOS_ART):
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir(parents=True)
    for old in ANDROID_ART.glob("sled_*.webp"):
        old.unlink()
    meta = {"info": {"author": "xcode", "version": 1}}
    (IOS_ART / "Contents.json").write_text(
        json.dumps({**meta, "properties": {"provides-namespace": True}}, indent=2) + "\n"
    )
    for name, art in arts.items():
        image = art["image"]
        image.save(WEB_ART / f"{name}.webp", "WEBP", quality=90, alpha_quality=100, method=6)
        image.save(ANDROID_ART / f"sled_{name.replace('-', '_')}.webp", "WEBP", quality=90, alpha_quality=100, method=6)
        folder = IOS_ART / f"{camel(name)}.imageset"
        folder.mkdir()
        image.save(folder / f"{name}.png", optimize=True)
        contents = {"images": [{"filename": f"{name}.png", "idiom": "universal"}], **meta}
        (folder / "Contents.json").write_text(json.dumps(contents, indent=2) + "\n")


def number(value: float) -> str:
    text = f"{float(value):.4f}".rstrip("0")
    return text + "0" if text.endswith(".") else text


def rust(rig: dict) -> str:
    def wave(value: dict | None) -> str:
        if value is None:
            return "None"
        fields = ", ".join(f"{field}: {number(value[field])}" for field in ("amplitude", "period", "phase"))
        return f"Some(Wave {{ {fields} }})"

    lines = []
    for node in rig["nodes"]:
        parent = "None" if node["parent"] is None else f"Some({node['parent']})"
        art = "None"
        if node["piece"]:
            frame = ", ".join(number(value) for value in node["frame"])
            art = f'Some(Art {{ image: asset!("/assets/sled/{node["piece"]}.webp"), frame: [{frame}] }})'
        lines.append(
            f"    // {node['name']}\n"
            f"    Node {{ parent: {parent}, art: {art}, "
            f"pivot: [{number(node['pivot'][0])}, {number(node['pivot'][1])}], "
            f"turn: {wave(node['turn'])}, lift: {wave(node['lift'])} }},"
        )
    spray = rig["spray"]
    return f"""//! The Sled Run rig. {NOTICE}
use dioxus::prelude::*;

use super::{{Art, Node, Spray, Wave}};

/// The duo, in scene units.
pub(super) const SIZE: [f32; 2] = [{number(rig["size"][0])}, {number(rig["size"][1])}];

/// How far the runners sit above the ground line, in scene units.
pub(super) const GROUND: f32 = {number(rig["ground"])};

pub(super) const SPRAY: Spray = Spray {{
    at: [{number(spray["at"][0])}, {number(spray["at"][1])}],
    travel: [{number(spray["travel"][0])}, {number(spray["travel"][1])}],
    period: {number(spray["period"])},
    radii: &[{", ".join(number(radius) for radius in spray["radii"])}],
}};

/// The nodes in drawing order. A parent comes before its children.
pub(super) const NODES: [Node; {len(rig["nodes"])}] = [
{chr(10).join(lines)}
];
"""


def swift(rig: dict) -> str:
    def wave(value: dict | None) -> str:
        if value is None:
            return "nil"
        fields = ", ".join(f"{field}: {number(value[field])}" for field in ("amplitude", "period", "phase"))
        return f"SledWave({fields})"

    lines = []
    for node in rig["nodes"]:
        parent = "nil" if node["parent"] is None else str(node["parent"])
        art = "nil"
        if node["piece"]:
            x, y, width, height = (number(value) for value in node["frame"])
            art = f'SledArt(image: "Sled/{camel(node["piece"])}", frame: CGRect(x: {x}, y: {y}, width: {width}, height: {height}))'
        lines.append(
            f"        // {node['name']}\n"
            f"        SledNode(\n"
            f"            parent: {parent},\n"
            f"            art: {art},\n"
            f"            pivot: CGPoint(x: {number(node['pivot'][0])}, y: {number(node['pivot'][1])}),\n"
            f"            turn: {wave(node['turn'])},\n"
            f"            lift: {wave(node['lift'])}\n"
            f"        ),"
        )
    spray = rig["spray"]
    return f"""// The Sled Run rig. {NOTICE}

import CoreGraphics

enum SledRig {{
    /// The duo, in scene units.
    static let size = CGSize(width: {number(rig["size"][0])}, height: {number(rig["size"][1])})

    /// How far the runners sit above the ground line, in scene units.
    static let ground: CGFloat = {number(rig["ground"])}

    static let spray = SledSpray(
        at: CGPoint(x: {number(spray["at"][0])}, y: {number(spray["at"][1])}),
        travel: CGVector(dx: {number(spray["travel"][0])}, dy: {number(spray["travel"][1])}),
        period: {number(spray["period"])},
        radii: [{", ".join(number(radius) for radius in spray["radii"])}]
    )

    /// The nodes in drawing order. A parent comes before its children.
    static let nodes: [SledNode] = [
{chr(10).join(lines)}
    ]
}}
"""


def kotlin(rig: dict) -> str:
    def floating(value: float) -> str:
        return number(value) + "f"

    def call(name: str, fields: list[tuple[str, str]]) -> str:
        """A constructor call as the value of a named argument, wrapped as ktlint wants."""
        indent = " " * 16
        lines = "".join(f"{indent}        {field} = {value},\n" for field, value in fields)
        return f"\n{indent}    {name}(\n{lines}{indent}    )"

    def wave(value: dict | None) -> str:
        if value is None:
            return " null"
        return call("SledWave", [(field, floating(value[field])) for field in ("amplitude", "period", "phase")])

    lines = []
    for node in rig["nodes"]:
        parent = "null" if node["parent"] is None else str(node["parent"])
        art = " null"
        if node["piece"]:
            x, y, width, height = (floating(value) for value in node["frame"])
            image = f"R.drawable.sled_{node['piece'].replace('-', '_')}"
            art = call("SledArt", [("image", image), ("x", x), ("y", y), ("width", width), ("height", height)])
        lines.append(
            f"            // {node['name']}\n"
            f"            SledNode(\n"
            f"                parent = {parent},\n"
            f"                art ={art},\n"
            f"                pivotX = {floating(node['pivot'][0])},\n"
            f"                pivotY = {floating(node['pivot'][1])},\n"
            f"                turn ={wave(node['turn'])},\n"
            f"                lift ={wave(node['lift'])},\n"
            f"            ),"
        )
    spray = rig["spray"]
    radii = ", ".join(floating(radius) for radius in spray["radii"])
    return f"""// The Sled Run rig. {NOTICE}

package ee.dogsled.android.designsystem.components

import ee.dogsled.android.R

internal object SledRig {{
    /** The duo, in scene units. */
    const val WIDTH = {floating(rig["size"][0])}
    const val HEIGHT = {floating(rig["size"][1])}

    /** How far the runners sit above the ground line, in scene units. */
    const val GROUND = {floating(rig["ground"])}

    val spray =
        SledSpray(
            x = {floating(spray["at"][0])},
            y = {floating(spray["at"][1])},
            travelX = {floating(spray["travel"][0])},
            travelY = {floating(spray["travel"][1])},
            period = {floating(spray["period"])},
            radii = listOf({radii}),
        )

    /** The nodes in drawing order. A parent comes before its children. */
    val nodes =
        listOf(
{chr(10).join(lines)}
        )
}}
"""


def write_code(rig: dict) -> None:
    WEB_CODE.parent.mkdir(parents=True, exist_ok=True)
    WEB_CODE.write_text(rust(rig))
    subprocess.run(["rustfmt", "--edition", "2024", str(WEB_CODE)], check=True)
    IOS_CODE.write_text(swift(rig))
    ANDROID_CODE.write_text(kotlin(rig))


def preview(out: Path, rig: dict, pieces: dict[str, np.ndarray]) -> None:
    """The master on slate, each piece tinted, with the pivots."""
    master = Image.open(MASTER)
    canvas = Image.new("RGBA", master.size, (15, 22, 38, 255))
    colours = [(255, 60, 60), (60, 120, 255), (60, 255, 60), (255, 220, 0), (255, 0, 255), (0, 255, 255), (255, 140, 0)]
    canvas.alpha_composite(Image.fromarray(pieces["body"], "RGBA"))
    for index, name in enumerate(name for name in pieces if name != "body"):
        art = pieces[name].astype(np.float32)
        tint = np.array(colours[index % len(colours)], np.float32)
        art[..., :3] = art[..., :3] * 0.55 + tint * 0.45
        canvas.alpha_composite(Image.fromarray(art.astype(np.uint8), "RGBA"))
    draw = ImageDraw.Draw(canvas)
    for node in rig["node"]:
        if "pivot" in node:
            x, y = node["pivot"]
            draw.ellipse((x - 6, y - 6, x + 6, y + 6), outline=(255, 0, 255), width=3)
    canvas.convert("RGB").save(out)


def main() -> None:
    if sys.argv[1:2] == ["key"]:
        key(Path(sys.argv[2]))
        return
    rig = tomllib.loads(RIG.read_text())
    pieces = cut(rig, Image.open(MASTER).convert("RGBA"))
    if sys.argv[1:2] == ["preview"]:
        preview(Path(sys.argv[2]), rig, pieces)
        return
    placed = layout(rig, pieces)
    write_art(placed["arts"])
    write_code(placed)


if __name__ == "__main__":
    main()
