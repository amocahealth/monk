//! `monk model fetch`: download the pinned model files, check them, and
//! move them into place. Files already there and intact are kept.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use crate::{EmbedError, MODEL};

/// Download what is missing or damaged in `dir`. `progress` is told each
/// file before its download starts (name and size). Returns the number of
/// files downloaded.
pub fn fetch(dir: &Path, progress: &mut dyn FnMut(&str, u64)) -> Result<usize, EmbedError> {
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| EmbedError::Io { path, source }
    };
    fs::create_dir_all(dir).map_err(io(dir))?;
    let client = reqwest::blocking::Client::builder()
        .user_agent(monk_core::brand::user_agent())
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| EmbedError::Download(e.to_string()))?;
    let mut fetched = 0;
    for f in MODEL.files {
        let path = dir.join(f.name);
        if fs::read(&path).is_ok_and(|d| blake3::hash(&d).to_hex().as_str() == f.blake3) {
            continue;
        }
        progress(f.name, f.size);
        let url = MODEL.url(f.name);
        let mut resp = client
            .get(&url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| EmbedError::Download(format!("{url}: {e}")))?;
        let mut data = Vec::with_capacity(f.size as usize);
        resp.read_to_end(&mut data)
            .map_err(|e| EmbedError::Download(format!("{url}: {e}")))?;
        if blake3::hash(&data).to_hex().as_str() != f.blake3 {
            return Err(EmbedError::Download(format!(
                "{url}: the file does not match the pinned digest"
            )));
        }
        let part = dir.join(format!(".{}.part", f.name));
        fs::write(&part, &data).map_err(io(&part))?;
        fs::rename(&part, &path).map_err(io(&path))?;
        fetched += 1;
    }
    Ok(fetched)
}
