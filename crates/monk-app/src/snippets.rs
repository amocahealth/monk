//! CSS snippets: the user's own stylesheets in `.monk/snippets/*.css`,
//! turned on one by one (`[app] snippets`). A snippet may restyle the app
//! but not load anything: one that imports a stylesheet or points a URL
//! anywhere but a `data:` image is refused with the reason, and the page's
//! CSP blocks such loads anyway.

use std::fs;

use monk_core::{Config, MONK_DIR};

use crate::{App, AppError, settings};

/// The folder in `.monk/` snippets live in.
pub const SNIPPETS_DIR: &str = "snippets";
/// The largest snippet read.
const MAX_SNIPPET: u64 = 256 * 1024;

/// A CSS snippet in `.monk/snippets/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    /// The file name without `.css`.
    pub name: String,
    /// Turned on in `[app] snippets`.
    pub enabled: bool,
    /// Why it is not used, if it is refused.
    pub problem: Option<String>,
}

/// `css` without comments and with its escapes decoded: the text a
/// browser would see, so a check cannot be dodged with `@\69mport`.
fn plain(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = rest[i + 2..]
            .find("*/")
            .map_or("", |j| &rest[i + 2 + j + 2..]);
        out.push(' ');
    }
    out.push_str(rest);
    let mut decoded = String::with_capacity(out.len());
    let mut chars = out.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            decoded.push(c);
            continue;
        }
        let mut hex = String::new();
        while hex.len() < 6 && chars.peek().is_some_and(char::is_ascii_hexdigit) {
            hex.push(chars.next().unwrap_or('0'));
        }
        if hex.is_empty() {
            if let Some(next) = chars.next() {
                decoded.push(next);
            }
        } else {
            if chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            let code = u32::from_str_radix(&hex, 16).unwrap_or(0xfffd);
            decoded.push(char::from_u32(code).unwrap_or('\u{fffd}'));
        }
    }
    decoded.to_lowercase()
}

/// Whether a snippet may be used, and if not, why.
pub fn check(css: &str) -> Result<(), String> {
    let text = plain(css);
    for (bad, why) in [
        ("@import", "it imports another stylesheet"),
        ("</style", "it closes the style element"),
        ("<!--", "it holds HTML"),
        ("image-set(", "it loads images by name (image-set)"),
        ("-moz-binding", "it binds scripts"),
        ("expression(", "it runs script expressions"),
    ] {
        if text.contains(bad) {
            return Err(format!("refused: {why}"));
        }
    }
    let mut rest = text.as_str();
    while let Some(i) = rest.find("url(") {
        let arg = rest[i + 4..].trim_start();
        let arg = arg.trim_start_matches(['"', '\'']).trim_start();
        if !(arg.starts_with("data:") || arg.starts_with('#')) {
            return Err("refused: it loads a URL (only data: images are allowed)".into());
        }
        rest = &rest[i + 4..];
    }
    Ok(())
}

impl App {
    fn snippets_dir(&self) -> std::path::PathBuf {
        self.root().join(MONK_DIR).join(SNIPPETS_DIR)
    }

    /// The names turned on, read fresh: a toggle takes effect at once.
    fn enabled_snippets(&self) -> Vec<String> {
        Config::load(self.root())
            .map(|c| c.app.snippets)
            .unwrap_or_else(|_| self.config().app.snippets.clone())
    }

    /// Every snippet in the folder, by name, with whether it is on and
    /// whether it is refused.
    pub fn snippets(&self) -> Vec<Snippet> {
        let enabled = self.enabled_snippets();
        let Ok(entries) = fs::read_dir(self.snippets_dir()) else {
            return Vec::new();
        };
        let mut out: Vec<Snippet> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let name = name.strip_suffix(".css")?.to_owned();
                let problem = match e.metadata() {
                    Ok(m) if m.len() > MAX_SNIPPET => {
                        Some("refused: larger than 256 KiB".to_owned())
                    }
                    _ => match fs::read_to_string(e.path()) {
                        Ok(css) => check(&css).err(),
                        Err(err) => Some(format!("cannot read it: {err}")),
                    },
                };
                Some(Snippet {
                    enabled: enabled.contains(&name),
                    name,
                    problem,
                })
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// The CSS of the snippets that are on and allowed, in name order.
    pub fn snippet_css(&self) -> String {
        let mut css = String::new();
        for s in self.snippets() {
            if !s.enabled || s.problem.is_some() {
                continue;
            }
            let path = self.snippets_dir().join(format!("{}.css", s.name));
            if let Ok(text) = fs::read_to_string(path)
                && check(&text).is_ok()
            {
                css.push_str(&format!("/* {} */\n{text}\n", s.name.replace("*/", "")));
            }
        }
        css
    }

    /// Turn snippet `name` on or off in `[app] snippets`. Comments and
    /// layout of the file are kept; the write is atomic and hash-checked.
    pub fn set_snippet(&self, name: &str, on: bool) -> Result<(), AppError> {
        let mut names = self.enabled_snippets();
        names.retain(|n| n != name);
        if on {
            names.push(name.to_owned());
            names.sort();
        }
        let change = settings::preview_list(self.root(), "app.snippets", &names)?;
        settings::apply(self.root(), &change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_styles_pass() {
        assert!(check(".note-title { color: #c33; font-weight: 700; }").is_ok());
        assert!(check("body { background: url(data:image/png;base64,AAAA) }").is_ok());
        assert!(check("body { background: url( \"data:image/svg+xml,<svg/>\" ) }").is_ok());
        assert!(
            check("p::before { content: \"\\201C\" }").is_ok(),
            "escapes in content"
        );
        assert!(check("/* url(http://x) in a comment */ p {}").is_ok());
    }

    #[test]
    fn loading_anything_is_refused() {
        for css in [
            "@import 'x.css';",
            "@IMPORT url(x.css);",
            "@\\69mport 'x.css';",
            "@\\000069 mport 'x.css';",
            "p { background: url(https://example.com/a.png) }",
            "p { background: url('//example.com/a.png') }",
            "p { background: u\\72l(http://x) }",
            "p { background: url(file:///etc/passwd) }",
            "p { background: image-set('a.png' 1x) }",
            "@font-face { src: url(font.woff) }",
            "</style><script>alert(1)</script>",
        ] {
            assert!(check(css).is_err(), "{css}");
        }
    }

    #[test]
    fn comments_cannot_hide_a_rule() {
        assert!(check("/* a */@import 'x.css';/* b */").is_err());
        assert!(check("p { color: red } /* unterminated").is_ok());
    }
}
