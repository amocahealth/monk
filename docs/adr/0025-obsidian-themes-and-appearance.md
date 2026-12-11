# 0025. Obsidian themes apply through their variables; appearance is app-wide

- Status: Accepted
- Date: 2026-12-12

## Context

The desktop app had one fixed palette, and its only styling hook was CSS
snippets. People coming from Obsidian expect their themes, and Obsidian
publishes a registry of about a thousand community themes
(`obsidianmd/obsidian-releases`, `community-css-themes.json`). A theme's
selectors are written for Obsidian's DOM (`.workspace-leaf`,
`.cm-s-obsidian`, ...), and Monk's DOM is different. Most of a theme's look,
though, lives in CSS custom properties with public names
(`--background-primary`, `--text-normal`, `--interactive-accent`,
`--h1-color`, `--code-keyword`, `--callout-warning`, ...). Those are set in
`body`, `.theme-dark` and `.theme-light` rules.

The window loads nothing from the network and runs no script but its own
bridge (ADR 0009). A theme file is about 100 KB to 1 MB of CSS written by
strangers, and some themes embed their fonts as `data:` URLs.

People also asked for a default look of their own (marine blue), zoom like
Notion's, and a layout whose sides can be hidden and resized.

## Decision

- **Variables only.** Monk takes only custom properties from a theme: those
  in `:root`, `html`, `body` and `body:not(...)` (base), and those in the
  `.theme-dark` and `.theme-light` forms (per mode). It also takes
  `@font-face` rules whose every `url()` is `data:`. Every other rule is
  dropped: selectors, `@media`, `@import`, and `body.some-class` options
  that are off by default. Each name must be `--[A-Za-z0-9_-]+`. Each value
  goes through the same check as a CSS snippet (no `url()` but `data:`
  images, no `@import`, no `image-set()`, no `expression(`), and may not
  contain `<` or a brace outside a string. A theme is at most 10 MiB.
- **Monk's stylesheet reads Obsidian's names.** A built-in base layer
  (`monk-app/assets/themes/base.css`, written in Obsidian's format) derives
  the documented names from `--color-base-NN` and `--accent-h/s/l`. Monk's
  own tokens are `--monk-*`, defined from those names, so that a theme's
  private variables cannot collide with them. The layers are composed in
  Rust in Obsidian's order: every layer's base, then every layer's mode
  block, then the user's accent. The result is written into one `<style>`
  in the page head and in the app.
- **Marine is the default.** Its dark mode is navy with a cyan accent and a
  glow, modelled on Obsidian-CyberGlow; its light mode has a marine accent.
  The old palette is kept as **Classic**. The mode follows the system unless
  the user picks one.
- **The network is used only on the user's action, and only GitHub.** The
  registry is fetched when the theme store opens and its copy is a day old,
  or on **Refresh**. A theme is fetched on **Install**, and a screenshot
  when its card is picked. Requests go to `raw.githubusercontent.com` and
  `github.com` only, carry the app's user agent and nothing from the vault,
  and are made by Rust: the page itself still fetches nothing. A screenshot
  is shown as a `data:` image.
- **The CSP gains `font-src data:`**, so that fonts a theme embeds load.
  Nothing remote is allowed.
- **Appearance is app-wide.** Theme, mode, accent, zoom and the sides' state
  are saved in `appearance.toml` in the user's config folder, beside
  `recent.json`, not in the vault. Installed themes live in
  `<config>/themes/<id>/`. A vault's own `.obsidian/themes/*/theme.css` are
  listed too, read in place, never copied.
- **Zoom is the webview's own** (`set_zoom_level`), not CSS `zoom`, so the
  pointer maths of the graph and canvas stay right.

## Consequences

- A theme's colours, fonts, sizes and radii carry over. Its layout tricks,
  animations, background images and Style Settings options do not. A theme
  that keeps its palette outside variables looks like Marine with a few
  changes. docs/themes.md says which names Monk reads.
- New Monk UI must use `--monk-*` or Obsidian names, never literal colours.
  A test asserts that every variable the stylesheet reads without a fallback
  is defined by the base layer.
- Uninstalling a theme deletes its folder in the config folder. That folder
  is outside the vault, so the trash rule (ADR 0005) does not apply.
- The theme store needs a network connection the first time. After that the
  cached list works offline, and installed themes never need the network.
- Changing appearance applies at once and is not reviewed as a diff. It is
  the user's preference, not vault data.
