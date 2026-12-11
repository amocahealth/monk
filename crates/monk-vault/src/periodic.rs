//! Daily, weekly and monthly notes: where they go and what they are named,
//! read from Obsidian's settings so both apps agree. Order of precedence:
//!
//! 1. the Periodic Notes plugin (`.obsidian/plugins/periodic-notes/data.json`),
//!    for each period it enables;
//! 2. the core Daily notes plugin (`.obsidian/daily-notes.json`), for days;
//! 3. Monk's config: `[app] daily_folder`, `[periodic]` and templates named
//!    `Daily.md`, `Weekly.md` and `Monthly.md` in `[app] templates`.

use std::fs;
use std::path::Path;

use chrono::{Datelike, Duration, NaiveDate};
use monk_core::{Config, DayRef, Note, PropType};
use serde::Serialize;
use serde_json::Value;

use crate::template;

/// The core Daily notes plugin's settings, relative to the vault root.
pub const DAILY_NOTES_JSON: &str = ".obsidian/daily-notes.json";
/// The Periodic Notes plugin's settings, relative to the vault root.
pub const PERIODIC_NOTES_JSON: &str = ".obsidian/plugins/periodic-notes/data.json";

/// The span a periodic note covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    /// A daily note.
    Day,
    /// A weekly note.
    Week,
    /// A monthly note.
    Month,
}

impl Period {
    fn key(self) -> &'static str {
        match self {
            Period::Day => "daily",
            Period::Week => "weekly",
            Period::Month => "monthly",
        }
    }
}

/// Where one period's notes go.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PeriodSettings {
    /// Vault-relative, `/`-separated; empty for the root.
    pub folder: String,
    /// moment.js format of the file name (may hold `/` for subfolders).
    pub format: String,
    /// Vault-relative path of the template, with `.md`.
    pub template: Option<String>,
    /// Which settings file said so (or `config`).
    pub source: &'static str,
}

/// Where each period's notes go.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Periodic {
    /// Daily notes.
    pub day: PeriodSettings,
    /// Weekly notes.
    pub week: PeriodSettings,
    /// Monthly notes.
    pub month: PeriodSettings,
}

impl Default for Periodic {
    fn default() -> Self {
        Periodic::from_config(&Config::default())
    }
}

fn slash(p: &Path) -> String {
    p.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// A template path as Obsidian writes it (`Templates/Daily`), with `.md`.
fn template_path(t: &str) -> Option<String> {
    let t = t.trim().trim_start_matches('/');
    if t.is_empty() {
        return None;
    }
    Some(if t.to_ascii_lowercase().ends_with(".md") {
        t.to_owned()
    } else {
        format!("{t}.md")
    })
}

/// A moment format without its `[literal]` parts.
fn without_literals(fmt: &str) -> String {
    let mut out = String::new();
    let mut in_literal = false;
    for c in fmt.chars() {
        match c {
            '[' => in_literal = true,
            ']' => in_literal = false,
            c if !in_literal => out.push(c),
            _ => {}
        }
    }
    out
}

fn folder(s: &str) -> String {
    s.trim().trim_matches('/').to_owned()
}

impl Periodic {
    /// Monk's own settings only.
    pub fn from_config(config: &Config) -> Periodic {
        let daily = slash(&config.app.daily_folder);
        let templates = slash(&config.app.templates);
        let p = &config.periodic;
        let or_daily = |f: &Path| {
            let f = slash(f);
            if f.is_empty() { daily.clone() } else { f }
        };
        let make = |folder: String, format: &str, name: &str| PeriodSettings {
            folder,
            format: format.to_owned(),
            template: Some(if templates.is_empty() {
                format!("{name}.md")
            } else {
                format!("{templates}/{name}.md")
            }),
            source: "config",
        };
        Periodic {
            day: make(daily.clone(), &p.daily_format, "Daily"),
            week: make(or_daily(&p.weekly_folder), &p.weekly_format, "Weekly"),
            month: make(or_daily(&p.monthly_folder), &p.monthly_format, "Monthly"),
        }
    }

    /// The vault's settings, Obsidian's first (see the module docs).
    pub fn load(root: &Path, config: &Config) -> Periodic {
        let mut out = Periodic::from_config(config);
        let read = |rel: &str| -> Option<Value> {
            serde_json::from_str(&fs::read_to_string(root.join(rel)).ok()?).ok()
        };
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        if let Some(v) = read(DAILY_NOTES_JSON) {
            let format = text(&v, "format");
            out.day = PeriodSettings {
                folder: folder(&text(&v, "folder")),
                format: if format.is_empty() {
                    "YYYY-MM-DD".into()
                } else {
                    format
                },
                template: template_path(&text(&v, "template")),
                source: DAILY_NOTES_JSON,
            };
        }
        if let Some(v) = read(PERIODIC_NOTES_JSON) {
            for period in [Period::Day, Period::Week, Period::Month] {
                let Some(p) = v.get(period.key()) else {
                    continue;
                };
                if p.get("enabled").and_then(Value::as_bool) != Some(true) {
                    continue;
                }
                let format = text(p, "format");
                let default = match period {
                    Period::Day => "YYYY-MM-DD",
                    Period::Week => "gggg-[W]ww",
                    Period::Month => "YYYY-MM",
                };
                *out.get_mut(period) = PeriodSettings {
                    folder: folder(&text(p, "folder")),
                    format: if format.is_empty() {
                        default.into()
                    } else {
                        format
                    },
                    template: template_path(&text(p, "template")),
                    source: PERIODIC_NOTES_JSON,
                };
            }
        }
        out
    }

    /// The settings for `period`.
    pub fn get(&self, period: Period) -> &PeriodSettings {
        match period {
            Period::Day => &self.day,
            Period::Week => &self.week,
            Period::Month => &self.month,
        }
    }

    fn get_mut(&mut self, period: Period) -> &mut PeriodSettings {
        match period {
            Period::Day => &mut self.day,
            Period::Week => &mut self.week,
            Period::Month => &mut self.month,
        }
    }

    /// The note for the period holding `day`: its path, and the day the
    /// period starts on (what `{{date}}` means in its template).
    pub fn note_for(&self, period: Period, day: NaiveDate) -> (String, NaiveDate) {
        let s = self.get(period);
        let start = match period {
            Period::Day => day,
            // ISO week tokens start weeks on Monday, the others on Sunday.
            Period::Week if without_literals(&s.format).contains(['G', 'W', 'E']) => {
                day - Duration::days(i64::from(day.weekday().num_days_from_monday()))
            }
            Period::Week => day - Duration::days(i64::from(day.weekday().num_days_from_sunday())),
            Period::Month => day.with_day(1).unwrap_or(day),
        };
        let name = template::format(start, None, &s.format);
        let path = if s.folder.is_empty() {
            format!("{name}.md")
        } else {
            format!("{}/{name}.md", s.folder)
        };
        (path, start)
    }

    /// The day of a daily note at `path`, if it is one.
    pub fn daily_day(&self, path: &str) -> Option<NaiveDate> {
        let rest = path.strip_suffix(".md")?;
        let rest = if self.day.folder.is_empty() {
            rest
        } else {
            rest.strip_prefix(&self.day.folder)?.strip_prefix('/')?
        };
        template::parse(rest, &self.day.format)
    }

    /// The day a link target names: a daily note's name (or path), else a
    /// plain `YYYY-MM-DD`.
    fn linked_day(&self, target: &str) -> Option<NaiveDate> {
        let target = target.split('#').next().unwrap_or(target).trim();
        let target = target.strip_suffix(".md").unwrap_or(target);
        let in_folder = |t: &str| self.daily_day(&format!("{t}.md"));
        let name = target.rsplit('/').next().unwrap_or(target);
        in_folder(target)
            .or_else(|| template::parse(name, &self.day.format))
            .or_else(|| template::parse(target, &self.day.format))
            .or_else(|| NaiveDate::parse_from_str(name, "%Y-%m-%d").ok())
    }

    /// Fill in `note.days`: the note's own day if it is a daily note, the
    /// days of its date properties, and the days its links name.
    pub fn apply(&self, note: &mut Note) {
        let mut days = Vec::new();
        let iso = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
        if let Some(d) = self.daily_day(&note.path) {
            days.push(DayRef {
                day: iso(d),
                via: "daily".into(),
            });
        }
        for p in &note.props {
            if matches!(p.ty, PropType::Date | PropType::Datetime)
                && let Some(d) = p
                    .value
                    .as_str()
                    .and_then(|s| s.get(..10))
                    .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            {
                days.push(DayRef {
                    day: iso(d),
                    via: p.key.clone(),
                });
            }
        }
        for l in &note.links {
            if let Some(d) = self.linked_day(&l.target) {
                days.push(DayRef {
                    day: iso(d),
                    via: l.via.clone().unwrap_or_else(|| "link".into()),
                });
            }
        }
        days.sort();
        days.dedup();
        note.days = days;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, dd: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, dd).unwrap()
    }

    #[test]
    fn obsidian_settings_win() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let p = Periodic::load(root, &Config::default());
        assert_eq!(
            p.note_for(Period::Day, d(2026, 12, 9)).0,
            "Daily/2026-12-09.md"
        );
        assert_eq!(p.day.template.as_deref(), Some("Templates/Daily.md"));
        // Weeks start on Sunday with the default (locale) week format.
        assert_eq!(
            p.note_for(Period::Week, d(2026, 12, 9)),
            ("Daily/2026-W50.md".to_owned(), d(2026, 12, 6))
        );
        assert_eq!(
            p.note_for(Period::Month, d(2026, 12, 9)),
            ("Daily/2026-12.md".to_owned(), d(2026, 12, 1))
        );

        fs::create_dir_all(root.join(".obsidian/plugins/periodic-notes")).unwrap();
        fs::write(
            root.join(DAILY_NOTES_JSON),
            r#"{"folder": "Journal/", "format": "DD.MM.YYYY", "template": "Templates/Day"}"#,
        )
        .unwrap();
        let p = Periodic::load(root, &Config::default());
        assert_eq!(p.day.source, DAILY_NOTES_JSON);
        assert_eq!(
            p.note_for(Period::Day, d(2026, 12, 9)).0,
            "Journal/09.12.2026.md"
        );
        assert_eq!(p.day.template.as_deref(), Some("Templates/Day.md"));
        assert_eq!(p.daily_day("Journal/09.12.2026.md"), Some(d(2026, 12, 9)));
        assert_eq!(p.daily_day("Journal/notes.md"), None);
        assert_eq!(p.daily_day("Other/09.12.2026.md"), None);

        fs::write(
            root.join(PERIODIC_NOTES_JSON),
            r#"{"daily": {"enabled": false, "format": "YYYY"},
                "weekly": {"enabled": true, "folder": "Weeks", "format": "GGGG-[W]WW", "template": ""},
                "monthly": {"enabled": true, "folder": "", "format": ""}}"#,
        )
        .unwrap();
        let p = Periodic::load(root, &Config::default());
        assert_eq!(
            p.day.source, DAILY_NOTES_JSON,
            "a disabled period is left alone"
        );
        // An ISO week starts on Monday: 2027-01-01 is in 2026-W53.
        assert_eq!(
            p.note_for(Period::Week, d(2027, 1, 1)),
            ("Weeks/2026-W53.md".to_owned(), d(2026, 12, 28))
        );
        assert_eq!(p.week.template, None);
        assert_eq!(p.note_for(Period::Month, d(2026, 12, 9)).0, "2026-12.md");
    }

    #[test]
    fn days_from_daily_notes_properties_and_links() {
        let p = Periodic::default();
        let mut note = crate::parse_note(
            Path::new("Daily/2026-12-07.md"),
            "---\nfinished: 2026-12-03\nnext: \"[[2026-12-08]]\"\n---\nSee [[2026-12-06]], [[Daily/2026-12-07#Plans]] and [[Dune]].",
        );
        crate::Schema::default().apply(&mut note);
        p.apply(&mut note);
        let got: Vec<_> = note
            .days
            .iter()
            .map(|d| (d.day.as_str(), d.via.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("2026-12-03", "finished"),
                ("2026-12-06", "link"),
                ("2026-12-07", "daily"),
                ("2026-12-07", "link"),
                ("2026-12-08", "next"),
            ]
        );
    }
}
