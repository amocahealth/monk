# Terminals

Monk has a terminal panel like VS Code's. Open as many terminals as you
like: a shell, or an AI agent such as Claude Code, Codex or Gemini CLI.
Each one works on its own task, and you can watch several side by side.
The decision record is [ADR 0035](adr/0035-terminals.md).

## The panel

- **Ctrl/Cmd+`** shows or hides the panel. If the panel is empty, opening
  it starts a shell. Hiding the panel does not stop its programs.
- **Ctrl/Cmd+Shift+T**, or **+** in the panel's header, opens a new shell.
- The robot button opens a new agent, and **⌄** lists every profile (see
  below).
- Drag the panel's top edge to resize it. **Maximize** gives it the
  whole window, and **⌄** hides it.
- With two or more terminals, a list sits beside the screen. Each line
  shows the profile's icon, a dot (green: running; grey: ended) and the
  name. Click a line to show that terminal, double-click it to rename it,
  and use **×** to close it (its program is stopped).
- **Move to an editor tab** puts the shown terminal in the editor area as
  a tab. Split the editor to watch two or more agents at once (Ctrl/Cmd+\\
  splits right). A terminal tab keeps drawing when its pane is not the
  focused one.

The panel's terminals, their names and the panel's height are kept in the
folder's `workspace.json`. Programs do not survive a restart: after one,
each terminal shows **Run again**, which starts the same profile in the
same folder.

## Attention marks

An agent left alone either finishes or stops to ask you something. A
terminal you are not looking at gets a ● beside its name when it:

- rings the bell;
- ends;
- prints and then goes quiet for 4 seconds.

**Go to the next terminal that wants you** (command palette) shows the
next marked terminal. Showing a terminal clears its mark.

## Profiles

| Profile | Runs | Writes to a vault |
|---|---|---|
| Shell | Your login shell (`$SHELL`; PowerShell on Windows) | Anything, without review |
| Claude Code (reviewed) | `claude` with only Monk's tools (vaults only) | Proposals, which you review |
| Claude Code | `claude` with its own tools | Anything, without review |
| Codex, Gemini CLI, Aider, OpenCode | The program, when it is on `PATH` | Anything, without review |
| monk chat | Monk's own agent, in the terminal | Proposals, which you review |

**Claude Code (reviewed)** gets the same arguments as the Agent panel's
Claude Code provider ([ADR 0028](adr/0028-claude-code-provider.md)):

- `--strict-mcp-config` with Monk's MCP server (`monk-app --mcp <vault>`);
- `--tools ""`, so Claude Code's own file and shell tools are off;
- `--allowedTools mcp__monk`.

Every write it makes is a proposal. Proposals wait in the Agent panel
("writes queued by MCP clients"), or for `monk proposals review`. In a
vault, the robot button opens this profile.

Every other profile can change files directly, and the menu says so. Monk
sees such a change the way it sees an edit made in another editor.

### Your own profiles

Add profiles in `terminal.toml` in your config folder (`~/.config/monk/` on
Linux). Monk never reads profiles from a vault or a project, so a folder
you clone cannot start a program just by being opened.

```toml
[[profile]]
id = "claude-opus"
name = "Claude Code (Opus, plan mode)"
program = "claude"
args = ["--model", "claude-opus-5-5", "--permission-mode", "plan"]
agent = true
note = "Plans before it edits"

[[profile]]
id = "htop"
name = "htop"
program = "htop"
```

## Agents in their own worktree (projects)

Two agents that edit the same working tree at once overwrite each other's
changes. In a project (a folder opened as code, not as a vault), the
branch button asks for a name and then:

1. runs `git worktree add` on a new branch `monk/<name>`, into
   `<data dir>/worktrees/<hash of the repository>/<name>`. That folder is
   outside the repository, so it is never committed and Monk does not
   index it;
2. opens the default agent in that worktree.

The terminal list marks it **worktree**, and hovering shows the branch.
Merge the branch with git as usual when the agent is done. Once the agent
has ended, **Remove** beside the mark runs `git worktree remove` and closes
the terminal. git refuses while the worktree has uncommitted changes, and
the branch is kept with its commits.

## GitHub in terminals

A terminal starts with the folder's GitHub account in its environment
([github.md](github.md)):

- `GH_TOKEN` (or `GH_HOST` and `GH_ENTERPRISE_TOKEN`), so `gh` acts as
  that account;
- a git credential helper for the account's host, given as
  `GIT_CONFIG_COUNT`/`GIT_CONFIG_KEY_n`/`GIT_CONFIG_VALUE_n`, so `git push`
  over HTTPS signs in as that account.

The terminal's environment also has `TERM=xterm-256color`,
`COLORTERM=truecolor`, `TERM_PROGRAM=Monk`, and `MONK_VAULT` in a vault.

## Keys, mouse and clipboard

- Keys go to the program, except the window's own chords: the command
  palette, the terminal chords, next and previous tab or pane, the side
  panels and zoom.
- **Copy:** Ctrl+Shift+C (Cmd+C on macOS) copies the selection.
  **Paste:** Ctrl+Shift+V (Cmd+V). Pastes are bracketed when the program
  asks, so a pasted command does not run by itself.
- Input methods work, for example Vietnamese Telex or Japanese IME. The
  text is sent when composition ends.
- **Select** by dragging, and **double-click** to select a word. When the
  program asks for the mouse (vim, htop, tmux), clicks and the wheel go to
  it instead; hold Shift to select anyway.
- The **wheel** scrolls back through 10,000 lines of history. In a
  full-screen program it sends arrow keys.
- **Ctrl/Cmd+click** opens a web link in the browser, or a `path:line`
  inside the folder in Monk's editor.
- A program can put text on the clipboard (OSC 52), and Monk says when it
  does. Programs cannot read the clipboard.

## Not there yet

- OSC 9 and OSC 777 notifications. Attention uses the bell, the exit and
  the quiet period instead.
- Splitting inside the panel. Move terminals to editor tabs and split
  panes instead.
- Ligatures, images (sixel, kitty graphics) and per-cell double width.
- The very end of a flood of output when the program exits at once: after
  a program ends, the emulator reads what is left only once, at most
  64 KB, so a program that prints megabytes and exits in the same instant
  can lose its last lines. A shell or an agent that keeps running is not
  affected.
- Terminal profiles defined by a vault or project.

## Code

| Where | What |
|---|---|
| `monk-term` | The PTY and its reader thread (`alacritty_terminal`'s tty and event loop), emulation, `Snapshot`s of styled runs, keys (`keys.rs`), links, a headless `Screen` for tests |
| `monk-app/src/terminal.rs` | Profiles, `terminal.toml`, what a terminal runs and its environment (`terminal_spawn`), worktrees, the list and its attention rules, the saved state |
| `monk-desktop/src/ui/terminal.rs` | The panel, the list and the view: rows of spans, the cursor, the mouse layer, the hidden text box |
| `monk-desktop/src/actions/terminal.rs` | The window's running terminals (`TermHub`), starting, closing, the 500 ms watch for state, titles and marks |
| `monk-desktop/src/bridge.rs` | Cell size and terminal size, focus, the clipboard |

`monk-term`'s PTY tests run on Unix and need `sh`. They check exit codes,
the environment, resizing (`stty size`), colour queries answered from the
palette, and that a 20 MB flood keeps snapshots fast.
