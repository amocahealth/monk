# GitHub

Monk works with GitHub through the GitHub CLI, `gh`. It reuses the
accounts you already signed in to with `gh auth login`, and it keeps no
GitHub token of its own. Each vault or project can use a different
account, and switching takes one click. The decision record is
[ADR 0036](adr/0036-github-through-gh.md).

## Setup

1. Install the GitHub CLI: <https://cli.github.com>. Monk runs `gh` from
   `PATH`; `[github] bin` in `.monk/config.toml` names another program.
2. Sign in, once per account: `gh auth login`. In the app, **Add
   account…** in the account switcher runs it in a terminal. When it ends,
   Monk reads the accounts again.

Without gh, the account chip is hidden and the GitHub pane says how to
install it. Plain git (`monk git push`, `pull`) works as before.

## Which account a folder uses

The status bar's chip shows the account this folder uses, for example
`@me`. Click it to see every account gh is signed in to, by host:

| Button | What it does |
|---|---|
| **Use here** | This folder, and the folders inside it, use the account |
| **Use gh's active account** | Forget this folder's choice |
| **Make gh's default** | `gh auth switch`: gh's active account for every program on this computer |
| **Commit as this account** | Set `user.name` and `user.email` in this repository's `.git/config` to the account's name and its no-reply address (`<id>+<login>@users.noreply.github.com`) |
| **Add account…** | `gh auth login --web`, in a terminal |

A folder that has no choice of its own uses the nearest folder above it
that has one, or else gh's active account for its remote's host.

Choices are kept in `github.toml` in your data folder, never in a vault: a
vault travels with git, and which login you use is yours. If a folder's
account is no longer signed in to gh, Monk stops with an error rather
than pushing as someone else.

The CLI does the same:

```bash
monk github accounts                 # every account, and this folder's
monk github use work-me              # this folder uses @work-me
monk github use work-me --identity   # and commits as it
monk github use --clear              # back to gh's active account
```

## How the account is used

Monk asks `gh auth token` for the account's token when a command needs
it. The token stays in memory, is wiped when dropped, and is passed only
through a program's environment, never its arguments:

- **gh** gets `GH_TOKEN` (github.com and `*.ghe.com`), or `GH_HOST` and
  `GH_ENTERPRISE_TOKEN` for GitHub Enterprise Server.
- **git** gets a credential helper for that host only, which reads the
  token from `MONK_GIT_TOKEN`. The helpers you configured are skipped for
  that host and kept for every other host. This applies to `monk git
  push`, `pull` and `sync`, to `monk watch`'s automatic push, and to
  clone and publish.
- **Terminals** get both, so `gh` and `git push` typed in a Monk terminal
  act as the folder's account ([terminal.md](terminal.md)).
- **SSH remotes** keep using your SSH key, and the switcher says so. The
  account then applies to gh only.

gh's own active account is never changed, except by **Make gh's default**
(or `monk github use --gh-default`). Terminals outside Monk keep using it.

## The GitHub pane

The right panel's **GitHub** tab works on the folder's repository, which
it finds from the git remote:

- **Pull requests** and **Issues**: the open ones, newest first, with
  author, labels, draft, and a dot for checks (green passing, red
  failing, yellow running).
  - The lists are fetched the first time you open the pane, then only
    when you press **Refresh**.
  - Between fetches they come from `.monk/cache/github/` (for a project,
    from its folder in your data folder).
- **Import as note** (vaults) shows the thread as a note in `GitHub/`. The
  note's frontmatter holds `github: owner/name#N`, `url`, `state`,
  `author`, `labels` and `created`, and its body holds the opening text
  and one heading per comment. You review it before it is written.
  Importing the same thread again updates that note, wherever you moved
  or renamed it, and shows the diff.
- **Check out** (projects) runs `gh pr checkout`. A vault refuses: git
  never writes a vault's files, Monk does, after review
  ([ADR 0010](adr/0010-sync-with-git-and-file-sync-tools.md)).
- **In terminal** runs `gh pr view N --comments` (or `gh issue view`) in a
  terminal.
- The `#N` link and the repository name open GitHub in your browser.

**Publish.** A folder that is not on GitHub gets a form instead: a name
(the folder's name by default) and **Private** (on by default). **Publish
to GitHub**, as the folder's account:

1. starts git and makes a first commit, if needed;
2. runs `gh repo create <name> --private --source <folder> --remote
   origin`, without `--push`;
3. pushes with Monk's git, as the account.

A folder that already has a remote is refused.

**Clone a repository…** asks for `owner/name` and a parent folder. It
clones as the folder's account, over SSH if gh uses SSH, and opens the
clone in a new window, as a vault if it has `.monk/`, otherwise as a
project. If this folder has an account of its own, the clone gets the
same one.

## On the command line

```bash
monk github repos [OWNER]
monk github clone owner/name [DIR]
monk github publish [--name N] [--public]          # shows the plan
monk github publish --apply
monk github prs
monk github issues
monk github import 12                              # shows the note
monk github import https://github.com/o/n/pull/7 --apply
```

Every one of them takes `--folder DIR`. See [cli.md](cli.md#monk-github-github-accounts-repositories-pull-requests-and-issues).

## The network

Monk reaches GitHub only when you:

- open the pane (once, when nothing is cached);
- press **Refresh**;
- clone, publish, import, check out or view a thread;
- run a `monk github` command;
- push, pull or sync.

It reads accounts with `gh auth status`, which uses no network, and never
runs `gh auth status --show-token`.

## Code

| Where | What |
|---|---|
| `monk-github` | `Gh`: accounts, tokens (`Secret`), `switch`, `api user`, repositories, lists, threads, `checkout_pr`; `Bindings` (`github.toml`); `env_for_folder`; `note.rs` (a thread as note text) |
| `monk-git` | `credential_args` and `credential_env` (the token helper), `with_env`, `clone_into`, `push_new`, `set_identity` |
| `monk-app/src/github.rs` | `Github`: status, binding, identity, clone, publish, lists and their cache, threads, checkout; `App::plan_github_note` |
| `monk-cli/src/github.rs` | `monk github …` |
| `monk-desktop/src/ui/github.rs` | The chip, the switcher and the pane |

The tests use a fake `gh` (a shell script with fixtures) and never the
network. They check the arguments gh gets, that a token is never among
them, publishing to a local bare repository with real git, and git's
credential helper answering for its own host only.
