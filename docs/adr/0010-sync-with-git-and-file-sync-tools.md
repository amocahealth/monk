# 0010. Sync is git and file-sync tools first; Monk runs no server

- Status: Accepted
- Date: 2026-12-08

## Context

Phase 5 brings several devices and people to one vault. Obsidian sells a
sync service; AnyType syncs peer to peer with a CRDT. Monk's constraints
are that the vault stays plain Markdown ([0001](0001-markdown-is-the-source-of-truth.md)),
that Monk writes files only through reviewed, hash-checked patches
([0005](0005-vault-edits-are-reviewed-patches.md)) with history
([0008](0008-history-snapshots.md)), and that we run no server.

Many people already sync their vaults with git (the Obsidian Git plugin) or
a file-sync tool (Syncthing, iCloud, Dropbox, Nextcloud). Those work today
and need no new protocol. A peer-to-peer CRDT (Loro or Automerge over iroh)
gives live, conflict-free editing but adds a second representation of
every note, key management and a network stack: weeks of work and a format
that must then be kept in step with the Markdown forever.

## Decision

1. **Git and file-sync tools first.** Peer-to-peer CRDT sync and shared
   vaults with roles wait for their own ADR, written when that work starts,
   so the git path is not shaped around a CRDT that does not exist yet.
2. **Built-in git is opt-in per vault** (`[git] enabled`, set by
   `monk git init`). ADR 0008's promise stands: Monk never commits to a
   repository the user has not turned it on for. Monk drives the `git`
   program, as it drives `relate`; no libgit2. The vault root must be the
   repository's top level.
3. **Commits and pushes are automatic if asked; pulls never are.** A
   commit only writes `.git/`, so `monk git commit`, `monk watch` and the
   app may commit on a schedule (`auto_commit_minutes`) and push
   (`auto_push`). Bringing other devices' changes in rewrites notes, so a
   pull is a reviewed change like any other.
4. **Git never writes the working tree.** `monk git pull` fetches, computes
   the merge with `git merge-tree --write-tree` (which touches no files),
   and shows every incoming file. With `--apply`, each change is written
   through `monk_vault::edit` (`FileOp::Put` for new and changed files,
   `FileOp::Trash` for deletions): hash-checked, atomic, the replaced
   version saved to the history, deletions into `.trash/`. Only then does
   Monk record the merge with plumbing (`write-tree`, `commit-tree`,
   `update-ref`). Uncommitted changes are committed first, so a pull starts
   from a clean tree.
5. **A text conflict becomes a conflict copy, not conflict markers.** For a
   file both sides changed, Monk keeps the local version and writes the
   other side next to it as `Name (conflicted copy <remote> <time>).md`,
   the same shape Dropbox and Nextcloud use. Markers would break the
   Markdown (and frontmatter) that Obsidian and the graph read.
6. **One way to settle conflict copies.** `monk conflicts` finds copies made
   by Monk, Syncthing (`.sync-conflict-`), Dropbox, Nextcloud and Obsidian
   (`(conflicted copy …)`), and resolves each as a reviewed patch: keep the
   original, keep the copy, or keep both (a line union). The losing file
   goes to `.trash/`.
7. **Publishing is a static site you host.** `monk publish` builds a site
   from `publish: true` notes (pages, backlinks, a graph, client-side
   search), with no CDN and a CSP that loads only its own files. A link to
   a note that is not published shows only the text written in the
   published note, with no link, path or content, and `%%comments%%` are
   dropped, so the site never leaks a private note or a hidden remark. `monk export` renders one note as a self-contained page, and
   prints it to PDF with a local headless Chromium when there is one.

## Consequences

- Sync works with tools people already trust, and every write is still
  reviewable, undoable and in the history.
- Live co-editing and invites with roles are not available in phase 5;
  a shared git remote (whose host enforces access) is the way to share a
  vault until the P2P ADR.
- A pull that hits a file someone edited between preview and apply stops
  before the merge commit; the next `monk git pull` starts from a commit of
  what is on disk and finishes the merge.
- Paths outside what Monk may write (`.git/`, `.trash/`, Monk's local
  state) cannot be pulled; Monk refuses the pull and names them, and git
  can still be used by hand.
- The site and exports depend on the editor's Markdown renderer
  (`monk-editor`), so what the app shows and what gets published match.
