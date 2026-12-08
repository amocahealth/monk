//! Note templates: `{{title}}`, `{{date}}`, `{{time}}` and
//! `{{date:FORMAT}}` / `{{time:FORMAT}}` with Obsidian's (moment.js)
//! tokens: `YYYY YY MMMM MMM MM M DD D dddd ddd HH H mm ss`.

use chrono::{DateTime, Local};

pub fn render(template: &str, title: &str, now: &DateTime<Local>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let Some(len) = rest[start..].find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = rest[start + 2..start + len].trim();
        let (name, fmt) = match inner.split_once(':') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (inner, None),
        };
        match (name, fmt) {
            ("title", _) => out.push_str(title),
            ("date", f) => out.push_str(&format(now, f.unwrap_or("YYYY-MM-DD"))),
            ("time", f) => out.push_str(&format(now, f.unwrap_or("HH:mm"))),
            // Unknown placeholders stay as written.
            _ => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

/// Format with moment.js tokens; text in `[brackets]` is literal.
fn format(now: &DateTime<Local>, fmt: &str) -> String {
    const TOKENS: &[(&str, &str)] = &[
        ("YYYY", "%Y"),
        ("YY", "%y"),
        ("MMMM", "%B"),
        ("MMM", "%b"),
        ("MM", "%m"),
        ("M", "%-m"),
        ("DD", "%d"),
        ("D", "%-d"),
        ("dddd", "%A"),
        ("ddd", "%a"),
        ("HH", "%H"),
        ("H", "%-H"),
        ("mm", "%M"),
        ("ss", "%S"),
    ];
    let mut strf = String::new();
    let mut s = fmt;
    'outer: while !s.is_empty() {
        if let Some(lit) = s.strip_prefix('[')
            && let Some(end) = lit.find(']')
        {
            strf.push_str(&lit[..end].replace('%', "%%"));
            s = &lit[end + 1..];
            continue;
        }
        for (tok, rep) in TOKENS {
            if let Some(after) = s.strip_prefix(tok) {
                strf.push_str(rep);
                s = after;
                continue 'outer;
            }
        }
        let c = s.chars().next().unwrap();
        if c == '%' {
            strf.push_str("%%");
        } else {
            strf.push(c);
        }
        s = &s[c.len_utf8()..];
    }
    now.format(&strf).to_string()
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
}
