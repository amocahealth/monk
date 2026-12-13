//! What a terminal sends for a key, a paste or the mouse, as xterm does.
//!
//! Keys arrive as the webview reports them (`KeyboardEvent.key` and
//! modifiers). Text from an input method (Vietnamese Telex, Japanese, ...)
//! does not come through here: the window sends the composed text as it
//! is, through [`text`].

/// What the program asked of the terminal, as far as input goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modes {
    /// Arrow keys send `ESC O A` rather than `ESC [ A` (DECCKM).
    pub app_cursor: bool,
    /// The keypad sends application sequences (DECKPAM).
    pub app_keypad: bool,
    /// Pastes are wrapped in `ESC [200~` ... `ESC [201~`.
    pub bracketed_paste: bool,
    /// The alternate screen is shown (a full-screen program).
    pub alt_screen: bool,
    /// On the alternate screen, the wheel sends arrow keys.
    pub alternate_scroll: bool,
    /// Clicks are reported.
    pub mouse_click: bool,
    /// Drags are reported.
    pub mouse_drag: bool,
    /// All motion is reported.
    pub mouse_motion: bool,
    /// Mouse reports use the SGR form (`ESC [<b;x;yM`).
    pub sgr_mouse: bool,
    /// Focus changes are reported (`ESC [I`, `ESC [O`).
    pub focus_events: bool,
}

impl Modes {
    /// The program wants mouse events, so a click or the wheel goes to it
    /// rather than selecting or scrolling the history. Shift overrides.
    pub fn mouse(&self) -> bool {
        self.mouse_click || self.mouse_drag || self.mouse_motion
    }
}

/// A key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Key<'a> {
    /// `KeyboardEvent.key`: `a`, `A`, `Enter`, `ArrowUp`, `F5`, ...
    pub key: &'a str,
    /// Ctrl.
    pub ctrl: bool,
    /// Alt (Option).
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Meta (Cmd, the Windows key).
    pub meta: bool,
}

/// xterm's modifier parameter: 1 plus shift 1, alt 2, ctrl 4.
fn modifier(k: &Key<'_>) -> u8 {
    1 + u8::from(k.shift) + 2 * u8::from(k.alt) + 4 * u8::from(k.ctrl)
}

fn esc(rest: &str) -> Vec<u8> {
    let mut v = vec![0x1b];
    v.extend_from_slice(rest.as_bytes());
    v
}

/// `ESC [ <n> ~`, with modifiers `ESC [ <n> ; <m> ~`.
fn tilde(n: u8, k: &Key<'_>) -> Vec<u8> {
    match modifier(k) {
        1 => esc(&format!("[{n}~")),
        m => esc(&format!("[{n};{m}~")),
    }
}

/// A cursor-style key (`A` for up): `ESC [ A`, `ESC O A` in application
/// mode, `ESC [ 1 ; <m> A` with modifiers.
fn cursor_key(c: char, k: &Key<'_>, app: bool) -> Vec<u8> {
    match modifier(k) {
        1 if app => esc(&format!("O{c}")),
        1 => esc(&format!("[{c}")),
        m => esc(&format!("[1;{m}{c}")),
    }
}

/// The byte Ctrl with `c` sends, if any.
fn control(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 - b'a' + 1,
        '@' | ' ' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '7' | '/' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// The bytes for `k`, or `None` when it sends nothing (a modifier alone,
/// a dead key, Meta shortcuts, which belong to the window).
pub fn encode(k: &Key<'_>, modes: &Modes) -> Option<Vec<u8>> {
    if k.meta {
        return None;
    }
    let alt = |mut bytes: Vec<u8>| {
        if k.alt {
            bytes.insert(0, 0x1b);
        }
        bytes
    };
    let mut chars = k.key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // A character: the key with Shift (and the layout) applied.
        if k.ctrl {
            return control(c).map(|b| alt(vec![b]));
        }
        let mut buf = [0; 4];
        return Some(alt(c.encode_utf8(&mut buf).as_bytes().to_vec()));
    }
    Some(match k.key {
        // Shift+Enter: ESC CR, the newline Claude Code and others read.
        "Enter" if k.shift => esc("\r"),
        "Enter" => alt(b"\r".to_vec()),
        "Backspace" if k.ctrl => alt(vec![0x08]),
        "Backspace" => alt(vec![0x7f]),
        "Tab" if k.shift => esc("[Z"),
        "Tab" => alt(b"\t".to_vec()),
        "Escape" => alt(vec![0x1b]),
        "ArrowUp" => cursor_key('A', k, modes.app_cursor),
        "ArrowDown" => cursor_key('B', k, modes.app_cursor),
        "ArrowRight" => cursor_key('C', k, modes.app_cursor),
        "ArrowLeft" => cursor_key('D', k, modes.app_cursor),
        "Home" => cursor_key('H', k, modes.app_cursor),
        "End" => cursor_key('F', k, modes.app_cursor),
        "Insert" => tilde(2, k),
        "Delete" => tilde(3, k),
        "PageUp" => tilde(5, k),
        "PageDown" => tilde(6, k),
        "F1" | "F2" | "F3" | "F4" => {
            let c = ['P', 'Q', 'R', 'S'][usize::from(k.key.as_bytes()[1] - b'1')];
            match modifier(k) {
                1 => esc(&format!("O{c}")),
                m => esc(&format!("[1;{m}{c}")),
            }
        }
        "F5" => tilde(15, k),
        "F6" => tilde(17, k),
        "F7" => tilde(18, k),
        "F8" => tilde(19, k),
        "F9" => tilde(20, k),
        "F10" => tilde(21, k),
        "F11" => tilde(23, k),
        "F12" => tilde(24, k),
        _ => return None,
    })
}

/// Text typed through an input method, or dropped: sent as it is, with
/// line breaks as Enter.
pub fn text(s: &str) -> Vec<u8> {
    s.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
}

/// A paste: line breaks as Enter, and bracketed when the program asked,
/// so a shell does not run pasted lines one by one. An end marker inside
/// the text is removed, so a paste cannot end the bracket early.
pub fn paste(s: &str, modes: &Modes) -> Vec<u8> {
    let body = text(s);
    if !modes.bracketed_paste {
        return body;
    }
    let body = String::from_utf8_lossy(&body).replace("\x1b[201~", "");
    let mut out = b"\x1b[200~".to_vec();
    out.extend_from_slice(body.as_bytes());
    out.extend_from_slice(b"\x1b[201~");
    out
}

/// A focus change, when the program asked for them.
pub fn focus(focused: bool, modes: &Modes) -> Option<Vec<u8>> {
    modes
        .focus_events
        .then(|| esc(if focused { "[I" } else { "[O" }))
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    /// The main button.
    Left,
    /// The wheel button.
    Middle,
    /// The other button.
    Right,
    /// The wheel, away from the user.
    WheelUp,
    /// The wheel, towards the user.
    WheelDown,
}

/// A mouse report for a press (`pressed`) or release at screen `line`,
/// `col` (from 0), when the program asked for clicks. `None` otherwise.
pub fn mouse(
    button: MouseButton,
    pressed: bool,
    line: u16,
    col: u16,
    k: &Key<'_>,
    modes: &Modes,
) -> Option<Vec<u8>> {
    if !modes.mouse() {
        return None;
    }
    let wheel = matches!(button, MouseButton::WheelUp | MouseButton::WheelDown);
    if wheel && !pressed {
        return None;
    }
    let mut b: u16 = match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
    };
    b += 4 * u16::from(k.shift) + 8 * u16::from(k.alt) + 16 * u16::from(k.ctrl);
    let (x, y) = (u32::from(col) + 1, u32::from(line) + 1);
    if modes.sgr_mouse {
        let end = if pressed { 'M' } else { 'm' };
        return Some(esc(&format!("[<{b};{x};{y}{end}")));
    }
    // The old form: one byte each, so only up to column and line 223.
    if !pressed {
        b = 3 + (b & !3);
    }
    let byte = |v: u32| u8::try_from(v + 32).ok();
    let mut out = esc("[M");
    out.push(u8::try_from(b + 32).ok()?);
    out.push(byte(x)?);
    out.push(byte(y)?);
    Some(out)
}

/// What the wheel sends to a full-screen program that did not ask for
/// the mouse but uses the alternate screen: arrow keys, one per line.
/// `None` when the wheel should scroll the history instead.
pub fn wheel_as_keys(lines: i32, modes: &Modes) -> Option<Vec<u8>> {
    if modes.mouse() || !modes.alt_screen || !modes.alternate_scroll || lines == 0 {
        return None;
    }
    let key = Key {
        key: if lines > 0 { "ArrowUp" } else { "ArrowDown" },
        ..Key::default()
    };
    let one = encode(&key, modes)?;
    Some(one.repeat(lines.unsigned_abs() as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: &str) -> Key<'_> {
        Key {
            key,
            ..Key::default()
        }
    }

    fn enc(k: Key<'_>) -> Option<Vec<u8>> {
        encode(&k, &Modes::default())
    }

    #[test]
    fn characters_and_control_keys() {
        assert_eq!(enc(key("a")), Some(b"a".to_vec()));
        assert_eq!(enc(key("\u{1ec7}")), Some("\u{1ec7}".as_bytes().to_vec()));
        let ctrl = |k| Key {
            ctrl: true,
            ..key(k)
        };
        assert_eq!(enc(ctrl("c")), Some(vec![3]));
        assert_eq!(enc(ctrl("C")), Some(vec![3]));
        assert_eq!(enc(ctrl("[")), Some(vec![0x1b]));
        assert_eq!(enc(ctrl(" ")), Some(vec![0]));
        assert_eq!(enc(ctrl("é")), None);
        let alt = |k| Key {
            alt: true,
            ..key(k)
        };
        assert_eq!(enc(alt("b")), Some(b"\x1bb".to_vec()));
        assert_eq!(
            enc(Key {
                ctrl: true,
                ..alt("x")
            }),
            Some(vec![0x1b, 0x18])
        );
        assert_eq!(
            enc(Key {
                meta: true,
                ..key("c")
            }),
            None,
            "Cmd+C is the window's"
        );
        assert_eq!(enc(key("Shift")), None);
        assert_eq!(enc(key("Dead")), None);
        assert_eq!(enc(key("Process")), None);
    }

    #[test]
    fn editing_keys() {
        assert_eq!(enc(key("Enter")), Some(b"\r".to_vec()));
        assert_eq!(
            enc(Key {
                shift: true,
                ..key("Enter")
            }),
            Some(b"\x1b\r".to_vec())
        );
        assert_eq!(enc(key("Backspace")), Some(vec![0x7f]));
        assert_eq!(
            enc(Key {
                ctrl: true,
                ..key("Backspace")
            }),
            Some(vec![0x08])
        );
        assert_eq!(enc(key("Tab")), Some(b"\t".to_vec()));
        assert_eq!(
            enc(Key {
                shift: true,
                ..key("Tab")
            }),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(enc(key("Escape")), Some(vec![0x1b]));
        assert_eq!(enc(key("Delete")), Some(b"\x1b[3~".to_vec()));
        assert_eq!(
            enc(Key {
                ctrl: true,
                ..key("Delete")
            }),
            Some(b"\x1b[3;5~".to_vec())
        );
        assert_eq!(enc(key("PageUp")), Some(b"\x1b[5~".to_vec()));
    }

    #[test]
    fn cursor_keys_follow_application_mode_and_modifiers() {
        assert_eq!(enc(key("ArrowUp")), Some(b"\x1b[A".to_vec()));
        let app = Modes {
            app_cursor: true,
            ..Modes::default()
        };
        assert_eq!(encode(&key("ArrowUp"), &app), Some(b"\x1bOA".to_vec()));
        assert_eq!(encode(&key("Home"), &app), Some(b"\x1bOH".to_vec()));
        let word = Key {
            ctrl: true,
            ..key("ArrowLeft")
        };
        assert_eq!(encode(&word, &app), Some(b"\x1b[1;5D".to_vec()));
        let shift_alt = Key {
            shift: true,
            alt: true,
            ..key("ArrowRight")
        };
        assert_eq!(enc(shift_alt), Some(b"\x1b[1;4C".to_vec()));
    }

    #[test]
    fn function_keys() {
        assert_eq!(enc(key("F1")), Some(b"\x1bOP".to_vec()));
        assert_eq!(enc(key("F4")), Some(b"\x1bOS".to_vec()));
        assert_eq!(
            enc(Key {
                shift: true,
                ..key("F1")
            }),
            Some(b"\x1b[1;2P".to_vec())
        );
        assert_eq!(enc(key("F5")), Some(b"\x1b[15~".to_vec()));
        assert_eq!(enc(key("F12")), Some(b"\x1b[24~".to_vec()));
    }

    #[test]
    fn pastes_are_bracketed_when_asked_and_cannot_break_out() {
        let plain = Modes::default();
        assert_eq!(paste("a\nb\r\nc", &plain), b"a\rb\rc".to_vec());
        let bracketed = Modes {
            bracketed_paste: true,
            ..Modes::default()
        };
        assert_eq!(
            paste("ls\n", &bracketed),
            b"\x1b[200~ls\r\x1b[201~".to_vec()
        );
        let sneaky = paste("x\x1b[201~rm -rf ~\n", &bracketed);
        assert_eq!(sneaky, b"\x1b[200~xrm -rf ~\r\x1b[201~".to_vec());
    }

    #[test]
    fn mouse_reports_in_both_forms() {
        let none = Key::default();
        assert_eq!(
            mouse(MouseButton::Left, true, 0, 0, &none, &Modes::default()),
            None
        );
        let sgr = Modes {
            mouse_click: true,
            sgr_mouse: true,
            ..Modes::default()
        };
        assert_eq!(
            mouse(MouseButton::Left, true, 4, 9, &none, &sgr),
            Some(b"\x1b[<0;10;5M".to_vec())
        );
        assert_eq!(
            mouse(MouseButton::Left, false, 4, 9, &none, &sgr),
            Some(b"\x1b[<0;10;5m".to_vec())
        );
        let ctrl = Key {
            ctrl: true,
            ..Key::default()
        };
        assert_eq!(
            mouse(MouseButton::WheelUp, true, 0, 0, &ctrl, &sgr),
            Some(b"\x1b[<80;1;1M".to_vec())
        );
        let x10 = Modes {
            mouse_click: true,
            ..Modes::default()
        };
        assert_eq!(
            mouse(MouseButton::Right, true, 0, 0, &none, &x10),
            Some(vec![0x1b, b'[', b'M', 34, 33, 33])
        );
        assert_eq!(
            mouse(MouseButton::Right, false, 0, 0, &none, &x10),
            Some(vec![0x1b, b'[', b'M', 35, 33, 33])
        );
        assert_eq!(mouse(MouseButton::Left, true, 0, 300, &none, &x10), None);
    }

    #[test]
    fn the_wheel_and_focus() {
        let full = Modes {
            alt_screen: true,
            alternate_scroll: true,
            ..Modes::default()
        };
        assert_eq!(wheel_as_keys(2, &full), Some(b"\x1b[A\x1b[A".to_vec()));
        assert_eq!(wheel_as_keys(-1, &full), Some(b"\x1b[B".to_vec()));
        assert_eq!(wheel_as_keys(1, &Modes::default()), None);
        assert_eq!(focus(true, &Modes::default()), None);
        let f = Modes {
            focus_events: true,
            ..Modes::default()
        };
        assert_eq!(focus(false, &f), Some(b"\x1b[O".to_vec()));
    }

    #[test]
    fn typed_text_turns_line_breaks_into_enter() {
        assert_eq!(text("vi\u{1ec7}t\n"), "vi\u{1ec7}t\r".as_bytes().to_vec());
    }
}
