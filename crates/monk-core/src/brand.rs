//! Who makes Monk: the product and company names, the bundle id and the
//! copyright line, in one place (docs/adr/0024). The CLI's `--version`, the
//! app's About page, HTTP `User-Agent` headers and published pages' generator
//! tag all read from here.

/// The product's name.
pub const PRODUCT: &str = "Monk";

/// The company that makes Monk.
pub const COMPANY: &str = "AMOCA Inc.";

/// The reverse-DNS id: the macOS bundle, the Windows installer and the
/// keychain service.
pub const BUNDLE_ID: &str = "com.amoca.monk";

/// The copyright line shown in the About page and `monk --help`.
pub const COPYRIGHT: &str = "Copyright (c) 2026 AMOCA Inc. All rights reserved.";

/// The licence, as Cargo spells it.
pub const LICENSE: &str = "Proprietary";

/// The version of this build.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where Monk's source and releases live.
pub const HOMEPAGE: &str = env!("CARGO_PKG_REPOSITORY");

/// "Monk by AMOCA Inc.": a published page's `generator`, the CLI's credit.
pub const BYLINE: &str = "Monk by AMOCA Inc.";

/// The `User-Agent` for Monk's HTTP clients: `Monk/0.1.0 (AMOCA Inc.)`.
#[must_use]
pub fn user_agent() -> String {
    format!("{PRODUCT}/{VERSION} ({COMPANY})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pieces_agree() {
        assert_eq!(BYLINE, format!("{PRODUCT} by {COMPANY}"));
        assert!(COPYRIGHT.contains(COMPANY));
        assert_eq!(user_agent(), format!("Monk/{VERSION} (AMOCA Inc.)"));
        assert!(HOMEPAGE.starts_with("https://"));
    }
}
