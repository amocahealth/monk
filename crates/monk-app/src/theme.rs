//! Themes. Monk's stylesheet reads Obsidian's public CSS variable names
//! (`--background-primary`, `--text-normal`, `--interactive-accent`, ...),
//! so an Obsidian theme recolours Monk once its variables are set. Only
//! the variables are taken (docs/adr/0025): a theme's selectors target
//! Obsidian's own markup, and a theme may not load anything.
//!
//! [`extract`] reads a theme's custom properties from its `:root`,
//! `body`, `.theme-dark` and `.theme-light` rules, plus `@font-face` rules
//! whose fonts are `data:` URLs. [`compose`] writes them, over Monk's own
//! layer (`assets/themes/base.css`), as one block for the page.

use serde::{Deserialize, Serialize};

use crate::snippets;

/// The largest theme read.
pub const MAX_THEME: usize = 10 * 1024 * 1024;

/// Monk's own variables, in Obsidian's names: the palette of each mode and
/// every name derived from it. Written for Monk, not copied from Obsidian.
pub const BASE_CSS: &str = include_str!("../assets/themes/base.css");

/// A theme that ships with Monk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    /// Its id in `appearance.toml`.
    pub id: &'static str,
    /// What the app calls it.
    pub name: &'static str,
    /// One line on how it looks.
    pub about: &'static str,
    /// The theme, in the same form as an Obsidian theme.
    pub css: &'static str,
}

/// The theme used when none is chosen.
pub const DEFAULT_THEME: &str = "marine";

/// The themes that ship with Monk; the first is the default.
pub const BUILTINS: &[Builtin] = &[
    Builtin {
        id: "marine",
        name: "Marine",
        about: "Monk's default: navy with a cyan glow when dark, marine blue when light.",
        css: include_str!("../assets/themes/marine.css"),
    },
    Builtin {
        id: "classic",
        name: "Classic",
        about: "Monk's first look: warm paper greys and a violet accent.",
        css: include_str!("../assets/themes/classic.css"),
    },
];

/// A built-in theme by id.
pub fn builtin(id: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.id == id)
}

/// Light, dark, or as the system says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Follow the system's setting.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl Mode {
    /// In the order the settings show them.
    pub const ALL: [Mode; 3] = [Mode::System, Mode::Light, Mode::Dark];

    /// What the settings call it.
    pub fn label(self) -> &'static str {
        match self {
            Mode::System => "System",
            Mode::Light => "Light",
            Mode::Dark => "Dark",
        }
    }

    /// The next one, for a key that cycles through them.
    pub fn next(self) -> Mode {
        match self {
            Mode::System => Mode::Light,
            Mode::Light => Mode::Dark,
            Mode::Dark => Mode::System,
        }
    }
}

/// Custom properties, in order; a name appears once.
pub type Vars = Vec<(String, String)>;

/// What Monk takes from a theme.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extracted {
    /// From `:root`, `html` and `body`: both modes.
    pub base: Vars,
    /// From `.theme-light`.
    pub light: Vars,
    /// From `.theme-dark`.
    pub dark: Vars,
    /// `@font-face` rules whose fonts are all `data:` URLs.
    pub fonts: Vec<String>,
}

impl Extracted {
    /// Whether it sets nothing at all.
    pub fn is_empty(&self) -> bool {
        self.base.is_empty() && self.light.is_empty() && self.dark.is_empty()
    }

    /// Whether it has a light mode (it does unless it styles only dark).
    pub fn has_light(&self) -> bool {
        !self.light.is_empty() || self.dark.is_empty()
    }

    /// Whether it has a dark mode (it does unless it styles only light).
    pub fn has_dark(&self) -> bool {
        !self.dark.is_empty() || self.light.is_empty()
    }

    fn vars(&self, dark: bool) -> &Vars {
        if dark { &self.dark } else { &self.light }
    }
}

fn set(vars: &mut Vars, name: &str, value: &str) {
    if let Some(i) = vars.iter().position(|(n, _)| n == name) {
        vars.remove(i);
    }
    vars.push((name.to_owned(), value.to_owned()));
}

/// The variables of theme `css`. Rules for other selectors, `@media`
/// and other at-rules are skipped; a declaration that would load
/// something (see [`snippets::check`]) is dropped. Err only when the
/// theme is larger than [`MAX_THEME`].
pub fn extract(css: &str) -> Result<Extracted, String> {
    if css.len() > MAX_THEME {
        return Err(format!(
            "the theme is larger than {} MiB",
            MAX_THEME / 1024 / 1024
        ));
    }
    let s = css.as_bytes();
    let mut out = Extracted::default();
    let mut i = 0;
    while i < s.len() {
        let Some(j) = find(s, i, b"{;}") else { break };
        if s[j] != b'{' {
            // `@charset ...;`, `@import ...;` (never followed) or a stray `}`.
            i = j + 1;
            continue;
        }
        let end = find(s, j + 1, b"}").unwrap_or(s.len());
        let prelude = strip_comments(&css[i..j]);
        let prelude = prelude.trim();
        let body = &css[j + 1..end];
        i = end + 1;
        if let Some(at) = prelude.strip_prefix('@') {
            if at.to_ascii_lowercase().starts_with("font-face") {
                let rule = format!("@font-face {{ {} }}", strip_comments(body).trim());
                if snippets::check(&rule).is_ok() {
                    out.fonts.push(rule);
                }
            }
            continue;
        }
        let mut buckets = [false; 3];
        for sel in split_top(prelude, b',') {
            if let Some(b) = classify(sel) {
                buckets[b as usize] = true;
            }
        }
        if buckets == [false; 3] {
            continue;
        }
        for (name, value) in declarations(body) {
            for (b, on) in buckets.iter().enumerate() {
                if *on {
                    let vars = match b {
                        0 => &mut out.base,
                        1 => &mut out.light,
                        _ => &mut out.dark,
                    };
                    set(vars, &name, &value);
                }
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Base = 0,
    Light = 1,
    Dark = 2,
}

/// Which variables a selector sets: one compound selector made of `body`,
/// `html`, `:root`, `.theme-dark` or `.theme-light`, and any `:not(...)`.
/// `body.some-option` (a Style Settings switch, off by default) and every
/// selector of Obsidian's markup set none.
fn classify(sel: &str) -> Option<Bucket> {
    let sel = sel.trim().to_ascii_lowercase();
    // Drop the `:not(...)` groups: the default state matches them.
    let mut plain = String::with_capacity(sel.len());
    let mut rest = sel.as_str();
    while let Some(k) = rest.find(":not(") {
        plain.push_str(&rest[..k]);
        let after = &rest[k + 5..];
        let close = find(after.as_bytes(), 0, b")")?;
        rest = &after[close + 1..];
    }
    plain.push_str(rest);
    let mut rest = plain.trim();
    if rest.is_empty() || rest.contains(|c: char| c.is_whitespace() || "<>+~*[".contains(c)) {
        return None;
    }
    let mut bucket = Bucket::Base;
    for start in ["body", "html"] {
        if let Some(r) = rest.strip_prefix(start) {
            rest = r;
            break;
        }
    }
    while !rest.is_empty() {
        let (part, sets) = [
            (":root", None),
            (".theme-dark", Some(Bucket::Dark)),
            (".theme-light", Some(Bucket::Light)),
        ]
        .into_iter()
        .find(|(p, _)| rest.starts_with(p))?;
        rest = &rest[part.len()..];
        if let Some(b) = sets {
            // Both mode classes at once matches no page.
            if bucket != Bucket::Base && bucket != b {
                return None;
            }
            bucket = b;
        }
        // `.theme-dark-x` is another class.
        if rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return None;
        }
    }
    Some(bucket)
}

/// The custom properties declared in a rule's body. Nested rules are
/// skipped; values lose `!important`; unsafe ones are dropped.
fn declarations(body: &str) -> Vars {
    let mut out = Vars::new();
    for decl in split_top(body, b';') {
        let decl = strip_comments(decl);
        let decl = decl.trim();
        let Some((name, value)) = decl.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if !valid_name(name) {
            continue;
        }
        let mut value = value.trim();
        if let Some(k) = value.to_ascii_lowercase().rfind("!important") {
            value = value[..k].trim_end();
        }
        if value.is_empty()
            || find(value.as_bytes(), 0, b"{}").is_some()
            || snippets::check(&format!("{name}: {value}")).is_err()
        {
            continue;
        }
        set(&mut out, name, value);
    }
    out
}

fn valid_name(name: &str) -> bool {
    name.len() > 2
        && name.starts_with("--")
        && name[2..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Pieces of `text` split at `sep` outside strings, comments and
/// brackets. A nested `{...}` block ends a piece too, so a nested rule
/// never swallows the declaration after it.
fn split_top(text: &str, sep: u8) -> Vec<&str> {
    let s = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut depth = 0i32;
    while i < s.len() {
        match s[i] {
            b'/' if s.get(i + 1) == Some(&b'*') => {
                i = find_sub(s, i + 2, b"*/").map_or(s.len(), |j| j + 2);
                continue;
            }
            b'"' | b'\'' => {
                i = skip_string(s, i);
                continue;
            }
            b'\\' => {
                i += 2;
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth = (depth - 1).max(0),
            b'}' => {
                depth = (depth - 1).max(0);
                if depth == 0 {
                    out.push(&text[start..=i]);
                    start = i + 1;
                }
            }
            c if c == sep && depth == 0 => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(&text[start.min(s.len())..]);
    out
}

/// The first byte of `stops` at nesting depth 0 from `i`, outside strings
/// and comments. Brackets and braces nest.
fn find(s: &[u8], mut i: usize, stops: &[u8]) -> Option<usize> {
    let mut depth = 0i32;
    while i < s.len() {
        let c = s[i];
        if c == b'/' && s.get(i + 1) == Some(&b'*') {
            i = find_sub(s, i + 2, b"*/").map_or(s.len(), |j| j + 2);
            continue;
        }
        if c == b'"' || c == b'\'' {
            i = skip_string(s, i);
            continue;
        }
        if c == b'\\' {
            i += 2;
            continue;
        }
        if depth == 0 && stops.contains(&c) {
            return Some(i);
        }
        match c {
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

fn find_sub(s: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    s.get(from..)?
        .windows(pat.len())
        .position(|w| w == pat)
        .map(|k| from + k)
}

/// The index after the string that starts at `i` (its quote). An
/// unterminated string ends at the line's end, as CSS reads it.
fn skip_string(s: &[u8], i: usize) -> usize {
    let quote = s[i];
    let mut j = i + 1;
    while j < s.len() {
        match s[j] {
            b'\\' => j += 2,
            b'\n' => return j,
            c if c == quote => return j + 1,
            _ => j += 1,
        }
    }
    s.len()
}

/// `text` without comments; strings are kept as they are.
fn strip_comments(text: &str) -> String {
    let s = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b'/' if s.get(i + 1) == Some(&b'*') => {
                out.push_str(&text[start..i]);
                out.push(' ');
                i = find_sub(s, i + 2, b"*/").map_or(s.len(), |j| j + 2);
                start = i;
            }
            b'"' | b'\'' => i = skip_string(s, i),
            _ => i += 1,
        }
    }
    out.push_str(&text[start.min(s.len())..]);
    out
}

/// An accent colour, as Obsidian's `--accent-h/s/l` hold it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsl {
    /// Hue, 0 to 360.
    pub h: f64,
    /// Saturation, 0 to 100.
    pub s: f64,
    /// Lightness, 0 to 100.
    pub l: f64,
}

impl Hsl {
    /// `#rrggbb` (or `#rgb`) as HSL; `None` for anything else.
    pub fn from_hex(text: &str) -> Option<Hsl> {
        let hex = text.trim().strip_prefix('#')?;
        let expand: String = match hex.len() {
            3 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 => hex.to_owned(),
            _ => return None,
        };
        let v = u32::from_str_radix(&expand, 16).ok()?;
        let [r, g, b] = [(v >> 16) & 255, (v >> 8) & 255, v & 255].map(|c| f64::from(c) / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) / 2.0;
        let d = max - min;
        let (h, s) = if d == 0.0 {
            (0.0, 0.0)
        } else {
            let s = d / (1.0 - (2.0 * l - 1.0).abs());
            let h = if max == r {
                ((g - b) / d).rem_euclid(6.0)
            } else if max == g {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            (h * 60.0, s)
        };
        Some(Hsl {
            h: h.round(),
            s: (s * 100.0).round(),
            l: (l * 100.0).round(),
        })
    }
}

/// The variables in force in one mode: every layer's base, then every
/// layer's mode block, later ones winning (as in Obsidian, where
/// `.theme-dark` outranks `body`).
fn resolve(layers: &[&Extracted], dark: bool) -> Vars {
    let mut out = Vars::new();
    for l in layers {
        for (n, v) in &l.base {
            set(&mut out, n, v);
        }
    }
    for l in layers {
        for (n, v) in l.vars(dark) {
            set(&mut out, n, v);
        }
    }
    out
}

fn block(
    out: &mut String,
    scope: &str,
    vars: &Vars,
    unset: &[&str],
    dark: bool,
    accent: Option<Hsl>,
) {
    out.push_str(scope);
    out.push_str(" {\n");
    for (n, v) in vars {
        out.push_str(&format!("  {n}: {v};\n"));
    }
    for n in unset {
        out.push_str(&format!("  {n}: initial;\n"));
    }
    if let Some(a) = accent {
        out.push_str(&format!(
            "  --accent-h: {}; --accent-s: {}%; --accent-l: {}%;\n",
            a.h, a.s, a.l
        ));
    }
    out.push_str(if dark {
        "  color-scheme: dark;\n}\n"
    } else {
        "  color-scheme: light;\n}\n"
    });
}

/// The CSS that gives `scope` (`:root` for the page) the variables of
/// `layers` (Monk's base first, the theme last) in `mode`, with the
/// accent replaced if one is given, and the layers' fonts if `fonts`.
/// A theme with one mode is shown in it whatever `mode` asks.
pub fn compose(
    scope: &str,
    layers: &[&Extracted],
    mode: Mode,
    accent: Option<Hsl>,
    fonts: bool,
) -> String {
    let (light_ok, dark_ok) = layers
        .last()
        .map_or((true, true), |t| (t.has_light(), t.has_dark()));
    let dark = match mode {
        Mode::Light => !light_ok,
        Mode::Dark => dark_ok,
        Mode::System => !light_ok,
    };
    let mut out = String::new();
    let light_vars = resolve(layers, dark);
    block(&mut out, scope, &light_vars, &[], dark, accent);
    if mode == Mode::System && light_ok && dark_ok {
        let dark_vars = resolve(layers, true);
        // A variable only the light mode sets must not leak into dark.
        let unset: Vec<&str> = light_vars
            .iter()
            .map(|(n, _)| n.as_str())
            .filter(|n| !dark_vars.iter().any(|(d, _)| d == n))
            .collect();
        out.push_str("@media (prefers-color-scheme: dark) {\n");
        block(&mut out, scope, &dark_vars, &unset, true, accent);
        out.push_str("}\n");
    }
    if fonts {
        for l in layers {
            for f in &l.fonts {
                out.push_str(f);
                out.push('\n');
            }
        }
    }
    ascii(&out)
}

/// `css` with every non-ASCII character written as a CSS escape: the
/// page's head may be read as Latin-1.
fn ascii(css: &str) -> String {
    if css.is_ascii() {
        return css.to_owned();
    }
    let mut out = String::with_capacity(css.len() + 16);
    for c in css.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            out.push_str(&format!("\\{:x} ", u32::from(c)));
        }
    }
    out
}

/// Monk's base layer.
pub fn base() -> Extracted {
    extract(BASE_CSS).unwrap_or_default()
}

/// The page's CSS for a built-in theme (or the base alone for an unknown
/// id): what the window starts with, before preferences are read.
pub fn builtin_css(id: &str, mode: Mode) -> String {
    let base = base();
    let theme = builtin(id)
        .or_else(|| builtin(DEFAULT_THEME))
        .map(|b| extract(b.css).unwrap_or_default())
        .unwrap_or_default();
    compose(":root", &[&base, &theme], mode, None, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(vars: &'a Vars, name: &str) -> Option<&'a str> {
        vars.iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn variables_come_from_root_body_and_the_mode_classes() {
        let e = extract(
            ":root { --a: 1; }
             body { --b: 2; color: red; }
             body:not(.no-glow) { --c: 3 }
             .theme-dark { --d: 4; }
             body.theme-light, .theme-dark { --e: 5; }
             .theme-dark.is-mobile { --skip: 1; }
             body.some-option { --skip: 2; }
             .workspace { --skip: 3; }
             .theme-dark .nav { --skip: 4; }
             .theme-darker { --skip: 5; }",
        )
        .unwrap();
        assert_eq!(get(&e.base, "--a"), Some("1"));
        assert_eq!(get(&e.base, "--b"), Some("2"));
        assert_eq!(get(&e.base, "--c"), Some("3"));
        assert!(get(&e.base, "color").is_none(), "only custom properties");
        assert_eq!(get(&e.dark, "--d"), Some("4"));
        assert_eq!(get(&e.dark, "--e"), Some("5"));
        assert_eq!(get(&e.light, "--e"), Some("5"));
        for v in [&e.base, &e.light, &e.dark] {
            assert!(get(v, "--skip").is_none(), "{v:?}");
        }
    }

    #[test]
    fn the_last_value_wins_and_important_is_dropped() {
        let e = extract("body { --x: 1; } body { --x: 2 !important; --y: a }").unwrap();
        assert_eq!(
            e.base,
            vec![("--x".into(), "2".into()), ("--y".into(), "a".into())]
        );
    }

    #[test]
    fn strings_comments_and_nesting_do_not_confuse_it() {
        let e = extract(
            "/* body { --no: 1 } */
             body { --s: \"a;b}c\"; /* --no: 2; */ --t: url(\"data:image/svg+xml;utf8,<svg/>\");
                    .nested { color: red } --u: 3 }
             @media (max-width: 400px) { body { --no: 3 } }
             @supports (x: y) { .theme-dark { --no: 4 } }
             .theme-dark { --after: ok }",
        )
        .unwrap();
        assert_eq!(get(&e.base, "--s"), Some("\"a;b}c\""));
        assert!(get(&e.base, "--t").unwrap().starts_with("url(\"data:"));
        assert_eq!(get(&e.base, "--u"), Some("3"));
        assert!(get(&e.base, "--no").is_none());
        assert!(get(&e.dark, "--no").is_none());
        assert_eq!(get(&e.dark, "--after"), Some("ok"));
    }

    #[test]
    fn nothing_that_loads_is_taken() {
        let e = extract(
            "body { --bad1: url(https://x.example/a.png); --bad2: u\\72l(http://x);
                    --bad3: expression(alert(1)); --bad4: \"</style>\"; --ok: #fff; }
             @import url(https://x.example/t.css);
             @font-face { font-family: A; src: url(data:font/woff2;base64,AAAA) format('woff2'); }
             @font-face { font-family: B; src: url(https://x.example/b.woff2); }",
        )
        .unwrap();
        assert_eq!(e.base, vec![("--ok".into(), "#fff".into())]);
        assert_eq!(e.fonts.len(), 1);
        assert!(e.fonts[0].contains("font-family: A"));
    }

    #[test]
    fn the_page_css_is_ascii() {
        let e = extract("body { --quote: \"\u{2192} \u{1F600}\"; }").unwrap();
        let css = compose(":root", &[&e], Mode::Light, None, false);
        assert!(css.is_ascii());
        assert!(css.contains("--quote: \"\\2192  \\1f600 \";"), "{css}");
    }

    #[test]
    fn a_huge_theme_is_refused() {
        assert!(extract(&" ".repeat(MAX_THEME + 1)).is_err());
    }

    /// An excerpt of Cyber Glow (thepharaohart/Obsidian-CyberGlow): its
    /// accent is set per mode and derived through `--accent-h/s/l`.
    #[test]
    fn a_real_theme_gives_its_accent() {
        let css = ".theme-dark {
    --New-Obsidiantoggle: url(\"data:image/svg+xml,%3csvg xmlns='http://www.w3.org/2000/svg'%3e%3c/svg%3e\");
    --color-base-00: rgba(0, 0, 0);
    --color-base-05: #171717b7;
      /*Accent*/
      --accent-h: 198;
      --accent-s: 63%;
      --accent-l: 57%;
    --color-accent: hsl(var(--accent-h), var(--accent-s), var(--accent-l));
}
.theme-light {
    --color-base-00: rgb(255, 255, 255);
    --accent-h: 198;
    --accent-s: 78%;
    --accent-l: 64%;
}
body:not(.restore-header) { --h2-glow: #0cd0d0; }";
        let e = extract(css).unwrap();
        assert_eq!(get(&e.dark, "--accent-s"), Some("63%"));
        assert_eq!(get(&e.light, "--accent-s"), Some("78%"));
        assert_eq!(get(&e.base, "--h2-glow"), Some("#0cd0d0"));
        assert!(
            get(&e.dark, "--New-Obsidiantoggle").is_some(),
            "data: URLs pass"
        );
        let page = compose(":root", &[&base(), &e], Mode::Dark, None, false);
        assert!(page.contains("--color-base-00: rgba(0, 0, 0);"));
        assert!(page.contains("color-scheme: dark"));
    }

    #[test]
    fn compose_orders_layers_and_modes() {
        let monk = extract(
            "body { --bg: var(--b0); } .theme-light { --b0: white } .theme-dark { --b0: black }",
        )
        .unwrap();
        let theme = extract("body { --bg: navy; --font: X } .theme-light { --only-light: 1 } .theme-dark { --b0: #111 }").unwrap();
        let light = compose(":root", &[&monk, &theme], Mode::Light, None, false);
        assert!(
            light.contains("--bg: navy;") && light.contains("--b0: white;"),
            "{light}"
        );
        assert!(!light.contains("@media"));
        let dark = compose(":root", &[&monk, &theme], Mode::Dark, None, false);
        assert!(
            dark.contains("--b0: #111;") && !dark.contains("--only-light"),
            "{dark}"
        );
        let system = compose(":root", &[&monk, &theme], Mode::System, None, false);
        let (l, d) = system
            .split_once("@media (prefers-color-scheme: dark)")
            .unwrap();
        assert!(l.contains("--b0: white;") && l.contains("--only-light: 1;"));
        assert!(
            d.contains("--b0: #111;") && d.contains("--only-light: initial;"),
            "{d}"
        );
    }

    #[test]
    fn a_theme_with_one_mode_keeps_it() {
        let monk = extract(".theme-light { --b0: white } .theme-dark { --b0: black }").unwrap();
        let dark_only = extract(".theme-dark { --b0: #111 }").unwrap();
        assert!(!dark_only.has_light() && dark_only.has_dark());
        for mode in Mode::ALL {
            let css = compose(":root", &[&monk, &dark_only], mode, None, false);
            assert!(
                css.contains("--b0: #111;") && !css.contains("@media"),
                "{mode:?}: {css}"
            );
        }
    }

    #[test]
    fn the_accent_is_replaced_last() {
        let a = Hsl::from_hex("#33a7d6").unwrap();
        assert_eq!((a.h, a.s, a.l), (197.0, 67.0, 52.0));
        assert_eq!(Hsl::from_hex("#fff").map(|c| c.l), Some(100.0));
        assert!(Hsl::from_hex("33a7d6").is_none() && Hsl::from_hex("#12345").is_none());
        let css = compose(":root", &[&base()], Mode::System, Some(a), false);
        assert_eq!(css.matches("--accent-h: 197;").count(), 2, "both modes");
        let last = css.rfind("--accent-h: 197").unwrap();
        assert!(css[..last].contains("--accent-h:"), "after the theme's own");
    }

    #[test]
    fn the_built_in_themes_are_whole() {
        let base = base();
        assert!(!base.light.is_empty() && !base.dark.is_empty() && !base.base.is_empty());
        for b in BUILTINS {
            let e = extract(b.css).unwrap();
            assert!(e.has_light() && e.has_dark(), "{}", b.id);
            assert!(get(&e.dark, "--accent-h").is_some(), "{}", b.id);
            // The head of the page is read as Latin-1 (see monk-desktop).
            assert!(builtin_css(b.id, Mode::System).is_ascii(), "{}", b.id);
        }
        assert_eq!(BUILTINS[0].id, DEFAULT_THEME);
        // Every name Monk's own layer refers to is defined by it.
        let all = resolve(&[&base], false);
        for (_, v) in &all {
            for name in v
                .split("var(")
                .skip(1)
                .map(|r| r.split([',', ')']).next().unwrap().trim())
            {
                assert!(get(&all, name).is_some(), "{name} is used but not defined");
            }
        }
    }
}
