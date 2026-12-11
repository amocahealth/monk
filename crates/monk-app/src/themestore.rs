//! The theme store: Obsidian's community themes, listed from the
//! `obsidian-releases` repository and installed from each theme's own
//! GitHub repository into `<config>/themes/<id>/`. Only the user's
//! actions reach the network (opening the store, installing, a
//! screenshot); nothing from a vault is sent (docs/adr/0025). Themes in a
//! vault's `.obsidian/themes/` are offered too, read where they are.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::AppError;
use crate::theme::{self, Extracted, MAX_THEME};

/// Obsidian's list of community themes.
pub const REGISTRY_URL: &str = "https://raw.githubusercontent.com/obsidianmd/obsidian-releases/master/community-css-themes.json";
/// How long the cached list is used before it is fetched again.
pub const REFRESH: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_REGISTRY: usize = 8 * 1024 * 1024;
const MAX_SHOT: usize = 5 * 1024 * 1024;
/// The folder in the config folder.
pub const THEMES_DIR: &str = "themes";
const REGISTRY_FILE: &str = "community.json";
const LISTING_FILE: &str = "listing.json";
/// The prefix of a theme read from the vault's `.obsidian/themes/`.
pub const VAULT_PREFIX: &str = "vault:";

/// A theme in Obsidian's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    /// Its name.
    pub name: String,
    /// Who made it.
    #[serde(default)]
    pub author: String,
    /// `owner/repository` on GitHub.
    pub repo: String,
    /// A picture of it, a path in the repository.
    #[serde(default)]
    pub screenshot: String,
    /// `dark`, `light`, or both.
    #[serde(default)]
    pub modes: Vec<String>,
    /// Made for Obsidian before 1.0: its variables may be older names.
    #[serde(default)]
    pub legacy: bool,
}

impl Listing {
    /// Its folder name once installed: the repository, lower-cased, with
    /// anything but letters and digits as `-`.
    pub fn id(&self) -> String {
        slug(&self.repo)
    }

    /// Whether it styles the dark (or the light) mode.
    pub fn has_mode(&self, dark: bool) -> bool {
        let want = if dark { "dark" } else { "light" };
        self.modes.is_empty() || self.modes.iter().any(|m| m.eq_ignore_ascii_case(want))
    }

    /// Whether `query` (lower-case words) matches its name or author.
    pub fn matches(&self, query: &str) -> bool {
        let hay = format!("{} {} {}", self.name, self.author, self.repo).to_lowercase();
        query.split_whitespace().all(|w| hay.contains(w))
    }
}

fn slug(text: &str) -> String {
    let mut s: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    s.trim_matches('-').to_owned()
}

/// Whether `repo` is `owner/name` with only the characters GitHub allows.
pub fn valid_repo(repo: &str) -> bool {
    let ok = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    matches!(repo.split_once('/'), Some((o, n)) if ok(o) && ok(n))
}

/// Where a theme's stylesheet is looked for, in order: the latest
/// release's asset (how Obsidian installs themes), the repository's
/// `theme.css`, and the `obsidian.css` of themes from before 1.0.
pub fn theme_urls(repo: &str) -> Vec<String> {
    vec![
        format!("https://github.com/{repo}/releases/latest/download/theme.css"),
        format!("https://raw.githubusercontent.com/{repo}/HEAD/theme.css"),
        format!("https://raw.githubusercontent.com/{repo}/HEAD/obsidian.css"),
    ]
}

/// The URL of a theme's screenshot and its media type, if the path is a
/// plain relative path to a picture.
pub fn screenshot_url(l: &Listing) -> Option<(String, &'static str)> {
    let path = l.screenshot.trim();
    if path.is_empty()
        || path.starts_with('/')
        || path.split('/').any(|p| p == ".." || p == ".")
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./ ()".contains(&b))
    {
        return None;
    }
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return None,
    };
    let path = path
        .replace(' ', "%20")
        .replace('(', "%28")
        .replace(')', "%29");
    Some((
        format!("https://raw.githubusercontent.com/{}/HEAD/{path}", l.repo),
        mime,
    ))
}

/// Downloads. [`Web`] uses the network; tests use their own.
pub trait Fetch {
    /// The body at `url`, refused if longer than `max` bytes.
    fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, String>;
}

/// Downloads over HTTPS, as Monk.
pub struct Web;

impl Fetch for Web {
    fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, String> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(monk_core::brand::user_agent())
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| e.to_string())?;
        let resp = client
            .get(url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        resp.take(max as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        if data.len() > max {
            return Err(format!("larger than {} KiB", max / 1024));
        }
        Ok(data)
    }
}

/// A theme on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Its id in `appearance.toml`.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Who made it.
    pub author: String,
    /// Its repository, when it came from the store.
    pub repo: String,
    /// Whether it has a dark and a light mode.
    pub dark: bool,
    /// See `dark`.
    pub light: bool,
    /// Built in, installed from the store, or found in the vault.
    pub source: Source,
}

/// Where an installed theme came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Ships with Monk.
    Builtin,
    /// Installed from the store.
    Store,
    /// In the vault's `.obsidian/themes/`.
    Vault,
}

/// The installed themes and the cached list, in config folder `<config>/themes/`.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// The store of config folder `config_dir`.
    pub fn new(config_dir: &Path) -> Store {
        Store {
            dir: config_dir.join(THEMES_DIR),
        }
    }

    fn io(&self) -> impl Fn(std::io::Error) -> AppError + '_ {
        move |e| AppError::Invalid(format!("{}: {e}", self.dir.display()))
    }

    /// The list as last fetched, and when, if there is one.
    pub fn cached(&self) -> Option<(Vec<Listing>, SystemTime)> {
        let path = self.dir.join(REGISTRY_FILE);
        let when = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
        let list = parse_registry(&fs::read(&path).ok()?).ok()?;
        Some((list, when))
    }

    /// Whether the list should be fetched again (none, or older than a day).
    pub fn stale(&self) -> bool {
        self.cached().is_none_or(|(_, when)| {
            SystemTime::now()
                .duration_since(when)
                .is_ok_and(|age| age > REFRESH)
        })
    }

    /// Fetch Obsidian's list and keep it.
    pub fn refresh(&self, f: &dyn Fetch) -> Result<Vec<Listing>, AppError> {
        let body = f
            .get(REGISTRY_URL, MAX_REGISTRY)
            .map_err(|e| AppError::Invalid(format!("Could not reach GitHub: {e}")))?;
        let list = parse_registry(&body)?;
        fs::create_dir_all(&self.dir).map_err(self.io())?;
        write_atomic(&self.dir.join(REGISTRY_FILE), &body).map_err(self.io())?;
        Ok(list)
    }

    /// The themes installed from the store, by name.
    pub fn installed(&self) -> Vec<Installed> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out: Vec<Installed> = entries
            .flatten()
            .filter(|e| e.path().join("theme.css").is_file())
            .filter_map(|e| {
                let id = e.file_name().to_string_lossy().into_owned();
                let listing: Listing =
                    serde_json::from_slice(&fs::read(e.path().join(LISTING_FILE)).ok()?).ok()?;
                Some(Installed {
                    id,
                    name: listing.name.clone(),
                    author: listing.author.clone(),
                    dark: listing.has_mode(true),
                    light: listing.has_mode(false),
                    repo: listing.repo,
                    source: Source::Store,
                })
            })
            .collect();
        out.sort_by_key(|t| t.name.to_lowercase());
        out
    }

    /// Download `l`'s stylesheet (see [`theme_urls`]) and keep it. A file
    /// that gives Monk no variables is refused.
    pub fn install(&self, l: &Listing, f: &dyn Fetch) -> Result<Installed, AppError> {
        if !valid_repo(&l.repo) {
            return Err(AppError::Invalid(format!(
                "{:?} is not a GitHub repository",
                l.repo
            )));
        }
        let mut tried = Vec::new();
        let mut found = None;
        for url in theme_urls(&l.repo) {
            match f.get(&url, MAX_THEME) {
                Ok(body) => {
                    found = Some(body);
                    break;
                }
                Err(e) => tried.push(format!("{url}: {e}")),
            }
        }
        let Some(body) = found else {
            return Err(AppError::Invalid(format!(
                "Could not download {}: {}",
                l.name,
                tried.join("; ")
            )));
        };
        let css = String::from_utf8(body)
            .map_err(|_| AppError::Invalid(format!("{} is not a text file", l.name)))?;
        let vars = theme::extract(&css).map_err(AppError::Invalid)?;
        if vars.is_empty() {
            return Err(AppError::Invalid(format!(
                "{} sets no colours Monk can use",
                l.name
            )));
        }
        let dir = self.dir.join(l.id());
        fs::create_dir_all(&dir).map_err(self.io())?;
        write_atomic(&dir.join("theme.css"), css.as_bytes()).map_err(self.io())?;
        let listing = serde_json::to_vec_pretty(l).map_err(|e| AppError::Invalid(e.to_string()))?;
        write_atomic(&dir.join(LISTING_FILE), &listing).map_err(self.io())?;
        Ok(Installed {
            id: l.id(),
            name: l.name.clone(),
            author: l.author.clone(),
            repo: l.repo.clone(),
            dark: vars.has_dark(),
            light: vars.has_light(),
            source: Source::Store,
        })
    }

    /// Remove an installed theme. Its folder is in the config folder, not
    /// a vault: it is deleted, not trashed.
    pub fn uninstall(&self, id: &str) -> Result<(), AppError> {
        if id.is_empty() || slug(id) != id {
            return Err(AppError::Invalid(format!(
                "{id:?} is not an installed theme"
            )));
        }
        let dir = self.dir.join(id);
        if dir.join("theme.css").is_file() {
            fs::remove_dir_all(&dir).map_err(self.io())?;
        }
        Ok(())
    }

    /// The stylesheet of installed theme `id`.
    pub fn css(&self, id: &str) -> Option<String> {
        if id.is_empty() || slug(id) != id {
            return None;
        }
        fs::read_to_string(self.dir.join(id).join("theme.css")).ok()
    }

    /// `l`'s screenshot as a `data:` URL, fetched once and then kept.
    pub fn screenshot(&self, l: &Listing, f: &dyn Fetch) -> Result<String, AppError> {
        let (url, mime) = screenshot_url(l)
            .ok_or_else(|| AppError::Invalid(format!("{} has no screenshot", l.name)))?;
        let shots = self.dir.join(".screenshots");
        let path = shots.join(l.id());
        let data = match fs::read(&path) {
            Ok(d) => d,
            Err(_) => {
                let d = f.get(&url, MAX_SHOT).map_err(|e| {
                    AppError::Invalid(format!("Could not download the screenshot: {e}"))
                })?;
                fs::create_dir_all(&shots).map_err(self.io())?;
                write_atomic(&path, &d).map_err(self.io())?;
                d
            }
        };
        Ok(format!("data:{mime};base64,{}", base64(&data)))
    }
}

/// The themes in the vault's `.obsidian/themes/`, by name.
pub fn vault_themes(vault: &Path) -> Vec<Installed> {
    let Ok(entries) = fs::read_dir(vault.join(".obsidian").join("themes")) else {
        return Vec::new();
    };
    let mut out: Vec<Installed> = entries
        .flatten()
        .filter(|e| e.path().join("theme.css").is_file())
        .filter_map(|e| {
            let folder = e.file_name().to_str()?.to_owned();
            #[derive(Deserialize)]
            struct Manifest {
                #[serde(default)]
                name: String,
                #[serde(default)]
                author: String,
            }
            let manifest: Option<Manifest> = fs::read(e.path().join("manifest.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok());
            let (name, author) = manifest
                .map(|m| (m.name, m.author))
                .filter(|(n, _)| !n.is_empty())
                .unwrap_or_else(|| (folder.clone(), String::new()));
            Some(Installed {
                id: format!("{VAULT_PREFIX}{folder}"),
                name,
                author,
                repo: String::new(),
                dark: true,
                light: true,
                source: Source::Vault,
            })
        })
        .collect();
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}

/// The built-in themes as installed ones.
pub fn builtins() -> Vec<Installed> {
    theme::BUILTINS
        .iter()
        .map(|b| Installed {
            id: b.id.to_owned(),
            name: b.name.to_owned(),
            author: monk_core::brand::PRODUCT.to_owned(),
            repo: String::new(),
            dark: true,
            light: true,
            source: Source::Builtin,
        })
        .collect()
}

/// Theme `id`'s variables: a built-in, one installed in config folder
/// `dir`, or `vault:<folder>` in `vault`'s `.obsidian/themes/`.
pub fn load(dir: &Path, vault: Option<&Path>, id: &str) -> Result<Extracted, AppError> {
    if let Some(b) = theme::builtin(id) {
        return theme::extract(b.css).map_err(AppError::Invalid);
    }
    let missing = || AppError::Invalid(format!("the theme {id:?} is not installed"));
    let css = if let Some(folder) = id.strip_prefix(VAULT_PREFIX) {
        if folder.is_empty() || folder.contains(['/', '\\']) || folder.starts_with('.') {
            return Err(missing());
        }
        let vault = vault.ok_or_else(missing)?;
        let path = vault
            .join(".obsidian")
            .join("themes")
            .join(folder)
            .join("theme.css");
        if fs::metadata(&path).is_ok_and(|m| m.len() as usize > MAX_THEME) {
            return Err(AppError::Invalid(format!("the theme {id:?} is too large")));
        }
        fs::read_to_string(path).map_err(|_| missing())?
    } else {
        Store::new(dir).css(id).ok_or_else(missing)?
    };
    theme::extract(&css).map_err(AppError::Invalid)
}

fn parse_registry(body: &[u8]) -> Result<Vec<Listing>, AppError> {
    let list: Vec<Listing> = serde_json::from_slice(body)
        .map_err(|e| AppError::Invalid(format!("Obsidian's theme list could not be read: {e}")))?;
    Ok(list.into_iter().filter(|l| valid_repo(&l.repo)).collect())
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("part");
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}

fn base64(data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// Answers from a table, and remembers what was asked.
    #[derive(Default)]
    struct Fake {
        pages: HashMap<String, Vec<u8>>,
        asked: RefCell<Vec<String>>,
    }

    impl Fake {
        fn with(mut self, url: &str, body: &str) -> Fake {
            self.pages.insert(url.to_owned(), body.as_bytes().to_vec());
            self
        }
    }

    impl Fetch for Fake {
        fn get(&self, url: &str, max: usize) -> Result<Vec<u8>, String> {
            self.asked.borrow_mut().push(url.to_owned());
            match self.pages.get(url) {
                Some(b) if b.len() > max => Err("too large".into()),
                Some(b) => Ok(b.clone()),
                None => Err("404".into()),
            }
        }
    }

    const REGISTRY: &str = r#"[
      {"name": "Cyber Glow", "author": "thepharaohart", "repo": "thepharaohart/Obsidian-CyberGlow",
       "screenshot": "Screenshot.png", "modes": ["dark", "light"]},
      {"name": "Ayu", "author": "bcdavasconcelos", "repo": "bcdavasconcelos/Obsidian-Ayu",
       "screenshot": "ayu2.png", "modes": ["light"], "legacy": true},
      {"name": "Bad", "author": "x", "repo": "../../etc", "screenshot": "a.png", "modes": []}
    ]"#;

    fn listing(list: &[Listing], name: &str) -> Listing {
        list.iter().find(|l| l.name == name).unwrap().clone()
    }

    #[test]
    fn the_list_is_parsed_kept_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        assert!(store.cached().is_none() && store.stale());
        let fake = Fake::default().with(REGISTRY_URL, REGISTRY);
        let list = store.refresh(&fake).unwrap();
        assert_eq!(list.len(), 2, "a bad repository is left out");
        let glow = listing(&list, "Cyber Glow");
        assert_eq!(glow.id(), "thepharaohart-obsidian-cyberglow");
        assert!(glow.has_mode(true) && glow.has_mode(false));
        assert!(!listing(&list, "Ayu").has_mode(true));
        assert!(glow.matches("cyber pharaoh") && !glow.matches("ayu"));
        let (cached, _) = store.cached().unwrap();
        assert_eq!(cached, list);
        assert!(!store.stale());
        // Offline: the cache is still there.
        assert!(store.refresh(&Fake::default()).is_err());
        assert!(store.cached().is_some());
    }

    #[test]
    fn repositories_and_screenshots_are_checked() {
        assert!(valid_repo("a/b.c-d_e"));
        for bad in ["a", "a/b/c", "../x", "a/..", "a/b c", "/b", "a/"] {
            assert!(!valid_repo(bad), "{bad}");
        }
        let mut l = Listing {
            name: "T".into(),
            author: String::new(),
            repo: "o/r".into(),
            screenshot: "shots/My Theme (dark).png".into(),
            modes: vec![],
            legacy: false,
        };
        assert_eq!(
            screenshot_url(&l),
            Some((
                "https://raw.githubusercontent.com/o/r/HEAD/shots/My%20Theme%20%28dark%29.png"
                    .into(),
                "image/png"
            ))
        );
        for bad in ["../x.png", "/x.png", "x.svg", "a?.png", ""] {
            l.screenshot = bad.into();
            assert!(screenshot_url(&l).is_none(), "{bad}");
        }
    }

    #[test]
    fn install_tries_the_release_then_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let list = parse_registry(REGISTRY.as_bytes()).unwrap();
        let glow = listing(&list, "Cyber Glow");
        let urls = theme_urls(&glow.repo);
        assert!(urls[0].contains("/releases/latest/download/theme.css"));
        let fake = Fake::default().with(
            &urls[1],
            ".theme-dark { --accent-h: 198; } .theme-light { --accent-h: 198; }",
        );
        let t = store.install(&glow, &fake).unwrap();
        assert_eq!(*fake.asked.borrow(), urls[..2].to_vec());
        assert_eq!(t.id, glow.id());
        assert!(t.dark && t.light);
        assert_eq!(store.installed(), vec![t.clone()]);
        let vars = load(dir.path(), None, &t.id).unwrap();
        assert_eq!(vars.dark[0], ("--accent-h".into(), "198".into()));
        // A legacy theme's obsidian.css is the last try.
        let ayu = listing(&list, "Ayu");
        let legacy = Fake::default().with(
            &theme_urls(&ayu.repo)[2],
            ":root { --background-primary: #fafafa }",
        );
        assert!(store.install(&ayu, &legacy).is_ok());
        // A stylesheet with nothing Monk can use is refused.
        let empty = Fake::default().with(&theme_urls(&ayu.repo)[0], ".workspace { color: red }");
        assert!(
            store
                .install(&ayu, &empty)
                .unwrap_err()
                .to_string()
                .contains("no colours")
        );
        assert!(store.install(&ayu, &Fake::default()).is_err());
        store.uninstall(&t.id).unwrap();
        assert!(load(dir.path(), None, &t.id).is_err());
        assert!(store.uninstall("../x").is_err());
        assert_eq!(store.installed().len(), 1);
    }

    #[test]
    fn screenshots_are_data_urls_fetched_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let glow = listing(&parse_registry(REGISTRY.as_bytes()).unwrap(), "Cyber Glow");
        let (url, _) = screenshot_url(&glow).unwrap();
        let fake = Fake::default().with(&url, "abc");
        assert_eq!(
            store.screenshot(&glow, &fake).unwrap(),
            "data:image/png;base64,YWJj"
        );
        assert_eq!(
            store.screenshot(&glow, &Fake::default()).unwrap(),
            "data:image/png;base64,YWJj"
        );
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"a"), "YQ==");
    }

    #[test]
    fn themes_in_the_vault_are_offered() {
        let vault = tempfile::tempdir().unwrap();
        let t = vault.path().join(".obsidian/themes/Minimal");
        fs::create_dir_all(&t).unwrap();
        fs::write(t.join("theme.css"), ".theme-dark { --accent-h: 10 }").unwrap();
        fs::write(
            t.join("manifest.json"),
            r#"{"name": "Minimal", "author": "kepano"}"#,
        )
        .unwrap();
        fs::create_dir_all(vault.path().join(".obsidian/themes/Empty")).unwrap();
        let found = vault_themes(vault.path());
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].id.as_str(), found[0].author.as_str()),
            ("vault:Minimal", "kepano")
        );
        let config = tempfile::tempdir().unwrap();
        assert!(load(config.path(), Some(vault.path()), "vault:Minimal").is_ok());
        assert!(load(config.path(), Some(vault.path()), "vault:../Minimal").is_err());
        assert!(load(config.path(), None, "vault:Minimal").is_err());
        assert!(load(config.path(), None, "marine").is_ok());
        assert_eq!(builtins()[0].id, "marine");
    }
}
