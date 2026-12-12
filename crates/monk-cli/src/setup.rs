//! Finding and creating a vault, and `monk doctor`.

use std::env;
use std::path::{Path, PathBuf};

use crate::{agent, memory, semantic};
use anyhow::{Context, Result, bail};
use monk_core::{Config, MONK_DIR, find_vault_root};
use monk_graph::Relate;

pub(crate) fn open_vault(flag: Option<PathBuf>) -> Result<(PathBuf, Config)> {
    let root = match flag {
        Some(p) => p,
        None => find_vault_root(&env::current_dir()?)
            .context("not inside a Monk vault: run `monk init` or pass --vault")?,
    };
    if !root.join(MONK_DIR).is_dir() {
        bail!(
            "{} is not a Monk vault (no {MONK_DIR}/): run `monk init` there",
            root.display()
        );
    }
    let cfg = Config::load(&root)?;
    Ok((root, cfg))
}

pub(crate) fn init(path: &Path, preset: Option<&str>) -> Result<()> {
    let pack = preset.map(crate::types::find_pack).transpose()?;
    if monk_app::init_vault(path)?.already {
        println!("{} is already a Monk vault", path.display());
        if let Some(pack) = pack {
            println!(
                "add the {} types with `monk types add {}` (it shows what it writes first)",
                pack.name, pack.name
            );
        }
        return Ok(());
    }
    println!("initialized Monk vault at {}", path.display());
    if let Some(pack) = pack {
        // A new vault: the pack only creates files and adds property types
        // to `.obsidian/types.json`, never changing a key already there.
        let vault = monk_vault::Vault::open(path)?;
        let plan = vault.plan_pack(pack)?;
        for (file, applied) in vault.apply_pack(&plan)? {
            match applied {
                monk_vault::Applied::Written => println!("  created {file}"),
                monk_vault::Applied::Skipped(why) => println!("  kept {file}: {why}"),
            }
        }
        println!(
            "added the {} types: {} (see `monk types`)",
            pack.name,
            pack.type_names().join(", ")
        );
    }
    println!("next: `monk index` (needs `relate` on PATH), then `monk stats`");
    Ok(())
}

pub(crate) fn doctor(flag: Option<PathBuf>) -> Result<()> {
    let mut problems = 0;
    let mut check = |ok: bool, what: &str, detail: String| {
        println!("[{}] {what}: {detail}", if ok { " ok " } else { "FAIL" });
        if !ok {
            problems += 1;
        }
    };

    let vault = open_vault(flag);
    let (root, cfg) = match &vault {
        Ok((root, cfg)) => (Some(root.clone()), cfg.clone()),
        Err(_) => (None, Config::default()),
    };
    match &vault {
        Ok((root, _)) => check(true, "vault", root.display().to_string()),
        Err(e) => check(false, "vault", e.to_string()),
    }

    let relate = Relate::new(
        &cfg.graph.relate_bin,
        root.as_deref()
            .map(|r| cfg.graph_path(r))
            .unwrap_or_default(),
    );
    match relate.version() {
        // Say which program runs: the one found on PATH, or the copy a
        // package bundles.
        Ok(v) if relate.bin() != cfg.graph.relate_bin => {
            check(true, "relate", format!("{v} ({})", relate.bin().display()))
        }
        Ok(v) => check(true, "relate", v),
        Err(e) => check(false, "relate", e.to_string()),
    }

    let (ok, detail) = memory::doctor_memory(&cfg);
    check(ok, "memory", detail);
    match &root {
        Some(root) if cfg.neo4j.enabled => {
            let (ok, detail) = memory::doctor_line(root, &cfg);
            check(ok, "neo4j backup", detail);
        }
        _ => println!(
            "[skip] neo4j backup: not set up (optional; [neo4j] enabled = true, see docs/memory.md)"
        ),
    }

    if let Some(root) = &root {
        let (ok, detail) = semantic::doctor_line(root, &cfg);
        println!(
            "[{}] embeddings: {detail}",
            if ok { " ok " } else { "info" }
        );
    }

    let (key, detail) = agent::doctor_line(&cfg);
    println!("[{}] agent: {detail}", if key { " ok " } else { "info" });

    if problems > 0 {
        bail!("{problems} problem(s) found");
    }
    Ok(())
}
