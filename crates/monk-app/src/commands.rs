//! Every action the window offers, by id: what the command palette lists
//! and what hotkeys run. Default keys can be changed or removed in
//! `[app.hotkeys]` (`"pane.outline" = "Mod+Shift+L"`, `"" ` to unbind);
//! two commands on one chord is reported, and the first one keeps it.

use std::collections::BTreeMap;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Command {
    pub id: &'static str,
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
    c("search.open", "Search the vault", "Mod+Shift+F"),
    c("vault.switch", "Open another vault", "Mod+Shift+O"),
    c("settings.open", "Open settings", "Mod+,"),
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
    c("snippets.reload", "Reload CSS snippets", ""),
    c("agent.open", "Ask the agent", "Mod+Shift+A"),
];

pub fn find(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

/// A key with modifiers. `key` is lower-case: a character, or a name such
/// as `tab`, `enter`, `escape`, `arrowup`, `f5`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Chord {
    /// Ctrl, or Cmd on macOS.
    pub primary: bool,
    pub shift: bool,
    pub alt: bool,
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

/// A chord two commands wanted, and who got it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conflict {
    pub chord: String,
    pub kept: &'static str,
    pub dropped: &'static str,
}

/// The keys in force: defaults with `[app.hotkeys]` applied.
#[derive(Debug, Clone, Default)]
pub struct Hotkeys {
    by_chord: BTreeMap<Chord, &'static str>,
    by_command: BTreeMap<&'static str, Chord>,
    /// `[app.hotkeys]` entries that name no command or no valid chord.
    pub invalid: Vec<String>,
    pub conflicts: Vec<Conflict>,
}

impl Hotkeys {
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
        self.by_chord.get(chord).copied()
    }

    /// The chord that runs a command, for the palette.
    pub fn chord(&self, id: &str) -> Option<&Chord> {
        self.by_command.get(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
