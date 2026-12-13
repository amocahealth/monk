//! Change one frontmatter property in a note's text, leaving every other
//! line exactly as it was (comments, key order, quoting, line endings).

use serde_json::Value;

/// Set `key` to `value` in the note's frontmatter, creating the block or the
/// key if needed. `Value::Null` leaves the key with an empty value (`key:`),
/// which Obsidian shows as an empty property. Lists are written in block
/// style, as Obsidian writes them.
pub fn set_property(text: &str, key: &str, value: &Value) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let rendered = render(key, value, nl);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();

    let Some(close) = frontmatter_end(&lines) else {
        return format!("---{nl}{rendered}---{nl}{text}");
    };
    // Lines 1..close are the frontmatter body.
    let found = (1..close).find(|&i| key_of(lines[i]).is_some_and(|k| k == key));
    let mut out = String::with_capacity(text.len() + rendered.len());
    match found {
        Some(start) => {
            let mut end = start + 1;
            while end < close && is_continuation(lines[end]) {
                end += 1;
            }
            lines[..start].iter().for_each(|l| out.push_str(l));
            out.push_str(&rendered);
            lines[end..].iter().for_each(|l| out.push_str(l));
        }
        None => {
            lines[..close].iter().for_each(|l| out.push_str(l));
            // The last frontmatter line may lack a newline only if the file
            // ends there, which `frontmatter_end` rules out.
            out.push_str(&rendered);
            lines[close..].iter().for_each(|l| out.push_str(l));
        }
    }
    out
}

/// Replace the note's body (everything after the frontmatter) with `body`,
/// keeping the frontmatter and the blank lines after it exactly as they
/// are. The file ends with one line break.
pub fn replace_body(text: &str, body: &str) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let keep = match crate::parse::frontmatter_block(text) {
        Some((_, old_body)) => {
            // The body is a slice of `text`: keep everything before it.
            let at = old_body.as_ptr() as usize - text.as_ptr() as usize;
            &text[..at]
        }
        None => "",
    };
    let body = body.trim_end_matches(['\r', '\n']);
    let mut out = String::with_capacity(keep.len() + body.len() + 2);
    out.push_str(keep);
    out.push_str(body);
    out.push_str(nl);
    out
}

/// Remove `key` (and its continuation lines) from the frontmatter.
pub fn remove_property(text: &str, key: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(close) = frontmatter_end(&lines) else {
        return text.to_owned();
    };
    let Some(start) = (1..close).find(|&i| key_of(lines[i]).is_some_and(|k| k == key)) else {
        return text.to_owned();
    };
    let mut end = start + 1;
    while end < close && is_continuation(lines[end]) {
        end += 1;
    }
    let mut out = String::with_capacity(text.len());
    lines[..start].iter().for_each(|l| out.push_str(l));
    lines[end..].iter().for_each(|l| out.push_str(l));
    out
}

/// Index of the closing `---` line, if the text opens with frontmatter.
fn frontmatter_end(lines: &[&str]) -> Option<usize> {
    let bare = |l: &str| l.trim_end_matches(['\n', '\r']).to_owned();
    if bare(lines.first()?) != "---" {
        return None;
    }
    (1..lines.len()).find(|&i| {
        let l = bare(lines[i]);
        (l == "---" || l == "...") && lines[i].ends_with('\n')
            || (l == "---" && i == lines.len() - 1)
    })
}

/// The key of a top-level `key: value` line.
fn key_of(line: &str) -> Option<String> {
    if line.starts_with([' ', '\t', '#', '-']) {
        return None;
    }
    let line = line.trim_end_matches(['\n', '\r']);
    let (key, _) = if let Some(rest) = line.strip_prefix('"') {
        let end = rest.find('"')?;
        return rest[end + 1..]
            .trim_start()
            .starts_with(':')
            .then(|| rest[..end].to_owned());
    } else if let Some(rest) = line.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return rest[end + 1..]
            .trim_start()
            .starts_with(':')
            .then(|| rest[..end].to_owned());
    } else {
        line.split_once(':')?
    };
    Some(key.trim_end().to_owned())
}

/// A line that belongs to the value above it: indented, or a block list
/// item at column 0 (`tags:\n- a`).
fn is_continuation(line: &str) -> bool {
    let bare = line.trim_end_matches(['\n', '\r']);
    !bare.is_empty() && (line.starts_with([' ', '\t']) || bare == "-" || bare.starts_with("- "))
}

fn render(key: &str, value: &Value, nl: &str) -> String {
    let key = if plain_ok(key) {
        key.to_owned()
    } else {
        quote(key)
    };
    match value {
        Value::Null => format!("{key}:{nl}"),
        Value::Array(items) if items.is_empty() => format!("{key}: []{nl}"),
        Value::Array(items) => {
            let mut s = format!("{key}:{nl}");
            for item in items {
                s.push_str(&format!("  - {}{nl}", scalar(item)));
            }
            s
        }
        v => format!("{key}: {}{nl}", scalar(v)),
    }
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) if plain_ok(s) => s.clone(),
        Value::String(s) => quote(s),
        // Flow-style JSON is valid YAML.
        other => other.to_string(),
    }
}

/// Whether a string can be written unquoted and still read back as the same
/// string.
fn plain_ok(s: &str) -> bool {
    const RESERVED: &[&str] = &[
        "true", "false", "yes", "no", "on", "off", "null", "~", "y", "n",
    ];
    !s.is_empty()
        && s.trim() == s
        && !s.starts_with([
            '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%',
            '@', '`',
        ])
        && !s.contains(": ")
        && !s.contains(" #")
        && !s.ends_with(':')
        && !s.contains(['\n', '\r', '\t'])
        && !RESERVED.contains(&s.to_lowercase().as_str())
        && s.parse::<f64>().is_err()
        && !s.starts_with("0x")
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;
    use crate::parse_note;

    fn fm(text: &str) -> Value {
        parse_note(Path::new("x.md"), text).frontmatter
    }

    #[test]
    fn a_new_body_keeps_the_frontmatter() {
        let text = "---\ntitle: Dune\n---\n\nOld body\n";
        assert_eq!(
            replace_body(text, "New body"),
            "---\ntitle: Dune\n---\n\nNew body\n"
        );
        assert_eq!(replace_body("Just text\n", "Other\n\n"), "Other\n");
        assert_eq!(
            replace_body("---\r\na: 1\r\n---\r\nx\r\n", "y"),
            "---\r\na: 1\r\n---\r\ny\r\n"
        );
        assert_eq!(replace_body("---\na: 1\n---\n", "y"), "---\na: 1\n---\ny\n");
    }

    #[test]
    fn replaces_only_the_key() {
        let text = "---\n# reading list\ntitle: Dune\nstatus: todo   # comment\ntags:\n- book\n- sf\nrating: 3\n---\nBody\n";
        let out = set_property(text, "status", &json!("done"));
        assert_eq!(
            out,
            "---\n# reading list\ntitle: Dune\nstatus: done\ntags:\n- book\n- sf\nrating: 3\n---\nBody\n"
        );
        let out = set_property(&out, "tags", &json!(["book", "classic"]));
        assert_eq!(
            out,
            "---\n# reading list\ntitle: Dune\nstatus: done\ntags:\n  - book\n  - classic\nrating: 3\n---\nBody\n"
        );
        assert_eq!(fm(&out)["tags"], json!(["book", "classic"]));
    }

    #[test]
    fn adds_keys_and_blocks() {
        assert_eq!(
            set_property("Body", "due", &json!("2026-12-07")),
            "---\ndue: 2026-12-07\n---\nBody"
        );
        assert_eq!(
            set_property("---\na: 1\n---\n", "b", &json!(true)),
            "---\na: 1\nb: true\n---\n"
        );
        assert_eq!(
            set_property("---\r\na: 1\r\n---\r\nx", "a", &json!(2)),
            "---\r\na: 2\r\n---\r\nx"
        );
        assert_eq!(
            set_property("---\na: 1\n---\n", "a", &Value::Null),
            "---\na:\n---\n"
        );
    }

    #[test]
    fn values_read_back_unchanged() {
        for v in [
            json!("[[Frank Herbert]]"),
            json!("yes"),
            json!("12"),
            json!("a: b"),
            json!("quote \" and \\ slash"),
            json!(" padded "),
            json!("#notatag"),
            json!(4.5),
            json!(false),
            json!(["[[A]]", "two words", "3"]),
            json!({"k": [1, 2]}),
        ] {
            let out = set_property("---\nx: 0\n---\n", "x", &v);
            assert_eq!(fm(&out)["x"], v, "{out}");
        }
        let out = set_property("", "my key: odd", &json!(1));
        assert_eq!(fm(&out)["my key: odd"], json!(1));
    }

    #[test]
    fn a_rule_in_the_body_is_not_frontmatter() {
        let text = "Intro\n---\nstatus: x\n---\n";
        assert_eq!(
            set_property(text, "status", &json!("z")),
            format!("---\nstatus: z\n---\n{text}")
        );
    }

    #[test]
    fn removes_keys() {
        let text = "---\na: 1\nlist:\n  - x\n  - y\nb: 2\n---\n";
        assert_eq!(remove_property(text, "list"), "---\na: 1\nb: 2\n---\n");
        assert_eq!(remove_property(text, "zzz"), text);
    }
}
