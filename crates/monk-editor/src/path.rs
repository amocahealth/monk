//! Vault-relative path helpers (always `/`-separated).

/// The last path segment without extension: `Books/Dune.md` -> `Dune`.
pub fn base_name(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

/// `Books/Dune.md` -> `Books`; `Dune.md` -> ``.
pub fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Lower-cased extension: `a/B.PNG` -> `png`; `.hidden` -> ``.
pub fn ext_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Image types the editor shows inline for `![[embeds]]`.
pub fn is_image(path: &str) -> bool {
    matches!(
        ext_of(path).as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts() {
        assert_eq!(base_name("Books/Dune.md"), "Dune");
        assert_eq!(base_name(".hidden"), ".hidden");
        assert_eq!(folder_of("Books/Dune.md"), "Books");
        assert_eq!(folder_of("Dune.md"), "");
        assert_eq!(ext_of("a/B.PNG"), "png");
        assert_eq!(ext_of("a.b/c"), "");
        assert!(is_image("Attachments/x.JPG") && !is_image("x.md"));
    }
}
