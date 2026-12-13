//! The main area's layout: panes side by side (or one above the other),
//! each with tabs of vault files, one of them shown. A pane can stack its
//! tabs: all of them shown as columns that scroll sideways. Saved in
//! `.monk/workspace.json` (see [`crate::panes::Workspace`]): the current
//! layout, restored at start, and named ones to switch between.

use serde::{Deserialize, Serialize};

/// The tab of the graph view. Tabs hold vault paths, or one of these
/// `monk:` names for a view of the app's own.
pub const GRAPH_TAB: &str = "monk:graph";
/// The library of sources (docs/research.md).
pub const LIBRARY_TAB: &str = "monk:library";
/// Claims and evidence: balance, questions, hypotheses, contradictions.
pub const CLAIMS_TAB: &str = "monk:claims";
/// Bridges between fields: suggestions, concepts and ontologies, the field map.
pub const BRIDGES_TAB: &str = "monk:bridges";

/// The title of an app tab (`Graph`, `Library`); `None` for a vault path.
/// A terminal's tab (`monk:term/<id>`) is `Terminal`; the window shows
/// the terminal's own name instead when it has the terminal.
pub fn app_tab_title(tab: &str) -> Option<&'static str> {
    Some(match tab {
        GRAPH_TAB => "Graph",
        LIBRARY_TAB => "Library",
        CLAIMS_TAB => "Claims and evidence",
        BRIDGES_TAB => "Bridges",
        _ if tab.starts_with(crate::terminal::TAB_PREFIX) => "Terminal",
        _ => return None,
    })
}

/// A tab of the app's own, not a vault file.
pub fn is_app_tab(tab: &str) -> bool {
    tab.starts_with("monk:")
}

/// How the panes are split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Side by side.
    #[default]
    Right,
    /// One above the other.
    Down,
}

/// A pane: its tabs and which one is shown.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pane {
    /// Vault paths, in tab order.
    pub tabs: Vec<String>,
    /// The shown tab, an index in `tabs`.
    pub active: usize,
    /// All tabs shown at once, as columns.
    pub stacked: bool,
}

impl Pane {
    /// The shown tab's path, if the pane has any tabs.
    pub fn current(&self) -> Option<&str> {
        self.tabs.get(self.active).map(String::as_str)
    }
}

/// The editor area: its panes, which one is active, and how they are split.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// Never empty.
    pub panes: Vec<Pane>,
    /// The pane keys and commands act on, an index in `panes`.
    pub active: usize,
    /// How the panes are laid out.
    pub direction: Direction,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout {
            panes: vec![Pane::default()],
            active: 0,
            direction: Direction::Right,
        }
    }
}

impl Layout {
    /// The file shown in the active pane.
    pub fn current(&self) -> Option<&str> {
        self.panes.get(self.active)?.current()
    }

    fn pane(&mut self) -> &mut Pane {
        self.fix();
        &mut self.panes[self.active]
    }

    /// Indices back in range after a load or a removal.
    pub fn fix(&mut self) {
        if self.panes.is_empty() {
            self.panes.push(Pane::default());
        }
        self.active = self.active.min(self.panes.len() - 1);
        for p in &mut self.panes {
            // Each file once per pane (a hand-edited file may repeat one).
            let mut seen = std::collections::HashSet::new();
            p.tabs.retain(|t| seen.insert(t.clone()));
            p.active = p.active.min(p.tabs.len().saturating_sub(1));
        }
    }

    /// Show `path` in the active pane: its tab if it has one, else in
    /// place of the shown tab (a new tab when the pane has none).
    pub fn open(&mut self, path: &str) {
        let pane = self.pane();
        if let Some(i) = pane.tabs.iter().position(|t| t == path) {
            pane.active = i;
        } else if pane.tabs.is_empty() {
            pane.tabs.push(path.to_owned());
            pane.active = 0;
        } else {
            let i = pane.active;
            pane.tabs[i] = path.to_owned();
        }
    }

    /// Show `path` in a new tab after the shown one (or its tab, if the
    /// active pane has one).
    pub fn open_in_tab(&mut self, path: &str) {
        let pane = self.pane();
        if let Some(i) = pane.tabs.iter().position(|t| t == path) {
            pane.active = i;
            return;
        }
        let at = if pane.tabs.is_empty() {
            0
        } else {
            pane.active + 1
        };
        pane.tabs.insert(at, path.to_owned());
        pane.active = at;
    }

    /// Make tab `tab` of pane `pane` the shown one, and that pane active.
    pub fn select(&mut self, pane: usize, tab: usize) {
        if let Some(p) = self.panes.get_mut(pane)
            && tab < p.tabs.len()
        {
            p.active = tab;
            self.active = pane;
        }
    }

    /// Close a tab. A pane left without tabs closes too, unless it is the
    /// last one.
    pub fn close(&mut self, pane: usize, tab: usize) {
        let Some(p) = self.panes.get_mut(pane) else {
            return;
        };
        if tab >= p.tabs.len() {
            return;
        }
        p.tabs.remove(tab);
        if tab < p.active || p.active >= p.tabs.len() {
            p.active = p.active.saturating_sub(1);
        }
        if p.tabs.is_empty() && self.panes.len() > 1 {
            self.panes.remove(pane);
            if pane < self.active || self.active >= self.panes.len() {
                self.active = self.active.saturating_sub(1);
            }
        }
        self.fix();
    }

    /// Close the active pane's shown tab.
    pub fn close_current(&mut self) {
        self.fix();
        let pane = self.active;
        let tab = self.panes[pane].active;
        self.close(pane, tab);
    }

    /// The next (or, `back`, the previous) tab of the active pane, round.
    pub fn cycle(&mut self, back: bool) {
        let pane = self.pane();
        let n = pane.tabs.len();
        if n > 1 {
            pane.active = if back {
                (pane.active + n - 1) % n
            } else {
                (pane.active + 1) % n
            };
        }
    }

    /// A new pane after the active one, showing what it shows, and active.
    /// All panes then split `direction`.
    pub fn split(&mut self, direction: Direction) {
        self.fix();
        let shown = self.current().map(str::to_owned);
        self.direction = direction;
        let at = self.active + 1;
        self.panes.insert(
            at,
            Pane {
                tabs: shown.into_iter().collect(),
                active: 0,
                stacked: false,
            },
        );
        self.active = at;
    }

    /// Close the active pane and its tabs, unless it is the only one.
    pub fn close_pane(&mut self) {
        self.fix();
        if self.panes.len() > 1 {
            self.panes.remove(self.active);
            self.fix();
        }
    }

    /// The next pane becomes active, round.
    pub fn focus_next(&mut self) {
        self.fix();
        self.active = (self.active + 1) % self.panes.len();
    }

    /// Stack or unstack the active pane's tabs.
    pub fn toggle_stacked(&mut self) {
        let pane = self.pane();
        pane.stacked = !pane.stacked;
    }

    /// Drop tabs whose file is gone (a layout restored after files moved
    /// outside the app), and panes left empty.
    pub fn retain(&mut self, exists: impl Fn(&str) -> bool) {
        for p in &mut self.panes {
            let shown = p.current().map(str::to_owned);
            p.tabs.retain(|t| exists(t));
            p.active = shown
                .and_then(|s| p.tabs.iter().position(|t| *t == s))
                .unwrap_or(0);
        }
        if self.panes.len() > 1 {
            // By position, not by value: two panes can show the same tabs.
            let before = self.active;
            let mut kept_before = 0;
            let mut i = 0;
            self.panes.retain(|p| {
                let keep = !p.tabs.is_empty();
                if keep && i < before {
                    kept_before += 1;
                }
                i += 1;
                keep
            });
            self.active = kept_before;
        }
        self.fix();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retain_keeps_the_active_pane_among_equal_ones() {
        let mut l = Layout::default();
        l.open("a.md");
        l.split(Direction::Right);
        l.split(Direction::Right);
        assert_eq!(l.active, 2);
        l.retain(|_| true);
        assert_eq!(l.active, 2, "three panes show a.md; the third stays active");
        // A pane emptied before the active one shifts it left.
        l.panes[0].tabs = vec!["gone.md".into()];
        l.retain(|t| t != "gone.md");
        assert_eq!((l.panes.len(), l.active), (2, 1));
        // The active pane emptied: the one after it takes over.
        l.active = 0;
        l.panes[0].tabs = vec!["gone.md".into()];
        l.retain(|t| t != "gone.md");
        assert_eq!((l.panes.len(), l.active), (1, 0));
    }

    #[test]
    fn split_survives_an_active_index_out_of_range() {
        let mut l = Layout::default();
        l.open("a.md");
        l.active = 9;
        l.split(Direction::Down);
        assert_eq!((l.panes.len(), l.active), (2, 1));
    }

    fn tabs(l: &Layout) -> Vec<Vec<&str>> {
        l.panes
            .iter()
            .map(|p| p.tabs.iter().map(String::as_str).collect())
            .collect()
    }

    #[test]
    fn open_replaces_the_shown_tab_and_open_in_tab_adds_one() {
        let mut l = Layout::default();
        assert_eq!(l.current(), None);
        l.open("a.md");
        l.open("b.md");
        assert_eq!(tabs(&l), [["b.md"]]);
        l.open_in_tab("c.md");
        l.open_in_tab("d.md");
        assert_eq!(tabs(&l), [["b.md", "c.md", "d.md"]]);
        assert_eq!(l.current(), Some("d.md"));
        // An open tab is selected, not opened twice.
        l.open("b.md");
        assert_eq!(l.current(), Some("b.md"));
        l.open_in_tab("c.md");
        assert_eq!(tabs(&l), [["b.md", "c.md", "d.md"]]);
        assert_eq!(l.panes[0].active, 1);
    }

    #[test]
    fn closing_keeps_a_sensible_tab_shown() {
        let mut l = Layout::default();
        for t in ["a", "b", "c"] {
            l.open_in_tab(t);
        }
        l.select(0, 1);
        l.close(0, 0);
        assert_eq!(l.current(), Some("b"), "a tab before it closed");
        l.close_current();
        assert_eq!(l.current(), Some("c"));
        l.close_current();
        assert_eq!(l.current(), None);
        assert_eq!(l.panes.len(), 1, "the last pane stays");
        l.cycle(false);
        l.close(3, 3); // out of range: nothing
    }

    #[test]
    fn cycling_wraps() {
        let mut l = Layout::default();
        for t in ["a", "b", "c"] {
            l.open_in_tab(t);
        }
        l.cycle(false);
        assert_eq!(l.current(), Some("a"));
        l.cycle(true);
        assert_eq!(l.current(), Some("c"));
    }

    #[test]
    fn splits_copy_the_shown_file_and_close_when_empty() {
        let mut l = Layout::default();
        l.open("a");
        l.split(Direction::Down);
        assert_eq!(l.direction, Direction::Down);
        assert_eq!(tabs(&l), [["a"], ["a"]]);
        assert_eq!(l.active, 1);
        l.open("b");
        assert_eq!(tabs(&l), [["a"], ["b"]]);
        l.focus_next();
        assert_eq!(l.current(), Some("a"));
        l.focus_next();
        l.close_current();
        assert_eq!(tabs(&l), [["a"]], "an empty pane closes");
        assert_eq!(l.active, 0);
        l.split(Direction::Right);
        l.close_pane();
        l.close_pane();
        assert_eq!(l.panes.len(), 1);
    }

    #[test]
    fn closing_an_earlier_pane_keeps_the_active_one() {
        let mut l = Layout::default();
        l.open("a");
        l.split(Direction::Right);
        l.open("b");
        l.split(Direction::Right);
        l.open("c");
        l.close(0, 0);
        assert_eq!(l.current(), Some("c"));
        assert_eq!(l.active, 1);
    }

    #[test]
    fn stacking_is_per_pane() {
        let mut l = Layout::default();
        l.open("a.md");
        l.split(Direction::Right);
        l.toggle_stacked();
        assert!(l.panes[1].stacked && !l.panes[0].stacked);
        l.toggle_stacked();
        assert!(!l.panes[1].stacked);
    }

    #[test]
    fn a_restored_layout_drops_missing_files() {
        let mut l = Layout::default();
        l.open("gone");
        l.split(Direction::Right);
        l.open_in_tab("x");
        l.open_in_tab("y");
        l.select(1, 1);
        l.retain(|p| p != "gone");
        assert_eq!(tabs(&l), [["x", "y"]]);
        assert_eq!(l.current(), Some("x"));
        assert_eq!(l.active, 0);
    }

    #[test]
    fn serializes_and_reads_back() {
        let mut l = Layout::default();
        l.open("a");
        l.split(Direction::Down);
        l.open_in_tab("b");
        l.toggle_stacked();
        let json = serde_json::to_string(&l).unwrap();
        assert!(json.contains("\"down\""));
        let back: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(back, l);
        // Missing or odd fields fall back, and indices are fixed.
        let mut odd: Layout = serde_json::from_str(r#"{"panes": [], "active": 7}"#).unwrap();
        odd.fix();
        assert_eq!(odd, Layout::default());
    }
}
