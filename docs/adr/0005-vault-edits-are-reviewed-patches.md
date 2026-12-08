# 0005. Vault edits are reviewed, hash-checked patches

- Status: Accepted
- Date: 2026-12-07

## Context

Until now Monk only read the vault ([0001](0001-markdown-is-the-source-of-truth.md)).
Rename detection creates the first reason to write: links that still use a
note's old name are broken, and fixing them by hand across many notes is
tedious. The agent (phase 3) will need the same ability. Writing to a user's
notes is the most dangerous thing Monk can do: a bad write corrupts the source
of truth, and an editor or sync client may be writing the same file.

## Decision

Every change Monk makes to a note is a **patch**: the exact new text, the
changed lines (shown to the user), and the BLAKE3 hash of the file it was
computed from. Patches are:

1. **Shown before they are written.** Commands are dry-run by default;
   writing needs an explicit `--apply` (CLI) or an approval (agent, phase 3).
2. **Hash-checked.** Just before writing, the file is re-read; if its hash
   no longer matches, that patch is skipped and reported, never merged.
3. **Atomic.** The new text goes to a temporary file in the same folder,
   which takes the original's permissions and then replaces it with a rename,
   so a crash never leaves a half-written note.
4. **Minimal.** Only the bytes being fixed change: line endings, formatting
   and everything outside the edited spans stay identical.

The code lives in `monk_vault::edit`; nothing else writes `.md` files.

## Consequences

- `monk fix-links` is the first user of this path; the agent's
  `propose_edit`/`create_note` will reuse it.
- A file changed between preview and apply is skipped, so users may need to
  re-run; that is preferred to a silent overwrite.
- There is no undo inside Monk; keeping the vault in git is recommended (and
  the dry-run output doubles as the review).
