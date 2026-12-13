//! Every action the window offers, by id: what the command palette lists
//! and what hotkeys run. Default keys can be changed or removed in
//! `[app.hotkeys]` (`"pane.outline" = "Mod+Shift+L"`, `"" ` to unbind);
//! two commands on one chord is reported, and the first one keeps it.

use std::collections::BTreeMap;

use serde::Serialize;

/// One action the window offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Command {
    /// Stable id, used in `[app.hotkeys]`: `pane.outline`.
    pub id: &'static str,
    /// What the palette shows.
    pub name: &'static str,
    /// `Mod` is Ctrl, or Cmd on macOS. Empty: no default key.
    pub keys: &'static str,
}

const fn c(id: &'static str, name: &'static str, keys: &'static str) -> Command {
    Command { id, name, keys }
}

/// Every command, in the palette's order when nothing is typed.
pub const COMMANDS: &[Command] = &[
    c("palette.open", "Open command palette", "Mod+P"),
    c(
        "switcher.open",
        "Open a note or file (quick switcher)",
        "Mod+O",
    ),
    c("note.new", "Create a new note", "Mod+N"),
    c("daily.open", "Open today's daily note", "Mod+D"),
    c("note.save", "Save the note now", "Mod+S"),
    c("source.toggle", "Toggle source mode", "Mod+E"),
    c(
        "search.open",
        "Search the vault, or across files",
        "Mod+Shift+F",
    ),
    c(
        "vault.switch",
        "Open another vault or folder",
        "Mod+Shift+O",
    ),
    c("settings.open", "Open settings", "Mod+,"),
    c(
        "settings.ai",
        "Open AI settings (model server, model, API key)",
        "",
    ),
    c(
        "bookmark.toggle",
        "Bookmark or unbookmark this note",
        "Mod+Shift+B",
    ),
    c("pane.backlinks", "Show backlinks", ""),
    c("pane.outgoing", "Show outgoing links", ""),
    c("pane.mentions", "Show unlinked mentions", ""),
    c("pane.outline", "Show the outline", "Mod+Shift+L"),
    c("pane.tags", "Show tags", ""),
    c("pane.bookmarks", "Show bookmarks", ""),
    c("pane.history", "Show this note's history", ""),
    c("note.random", "Open a random note", ""),
    c("tab.close", "Close this tab", "Mod+W"),
    c("tab.next", "Go to the next tab", "Mod+Tab"),
    c("tab.prev", "Go to the previous tab", "Mod+Shift+Tab"),
    c("split.right", "Split right", "Mod+\\"),
    c("split.down", "Split down", ""),
    c("pane.next", "Focus the next pane", ""),
    c("pane.close", "Close this pane", ""),
    c("tabs.stack", "Stack or unstack this pane's tabs", ""),
    c("workspace.manage", "Save or load a workspace", ""),
    c("graph.open", "Open the graph view", "Mod+G"),
    c("research.library", "Open the library of sources", ""),
    c("research.claims", "Open claims and evidence", ""),
    c("research.bridges", "Open bridges between fields", ""),
    c(
        "research.import",
        "Import a bibliography (BibTeX, CSL-JSON, Zotero)",
        "",
    ),
    c(
        "research.lookup",
        "Add a source by DOI, arXiv, PubMed or ISBN",
        "",
    ),
    c("research.types", "Add the research types to this vault", ""),
    c(
        "report.new",
        "New report from notes (the agent writes it)",
        "",
    ),
    c(
        "dataview.convert",
        "Convert Dataview queries to base views (review first)",
        "",
    ),
    c("pane.research", "Show the research pane", ""),
    c("snippets.reload", "Reload CSS snippets", ""),
    c("view.zoom_in", "Zoom in", "Mod+="),
    c("view.zoom_out", "Zoom out", "Mod+-"),
    c("view.zoom_reset", "Reset zoom", "Mod+0"),
    c(
        "sidebar.toggle",
        "Show or hide the left sidebar",
        "Mod+Shift+E",
    ),
    c(
        "panel.toggle",
        "Show or hide the right panel",
        "Mod+Shift+R",
    ),
    c(
        "theme.mode",
        "Switch light and dark mode (system, light, dark)",
        "",
    ),
    c("theme.browse", "Browse themes", ""),
    c(
        "github.accounts",
        "Switch the GitHub account for this folder",
        "",
    ),
    c(
        "terminal.toggle",
        "Show or hide the terminal panel",
        "Mod+`",
    ),
    c("terminal.new", "New terminal", "Mod+Shift+T"),
    c("terminal.agent", "New agent terminal (Claude Code)", ""),
    c("terminal.worktree", "New agent in its own git worktree", ""),
    c("terminal.kill", "Close the terminal", ""),
    c(
        "terminal.to_editor",
        "Move the terminal to an editor tab",
        "",
    ),
    c(
        "terminal.attention",
        "Go to the next terminal that wants you",
        "",
    ),
    c("settings.appearance", "Open appearance settings", ""),
    c("agent.open", "Ask the agent", "Mod+Shift+A"),
    c("note.rename", "Rename or move this note (links follow)", ""),
    c("links.fix", "Fix links to notes renamed outside Monk", ""),
    c(
        "memory.promote",
        "Promote this note to long-term memory",
        "",
    ),
    c("memory.settings", "Open long-term memory settings", ""),
];

/// Commands that need a vault's notes, graph or agent: a project
/// (docs/adr/0026) leaves them out of the palette, and their keys do
/// nothing there.
pub const VAULT_ONLY: &[&str] = &[
    "note.new",
    "note.rename",
    "links.fix",
    "memory.promote",
    "memory.settings",
    "daily.open",
    "settings.ai",
    "pane.backlinks",
    "pane.outgoing",
    "pane.mentions",
    "pane.tags",
    "note.random",
    "graph.open",
    "agent.open",
    "research.library",
    "research.claims",
    "research.bridges",
    "research.import",
    "research.lookup",
    "research.types",
    "dataview.convert",
    "pane.research",
];

/// Whether command `id` works in a project.
pub fn in_project(id: &str) -> bool {
    !VAULT_ONLY.contains(&id)
}

/// The command with id `id`.
pub fn find(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

/// A key with modifiers. `key` is lower-case: a character, or a name such
/// as `tab`, `enter`, `escape`, `arrowup`, `f5`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Chord {
    /// Ctrl, or Cmd on macOS.
    pub primary: bool,
    /// Shift is held.
    pub shift: bool,
    /// Alt (Option on macOS) is held.
    pub alt: bool,
    /// The key itself, lower-case.
    pub key: String,
}

impl Chord {
    /// `Mod+Shift+F`, `Ctrl+Alt+K`, `Cmd+,`. Modifier names are case-blind;
    /// `Ctrl`, `Cmd` and `Mod` all mean the primary modifier.
    pub fn parse(text: &str) -> Option<Chord> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        // The key itself may be `+`: `Mod++`.
        let (mods, key) = match text.strip_suffix("++") {
            Some(m) => (m, "+"),
            None => match text.rsplit_once('+') {
                Some((m, k)) => (m, k),
                None => ("", text),
            },
        };
        let mut chord = Chord {
            primary: false,
            shift: false,
            alt: false,
            key: key.trim().to_lowercase(),
        };
        if chord.key.is_empty() {
            return None;
        }
        for m in mods.split('+').map(str::trim).filter(|m| !m.is_empty()) {
            match m.to_ascii_lowercase().as_str() {
                "mod" | "ctrl" | "cmd" | "control" | "command" | "cmdorctrl" => {
                    chord.primary = true
                }
                "shift" => chord.shift = true,
                "alt" | "option" | "opt" => chord.alt = true,
                _ => return None,
            }
        }
        Some(chord)
    }

    /// The same key as most layouts type it: `+` is `=` (Shift+= on many
    /// keyboards, or the keypad) and `_` is `-`, so `Mod+Shift+=`,
    /// `Mod++` and the keypad's plus all zoom in like `Mod+=`.
    pub fn normalized(mut self) -> Chord {
        let base = match self.key.as_str() {
            "+" => "=",
            "_" => "-",
            _ => return self,
        };
        self.key = base.to_owned();
        self.shift = false;
        self
    }

    /// As the palette shows it: `Ctrl+Shift+F`.
    pub fn label(&self) -> String {
        let mut out = String::new();
        if self.primary {
            out.push_str(if cfg!(target_os = "macos") {
                "Cmd+"
            } else {
                "Ctrl+"
            });
        }
        if self.alt {
            out.push_str("Alt+");
        }
        if self.shift {
            out.push_str("Shift+");
        }
        let mut chars = self.key.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => out.extend(c.to_uppercase()),
            _ => {
                let mut k = self.key.clone();
                if let Some(first) = k.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                out.push_str(&k);
            }
        }
        out
    }
}

/// `[app] capture_hotkey` as a system-wide shortcut, in the form the
/// `global-hotkey` crate reads (`CmdOrCtrl+Alt+Space`). `Ok(None)` when
/// it is empty (no shortcut). A global key needs Ctrl/Cmd or Alt, or it
/// would take ordinary typing away from every other program.
pub fn global_hotkey(text: &str) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let bad = |why: &str| Err(format!("capture_hotkey {text:?}: {why}"));
    let Some(chord) = Chord::parse(text) else {
        return bad("not a key (write it like Mod+Alt+Space)");
    };
    if !(chord.primary || chord.alt) {
        return bad("needs Ctrl/Cmd (Mod) or Alt");
    }
    let k = chord.key.as_str();
    let code = match k {
        _ if k.len() == 1 && k.as_bytes()[0].is_ascii_lowercase() => {
            format!("Key{}", k.to_ascii_uppercase())
        }
        _ if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() => format!("Digit{k}"),
        _ if k.starts_with('f') && k[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => {
            k.to_ascii_uppercase()
        }
        "space" | " " => "Space".into(),
        "enter" => "Enter".into(),
        "tab" => "Tab".into(),
        "backspace" => "Backspace".into(),
        "delete" => "Delete".into(),
        "insert" => "Insert".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        "arrowup" | "up" => "ArrowUp".into(),
        "arrowdown" | "down" => "ArrowDown".into(),
        "arrowleft" | "left" => "ArrowLeft".into(),
        "arrowright" | "right" => "ArrowRight".into(),
        "," => "Comma".into(),
        "." => "Period".into(),
        "/" => "Slash".into(),
        ";" => "Semicolon".into(),
        "'" => "Quote".into(),
        "[" => "BracketLeft".into(),
        "]" => "BracketRight".into(),
        "\\" => "Backslash".into(),
        "-" => "Minus".into(),
        "=" => "Equal".into(),
        "`" => "Backquote".into(),
        _ => return bad("that key cannot be a system-wide shortcut"),
    };
    let mut out = String::new();
    if chord.primary {
        out.push_str("CmdOrCtrl+");
    }
    if chord.alt {
        out.push_str("Alt+");
    }
    if chord.shift {
        out.push_str("Shift+");
    }
    out.push_str(&code);
    Ok(Some(out))
}

/// A chord two commands wanted, and who got it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conflict {
    /// The chord, as [`Chord::label`] writes it.
    pub chord: String,
    /// The command that kept it.
    pub kept: &'static str,
    /// The command left without it.
    pub dropped: &'static str,
}

/// The keys in force: defaults with `[app.hotkeys]` applied.
#[derive(Debug, Clone, Default)]
pub struct Hotkeys {
    by_chord: BTreeMap<Chord, &'static str>,
    by_command: BTreeMap<&'static str, Chord>,
    /// `[app.hotkeys]` entries that name no command or no valid chord.
    pub invalid: Vec<String>,
    /// Chords two commands wanted.
    pub conflicts: Vec<Conflict>,
}

impl Hotkeys {
    /// The default keys with `overrides` (command id to chord, empty to unbind) applied. Bad entries go to `invalid`, clashes to `conflicts`.
    pub fn new(overrides: &BTreeMap<String, String>) -> Hotkeys {
        let mut keys = Hotkeys::default();
        for (id, chord) in overrides {
            if find(id).is_none() {
                keys.invalid.push(format!("{id}: no such command"));
            } else if !chord.trim().is_empty() && Chord::parse(chord).is_none() {
                keys.invalid.push(format!("{id}: {chord:?} is not a key"));
            }
        }
        // Overridden commands first, so a key the user chose wins over a
        // default that wants the same chord.
        let wanted = |cmd: &Command| -> Option<Chord> {
            match overrides.get(cmd.id) {
                Some(text) => Chord::parse(text),
                None => Chord::parse(cmd.keys),
            }
            .map(Chord::normalized)
        };
        let (user, default): (Vec<&Command>, Vec<&Command>) =
            COMMANDS.iter().partition(|c| overrides.contains_key(c.id));
        for cmd in user.into_iter().chain(default) {
            let Some(chord) = wanted(cmd) else { continue };
            match keys.by_chord.get(&chord) {
                Some(kept) => keys.conflicts.push(Conflict {
                    chord: chord.label(),
                    kept,
                    dropped: cmd.id,
                }),
                None => {
                    keys.by_chord.insert(chord.clone(), cmd.id);
                    keys.by_command.insert(cmd.id, chord);
                }
            }
        }
        keys
    }

    /// The command a chord runs.
    pub fn command(&self, chord: &Chord) -> Option<&'static str> {
        self.by_chord.get(&chord.clone().normalized()).copied()
    }

    /// The chord that runs a command, for the palette.
    pub fn chord(&self, id: &str) -> Option<&Chord> {
        self.by_command.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_hotkeys_become_global_shortcuts() {
        let g = |t: &str| global_hotkey(t);
        assert_eq!(g(""), Ok(None));
        assert_eq!(g("  "), Ok(None));
        assert_eq!(
            g("CmdOrCtrl+Alt+Space").unwrap().as_deref(),
            Some("CmdOrCtrl+Alt+Space")
        );
        assert_eq!(
            g("Mod+Shift+m").unwrap().as_deref(),
            Some("CmdOrCtrl+Shift+KeyM")
        );
        assert_eq!(g("Alt+3").unwrap().as_deref(), Some("Alt+Digit3"));
        assert_eq!(
            g("Ctrl+Alt+F12").unwrap().as_deref(),
            Some("CmdOrCtrl+Alt+F12")
        );
        assert_eq!(g("Mod+,").unwrap().as_deref(), Some("CmdOrCtrl+Comma"));
        assert!(g("Shift+K").is_err(), "no Ctrl/Cmd or Alt");
        assert!(g("K").is_err());
        assert!(g("Mod+Hyper+K").is_err(), "unknown modifier");
        assert!(
            g("Mod+Escape").is_err(),
            "not a key the shortcut crate takes"
        );
        assert!(g("Mod+F25").is_err());
    }

    fn chord(t: &str) -> Chord {
        Chord::parse(t).unwrap()
    }

    #[test]
    fn chords_parse() {
        assert_eq!(
            chord("Mod+Shift+F"),
            Chord {
                primary: true,
                shift: true,
                alt: false,
                key: "f".into()
            }
        );
        assert_eq!(chord("Ctrl+,").key, ",");
        assert_eq!(chord("Mod++").key, "+");
        assert_eq!(chord("cmd+alt+K"), chord("Ctrl+Option+k"));
        assert!(Chord::parse("Hyper+K").is_none());
        assert!(Chord::parse("").is_none());
    }

    #[test]
    fn every_default_key_parses_and_ids_are_unique() {
        let mut ids: Vec<&str> = COMMANDS.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), COMMANDS.len());
        for cmd in COMMANDS.iter().filter(|c| !c.keys.is_empty()) {
            assert!(Chord::parse(cmd.keys).is_some(), "{}", cmd.id);
        }
        let keys = Hotkeys::new(&BTreeMap::new());
        assert!(keys.conflicts.is_empty(), "{:?}", keys.conflicts);
        assert_eq!(keys.command(&chord("Mod+P")), Some("palette.open"));
    }

    #[test]
    fn zoom_keys_work_on_every_layout() {
        let keys = Hotkeys::new(&BTreeMap::new());
        for (typed, id) in [
            ("Mod+=", "view.zoom_in"),
            ("Mod+Shift++", "view.zoom_in"),
            ("Mod++", "view.zoom_in"),
            ("Mod+-", "view.zoom_out"),
            ("Mod+Shift+_", "view.zoom_out"),
            ("Mod+0", "view.zoom_reset"),
            ("Mod+Shift+E", "sidebar.toggle"),
            ("Mod+Shift+R", "panel.toggle"),
        ] {
            assert_eq!(keys.command(&chord(typed)), Some(id), "{typed}");
        }
        // Split right keeps Mod+\.
        assert_eq!(keys.command(&chord("Mod+\\")), Some("split.right"));
    }

    #[test]
    fn overrides_win_and_conflicts_are_reported() {
        let overrides = BTreeMap::from([
            ("pane.tags".to_owned(), "Mod+P".to_owned()),
            ("note.save".to_owned(), String::new()),
            ("nope".to_owned(), "Mod+K".to_owned()),
            ("pane.history".to_owned(), "Wat+K".to_owned()),
        ]);
        let keys = Hotkeys::new(&overrides);
        assert_eq!(keys.command(&chord("Mod+P")), Some("pane.tags"));
        assert_eq!(
            keys.conflicts,
            [Conflict {
                chord: chord("Mod+P").label(),
                kept: "pane.tags",
                dropped: "palette.open"
            }]
        );
        assert_eq!(keys.command(&chord("Mod+S")), None, "unbound");
        assert_eq!(keys.invalid.len(), 2);
    }
}
