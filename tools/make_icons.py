#!/usr/bin/env python3
"""Regenerates crates/win/assets/*.ico from assets/branding/*.png (requires Pillow).
The outputs are committed, so this only needs running when the artwork changes."""
from pathlib import Path
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
BRANDING = ROOT / "assets" / "branding"
ASSETS = ROOT / "crates" / "win" / "assets"

# Transparent padding is cropped away, keeping this fraction as a margin.
CROP_MARGIN = 0.0

ICONS = [
    ("apocra.png", "app.ico", [16, 24, 32, 48, 256]),
    ("apocra_shield_hollow.png", "tray.ico", [16, 24, 32, 48, 256]),
    ("apocra_shield_hollow_locked.png", "locked.ico", [16, 24, 32, 48, 256]),
    ("apocra_shield.png", "shield.ico", [32, 48, 64, 96, 128]),
    ("apocra_shield_hollow.png", "shield_hollow.ico", [16, 20, 24, 32, 48]),
]

def fit_square(src: Image.Image, size: int) -> Image.Image:
    """Scales `src` to fit inside a transparent square canvas, preserving aspect ratio."""
    rgba = src.convert("RGBA")
    alpha = rgba.getchannel("A")
    # Ignore near-transparent stray pixels (alpha <= 20) when finding the artwork bounds
    bbox = alpha.point(lambda a: 255 if a > 20 else 0).getbbox()
    if bbox is not None:
        left, top, right, bottom = bbox
        margin = round(max(right - left, bottom - top) * CROP_MARGIN)
        rgba = rgba.crop(
            (
                max(0, left - margin),
                max(0, top - margin),
                min(rgba.width, right + margin),
                min(rgba.height, bottom + margin),
            )
        )
    w, h = rgba.size
    if w == 0 or h == 0:
        raise ValueError("source image has zero dimension")
    scale = min(size / w, size / h)
    new_w = max(1, round(w * scale))
    new_h = max(1, round(h * scale))
    resized = rgba.resize((new_w, new_h), Image.LANCZOS)
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    canvas.paste(resized, ((size - new_w) // 2, (size - new_h) // 2), resized)
    return canvas


def write_ico(src_name: str, dst_name: str, sizes: list[int]) -> None:
    with Image.open(BRANDING / src_name) as src:
        frames = [fit_square(src, n) for n in sizes]
    frames[-1].save(
        ASSETS / dst_name,
        format="ICO",
        sizes=[(n, n) for n in sizes],
        append_images=frames[:-1],
    )


if __name__ == "__main__":
    ASSETS.mkdir(parents=True, exist_ok=True)
    for src_name, dst_name, sizes in ICONS:
        write_ico(src_name, dst_name, sizes)
        print(f"Generated {dst_name} ({', '.join(map(str, sizes))})")
