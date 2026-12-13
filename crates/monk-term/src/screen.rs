//! What a terminal shows, as data the window draws: a [`Snapshot`] of the
//! visible rows (runs of text in one style) and the cursor.

use alacritty_terminal::event::{EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{self, NamedColor, Processor};

use crate::events::Listener;
use crate::keys::Modes;

/// Lines of history kept above the screen.
pub(crate) const HISTORY: usize = 10_000;

/// A colour as the program asked for it. The theme decides what the
/// default colours and the 16 ANSI colours look like; the rest are exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Color {
    /// The default text colour.
    #[default]
    Fg,
    /// The default background.
    Bg,
    /// ANSI colour 0-15 (8-15 the bright ones).
    Ansi(u8),
    /// xterm colour 16-255.
    Indexed(u8),
    /// A true colour.
    Rgb(u8, u8, u8),
}

/// How a run of text looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Style {
    /// Text colour (inverse video already applied).
    pub fg: Color,
    /// Background (inverse video already applied).
    pub bg: Color,
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
    /// Underlined (any kind).
    pub underline: bool,
    /// Faint.
    pub dim: bool,
    /// Struck through.
    pub strike: bool,
    /// Inside the user's selection.
    pub selected: bool,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            fg: Color::Fg,
            bg: Color::Bg,
            bold: false,
            italic: false,
            underline: false,
            dim: false,
            strike: false,
            selected: false,
        }
    }
}

impl Style {
    /// A cell in this style shows nothing when it holds a space.
    fn blank(&self) -> bool {
        self.bg == Color::Bg && !self.underline && !self.strike && !self.selected
    }
}

/// Text in one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The characters (a wide character once, not with its spacer).
    pub text: String,
    /// Columns it covers (a wide character counts two).
    pub cells: u16,
    /// How it looks.
    pub style: Style,
}

/// One screen line: its runs, without the blank cells at its end.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Row {
    /// Left to right.
    pub runs: Vec<Run>,
}

impl Row {
    /// The line's text.
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// The cursor's look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    /// A filled cell.
    Block,
    /// A line under the cell.
    Underline,
    /// A bar before the cell.
    Beam,
    /// An outlined cell (the window does not have focus).
    HollowBlock,
}

/// Where the cursor is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    /// Screen line, from the top.
    pub line: u16,
    /// Column, from the left.
    pub col: u16,
    /// Its look.
    pub shape: CursorShape,
}

/// What the screen shows now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    /// Columns.
    pub cols: u16,
    /// Lines.
    pub rows: u16,
    /// Each screen line, top first.
    pub lines: Vec<Row>,
    /// The cursor, unless it is hidden or scrolled out of view.
    pub cursor: Option<Cursor>,
    /// Lines scrolled back into history (0: at the bottom).
    pub display_offset: usize,
    /// Lines of history there are.
    pub history: usize,
    /// What the program asked of the terminal.
    pub modes: Modes,
}

/// The modes that change what keys, pastes and the wheel send.
pub(crate) fn modes_of(mode: TermMode) -> Modes {
    Modes {
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        app_keypad: mode.contains(TermMode::APP_KEYPAD),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        alt_screen: mode.contains(TermMode::ALT_SCREEN),
        alternate_scroll: mode.contains(TermMode::ALTERNATE_SCROLL),
        mouse_click: mode.contains(TermMode::MOUSE_REPORT_CLICK),
        mouse_drag: mode.contains(TermMode::MOUSE_DRAG),
        mouse_motion: mode.contains(TermMode::MOUSE_MOTION),
        sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
        focus_events: mode.contains(TermMode::FOCUS_IN_OUT),
    }
}

/// `color` as a [`Color`], with what the program set through OSC 4/10/11
/// taking the place of the theme's, and whether it is a dim one.
fn color_of<T>(term: &Term<T>, color: ansi::Color) -> (Color, bool) {
    let custom = |i: usize| term.colors()[i].map(|c| Color::Rgb(c.r, c.g, c.b));
    match color {
        ansi::Color::Spec(c) => (Color::Rgb(c.r, c.g, c.b), false),
        ansi::Color::Indexed(i) if i < 16 => (custom(i.into()).unwrap_or(Color::Ansi(i)), false),
        ansi::Color::Indexed(i) => (custom(i.into()).unwrap_or(Color::Indexed(i)), false),
        ansi::Color::Named(n) => {
            let i = n as usize;
            match n {
                NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => {
                    (custom(256).unwrap_or(Color::Fg), false)
                }
                NamedColor::DimForeground => (custom(256).unwrap_or(Color::Fg), true),
                NamedColor::Background => (custom(257).unwrap_or(Color::Bg), false),
                _ if i < 16 => (custom(i).unwrap_or(Color::Ansi(i as u8)), false),
                // DimBlack .. DimWhite follow Cursor: ANSI 0-7, faint.
                _ => {
                    let base = i.saturating_sub(NamedColor::DimBlack as usize).min(7);
                    (custom(base).unwrap_or(Color::Ansi(base as u8)), true)
                }
            }
        }
    }
}

/// The visible screen of `term`.
pub(crate) fn snapshot<T: EventListener>(term: &Term<T>) -> Snapshot {
    let content = term.renderable_content();
    let offset = content.display_offset;
    let selection = content.selection;
    let (cols, rows) = (term.columns(), term.screen_lines());
    let grid = term.grid();
    let mut lines = Vec::with_capacity(rows);
    for screen_line in 0..rows {
        let line = Line(screen_line as i32 - offset as i32);
        let row = &grid[line];
        let mut runs: Vec<Run> = Vec::new();
        for col in 0..cols {
            let cell = &row[Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let (mut fg, fg_dim) = color_of(term, cell.fg);
            let (mut bg, _) = color_of(term, cell.bg);
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if cell.flags.contains(Flags::HIDDEN) {
                fg = bg;
            }
            let style = Style {
                fg,
                bg,
                bold: cell.flags.contains(Flags::BOLD),
                italic: cell.flags.contains(Flags::ITALIC),
                underline: cell.flags.intersects(Flags::ALL_UNDERLINES),
                dim: fg_dim || cell.flags.contains(Flags::DIM),
                strike: cell.flags.contains(Flags::STRIKEOUT),
                selected: selection.is_some_and(|s| s.contains(Point::new(line, Column(col)))),
            };
            let width: u16 = if cell.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            let ch = if cell.c == '\t' { ' ' } else { cell.c };
            match runs.last_mut() {
                Some(r) if r.style == style => {
                    r.text.push(ch);
                    r.cells += width;
                }
                _ => runs.push(Run {
                    text: ch.to_string(),
                    cells: width,
                    style,
                }),
            }
            if let (Some(r), Some(extra)) = (runs.last_mut(), cell.zerowidth()) {
                r.text.extend(extra);
            }
        }
        trim_end(&mut runs);
        lines.push(Row { runs });
    }
    let cursor = content.cursor;
    let cursor_line = cursor.point.line.0 + offset as i32;
    let shape = match cursor.shape {
        ansi::CursorShape::Block => Some(CursorShape::Block),
        ansi::CursorShape::Underline => Some(CursorShape::Underline),
        ansi::CursorShape::Beam => Some(CursorShape::Beam),
        ansi::CursorShape::HollowBlock => Some(CursorShape::HollowBlock),
        ansi::CursorShape::Hidden => None,
    };
    Snapshot {
        cols: cols as u16,
        rows: rows as u16,
        lines,
        cursor: shape
            .filter(|_| (0..rows as i32).contains(&cursor_line))
            .map(|shape| Cursor {
                line: cursor_line as u16,
                col: cursor.point.column.0 as u16,
                shape,
            }),
        display_offset: offset,
        history: grid.history_size(),
        modes: modes_of(content.mode),
    }
}

/// Drop the blank cells at a line's end.
fn trim_end(runs: &mut Vec<Run>) {
    while let Some(last) = runs.last_mut() {
        if !last.style.blank() {
            return;
        }
        let kept = last.text.trim_end_matches(' ').len();
        let dropped = last.text.len() - kept;
        if dropped == 0 {
            return;
        }
        last.text.truncate(kept);
        last.cells -= dropped as u16;
        if last.text.is_empty() {
            runs.pop();
        }
    }
}

/// The emulator's size for `cols` × `rows`.
pub(crate) struct Size {
    pub(crate) cols: usize,
    pub(crate) rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

pub(crate) fn window_size(cols: u16, rows: u16, cell_w: u16, cell_h: u16) -> WindowSize {
    WindowSize {
        num_lines: rows.max(1),
        num_cols: cols.max(2),
        cell_width: cell_w.max(1),
        cell_height: cell_h.max(1),
    }
}

pub(crate) fn new_term(listener: Listener, size: WindowSize) -> Term<Listener> {
    let config = Config {
        scrolling_history: HISTORY,
        ..Config::default()
    };
    let size = Size {
        cols: size.num_cols.into(),
        rows: size.num_lines.into(),
    };
    Term::new(config, &size, listener)
}

/// Point a selection at screen line `line`, column `col`.
pub(crate) fn point<T>(term: &Term<T>, line: u16, col: u16) -> Point {
    let offset = term.grid().display_offset() as i32;
    let last = term.columns().saturating_sub(1);
    Point::new(
        Line(i32::from(line) - offset),
        Column(usize::from(col).min(last)),
    )
}

/// Start a selection at a screen position (`word`: whole words, as a
/// double click does).
pub(crate) fn select_start<T>(term: &mut Term<T>, line: u16, col: u16, word: bool) {
    let ty = if word {
        SelectionType::Semantic
    } else {
        SelectionType::Simple
    };
    let p = point(term, line, col);
    term.selection = Some(Selection::new(ty, p, Side::Left));
}

/// Move the selection's end to a screen position.
pub(crate) fn select_to<T>(term: &mut Term<T>, line: u16, col: u16) {
    let p = point(term, line, col);
    if let Some(s) = term.selection.as_mut() {
        s.update(p, Side::Right);
    }
}

/// The emulator alone, fed bytes by hand: for tests, and for previews of
/// a terminal's output.
pub struct Screen {
    term: Term<Listener>,
    parser: Processor,
    listener: Listener,
}

impl Screen {
    /// An empty screen of `cols` × `rows`.
    pub fn new(cols: u16, rows: u16) -> Screen {
        let size = window_size(cols, rows, 8, 16);
        let listener = Listener::new(size, Box::new(|| {}));
        Screen {
            term: new_term(listener.clone(), size),
            parser: Processor::new(),
            listener,
        }
    }

    /// Feed it what a program printed.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    /// What it shows.
    pub fn snapshot(&self) -> Snapshot {
        snapshot(&self.term)
    }

    /// Each screen line's text, without trailing blanks, joined by `\n`.
    pub fn text(&self) -> String {
        let s = self.snapshot();
        let mut lines: Vec<String> = s.lines.iter().map(Row::text).collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.join("\n")
    }

    /// Change its size; text wraps again.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let size = window_size(cols, rows, 8, 16);
        self.term.resize(Size {
            cols: size.num_cols.into(),
            rows: size.num_lines.into(),
        });
    }

    /// Scroll back (positive) or forward through history.
    pub fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
    }

    /// The title the program set (OSC 0 or 2).
    pub fn title(&self) -> Option<String> {
        self.listener.title()
    }

    /// How many times the bell rang.
    pub fn bells(&self) -> u64 {
        self.listener.bells()
    }

    /// Select from one screen position to another, inclusive.
    pub fn select(&mut self, from: (u16, u16), to: (u16, u16)) {
        select_start(&mut self.term, from.0, from.1, false);
        select_to(&mut self.term, to.0, to.1);
    }

    /// The selected text.
    pub fn selection_text(&self) -> Option<String> {
        self.term.selection_to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(bytes: &str) -> Screen {
        let mut s = Screen::new(20, 5);
        s.feed(bytes.as_bytes());
        s
    }

    #[test]
    fn text_and_the_cursor_land_where_the_program_put_them() {
        let s = screen("hello\r\nworld\x1b[3;5Hx");
        assert_eq!(s.text(), "hello\nworld\n    x");
        let snap = s.snapshot();
        assert_eq!((snap.cols, snap.rows, snap.lines.len()), (20, 5, 5));
        let c = snap.cursor.unwrap();
        assert_eq!((c.line, c.col, c.shape), (2, 5, CursorShape::Block));
        // Cursor shapes (DECSCUSR) and hiding (DECTCEM).
        let s = screen("\x1b[6 q");
        assert_eq!(s.snapshot().cursor.unwrap().shape, CursorShape::Beam);
        let s = screen("\x1b[?25l");
        assert!(s.snapshot().cursor.is_none());
    }

    #[test]
    fn colours_come_out_as_the_program_asked() {
        let s = screen("\x1b[31mred\x1b[0m \x1b[38;5;208mo\x1b[38;2;1;2;3mrgb\x1b[1;4;7mX");
        let runs = &s.snapshot().lines[0].runs;
        let styled: Vec<(&str, Color)> =
            runs.iter().map(|r| (r.text.as_str(), r.style.fg)).collect();
        assert_eq!(
            styled,
            [
                ("red", Color::Ansi(1)),
                (" ", Color::Fg),
                ("o", Color::Indexed(208)),
                ("rgb", Color::Rgb(1, 2, 3)),
                ("X", Color::Bg)
            ]
        );
        let x = &runs[4].style;
        assert!(x.bold && x.underline, "{x:?}");
        assert_eq!(x.bg, Color::Rgb(1, 2, 3), "inverse swaps the colours");
        // Bright colours are ANSI 8-15; faint text is marked.
        let s = screen("\x1b[92mg\x1b[0;2md");
        let runs = &s.snapshot().lines[0].runs;
        assert_eq!(runs[0].style.fg, Color::Ansi(10));
        assert!(runs[1].style.dim);
    }

    #[test]
    fn a_program_set_colour_wins_over_the_theme() {
        // OSC 4: colour 1 is now pure blue.
        let s = screen("\x1b]4;1;rgb:00/00/ff\x07\x1b[31mx");
        assert_eq!(
            s.snapshot().lines[0].runs[0].style.fg,
            Color::Rgb(0, 0, 255)
        );
    }

    #[test]
    fn wide_characters_take_two_cells_and_trailing_blanks_go() {
        let s = screen("a\u{4e2d}b   ");
        let row = &s.snapshot().lines[0];
        assert_eq!(row.text(), "a\u{4e2d}b");
        assert_eq!(row.runs[0].cells, 4);
        // A coloured background at the end is kept.
        let s = screen("x\x1b[44m  ");
        assert_eq!(s.snapshot().lines[0].runs.len(), 2);
    }

    #[test]
    fn the_alternate_screen_title_and_bell() {
        let mut s = screen("main\x1b]0;my title\x07\x07");
        assert_eq!(s.title().as_deref(), Some("my title"));
        assert_eq!(s.bells(), 1);
        s.feed(b"\x1b[?1049h\x1b[2J\x1b[Hfull screen");
        assert!(s.snapshot().modes.alt_screen);
        assert_eq!(s.text(), "full screen");
        s.feed(b"\x1b[?1049l");
        assert_eq!(s.text(), "main");
    }

    #[test]
    fn modes_follow_the_program() {
        let s = screen("\x1b[?1h\x1b[?2004h\x1b[?1000h\x1b[?1006h");
        let m = s.snapshot().modes;
        assert!(m.app_cursor && m.bracketed_paste && m.mouse_click && m.sgr_mouse);
        assert!(!m.alt_screen && !m.mouse_motion);
    }

    #[test]
    fn history_scrolls_back_and_resizing_rewraps() {
        let mut s = Screen::new(10, 3);
        for i in 0..10 {
            s.feed(format!("line {i}\r\n").as_bytes());
        }
        assert_eq!(s.text(), "line 8\nline 9");
        assert!(s.snapshot().history >= 8);
        s.scroll(2);
        let snap = s.snapshot();
        assert_eq!(snap.display_offset, 2);
        assert_eq!(snap.lines[0].text(), "line 6");
        assert!(snap.cursor.is_none(), "the cursor is below the view");

        let mut s = Screen::new(10, 3);
        s.feed(b"abcdefghijKLM");
        assert_eq!(s.text(), "abcdefghij\nKLM");
        s.resize(20, 3);
        assert_eq!(s.text(), "abcdefghijKLM");
    }

    #[test]
    fn a_selection_is_marked_and_copied() {
        let mut s = screen("hello world\r\nsecond");
        s.select((0, 6), (1, 2));
        assert_eq!(s.selection_text().as_deref(), Some("world\nsec"));
        let snap = s.snapshot();
        let first = &snap.lines[0].runs;
        assert_eq!(first.len(), 2);
        assert!(!first[0].style.selected && first[1].style.selected);
        // A selection that goes on to the next line covers the rest of this one.
        assert_eq!(first[1].text.trim_end(), "world");
        assert_eq!(first[1].cells, 14);
    }
}
