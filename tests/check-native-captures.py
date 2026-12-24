#!/usr/bin/env python3
"""Check measured Settings landmarks and visual state changes in the 1x MCP captures.

Run after check-native-wayland.py. Pillow decodes the captured JPEGs. Tolerances
allow for JPEG quantization and different live device names and inventories.
"""
import argparse
from pathlib import Path

from PIL import Image, ImageChops, ImageStat


def verify(folder):
    def read(name):
        path = folder / f"{name}.jpg"
        with Image.open(path) as src:
            if src.size != (1280, 832):
                raise ValueError(f"{path} has unexpected size {src.size}")
            return src.convert("RGB")

    def brightness(image, rect):
        return ImageStat.Stat(image.crop(rect).convert("L")).mean[0]

    def require(condition, reason):
        if not condition:
            raise ValueError(f"{folder} — {reason}")

    about = read("about")
    hover = read("hover")
    sound = read("sound")
    filtered = read("filtered")
    original, switched = read("appearance"), read("live-theme")
    dark = folder.name == "dark"
    # Figma 20:64, window origin (240,166), sidebar 21:131.
    # Sample inside the disks but away from the white Wi-Fi and speaker glyphs.
    for y, channel in [(298, 2), (339, 2), (559, 0), (615, 2)]:
        tile = about.crop((258, y - 10, 281, y + 10))
        pixels = (tile.getpixel((x, y)) for y in range(tile.height) for x in range(tile.width))
        vivid = sum(rgb[channel] - min(rgb) > 85 for rgb in pixels)
        require(vivid >= 160, f"Missing sidebar badge near (270,{y})")
    delta = ImageChops.difference(about, hover).convert("L")
    require(brightness(delta, (352, 546, 470, 570)) > 4, "No highlight on Sound")
    require(brightness(delta, (510, 480, 1010, 610)) < 2, "Hover changed the detail background")
    require(brightness(ImageChops.difference(about, sound), (502, 230, 1028, 390)) > 2,
            "The five Sound rows did not replace About")
    require(brightness(ImageChops.difference(filtered, sound), (252, 280, 480, 640)) > 3,
            "Search did not filter the sidebar")
    detail = (507, 550, 995, 610)
    for image, expected in ((original, dark), (switched, not dark)):
        level = brightness(image, detail)
        require(level < 80 if expected else level > 185, "Wrong live appearance")
    require(ImageChops.difference(read("wallpaper"), read("minimized")).getbbox() is None,
            "A minimized window left visible pixels")
    print(f"{folder} passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("captures", type=Path, help="directory with light and dark subdirectories")
    args = parser.parse_args()
    for mode in ("light", "dark"):
        verify(args.captures / mode)
