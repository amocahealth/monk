//! Where Monk keeps state that belongs to the user rather than to a vault:
//! project state (docs/adr/0026) and the long-term memory store
//! (docs/adr/0029).

use std::path::PathBuf;

/// The user's Monk data folder: `$MONK_DATA_DIR`, else
/// `$XDG_DATA_HOME/monk`, `%LOCALAPPDATA%\monk` on Windows,
/// `~/Library/Application Support/monk` on macOS, `~/.local/share/monk`.
pub fn data_dir() -> PathBuf {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(d) = env("MONK_DATA_DIR") {
        return d;
    }
    if let Some(d) = env("XDG_DATA_HOME") {
        return d.join("monk");
    }
    if cfg!(windows)
        && let Some(d) = env("LOCALAPPDATA")
    {
        return d.join("monk");
    }
    if cfg!(target_os = "macos")
        && let Some(h) = env("HOME")
    {
        return h.join("Library/Application Support/monk");
    }
    env("HOME")
        .map(|h| h.join(".local/share/monk"))
        .unwrap_or_else(|| std::env::temp_dir().join("monk"))
}

/// The folder of long-term memory: `<data dir>/memory`. Holds the memory
/// store (`graph/`), its snapshots and the Neo4j backup's settings.
pub fn memory_dir() -> PathBuf {
    data_dir().join("memory")
}
