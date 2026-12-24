#!/usr/bin/env python3
"""Compress the bundled Inter fonts with raw DEFLATE (RFC 1951, no header).

The app inflates them once at startup (crates/win/src/ui/inflate.rs). Run this
again whenever a font in assets/fonts/ changes.
"""
import pathlib
import zlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
FONTS = ["Inter_18pt-Regular.ttf", "Inter_18pt-SemiBold.ttf"]
OUT = ROOT / "crates" / "win" / "assets" / "fonts"

OUT.mkdir(parents=True, exist_ok=True)
for name in FONTS:
    raw = (ROOT / "assets" / "fonts" / name).read_bytes()
    co = zlib.compressobj(level=9, wbits=-15)
    packed = co.compress(raw) + co.flush()
    (OUT / (name + ".deflate")).write_bytes(packed)
    print(f"{name}: {len(raw)} -> {len(packed)} bytes")
