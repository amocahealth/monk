# 0036. GitHub through the GitHub CLI: Monk keeps no GitHub token; each folder uses an account, passed by environment

- Status: Accepted
- Date: 2026-12-13

## Context

Users want GitHub in Monk: clone and publish, pull requests and issues,
and easy switching between accounts (work and personal). Most of them
have already signed the GitHub CLI (`gh`) in to those accounts. `gh` 2.x
keeps several accounts per host. `gh auth status --json hosts` lists them
without their tokens, and `gh auth token --user L --hostname H` gives one
account's token.

`gh auth switch` changes the active account for every program on the
computer. Using it to switch per folder would change other terminals and
editors behind the user's back.

Monk already drives `git` as a program ([ADR 0010](0010-sync-with-git-and-file-sync-tools.md)),
and git never writes a vault's working tree.

## Decision

- **`monk-github`** drives `gh` the way `monk-git` drives git: a program
  path (`[github] bin`, default `gh`), no prompts (`GH_PROMPT_DISABLED`), no
  colours, `LC_ALL=C`. Monk never runs `gh auth status --show-token`.
- **Monk stores no GitHub token.** When a command needs one, Monk asks
  `gh auth token` for it. The token is held in a `Secret`, which is wiped
  from memory when dropped and never printed. It reaches other programs
  only through their environment, never their arguments, logs, the vault
  or the data folder.
- **Each folder uses an account.** A vault or project may be bound to one
  (`<data dir>/github.toml`, keyed by the folder's canonical path). The
  nearest bound folder above applies, else gh's active account for the
  remote's host.
  - Bindings are not in the vault's `config.toml`: that file travels with
    git, and which login a person uses is theirs.
  - A binding to an account gh no longer has is an error, never a silent
    fallback, so a push never goes out as someone else.
- **The account reaches programs by environment.**
  - gh gets `GH_TOKEN` for github.com and `*.ghe.com`, else `GH_HOST` and
    `GH_ENTERPRISE_TOKEN`.
  - git gets `MONK_GIT_HOST` and `MONK_GIT_TOKEN`, plus a credential helper
    for that host only: `-c credential.https://<host>.helper=` (which drops
    the other helpers for it), then a helper that prints the token from the
    environment.
  - Programs git is run by (gh, a shell in a terminal) get the same helper
    as `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_n` and `GIT_CONFIG_VALUE_n`.
  - SSH remotes keep signing in with the user's SSH key. The account then
    applies to gh and the API only, and the switcher says so.
- **gh's own active account changes only on request:** "Make gh's
  default", which runs `gh auth switch`. "Commit as this account" sets
  `user.name` and `user.email` in the repository's `.git/config` to the
  account's name and no-reply address. Nothing else is written there.
- **Adding an account** runs `gh auth login --web` in a terminal of its
  own. That terminal is started without the folder's token, because gh
  refuses to sign in while one is set. When it ends, the accounts are
  read again.
- **The network only on an explicit action:** opening the GitHub pane (the
  first time, when nothing is cached), **Refresh**, clone, publish, import
  and checkout. Lists are cached in `.monk/cache/github/`, or for a project
  in its state folder.
- **Writes stay reviewed.**
  - Importing an issue or a pull request makes a note through a reviewed
    `FileOp::Put`. Importing it again updates that same note, found by its
    `github:` property, and shows the diff.
  - Checking out a pull request runs only in a project. In a vault it is
    refused, because git never writes a vault's files (ADR 0010).
  - Publishing creates the repository without `--push`. Monk then pushes
    with the folder's account.

## Consequences

- Users sign in once, with gh, and every program that uses gh or git
  agrees on the accounts. Monk has no OAuth app, no token storage and no
  token refresh to get wrong.
- Without gh, GitHub features are hidden and the pane says how to install
  it. Plain git (push, pull) works as before.
- An account switch per folder works for Monk's git, Monk's terminals and
  the agents in them. A terminal opened outside Monk still uses gh's
  active account.
- The app has no push or pull of its own yet. The folder's account applies
  to `monk git push`/`pull`/`sync`, to `monk watch`'s automatic push, and
  to git typed in a Monk terminal.
