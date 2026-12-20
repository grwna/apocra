#!/usr/bin/env python3
"""Regenerates crates/win/assets/*.ico (requires Pillow). The outputs are committed, so
this only needs running when the artwork changes."""
from pathlib import Path
from PIL import Image, ImageDraw

ASSETS = Path(__file__).resolve().parent.parent / "crates" / "win" / "assets"
SIZES = [16, 20, 24, 32, 40, 48, 64, 256]


def render(size, background):
    """A rounded square with a keyhole, drawn large and scaled down for clean edges."""
    s = size * 8
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([0, 0, s - 1, s - 1], radius=s * 0.22, fill=background)
    white = (255, 255, 255, 255)
    cx, cy, r = s * 0.5, s * 0.39, s * 0.17
    d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=white)
    d.polygon(
        [(cx - s * 0.075, cy), (cx + s * 0.075, cy), (cx + s * 0.135, s * 0.78), (cx - s * 0.135, s * 0.78)],
        fill=white,
    )
    return img.resize((size, size), Image.LANCZOS)


def write_ico(name, background):
    images = [render(n, background) for n in SIZES]
    images[-1].save(ASSETS / name, format="ICO", sizes=[(n, n) for n in SIZES], append_images=images[:-1])


if __name__ == "__main__":
    ASSETS.mkdir(exist_ok=True)
    write_ico("app.ico", (47, 111, 235, 255))  # also the tray icon while unlocked
    write_ico("locked.ico", (108, 114, 126, 255))
