//! How the app looks, for every vault: the theme, light or dark, the
//! accent, the zoom, and the sidebars. Kept in `appearance.toml` in the
//! user's Monk config folder (`recent::config_dir`), not in a vault
//! (docs/adr/0025). A missing or unreadable file is the defaults.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::AppError;
use crate::theme::{self, Hsl, Mode};
use crate::themestore;

/// The file in the config folder.
pub const FILE: &str = "appearance.toml";

/// The zoom levels the keys step through, as in a browser.
pub const ZOOM_STEPS: &[f64] = &[0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// Accent colours offered besides the theme's own: name and `#rrggbb`.
pub const ACCENTS: &[(&str, &str)] = &[
    ("Cyan", "#33a7d6"),
    ("Marine", "#145aa4"),
    ("Teal", "#14a38b"),
    ("Green", "#3aa655"),
    ("Amber", "#d99a06"),
    ("Coral", "#e5604d"),
    ("Rose", "#d6457f"),
    ("Violet", "#7a5cd6"),
];

/// One side of the window: shown or not, and how wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Side {
    /// Shown.
    pub open: bool,
    /// Width in CSS pixels.
    pub width: u32,
}

/// Which side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The file tree on the left.
    Sidebar,
    /// Backlinks, search and the agent on the right.
    Panel,
}

impl Which {
    /// Narrowest, widest and default width.
    pub fn bounds(self) -> (u32, u32, u32) {
        match self {
            Which::Sidebar => (180, 480, 248),
            Which::Panel => (220, 520, 300),
        }
    }

    /// `width` kept within the side's bounds.
    pub fn clamp(self, width: f64) -> u32 {
        let (min, max, default) = self.bounds();
        if !width.is_finite() {
            return default;
        }
        (width.round() as i64).clamp(i64::from(min), i64::from(max)) as u32
    }
}

impl Default for Side {
    fn default() -> Side {
        Side {
            open: true,
            width: Which::Sidebar.bounds().2,
        }
    }
}

/// The app-wide look.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// A built-in theme's id, an installed one's, or `vault:<folder>` for
    /// one in the vault's `.obsidian/themes/`.
    pub theme: String,
    /// Light, dark, or the system's.
    pub mode: Mode,
    /// `#rrggbb` to replace the theme's accent; empty keeps it.
    pub accent: String,
    /// The page zoom, 1.0 for none.
    pub zoom: f64,
    /// The file tree.
    pub sidebar: Side,
    /// The right panel.
    pub panel: Side,
}

impl Default for Appearance {
    fn default() -> Appearance {
        Appearance {
            theme: theme::DEFAULT_THEME.to_owned(),
            mode: Mode::System,
            accent: String::new(),
            zoom: 1.0,
            sidebar: Side::default(),
            panel: Side {
                open: true,
                width: Which::Panel.bounds().2,
            },
        }
    }
}

impl Appearance {
    /// The settings in config folder `dir`, made sane.
    pub fn load(dir: &Path) -> Appearance {
        let mut a: Appearance = fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        a.zoom = clamp_zoom(a.zoom);
        a.sidebar.width = Which::Sidebar.clamp(f64::from(a.sidebar.width));
        a.panel.width = Which::Panel.clamp(f64::from(a.panel.width));
        if a.theme.trim().is_empty() {
            a.theme = theme::DEFAULT_THEME.to_owned();
        }
        a
    }

    /// Write them to config folder `dir`, atomically.
    pub fn save(&self, dir: &Path) -> Result<(), AppError> {
        let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", dir.display()));
        fs::create_dir_all(dir).map_err(io)?;
        let text = toml::to_string_pretty(self).map_err(|e| AppError::Invalid(e.to_string()))?;
        let path = dir.join(FILE);
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(io)?;
        fs::rename(&tmp, &path).map_err(io)
    }

    /// The accent to use instead of the theme's, if one is set.
    pub fn accent_hsl(&self) -> Option<Hsl> {
        Hsl::from_hex(&self.accent)
    }

    /// The side's settings.
    pub fn side(&mut self, which: Which) -> &mut Side {
        match which {
            Which::Sidebar => &mut self.sidebar,
            Which::Panel => &mut self.panel,
        }
    }

    /// The page CSS for these settings: Monk's base layer, then the
    /// theme. A theme that cannot be read falls back to the default,
    /// and the second value says why.
    pub fn css(&self, dir: &Path, vault: Option<&Path>) -> (String, Option<String>) {
        let base = theme::base();
        let (theme, problem) = match themestore::load(dir, vault, &self.theme) {
            Ok(t) => (t, None),
            Err(e) => {
                let fallback = theme::builtin(theme::DEFAULT_THEME)
                    .map(|b| theme::extract(b.css).unwrap_or_default())
                    .unwrap_or_default();
                (fallback, Some(e.to_string()))
            }
        };
        let css = theme::compose(
            ":root",
            &[&base, &theme],
            self.mode,
            self.accent_hsl(),
            true,
        );
        (css, problem)
    }
}

fn clamp_zoom(z: f64) -> f64 {
    if z.is_finite() {
        z.clamp(ZOOM_STEPS[0], ZOOM_STEPS[ZOOM_STEPS.len() - 1])
    } else {
        1.0
    }
}

/// The next step up from `z`.
pub fn zoom_in(z: f64) -> f64 {
    ZOOM_STEPS
        .iter()
        .copied()
        .find(|s| *s > z + 0.001)
        .unwrap_or(ZOOM_STEPS[ZOOM_STEPS.len() - 1])
}

/// The next step down from `z`.
pub fn zoom_out(z: f64) -> f64 {
    ZOOM_STEPS
        .iter()
        .rev()
        .copied()
        .find(|s| *s < z - 0.001)
        .unwrap_or(ZOOM_STEPS[0])
}

/// `110%`.
pub fn zoom_label(z: f64) -> String {
    format!("{:.0}%", z * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_broken_files_are_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Appearance::load(dir.path()), Appearance::default());
        fs::write(dir.path().join(FILE), "theme = [ not toml").unwrap();
        assert_eq!(Appearance::load(dir.path()), Appearance::default());
        assert_eq!(Appearance::default().theme, "marine");
        assert_eq!(Appearance::default().mode, Mode::System);
    }

    #[test]
    fn settings_round_trip_and_are_made_sane() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Appearance {
            theme: "classic".into(),
            mode: Mode::Dark,
            accent: "#33a7d6".into(),
            zoom: 1.25,
            ..Appearance::default()
        };
        a.sidebar.open = false;
        a.save(dir.path()).unwrap();
        assert_eq!(Appearance::load(dir.path()), a);
        fs::write(
            dir.path().join(FILE),
            "zoom = 9.0\ntheme = \"\"\n[sidebar]\nwidth = 5\n[panel]\nwidth = 99999\n",
        )
        .unwrap();
        let b = Appearance::load(dir.path());
        assert_eq!(b.zoom, 2.0);
        assert_eq!(b.theme, "marine");
        assert_eq!(b.sidebar.width, 180);
        assert!(b.sidebar.open, "a key left out keeps its default");
        assert_eq!(b.panel.width, 520);
    }

    #[test]
    fn zoom_steps() {
        assert_eq!(zoom_in(1.0), 1.1);
        assert_eq!(zoom_out(1.0), 0.9);
        assert_eq!(zoom_in(2.0), 2.0);
        assert_eq!(zoom_out(0.5), 0.5);
        assert_eq!(zoom_in(1.05), 1.1, "between steps goes to the next");
        assert_eq!(zoom_out(1.05), 1.0);
        assert_eq!(zoom_label(1.1), "110%");
        assert_eq!(zoom_label(0.67), "67%");
    }

    #[test]
    fn widths_stay_in_bounds() {
        assert_eq!(Which::Sidebar.clamp(10.0), 180);
        assert_eq!(Which::Sidebar.clamp(300.4), 300);
        assert_eq!(Which::Panel.clamp(f64::NAN), 300);
        assert_eq!(Which::Panel.clamp(1e9), 520);
    }

    #[test]
    fn the_css_falls_back_to_the_default_theme() {
        let dir = tempfile::tempdir().unwrap();
        let a = Appearance {
            theme: "no-such-theme".into(),
            mode: Mode::Light,
            accent: "#d6457f".into(),
            ..Appearance::default()
        };
        let (css, problem) = a.css(dir.path(), None);
        assert!(problem.is_some());
        assert!(css.contains("--color-base-00: #f7fafd;"), "Marine, light");
        assert!(css.contains("--accent-h: 336;"), "{css}");
        let (dark, none) = Appearance {
            mode: Mode::Dark,
            ..Appearance::default()
        }
        .css(dir.path(), None);
        assert!(none.is_none());
        assert!(dark.contains("--color-base-00: #07111c;"));
    }
}
