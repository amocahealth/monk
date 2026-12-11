# Themes

Monk's desktop app wears Obsidian's community themes. It reads a theme's
**variables**, not its rules: the colours, fonts, sizes and radii a theme
sets as CSS custom properties. Why, and what this rules out, is in
[ADR 0025](adr/0025-obsidian-themes-and-appearance.md). Using themes from the
app is described in [app.md](app.md#appearance).

## Where a theme comes from

| Source | Where it lives | Listed as |
|---|---|---|
| Built in | compiled into the app (`crates/monk-app/assets/themes/`) | **Marine** (the default), **Classic** |
| The theme store | `<config>/themes/<id>/theme.css`, with `listing.json` | its name and author |
| The open vault | `.obsidian/themes/<name>/theme.css`, read in place | "from this vault" |

`<config>` is the app's config folder (see [app.md](app.md#vaults)). The
store's list is Obsidian's registry,
`obsidianmd/obsidian-releases/community-css-themes.json`, cached as
`<config>/themes/community.json` and fetched again when it is a day old.
Installing tries, in order, the latest GitHub release's `theme.css`, then
`theme.css` on the repository's default branch, then `obsidian.css` (older
themes). A download that yields no variables is refused.

## What is read

The extractor (`crates/monk-app/src/theme.rs`) skips comments and strings
and keeps:

| Rule | Bucket |
|---|---|
| `:root`, `html`, `body`, `body:not(...)` | base: both modes |
| `.theme-dark`, `body.theme-dark`, `.theme-dark body`, `:root.theme-dark` (and the same with `:not(...)`) | dark |
| The same forms with `.theme-light` | light |
| `@font-face` whose every `url()` is `data:` | fonts |

Everything else is dropped: other selectors, `@media`, `@supports`,
`@import`, and `body.some-class` (an option a theme offers through Style
Settings, off by default). Within a bucket the last value of a name wins.

A declaration is kept only when its name is `--` followed by letters,
digits, `-` or `_`, and its value:

- has no `<`, and no `{` or `}` outside a string;
- loads nothing: no `url()` other than a `data:` image, no `@import`, no
  `image-set()`, no `expression(` (the CSS snippet rules).

The composed CSS is ASCII: other characters are written as CSS escapes.

## How the layers stack

For each mode, in this order (later wins):

1. Monk's base layer, base then mode block (`base.css`).
2. The chosen theme's base block.
3. The chosen theme's block for the mode. A theme with one mode only is
   always shown in that mode.
4. The accent picked in Settings, as `--accent-h`, `--accent-s`,
   `--accent-l`.

With **System** mode the light result comes first and the dark one inside
`@media (prefers-color-scheme: dark)`. CSS snippets come after the theme, so
a snippet still wins.

## The names Monk reads

Monk's stylesheet uses `--monk-*` tokens, each defined from the Obsidian
names below. A theme that sets these names restyles that part of the app.

| Part of Monk | Obsidian variables |
|---|---|
| Palette | `--color-base-00` … `--color-base-100`, `--accent-h/s/l`, `--color-red` … `--color-pink` and their `-rgb` forms |
| Page and sides | `--background-primary`, `--background-primary-alt`, `--background-secondary`, `--background-modifier-border`, `--background-modifier-hover`, `--background-modifier-cover`, `--divider-color` |
| Text | `--text-normal`, `--text-muted`, `--text-faint`, `--text-accent`, `--text-on-accent`, `--text-selection`, `--text-highlight-bg` |
| Buttons and fields | `--interactive-normal`, `--interactive-hover`, `--interactive-accent`, `--interactive-accent-hover`, `--background-modifier-form-field` |
| Type | `--font-interface`, `--font-text`, `--font-monospace`, `--font-text-size`, `--line-height-normal` |
| Shape | `--radius-s`, `--radius-m`, `--radius-l`, `--shadow-s`, `--shadow-l` |
| Headings | `--h1-color` … `--h6-color`, `--h1-size` …, `--h1-font` …, `--h1-weight` …, `--inline-title-*` |
| Links and tags | `--link-color`, `--link-unresolved-color`, `--tag-color`, `--tag-background` |
| Code | `--code-background`, `--code-normal`, `--code-comment`, `--code-keyword`, `--code-string`, `--code-function`, `--code-value`, `--code-property`, `--code-tag`, `--code-important` |
| Blocks | `--blockquote-border-color`, `--hr-color`, `--table-border-color`, `--checkbox-color` |
| Callouts | `--callout-default`, `--callout-info`, `--callout-tip`, `--callout-success`, `--callout-warning`, `--callout-error`, `--callout-quote`, … (as `r, g, b`) |
| Nav and tabs | `--nav-item-color`, `--nav-item-color-hover`, `--nav-item-background-hover`, `--nav-item-color-active`, `--nav-item-background-active`, `--tab-text-color-focused-active` |
| Graph and canvas | `--graph-node`, `--graph-node-unresolved`, `--graph-node-tag`, `--graph-line`, `--canvas-color-1` … `--canvas-color-6` |
| Scrollbars | `--scrollbar-thumb-bg`, `--scrollbar-active-thumb-bg` |

The full list, with Monk's values, is `crates/monk-app/assets/themes/base.css`.
Two Monk-only names add effects a theme may set: `--monk-glow` (a box shadow
on focus and the active tab) and `--monk-heading-glow` (a text shadow on
headings). Marine's dark mode uses both.

## Writing a theme that suits Monk

- Put the palette in `.theme-dark { }` and `.theme-light { }`, and derived
  values in `body { }`, as Obsidian's own guide says.
- Set `--color-base-NN` and `--accent-h/s/l` and let the rest derive, or
  set the names in the table directly.
- Embed fonts as `data:` URLs in `@font-face`. Monk loads no remote font.
- Test it by dropping it in a vault's `.obsidian/themes/<name>/theme.css`:
  it is listed under that vault's themes at once.
