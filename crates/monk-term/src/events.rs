//! What the emulator reports (a title, a bell, the program's exit, an
//! answer it owes the program), kept where the window can read it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoopSender, Msg};
use alacritty_terminal::vte::ansi::Rgb;

/// The colours a program may ask for (OSC 10, 11 and 4): Monk answers
/// with the theme's, so a program that picks light or dark output by the
/// background (Claude Code does) picks right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Default text colour.
    pub fg: (u8, u8, u8),
    /// Default background.
    pub bg: (u8, u8, u8),
    /// The 16 ANSI colours.
    pub ansi: [(u8, u8, u8); 16],
}

impl Default for Palette {
    /// A dark palette (xterm's colours).
    fn default() -> Palette {
        Palette {
            fg: (0xd4, 0xd4, 0xd4),
            bg: (0x1e, 0x1e, 0x1e),
            ansi: [
                (0x00, 0x00, 0x00),
                (0xcd, 0x31, 0x31),
                (0x0d, 0xbc, 0x79),
                (0xe5, 0xe5, 0x10),
                (0x24, 0x72, 0xc8),
                (0xbc, 0x3f, 0xbc),
                (0x11, 0xa8, 0xcd),
                (0xe5, 0xe5, 0xe5),
                (0x66, 0x66, 0x66),
                (0xf1, 0x4c, 0x4c),
                (0x23, 0xd1, 0x8b),
                (0xf5, 0xf5, 0x43),
                (0x3b, 0x8e, 0xea),
                (0xd6, 0x70, 0xd6),
                (0x29, 0xb8, 0xdb),
                (0xe5, 0xe5, 0xe5),
            ],
        }
    }
}

impl Palette {
    /// A light palette, for light themes.
    pub fn light() -> Palette {
        let mut p = Palette {
            fg: (0x1f, 0x1f, 0x1f),
            bg: (0xff, 0xff, 0xff),
            ..Palette::default()
        };
        p.ansi[7] = (0x55, 0x55, 0x55);
        p.ansi[15] = (0x1f, 0x1f, 0x1f);
        p
    }

    /// The RGB of xterm colour `index` (16-255: the cube and the greys;
    /// 0-15 from this palette).
    pub fn xterm(&self, index: u8) -> (u8, u8, u8) {
        let c = self.rgb(index.into());
        (c.r, c.g, c.b)
    }

    /// Colour `index` as the emulator numbers them: 0-15 ANSI, 16-255 the
    /// xterm cube and greys, 256 the foreground, 257 the background, 258
    /// the cursor.
    pub(crate) fn rgb(&self, index: usize) -> Rgb {
        let (r, g, b) = match index {
            0..16 => self.ansi[index],
            16..232 => {
                let i = index - 16;
                let level = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
                (level(i / 36), level((i / 6) % 6), level(i % 6))
            }
            232..256 => {
                let v = (8 + (index - 232) * 10) as u8;
                (v, v, v)
            }
            256 => self.fg,
            257 => self.bg,
            // The cursor, and anything else: the text colour.
            _ => self.fg,
        };
        Rgb { r, g, b }
    }
}

/// How the program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit {
    /// Its exit code; `None` when a signal ended it.
    pub code: Option<i32>,
}

pub(crate) struct Shared {
    title: Mutex<Option<String>>,
    bells: AtomicU64,
    exit: Mutex<Option<Exit>>,
    /// The code from `ChildExit`, published as [`Shared::exit`] once the
    /// emulator has read the program's last output and sent `Exit`.
    child_exit: Mutex<Option<Exit>>,
    generation: AtomicU64,
    last_output: Mutex<Option<Instant>>,
    clipboard: Mutex<Option<String>>,
    pub(crate) palette: Mutex<Palette>,
    pub(crate) size: Mutex<WindowSize>,
    sender: OnceLock<EventLoopSender>,
    on_change: Box<dyn Fn() + Send + Sync>,
}

/// The emulator's event sink, shared with the [`crate::Terminal`].
#[derive(Clone)]
pub(crate) struct Listener(pub(crate) Arc<Shared>);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Listener {
    pub(crate) fn new(size: WindowSize, on_change: Box<dyn Fn() + Send + Sync>) -> Listener {
        Listener(Arc::new(Shared {
            title: Mutex::new(None),
            bells: AtomicU64::new(0),
            exit: Mutex::new(None),
            child_exit: Mutex::new(None),
            generation: AtomicU64::new(0),
            last_output: Mutex::new(None),
            clipboard: Mutex::new(None),
            palette: Mutex::new(Palette::default()),
            size: Mutex::new(size),
            sender: OnceLock::new(),
            on_change,
        }))
    }

    /// Where answers to the program go, once the reader thread exists.
    pub(crate) fn connect(&self, sender: EventLoopSender) {
        let _ = self.0.sender.set(sender);
    }

    pub(crate) fn write(&self, bytes: Vec<u8>) {
        if let Some(s) = self.0.sender.get() {
            let _ = s.send(Msg::Input(bytes.into()));
        }
    }

    pub(crate) fn title(&self) -> Option<String> {
        lock(&self.0.title).clone()
    }

    pub(crate) fn bells(&self) -> u64 {
        self.0.bells.load(Ordering::Relaxed)
    }

    pub(crate) fn exit(&self) -> Option<Exit> {
        *lock(&self.0.exit)
    }

    pub(crate) fn generation(&self) -> u64 {
        self.0.generation.load(Ordering::Relaxed)
    }

    pub(crate) fn last_output(&self) -> Option<Instant> {
        *lock(&self.0.last_output)
    }

    pub(crate) fn take_clipboard(&self) -> Option<String> {
        lock(&self.0.clipboard).take()
    }

    pub(crate) fn changed(&self) {
        self.0.generation.fetch_add(1, Ordering::Relaxed);
        (self.0.on_change)();
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Title(t) => *lock(&self.0.title) = Some(t),
            Event::ResetTitle => *lock(&self.0.title) = None,
            Event::Bell => {
                self.0.bells.fetch_add(1, Ordering::Relaxed);
            }
            Event::PtyWrite(text) => self.write(text.into_bytes()),
            Event::ColorRequest(index, format) => {
                let rgb = lock(&self.0.palette).rgb(index);
                self.write(format(rgb).into_bytes());
            }
            Event::TextAreaSizeRequest(format) => {
                let size = *lock(&self.0.size);
                self.write(format(size).into_bytes());
            }
            // OSC 52 copy: kept for the window to put on the clipboard.
            Event::ClipboardStore(_, text) => *lock(&self.0.clipboard) = Some(text),
            // OSC 52 paste is off (the emulator's default): a program may
            // not read the clipboard.
            Event::ClipboardLoad(..) => {}
            // The program ended, but its last output may still be unread:
            // keep the code until the emulator says it is done (`Exit`).
            Event::ChildExit(status) => {
                *lock(&self.0.child_exit) = Some(Exit {
                    code: status.code(),
                });
                return;
            }
            Event::Exit => {
                let code = lock(&self.0.child_exit).take();
                let mut exit = lock(&self.0.exit);
                if exit.is_none() {
                    *exit = Some(code.unwrap_or(Exit { code: None }));
                }
            }
            Event::Wakeup => *lock(&self.0.last_output) = Some(Instant::now()),
            Event::MouseCursorDirty | Event::CursorBlinkingChange => return,
        }
        self.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_answers_for_every_index() {
        let p = Palette::default();
        assert_eq!(
            p.rgb(257),
            Rgb {
                r: 0x1e,
                g: 0x1e,
                b: 0x1e
            }
        );
        assert_eq!(
            p.rgb(256),
            Rgb {
                r: 0xd4,
                g: 0xd4,
                b: 0xd4
            }
        );
        assert_eq!(p.rgb(16), Rgb { r: 0, g: 0, b: 0 });
        assert_eq!(
            p.rgb(231),
            Rgb {
                r: 255,
                g: 255,
                b: 255
            }
        );
        assert_eq!(p.rgb(196), Rgb { r: 255, g: 0, b: 0 });
        assert_eq!(p.rgb(232), Rgb { r: 8, g: 8, b: 8 });
        assert_eq!(
            p.rgb(255),
            Rgb {
                r: 238,
                g: 238,
                b: 238
            }
        );
    }
}
