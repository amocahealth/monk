//! The page's only way to play a vault file that is too big for a `data:`
//! URL (video, audio, PDF). A file is served only after the app shares it
//! for an embed; the page asks for it by a number, never by a path, so
//! nothing it sends can name another file. Byte ranges are honoured, which
//! audio and video need to seek.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Mutex;

use crate::embed::Media;

/// The longest answer to an open range (`bytes=N-`), so a seek in a long
/// video does not read the rest of the file.
const CHUNK: u64 = 4 << 20;
/// The biggest file sent whole (a request without a range).
const WHOLE: u64 = 256 << 20;

/// Files shared with the page, by number.
#[derive(Default)]
pub struct Assets {
    files: Mutex<Shared>,
}

#[derive(Default)]
struct Shared {
    by_id: Vec<PathBuf>,
    ids: HashMap<PathBuf, usize>,
}

/// An HTTP answer, for the webview's protocol handler to send.
#[derive(Debug, PartialEq, Eq)]
pub struct Reply {
    /// HTTP status code.
    pub status: u16,
    /// Response headers.
    pub headers: Vec<(&'static str, String)>,
    /// Response body.
    pub body: Vec<u8>,
}

impl Reply {
    fn status(status: u16) -> Reply {
        Reply {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }
}

impl Assets {
    /// No files shared yet.
    pub fn new() -> Assets {
        Assets::default()
    }

    /// Share a file (an absolute path inside the vault, as
    /// [`crate::App::asset_path`] gives it). Returns the URL path to ask
    /// for: `/<n>/<file name>`. Sharing a file again gives the same path.
    pub fn share(&self, file: PathBuf) -> String {
        let mut shared = self.files.lock().unwrap_or_else(|e| e.into_inner());
        let name = file
            .file_name()
            .map(|n| percent(&n.to_string_lossy()))
            .unwrap_or_default();
        let id = match shared.ids.get(&file) {
            Some(&id) => id,
            None => {
                let id = shared.by_id.len();
                shared.ids.insert(file.clone(), id);
                shared.by_id.push(file);
                id
            }
        };
        format!("/{id}/{name}")
    }

    /// Answer a request for `path` (the URL's path) with an optional
    /// `Range` header.
    pub fn serve(&self, path: &str, range: Option<&str>) -> Reply {
        let id = path
            .trim_start_matches('/')
            .split('/')
            .next()
            .and_then(|n| n.parse::<usize>().ok());
        let file = {
            let shared = self.files.lock().unwrap_or_else(|e| e.into_inner());
            id.and_then(|id| shared.by_id.get(id).cloned())
        };
        let Some(file) = file else {
            return Reply::status(404);
        };
        let Ok(mut f) = File::open(&file) else {
            return Reply::status(404);
        };
        let Ok(len) = f.metadata().map(|m| m.len()) else {
            return Reply::status(404);
        };
        let mime = Media::mime(&file.to_string_lossy()).to_owned();
        let mut headers = vec![
            ("Content-Type", mime),
            ("Accept-Ranges", "bytes".to_owned()),
            ("Cache-Control", "no-store".to_owned()),
            ("X-Content-Type-Options", "nosniff".to_owned()),
        ];
        let (status, start, end) = match range.map(|r| parse_range(r, len)) {
            None if len > WHOLE => return Reply::status(413),
            None => (200, 0, len),
            Some(None) => {
                headers.push(("Content-Range", format!("bytes */{len}")));
                return Reply {
                    status: 416,
                    headers,
                    body: Vec::new(),
                };
            }
            Some(Some((start, end))) => (206, start, end),
        };
        let mut body = Vec::with_capacity((end - start) as usize);
        let read = f
            .seek(SeekFrom::Start(start))
            .and_then(|_| f.by_ref().take(end - start).read_to_end(&mut body));
        if read.is_err() {
            return Reply::status(500);
        }
        if status == 206 {
            headers.push((
                "Content-Range",
                format!("bytes {start}-{}/{len}", end.saturating_sub(1)),
            ));
        }
        headers.push(("Content-Length", body.len().to_string()));
        Reply {
            status,
            headers,
            body,
        }
    }
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n` as a half-open range within a
/// file of `len` bytes; `None` when it cannot be met. Only the first range
/// of a list is answered.
pub fn parse_range(header: &str, len: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (a, b) = first.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        if n == 0 {
            return None;
        }
        (len.saturating_sub(n), len)
    } else {
        let start: u64 = a.parse().ok()?;
        let end = if b.is_empty() {
            len.min(start.saturating_add(CHUNK))
        } else {
            let last: u64 = b.parse().ok()?;
            if last < start {
                return None;
            }
            len.min(last.saturating_add(1))
        };
        (start, end)
    };
    (start < len && start < end).then_some((start, end))
}

/// A file name for a URL path: everything but unreserved ASCII escaped.
fn percent(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-9", 100), Some((0, 10)));
        assert_eq!(parse_range("bytes=90-", 100), Some((90, 100)));
        assert_eq!(parse_range("bytes=-10", 100), Some((90, 100)));
        assert_eq!(parse_range("bytes=50-500", 100), Some((50, 100)));
        assert_eq!(parse_range("bytes=100-", 100), None);
        assert_eq!(parse_range("bytes=9-3", 100), None);
        assert_eq!(parse_range("items=0-1", 100), None);
        assert_eq!(parse_range("bytes=0-", 10 << 20), Some((0, CHUNK)));
    }

    #[test]
    fn only_shared_files_are_served() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("a clip.mp4");
        std::fs::write(&clip, b"0123456789").unwrap();
        std::fs::write(dir.path().join("secret.txt"), b"no").unwrap();
        let assets = Assets::new();
        let url = assets.share(clip.clone());
        assert_eq!(url, "/0/a%20clip.mp4");
        assert_eq!(assets.share(clip), url);

        let whole = assets.serve(&url, None);
        assert_eq!(whole.status, 200);
        assert_eq!(whole.body, b"0123456789");
        assert!(
            whole
                .headers
                .contains(&("Content-Type", "video/mp4".into()))
        );

        let part = assets.serve(&url, Some("bytes=2-4"));
        assert_eq!(part.status, 206);
        assert_eq!(part.body, b"234");
        assert!(
            part.headers
                .contains(&("Content-Range", "bytes 2-4/10".into()))
        );

        assert_eq!(assets.serve(&url, Some("bytes=20-")).status, 416);
        assert_eq!(assets.serve("/1/secret.txt", None).status, 404);
        assert_eq!(assets.serve("/../secret.txt", None).status, 404);
        assert_eq!(assets.serve("/x", None).status, 404);
    }
}
