#!/usr/bin/env bash
# Monk by AMOCA Inc. Copyright (c) 2026 AMOCA Inc. All rights reserved.
#
# Render the app icons from the brand kit (docs/brand/README.md):
#
#   docs/brand/monk-mark.svg        -> hicolor/{48..512}/apps/monk.png
#   docs/brand/monk-mark-small.svg  -> hicolor/{16,24,32}/apps/monk.png
#   both                            -> monk.ico (Windows: the installer, and monk-app.exe via build.rs)
#
# Needs resvg (`cargo install resvg`, or the distribution's package) and
# Python 3 with Pillow (for the .ico, whose entries are PNG-compressed). The PNGs and the .ico are committed: rerun this
# only when the design changes. The scalable icon the packages install is
# docs/brand/monk-mark.svg itself.
set -euo pipefail

here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
brand=$(cd -- "$here/../../../../docs/brand" && pwd)
for tool in resvg python3; do
  command -v "$tool" >/dev/null || { echo "render: $tool is missing" >&2; exit 1; }
done

for size in 16 24 32 48 64 128 256 512; do
  src=$brand/monk-mark.svg
  [ "$size" -le 32 ] && src=$brand/monk-mark-small.svg
  out=$here/hicolor/${size}x${size}/apps/monk.png
  mkdir -p "$(dirname -- "$out")"
  resvg -w "$size" -h "$size" "$src" "$out"
  echo "render: ${out#"$here"/}"
done

# Each .ico entry is the PNG rendered above at that size, so 16-32 px use
# the small mark too.
python3 -I - "$here" <<'PY'
import sys
from pathlib import Path
from PIL import Image
here = Path(sys.argv[1])
sizes = [16, 24, 32, 48, 64, 128, 256]
imgs = [Image.open(here / "hicolor" / f"{n}x{n}" / "apps" / "monk.png").convert("RGBA") for n in sizes]
imgs[-1].save(here / "monk.ico", sizes=[(n, n) for n in sizes], append_images=imgs[:-1], bitmap_format="png")
PY
echo "render: monk.ico"
