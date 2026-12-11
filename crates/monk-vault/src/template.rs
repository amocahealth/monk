//! Note templates, as Obsidian's Templates, Daily notes and Periodic Notes
//! fill them:
//!
//! - `{{title}}`: the new note's name
//! - `{{date}}` and `{{time}}`, or `{{date:FORMAT}}` and `{{time:FORMAT}}`
//!   with moment.js tokens (see [`format()`])
//! - `{{type}}`: the note's type, for a note made from a type
//! - `{{prompt:Question}}`: a value asked for when the note is made
//!   ([`prompts`] lists them)
//! - `{{sunday:FORMAT}}` … `{{saturday:FORMAT}}`: that day of the note's
//!   week (weeks start on Sunday, as in Periodic Notes)
//! - any other `{{name}}` given in [`Fill::vars`]
//!
//! Anything else stays as written.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, Weekday};

/// What a template is filled with besides the time.
#[derive(Debug, Clone, Default)]
pub struct Fill<'a> {
    /// The new note's name, for `{{title}}`.
    pub title: &'a str,
    /// The note's type, for `{{type}}`.
    pub note_type: Option<&'a str>,
    /// Answers to `{{prompt:Question}}` (keyed by the question) and values
    /// of other `{{name}}` placeholders.
    pub vars: BTreeMap<String, String>,
}

/// Fill `template` for a note named `title` made at `now`.
pub fn render(template: &str, title: &str, now: &DateTime<Local>) -> String {
    render_with(
        template,
        &Fill {
            title,
            ..Fill::default()
        },
        now,
    )
}

const WEEKDAYS: [(&str, Weekday); 7] = [
    ("sunday", Weekday::Sun),
    ("monday", Weekday::Mon),
    ("tuesday", Weekday::Tue),
    ("wednesday", Weekday::Wed),
    ("thursday", Weekday::Thu),
    ("friday", Weekday::Fri),
    ("saturday", Weekday::Sat),
];

/// Fill `template`; see the module docs for the placeholders.
pub fn render_with(template: &str, fill: &Fill<'_>, now: &DateTime<Local>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let Some(len) = rest[start..].find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let whole = &rest[start..start + len + 2];
        let inner = rest[start + 2..start + len].trim();
        let (name, arg) = match inner.split_once(':') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner, None),
        };
        let day = now.date_naive();
        match (name, arg) {
            ("title", _) => out.push_str(fill.title),
            ("date", f) => out.push_str(&format(day, Some(now), f.unwrap_or("YYYY-MM-DD"))),
            ("time", f) => out.push_str(&format(day, Some(now), f.unwrap_or("HH:mm"))),
            ("type", None) => out.push_str(fill.note_type.unwrap_or_default()),
            ("prompt", Some(q)) => out.push_str(fill.vars.get(q).map_or("", String::as_str)),
            (n, f) if WEEKDAYS.iter().any(|(w, _)| *w == n.to_ascii_lowercase()) => {
                let wd = WEEKDAYS
                    .iter()
                    .find(|(w, _)| *w == n.to_ascii_lowercase())
                    .map(|(_, d)| *d)
                    .unwrap_or(Weekday::Sun);
                let sunday = day - Duration::days(i64::from(day.weekday().num_days_from_sunday()));
                let that = sunday + Duration::days(i64::from(wd.num_days_from_sunday()));
                out.push_str(&format(that, None, f.unwrap_or("YYYY-MM-DD")));
            }
            (n, None) if fill.vars.contains_key(n) => out.push_str(&fill.vars[n]),
            // Unknown placeholders stay as written.
            _ => out.push_str(whole),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

/// The questions of a template's `{{prompt:Question}}` placeholders, each
/// once, in order.
pub fn prompts(template: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start..].find("}}") else {
            break;
        };
        let inner = rest[start + 2..start + len].trim();
        if let Some((name, q)) = inner.split_once(':')
            && name.trim() == "prompt"
            && !out.iter().any(|o| o == q.trim())
        {
            out.push(q.trim().to_owned());
        }
        rest = &rest[start + len + 2..];
    }
    out
}

/// moment.js tokens Monk understands, longest first. `[text]` is literal.
const TOKENS: &[&str] = &[
    "YYYY", "GGGG", "gggg", "MMMM", "dddd", "DDDD", "MMM", "ddd", "DDD", "YY", "GG", "gg", "MM",
    "Do", "DD", "dd", "WW", "ww", "HH", "hh", "mm", "ss", "M", "D", "d", "E", "e", "W", "w", "Q",
    "H", "h", "A", "a",
];

/// Format `day` (and the time of `at`, if given) with moment.js tokens:
/// years `YYYY YY`, ISO week-years and weeks `GGGG GG WW W`, locale (Sunday
/// first) week-years and weeks `gggg gg ww w`, quarter `Q`, months
/// `MMMM MMM MM M`, days `DDDD DDD` (of the year) `DD D Do`, weekdays
/// `dddd ddd dd d E e`, time `HH H hh h mm ss A a`.
pub fn format(day: NaiveDate, at: Option<&DateTime<Local>>, fmt: &str) -> String {
    use chrono::Timelike;
    let (h, m, s) = at.map_or((0, 0, 0), |t| (t.hour(), t.minute(), t.second()));
    let mut out = String::new();
    let mut rest = fmt;
    'outer: while !rest.is_empty() {
        if let Some(lit) = rest.strip_prefix('[')
            && let Some(end) = lit.find(']')
        {
            out.push_str(&lit[..end]);
            rest = &lit[end + 1..];
            continue;
        }
        for tok in TOKENS {
            if let Some(after) = rest.strip_prefix(tok) {
                out.push_str(&token(day, (h, m, s), tok));
                rest = after;
                continue 'outer;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn token(day: NaiveDate, (h, m, s): (u32, u32, u32), tok: &str) -> String {
    let (gy, gw) = locale_week(day);
    let iso = day.iso_week();
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    match tok {
        "YYYY" => format!("{:04}", day.year()),
        "YY" => format!("{:02}", day.year().rem_euclid(100)),
        "GGGG" => format!("{:04}", iso.year()),
        "GG" => format!("{:02}", iso.year().rem_euclid(100)),
        "WW" => format!("{:02}", iso.week()),
        "W" => iso.week().to_string(),
        "gggg" => format!("{gy:04}"),
        "gg" => format!("{:02}", gy.rem_euclid(100)),
        "ww" => format!("{gw:02}"),
        "w" => gw.to_string(),
        "Q" => (day.month0() / 3 + 1).to_string(),
        "MMMM" => day.format("%B").to_string(),
        "MMM" => day.format("%b").to_string(),
        "MM" => format!("{:02}", day.month()),
        "M" => day.month().to_string(),
        "DDDD" => format!("{:03}", day.ordinal()),
        "DDD" => day.ordinal().to_string(),
        "DD" => format!("{:02}", day.day()),
        "D" => day.day().to_string(),
        "Do" => {
            let d = day.day();
            let suffix = match (d % 10, d % 100) {
                (_, 11..=13) => "th",
                (1, _) => "st",
                (2, _) => "nd",
                (3, _) => "rd",
                _ => "th",
            };
            format!("{d}{suffix}")
        }
        "dddd" => day.format("%A").to_string(),
        "ddd" => day.format("%a").to_string(),
        "dd" => day.format("%a").to_string()[..2].to_owned(),
        "d" | "e" => day.weekday().num_days_from_sunday().to_string(),
        "E" => day.weekday().number_from_monday().to_string(),
        "HH" => format!("{h:02}"),
        "H" => h.to_string(),
        "hh" => format!("{h12:02}"),
        "h" => h12.to_string(),
        "mm" => format!("{m:02}"),
        "ss" => format!("{s:02}"),
        "A" => if h < 12 { "AM" } else { "PM" }.into(),
        "a" => if h < 12 { "am" } else { "pm" }.into(),
        _ => tok.into(),
    }
}

/// moment's default (`en`) locale week: weeks start on Sunday, and week 1
/// is the week holding January 1st. Returns the week-year and the week.
pub fn locale_week(day: NaiveDate) -> (i32, u32) {
    let start = |d: NaiveDate| d - Duration::days(i64::from(d.weekday().num_days_from_sunday()));
    let sunday = start(day);
    let year = (sunday + Duration::days(6)).year();
    let first = start(NaiveDate::from_ymd_opt(year, 1, 1).unwrap_or(day));
    (year, ((sunday - first).num_days() / 7 + 1) as u32)
}

/// Read `text` as a date written in moment format `fmt` (the reverse of
/// [`format()`], for the day-level tokens: `YYYY`, `YY`, `MM`, `M`, `DD`,
/// `D`, `Do`, `MMMM`, `MMM`, `dddd`, `ddd`, `DDDD`). `None` when it does
/// not match or the format names no full day.
pub fn parse(text: &str, fmt: &str) -> Option<NaiveDate> {
    let (mut y, mut mo, mut d, mut doy) = (None, None, None, None);
    let mut rest = text;
    let mut f = fmt;
    let digits = |s: &str, max: usize| -> Option<(u32, usize)> {
        let n = s.chars().take(max).take_while(char::is_ascii_digit).count();
        if n == 0 {
            return None;
        }
        s[..n].parse().ok().map(|v| (v, n))
    };
    let month_name = |s: &str, short: bool| -> Option<(u32, usize)> {
        (1..=12).find_map(|m| {
            let name = NaiveDate::from_ymd_opt(2000, m, 1)?
                .format(if short { "%b" } else { "%B" })
                .to_string();
            s.get(..name.len())
                .filter(|p| p.eq_ignore_ascii_case(&name))
                .map(|_| (m, name.len()))
        })
    };
    'outer: while !f.is_empty() {
        if let Some(lit) = f.strip_prefix('[')
            && let Some(end) = lit.find(']')
        {
            rest = rest.strip_prefix(&lit[..end])?;
            f = &lit[end + 1..];
            continue;
        }
        for tok in TOKENS {
            if let Some(after) = f.strip_prefix(tok) {
                let (v, n) = match *tok {
                    "YYYY" => digits(rest, 4).filter(|(_, n)| *n == 4)?,
                    "YY" => digits(rest, 2).map(|(v, n)| (v + 2000, n))?,
                    "MM" | "DD" => digits(rest, 2)?,
                    "M" | "D" => digits(rest, 2)?,
                    "DDDD" => digits(rest, 3)?,
                    "Do" => {
                        let (v, n) = digits(rest, 2)?;
                        (v, n + 2)
                    }
                    "MMMM" => month_name(rest, false)?,
                    "MMM" => month_name(rest, true)?,
                    "dddd" | "ddd" => {
                        let n = rest.chars().take_while(char::is_ascii_alphabetic).count();
                        (0, n)
                    }
                    _ => return None,
                };
                match *tok {
                    "YYYY" | "YY" => y = Some(v as i32),
                    "MM" | "M" | "MMMM" | "MMM" => mo = Some(v),
                    "DD" | "D" | "Do" => d = Some(v),
                    "DDDD" => doy = Some(v),
                    _ => {}
                }
                rest = rest.get(n..)?;
                f = after;
                continue 'outer;
            }
        }
        let c = f.chars().next()?;
        rest = rest.strip_prefix(c)?;
        f = &f[c.len_utf8()..];
    }
    if !rest.is_empty() {
        return None;
    }
    match (y?, mo, d, doy) {
        (y, Some(m), Some(d), _) => NaiveDate::from_ymd_opt(y, m, d),
        (y, None, None, Some(o)) => NaiveDate::from_yo_opt(y, o),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn fills_placeholders() {
        let now = Local.with_ymd_and_hms(2026, 12, 7, 9, 5, 0).unwrap();
        assert_eq!(
            render(
                "# {{title}}\nCreated {{date}} {{time}} ({{date:dddd, D MMMM YYYY}}) [[{{date:YYYY-[W]MM}}]] {{other}} {{",
                "Plan",
                &now
            ),
            "# Plan\nCreated 2026-12-07 09:05 (Monday, 7 December 2026) [[2026-W12]] {{other}} {{"
        );
    }

    #[test]
    fn types_prompts_vars_and_weekdays() {
        let now = Local.with_ymd_and_hms(2026, 12, 9, 14, 30, 0).unwrap();
        let t = "type: {{type}}\nby: {{prompt:Who wrote it?}} / {{ prompt : Who wrote it? }}\n{{mood}} {{prompt:Rating}}|\n{{monday:ddd D}} to {{sunday}}..{{saturday:MM-DD}}";
        assert_eq!(prompts(t), ["Who wrote it?", "Rating"]);
        let fill = Fill {
            title: "Dune",
            note_type: Some("Book"),
            vars: [
                ("Who wrote it?".to_owned(), "Frank Herbert".to_owned()),
                ("mood".to_owned(), "calm".to_owned()),
            ]
            .into(),
        };
        assert_eq!(
            render_with(t, &fill, &now),
            "type: Book\nby: Frank Herbert / Frank Herbert\ncalm |\nMon 7 to 2026-12-06..12-12"
        );
    }

    #[test]
    fn moment_tokens() {
        let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
        let at = Local.with_ymd_and_hms(2026, 12, 7, 0, 5, 9).unwrap();
        assert_eq!(
            format(d(2026, 12, 7), Some(&at), "Q DDDD Do E e dd hh:mm:ss A"),
            "4 341 7th 1 1 Mo 12:05:09 AM"
        );
        // ISO weeks start on Monday; 2027-01-01 is a Friday in 2026-W53.
        assert_eq!(format(d(2027, 1, 1), None, "GGGG-[W]WW"), "2026-W53");
        // Locale weeks start on Sunday; the week of January 1st is week 1.
        assert_eq!(format(d(2027, 1, 1), None, "gggg-[W]ww"), "2027-W01");
        assert_eq!(format(d(2026, 12, 27), None, "gggg-[W]ww"), "2027-W01");
        assert_eq!(format(d(2026, 12, 26), None, "gggg-[W]ww"), "2026-W52");
        assert_eq!(format(d(2026, 1, 4), None, "gggg-[W]w"), "2026-W2");
        assert_eq!(format(d(2026, 11, 22), None, "Do"), "22nd");
        assert_eq!(format(d(2026, 11, 13), None, "Do [of] MMM"), "13th of Nov");
    }

    #[test]
    fn parses_what_it_formats() {
        let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
        for fmt in [
            "YYYY-MM-DD",
            "DD.MM.YYYY",
            "YYYY/MM/[Daily] D",
            "dddd, MMMM Do YYYY",
            "YYYYMMDD",
            "YY-M-D",
            "YYYY-DDDD",
        ] {
            for day in [d(2026, 1, 5), d(2026, 12, 31), d(2024, 2, 29)] {
                let text = format(day, None, fmt);
                assert_eq!(parse(&text, fmt), Some(day), "{fmt}: {text}");
            }
        }
        assert_eq!(parse("2026-12-07 notes", "YYYY-MM-DD"), None);
        assert_eq!(parse("2026-13-07", "YYYY-MM-DD"), None);
        assert_eq!(parse("2026-12", "YYYY-MM"), None);
    }
}
