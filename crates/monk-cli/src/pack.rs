//! `monk pack`: build, check, inspect and compose Relate packs
//! (docs/packs.md). Printing only; the work is `monk_graph::pack`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use monk_graph::Relate;
use monk_graph::pack::{self, CheckReport, ComposeOptions, PackInfo, Prefer};

use crate::cli::{PackCmd, PreferArg};

pub(crate) fn run(bin: &Path, action: PackCmd) -> Result<()> {
    match action {
        PackCmd::Build { dir, out, force } => build(bin, &dir, out, force),
        PackCmd::Check { path } => check(bin, &path),
        PackCmd::Inspect { paths } => inspect(bin, &paths),
        PackCmd::Compose {
            inputs,
            out,
            prefer,
            name,
            version,
            description,
            force,
            apply,
        } => {
            let prefer = match prefer {
                PreferArg::First => Prefer::First,
                PreferArg::Last => Prefer::Last,
            };
            let name = match name {
                Some(n) => n,
                None => out
                    .file_stem()
                    .map(|s| {
                        s.to_string_lossy()
                            .to_lowercase()
                            .replace([' ', '_', '.'], "-")
                    })
                    .context("name the composed pack with --name")?,
            };
            let opts = ComposeOptions {
                name,
                version,
                description,
                force,
            };
            compose(bin, &inputs, &out, prefer, &opts, apply)
        }
    }
}

fn build(bin: &Path, dir: &Path, out: Option<PathBuf>, force: bool) -> Result<()> {
    let out = match out {
        Some(o) => o,
        None => PathBuf::from(format!("{}.rl", pack::load_manifest(dir)?.name)),
    };
    let built = pack::build(bin, dir, &out, force)?;
    println!("built {} → {}", built.info.label(), built.path.display());
    print_contents(&built.report);
    print_warnings(&built.report);
    Ok(())
}

fn check(bin: &Path, path: &Path) -> Result<()> {
    let report = if path.join(pack::MANIFEST).is_file() {
        // A source folder: build it somewhere temporary, then check that.
        let tmp = tempfile::tempdir()?;
        let out = tmp.path().join("check.rl");
        match pack::build(bin, path, &out, false) {
            Ok(b) => b.report,
            Err(pack::PackError::Contract(errors)) => {
                print_problems("error", &errors);
                bail!("{} breaks the pack contract", path.display());
            }
            Err(e) => return Err(e.into()),
        }
    } else {
        if !path.exists() {
            bail!("{}: no such pack or store", path.display());
        }
        pack::check(&Relate::new(bin, path).read_only())?
    };
    for p in &report.packs {
        println!("{}  {}", p.label(), p.description);
    }
    print_contents(&report);
    print_warnings(&report);
    if !report.errors.is_empty() {
        print_problems("error", &report.errors);
        bail!("{} breaks the pack contract", path.display());
    }
    println!("ok: keys and constraints follow the pack contract");
    Ok(())
}

fn inspect(bin: &Path, paths: &[PathBuf]) -> Result<()> {
    let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in paths {
        if !path.exists() {
            bail!("{}: no such pack or store", path.display());
        }
        let relate = Relate::new(bin, path).read_only();
        let report = pack::check(&relate)?;
        println!("{}", path.display());
        for p in &report.packs {
            print_pack(p);
        }
        print_contents(&report);
        print_warnings(&report);
        print_problems("error", &report.errors);
        if paths.len() > 1 {
            let rows = relate.query(
                "MATCH (n) WHERE NOT n:Pack AND n.key IS NOT NULL RETURN n.key AS key",
                &monk_graph::Params::new(),
            )?;
            let name = path.display().to_string();
            for r in rows {
                if let Some(k) = r.get("key").and_then(|v| v.as_str()) {
                    owners.entry(k.to_owned()).or_default().push(name.clone());
                }
            }
        }
        println!();
    }
    if paths.len() > 1 {
        let shared: Vec<_> = owners.iter().filter(|(_, o)| o.len() > 1).collect();
        println!("{} keys shared by two or more of them", shared.len());
        for (k, o) in shared.iter().take(40) {
            println!("  {k}  ({})", o.join(", "));
        }
        if shared.len() > 40 {
            println!("  … and {} more", shared.len() - 40);
        }
    }
    Ok(())
}

fn compose(
    bin: &Path,
    inputs: &[PathBuf],
    out: &Path,
    prefer: Prefer,
    opts: &ComposeOptions,
    apply: bool,
) -> Result<()> {
    let plan = pack::plan_compose(bin, inputs, prefer)?;
    println!("order:");
    for (i, input) in plan.inputs.iter().enumerate() {
        let packs: Vec<String> = input.packs.iter().map(PackInfo::label).collect();
        println!(
            "  {}. {}  ({})",
            i + 1,
            input.path.display(),
            packs.join(", ")
        );
    }
    println!(
        "{} nodes ({} merged across inputs), {} relationships ({} merged), {} schema statements",
        plan.nodes.len(),
        plan.shared_nodes,
        plan.edges.len(),
        plan.shared_edges,
        plan.schema.len()
    );
    print_counts("nodes by label", &plan.labels());
    print_counts("relationships by type", &plan.types());
    if plan.conflicts.is_empty() {
        println!("no conflicts");
    } else {
        println!("{} conflicts:", plan.conflicts.len());
        for c in plan.conflicts.iter().take(40) {
            println!(
                "  {} .{}: keeps {} from {}, drops {} from {}",
                c.target, c.property, c.kept.1, c.kept.0, c.dropped.1, c.dropped.0
            );
        }
        if plan.conflicts.len() > 40 {
            println!("  … and {} more", plan.conflicts.len() - 40);
        }
    }
    if !apply {
        println!(
            "dry run: pass --apply to write {} as {}@{}",
            out.display(),
            opts.name,
            opts.version
        );
        return Ok(());
    }
    let own = pack::compose_bundle(bin, &plan, out, opts)?;
    println!("wrote {} → {}", own.label(), out.display());
    Ok(())
}

fn print_pack(p: &PackInfo) {
    println!("  pack {}  {}", p.label(), p.description);
    if !p.requires.is_empty() {
        println!("    requires {}", p.requires.join(", "));
    }
    if !p.composed_of.is_empty() {
        println!("    composed of {}", p.composed_of.join(", "));
    }
    if !p.built_with.is_empty() {
        println!("    built {} with {}", p.built_at, p.built_with);
    }
}

fn print_contents(r: &CheckReport) {
    println!("{} nodes, {} relationships", r.nodes, r.edges);
    print_counts("nodes by label", &r.labels);
    print_counts("relationships by type", &r.types);
}

fn print_counts(title: &str, counts: &BTreeMap<String, usize>) {
    if counts.is_empty() {
        return;
    }
    let parts: Vec<String> = counts.iter().map(|(k, v)| format!("{k} {v}")).collect();
    println!("  {title}: {}", parts.join(", "));
}

fn print_warnings(r: &CheckReport) {
    print_problems("warning", &r.warnings);
}

fn print_problems(kind: &str, items: &[String]) {
    for w in items {
        println!("{kind}: {w}");
    }
}
