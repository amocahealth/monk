"""Write Monk's brand SVGs (docs/brand/README.md) into this folder.

Every file is drawn from the shapes below, so the app icon, the symbol, the
wordmark and the lockups never drift apart. After a change, run

    python3 -I docs/brand/generate.py
    crates/monk-desktop/packaging/icons/render.sh

and look at the results. No dependencies beyond Python 3.
"""

import pathlib, sys
OUT = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else pathlib.Path(__file__).resolve().parent
# The circle: centre (128, 128) in the 256 icon grid, one even stroke.
RING = (128, 128, 68, 16)          # cx, cy, r, stroke width
RING_SMALL = (128, 128, 74, 28)
# The graph: an equilateral triangle of nodes, centred in the circle.
NODES = [(128, 96), (155.71, 144), (100.29, 144)]
EDGES = "M 128 96 L 155.71 144 L 100.29 144 Z"

def ring(stroke, r=RING):
    cx, cy, rr, w = r
    return f'<circle cx="{cx}" cy="{cy}" r="{rr}" fill="none" stroke="{stroke}" stroke-width="{w}"/>'

INK = """    <linearGradient id="{p}ink" x1="0.15" y1="0.1" x2="0.85" y2="0.95">
      <stop offset="0" stop-color="#6fd3f7"/>
      <stop offset="0.55" stop-color="#3a9fe0"/>
      <stop offset="1" stop-color="#1f6cc2"/>
    </linearGradient>"""
BG = """    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#13273f"/>
      <stop offset="1" stop-color="#07111c"/>
    </linearGradient>"""

def glyph(p, edge, edge_op, node_fill, node_stroke):
    """The circle and graph, in the 256 icon grid."""
    nodes = "\n".join(f'    <circle cx="{x}" cy="{y}" r="10"/>' for x, y in NODES)
    return f"""  {ring(f"url(#{p}ink)")}
  <path d="{EDGES}" fill="none" stroke="{edge}" stroke-opacity="{edge_op}" stroke-width="5" stroke-linejoin="round"/>
  <g fill="{node_fill}" stroke="{node_stroke}" stroke-width="3">
{nodes}
  </g>"""

DARK = dict(edge="#9fe3ff", edge_op="0.6", node_fill="#e8f8ff", node_stroke="#3a9fe0")
LIGHT = dict(edge="#3a9fe0", edge_op="0.65", node_fill="#ffffff", node_stroke="#2f8fd6")

WORD_INK = """    <linearGradient id="{p}oink" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#3db3e3"/>
      <stop offset="1" stop-color="#1f6cc2"/>
    </linearGradient>"""
def word(p, ink):
    """The wordmark, baseline y=100, x-height 44 to 100."""
    return f"""  <g fill="none" stroke="{ink}" stroke-width="12" stroke-linecap="round" stroke-linejoin="round">
    <path d="M 0 100 V 62 A 17 17 0 0 1 34 62 V 100 M 34 62 A 17 17 0 0 1 68 62 V 100"/>
    <path d="M 168 100 V 66 A 21 21 0 0 1 210 66 V 100"/>
    <path d="M 234 100 V 18 M 272 46 L 236 78 M 248 68 L 276 100"/>
  </g>
  <circle cx="118" cy="72" r="28" fill="none" stroke="url(#{p}oink)" stroke-width="12"/>"""

def svg(name, view, w, h, title, desc, defs, body):
    d = f"  <defs>\n{defs}\n  </defs>\n" if defs else ""
    text = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}" width="{w}" height="{h}">\n'
            f"  <title>{title}</title>\n  <desc>{desc}</desc>\n{d}{body}\n</svg>\n")
    (OUT / name).write_text(text)

GLYPH_DESC = ("a perfect, complete circle of even thickness in a cyan-to-marine gradient, "
              "with three linked nodes centred inside it: a small knowledge graph")

svg("monk-mark.svg", "0 0 256 256", 256, 256, "Monk",
    "The Monk app icon: on a navy rounded square, " + GLYPH_DESC + ".",
    "\n".join([BG, INK.format(p=""),
               """    <radialGradient id="sheen" cx="0.3" cy="0.2" r="0.9">
      <stop offset="0" stop-color="#3db3e3" stop-opacity="0.16"/>
      <stop offset="1" stop-color="#3db3e3" stop-opacity="0"/>
    </radialGradient>"""]),
    """  <rect x="16" y="16" width="224" height="224" rx="56" fill="url(#bg)"/>
  <rect x="16" y="16" width="224" height="224" rx="56" fill="url(#sheen)"/>
  <rect x="16.75" y="16.75" width="222.5" height="222.5" rx="55.25" fill="none" stroke="#6fd3f7" stroke-opacity="0.14" stroke-width="1.5"/>
""" + glyph("", **DARK))

svg("monk-mark-small.svg", "0 0 256 256", 256, 256, "Monk",
    "The Monk app icon simplified for 16 to 32 pixels: a heavy, complete cyan-to-marine circle on a navy rounded square, with one node at its centre.",
    "\n".join([BG, INK.format(p="")]),
    f"""  <rect x="8" y="8" width="240" height="240" rx="52" fill="url(#bg)"/>
  {ring("url(#ink)", RING_SMALL)}
  <circle cx="128" cy="128" r="24" fill="#e8f8ff"/>""")

GLYPH_VIEW = "44 44 168 168"
svg("monk-glyph.svg", GLYPH_VIEW, 168, 168, "Monk",
    "The Monk symbol for light backgrounds, with no tile: " + GLYPH_DESC + ".",
    INK.format(p=""), glyph("", **LIGHT))

svg("monk-glyph-dark.svg", GLYPH_VIEW, 168, 168, "Monk",
    "The Monk symbol for dark backgrounds, with no tile: " + GLYPH_DESC + ".",
    INK.format(p=""), glyph("", **DARK))

svg("monk-glyph-mono.svg", GLYPH_VIEW, 168, 168, "Monk",
    "The Monk symbol in one colour (the current text colour): a complete circle with three linked nodes centred inside it.",
    "",
    f"""  {ring("currentColor")}
  <path d="{EDGES}" fill="none" stroke="currentColor" stroke-width="5" stroke-linejoin="round"/>
  <g fill="currentColor">
""" + "\n".join(f'    <circle cx="{x}" cy="{y}" r="11"/>' for x, y in NODES) + """
  </g>""")

svg("monk-wordmark.svg", "-12 8 300 104", 600, 208, "monk",
    "The Monk wordmark: the lowercase word monk in round geometric strokes in navy; the o is a complete cyan-to-marine circle, like the symbol.",
    WORD_INK.format(p=""), word("", "#0d3563"))

# Lockups: glyph 140 units tall at (10,10); wordmark scaled 1.1 beside it.
G = 'transform="translate(10 10) scale(0.83333) translate(-44 -44)"'
W = 'transform="translate(176 0.8) scale(1.1)"'
for name, ink, style, label in [("monk-logo.svg", "#0d3563", LIGHT, "light"), ("monk-logo-dark.svg", "#e3eef8", DARK, "dark")]:
    svg(name, "0 0 500 160", 500, 160, "Monk",
        f"The Monk logo for {label} backgrounds: the Monk symbol ({GLYPH_DESC}) beside the lowercase wordmark monk, whose o repeats the circle.",
        "\n".join([INK.format(p="g"), WORD_INK.format(p="w")]),
        f"  <g {G}>\n" + glyph("g", **style).replace("\n", "\n  ") + f"\n  </g>\n  <g {W}>\n" + word("w", ink).replace("\n", "\n  ") + "\n  </g>")
print("written", sorted(p.name for p in OUT.glob("*.svg")))
