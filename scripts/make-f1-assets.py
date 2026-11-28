"""Rebuild the in-game settings card's glyph atlas from PalmVI's bundled OFL fonts."""
from pathlib import Path
import struct

from PIL import Image, ImageDraw, ImageFont

root = Path(__file__).resolve().parents[1]
asset = bytearray()
# Each strike is rasterized from the font outlines at its own pixel size.
strikes = [("JosefinSans-SemiBold", size) for size in (12, 16, 24, 32, 48, 64)]
strikes += [("JosefinSans-Bold", size) for size in (31, 62, 93)]
for name, size in strikes:
    font = ImageFont.truetype(str(root / f"fonts/{name}.ttf"), size)
    metrics = bytearray()
    pixels = bytearray()
    for code in range(32, 127):
        ch = chr(code)
        left, top, right, bottom = font.getbbox(ch, anchor="ls")
        width, height = right - left, bottom - top
        metrics.extend(struct.pack("<IbbBBB", len(pixels), left, top, width, height, round(font.getlength(ch))))
        if width and height:
            mask = Image.new("L", (width, height))
            ImageDraw.Draw(mask).text((-left, -top), ch, font=font, fill=255, anchor="ls")
            pixels.extend(mask.tobytes())
    asset.extend(struct.pack("<I", len(pixels)))
    asset.extend(metrics)
    asset.extend(pixels)
(root / "data/palmvi_f1.atlas").write_bytes(asset)
