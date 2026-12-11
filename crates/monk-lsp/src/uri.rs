//! `file:` URIs, the protocol's names for files, to and from paths.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use lsp_types::Uri;

/// Bytes kept as they are in a path; everything else is `%XX`.
fn keep(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/')
}

/// The `file:` URI of the absolute path `path`.
pub fn from_path(path: &Path) -> Uri {
    let text = path.to_string_lossy();
    let text = text.replace('\\', "/");
    let mut out = String::from("file://");
    // `C:/x` on Windows becomes `file:///C:/x`.
    if !text.starts_with('/') {
        out.push('/');
    }
    for (i, b) in text.bytes().enumerate() {
        // The drive's colon stays.
        if keep(b) || (b == b':' && i == 1 && cfg!(windows)) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Uri::from_str(&out).unwrap_or_else(|_| {
        // Every byte outside the kept set is escaped, so this cannot fail;
        // a root URI keeps the types simple if it ever does.
        Uri::from_str("file:///").expect("a valid URI")
    })
}

/// The path a `file:` URI names (`None` for another scheme).
pub fn to_path(uri: &Uri) -> Option<PathBuf> {
    let rest = uri.as_str().strip_prefix("file://")?;
    // `file://host/x`: only the local host.
    let rest = match rest.find('/') {
        Some(0) => rest,
        Some(i) if &rest[..i] == "localhost" => &rest[i..],
        _ => return None,
    };
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let bytes = decode(rest)?;
    let text = String::from_utf8(bytes).ok()?;
    if cfg!(windows) {
        // `/C:/x` is `C:\x`.
        let t = text.strip_prefix('/').unwrap_or(&text);
        return Some(PathBuf::from(t.replace('/', "\\")));
    }
    Some(PathBuf::from(text))
}

fn decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(out)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip_through_uris() {
        let p = Path::new("/home/a b/ré#1/main.rs");
        let u = from_path(p);
        assert_eq!(u.as_str(), "file:///home/a%20b/r%C3%A9%231/main.rs");
        assert_eq!(to_path(&u).as_deref(), Some(p));
        let other = Uri::from_str("untitled:Untitled-1").unwrap();
        assert_eq!(to_path(&other), None);
        let host = Uri::from_str("file://localhost/etc/x").unwrap();
        assert_eq!(to_path(&host), Some(PathBuf::from("/etc/x")));
    }
}
