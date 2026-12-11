//! Starting other programs: the desktop app and the browser.

use std::env;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Start `monk-app` (next to this binary, else on PATH) on the vault.
pub(crate) fn launch_app(root: &Path) -> Result<()> {
    let name = format!("monk-app{}", env::consts::EXE_SUFFIX);
    let beside = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(&name)))
        .filter(|p| p.is_file());
    let program = beside.unwrap_or_else(|| PathBuf::from(&name));
    std::process::Command::new(&program)
        .arg(root)
        .spawn()
        .with_context(|| {
            format!(
                "cannot start {}; build it with `cargo build -p monk-desktop` (see docs/app.md)",
                program.display()
            )
        })?;
    Ok(())
}

pub(crate) fn open_in_browser(path: &Path) {
    let (cmd, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("cmd", &["/C", "start", ""])
    } else {
        ("xdg-open", &[])
    };
    let spawned = std::process::Command::new(cmd)
        .args(args)
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = spawned {
        eprintln!(
            "note: could not open a browser ({cmd}: {e}); open {} yourself",
            path.display()
        );
    }
}
