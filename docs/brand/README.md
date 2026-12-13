# Monk brand kit

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="monk-logo-dark.svg">
    <img src="monk-logo.svg" alt="Monk" width="420">
  </picture>
</p>

Monk's symbol is a **perfect, complete circle**: one ring of even
thickness in a cyan-to-marine gradient. Centred inside it, three linked
nodes form a small knowledge graph.

The meaning: your notes are a whole, closed circle of your own, kept on
your machine, and Monk links what is inside it. The design is kept simple
on purpose: one circle and one triangle of nodes, with nothing added. It
reads the same as a 512 px icon and as a 16 px tab icon.

## Files

| File | Use |
|---|---|
| [`monk-mark.svg`](monk-mark.svg) | **The app icon**: the symbol on a navy tile. Source of every installed icon (scalable, PNG sizes from 48 px up, `.ico`) |
| [`monk-mark-small.svg`](monk-mark-small.svg) | The app icon at 16, 24 and 32 px: a heavier ring and one centre node, with no graph |
| [`monk-glyph.svg`](monk-glyph.svg) | The symbol alone, for light backgrounds |
| [`monk-glyph-dark.svg`](monk-glyph-dark.svg) | The symbol alone, for dark backgrounds |
| [`monk-glyph-mono.svg`](monk-glyph-mono.svg) | One colour (`currentColor`), for print, stamps and UI. The desktop app's welcome screen draws these shapes in the theme's accent |
| [`monk-wordmark.svg`](monk-wordmark.svg) | The word **monk** alone |
| [`monk-logo.svg`](monk-logo.svg) | Symbol and wordmark, for light backgrounds |
| [`monk-logo-dark.svg`](monk-logo-dark.svg) | Symbol and wordmark, for dark backgrounds |

Every file is self-contained. None uses a font, an image or an external
link: the wordmark is drawn as strokes, so it looks the same everywhere.

## Colour

The palette is the one of the app's default **Marine** theme
([themes.md](../themes.md)).

| Role | Hex | Where |
|---|---|---|
| Navy, top | `#13273f` | Icon tile gradient |
| Navy, bottom | `#07111c` | Icon tile gradient; dark backgrounds |
| Cyan | `#6fd3f7` | Start of the circle's gradient |
| Sky | `#3a9fe0` | Middle of the circle's gradient; node rings |
| Marine | `#1f6cc2` | End of the circle's gradient |
| Link | `#9fe3ff` | The graph's links on dark |
| Ink | `#0d3563` | The wordmark on light backgrounds |
| Paper | `#e3eef8` | The wordmark on dark backgrounds |
| Node | `#e8f8ff` / `#ffffff` | Node fill on dark / light |

## Typography

The wordmark is lowercase **monk** in round geometric strokes, one stroke
width throughout, with round ends. Its **o** repeats the symbol: a complete
circle in the cyan-to-marine gradient. In running text, write the name as
**Monk**.

## Use

- **Clear space**: keep at least the height of the wordmark's **o** free
  around the logo, and a quarter of the tile's width around the icon.
- **Minimum size**:
  - the symbol: 16 px, using `monk-mark-small.svg` below 48 px;
  - the logo: 120 px wide;
  - below that, use the symbol alone.
- **Light or dark**: use `monk-logo.svg` on light backgrounds and
  `monk-logo-dark.svg` on dark ones. On a photo or a busy background, use
  the app icon (`monk-mark.svg`), whose tile carries its own background.
- **Don't**:
  - recolour the gradient;
  - open, break or thin part of the circle;
  - move the graph off centre or add nodes;
  - stretch or rotate the symbol;
  - set the wordmark in a font;
  - add glows, shadows or other effects.

## Changing it

The SVGs are written by [`generate.py`](generate.py) from one set of
shapes, so the icon, the symbol, the wordmark and the logos cannot drift
apart. After changing it:

```bash
python3 -I docs/brand/generate.py                    # rewrites docs/brand/*.svg
crates/monk-desktop/packaging/icons/render.sh       # PNG sizes and monk.ico (needs resvg and Pillow)
```

Then look at the results. Check the 16 and 32 px PNGs especially, which
must still read as a ring and a dot. If the symbol's shapes change, update
`MonkMark` in `crates/monk-desktop/src/ui/icons.rs` to match. Commit the
SVGs, the PNGs and `monk.ico` together.
