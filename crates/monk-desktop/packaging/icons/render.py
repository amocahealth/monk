"""Draw the PNG app icons, and monk.ico for Windows, from the same shapes as
monk.svg.

Run from anywhere with `python3 -I render.py` (needs Pillow). The PNGs are
committed; rerun this only when the design changes, and keep monk.svg in step.
"""

import math
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
SIZES = [16, 24, 32, 48, 64, 128, 256, 512]
ACCENT = (0x5B, 0x5B, 0xD6, 255)
WHITE = (255, 255, 255, 255)
SS = 8  # supersampling factor


def draw(size: int) -> Image.Image:
    big = size * SS
    s = big / 256  # monk.svg's viewBox is 256 wide
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([16 * s, 16 * s, 240 * s, 240 * s], radius=52 * s, fill=ACCENT)
    cx = cy = 128 * s
    r, w = 64 * s, 22 * s
    # PIL measures clockwise from 3 o'clock: from -20 deg round to -70 deg,
    # leaving the gap at the top right.
    d.arc([cx - r - w / 2, cy - r - w / 2, cx + r + w / 2, cy + r + w / 2],
          start=-20, end=290, fill=WHITE, width=round(w))
    for deg in (-20, 290):  # round caps
        x = cx + r * math.cos(math.radians(deg))
        y = cy + r * math.sin(math.radians(deg))
        d.ellipse([x - w / 2, y - w / 2, x + w / 2, y + w / 2], fill=WHITE)
    return img.resize((size, size), Image.Resampling.LANCZOS)


for n in SIZES:
    out = HERE / "hicolor" / f"{n}x{n}" / "apps" / "monk.png"
    out.parent.mkdir(parents=True, exist_ok=True)
    draw(n).save(out, optimize=True)
    print(out.relative_to(HERE))

# Windows: the installer's icon and the one built into monk-app.exe.
ICO = [16, 24, 32, 48, 64, 128, 256]
ico = HERE / "monk.ico"
draw(256).save(ico, sizes=[(n, n) for n in ICO], bitmap_format="png")
print(ico.relative_to(HERE))
