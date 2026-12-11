# 0026. Any folder opens as a project; language servers run only in trusted folders

- Status: Accepted. Projects are built; the trust prompt comes with the
  language servers it guards (PLAN.md, the code editor phase).
- Date: 2026-12-12

## Context

Monk opens only vaults: folders with a `.monk/` directory, which holds the
graph, the layout, history and the trash. People also want to open a code
repository that is not a vault, to edit it with the code editor
(ADR 0027). Writing `.monk/` or `.trash/` into someone's repository would
put Monk's files into their commits.

Language servers run code from the folder they serve: rust-analyzer builds
`build.rs` scripts and procedural macros, and other servers run project
plugins. A folder from the internet should not run code just by being
opened.

## Decision

- **A folder without `.monk/` opens as a project.** Monk writes nothing into
  it but the user's own edits. A project's layout, history, trash and lock
  live in `<data>/monk/projects/<BLAKE3 of the canonical path>/`. It has no
  graph and no indexing, and the agent does not write to it.
- **Writes still go through `monk-vault`** (hash-checked, atomic, history
  first); only the history and trash folders move. Deletes go to the
  project's trash in the data folder, not to a `.trash/` in the repository.
- **The file list follows `.gitignore`** (the `ignore` crate, ripgrep's walker).
  It is listed whole, up to 100,000 entries, because the quick switcher and
  search need every file; folders start closed, so the tree draws only what
  is opened. The watcher skips paths the folder's own ignore rules cover, so
  a build does not cause a re-scan per file.
- **Workspace trust.** Only in a trusted folder (vault or project) do
  language servers start. The first time a server would start in a folder,
  Monk asks whether to trust it. A restricted folder still opens and edits.
  Trusted folders are kept in `<config>/trust.toml`; trusting a folder
  trusts the folders inside it.

## Consequences

- A repository opened in Monk stays clean: `git status` shows only the
  user's edits.
- Two places hold per-folder state (`.monk/` for vaults, the data folder for
  projects). Moving a project folder loses its layout and history.
- Opening a folder for the first time takes one more decision (trust).
