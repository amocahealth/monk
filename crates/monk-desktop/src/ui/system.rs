//! What the app does outside its window: a system-wide capture key
//! (`[app] capture_hotkey`) and a tray icon (`[app] tray`). Both bring the
//! window forward with the cursor in quick capture, which saves through
//! the same `monk_app` capture as the box always has. Neither is drawn in
//! the page; both are read once, at start.
//!
//! Where the system will not have them, the app goes on without them and
//! says why: a key another program holds, Wayland sessions (global keys
//! reach only X11 windows there), or Linux without the AppIndicator
//! library. `monk capture` bound to a desktop shortcut works everywhere.

use std::rc::Rc;
use std::str::FromStr;

use dioxus::core::use_hook_with_cleanup;
use dioxus::desktop::trayicon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use dioxus::desktop::trayicon::{TrayIcon, TrayIconBuilder};
use dioxus::desktop::{HotKeyState, ShortcutHandle, use_tray_menu_event_handler, window};
use dioxus::prelude::*;
use global_hotkey::hotkey::HotKey;
use monk_app::commands::global_hotkey;

use crate::actions;
use crate::session::Session;
use crate::state::Ui;

const CAPTURE: &str = "monk.capture";
const SHOW: &str = "monk.show";
const TODAY: &str = "monk.today";
const QUIT: &str = "monk.quit";

#[component]
pub fn System() -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let app = s.app.config().app.clone();

    // The capture key, removed again when the window goes.
    use_hook_with_cleanup(
        {
            let key = app.capture_hotkey.clone();
            move || register_hotkey(&key, ui)
        },
        |handle: Option<ShortcutHandle>| {
            if let Some(h) = handle {
                h.remove();
            }
        },
    );

    // The tray icon lives as long as this hook keeps it.
    let _tray: Rc<Option<TrayIcon>> =
        use_hook(move || Rc::new(app.tray.then(|| tray(ui)).flatten()));
    let s_menu = s.clone();
    use_tray_menu_event_handler(move |e: &MenuEvent| match e.id().as_ref() {
        CAPTURE => summon(ui),
        SHOW => raise(),
        TODAY => {
            raise();
            actions::daily(&s_menu, ui);
        }
        QUIT => window().close(),
        _ => {}
    });
    rsx! {}
}

/// Register the capture key; `None` when there is none or it is refused.
fn register_hotkey(text: &str, ui: Ui) -> Option<ShortcutHandle> {
    let accel = match global_hotkey(text) {
        Ok(Some(a)) => a,
        Ok(None) => return None,
        Err(e) => {
            ui.error(e);
            return None;
        }
    };
    let hotkey = match HotKey::from_str(&accel) {
        Ok(k) => k,
        Err(e) => {
            ui.error(format!("capture_hotkey {text:?}: {e}"));
            return None;
        }
    };
    match window().create_shortcut(hotkey, move |state| {
        if state == HotKeyState::Pressed {
            summon(ui);
        }
    }) {
        Ok(h) => Some(h),
        Err(e) => {
            ui.error(format!(
                "The capture key {text} is not available ({e:?}); another program may hold it"
            ));
            None
        }
    }
}

/// The tray icon and its menu, or `None` (with a note) when the system
/// has no tray to put it in.
fn tray(ui: Ui) -> Option<TrayIcon> {
    let menu = Menu::new();
    let items = [
        MenuItem::with_id(CAPTURE, "Quick capture", true, None),
        MenuItem::with_id(TODAY, "Today's note", true, None),
        MenuItem::with_id(SHOW, "Show Monk", true, None),
    ];
    for item in &items {
        menu.append(item).ok()?;
    }
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    menu.append(&MenuItem::with_id(QUIT, "Quit", true, None))
        .ok()?;
    let icon =
        dioxus::desktop::icon_from_memory::<dioxus::desktop::trayicon::Icon>(crate::APP_ICON).ok();
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Monk");
    if let Some(icon) = icon {
        builder = builder.with_icon(icon);
    }
    // On Linux the tray library loads AppIndicator when it starts, and
    // panics if the system has none.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| builder.build())) {
        Ok(Ok(tray)) => Some(tray),
        Ok(Err(e)) => {
            ui.error(format!("No tray icon: {e}"));
            None
        }
        Err(_) => {
            ui.error("No tray icon: this system has no tray (AppIndicator) to put it in");
            None
        }
    }
}

/// The window, shown and in front.
pub(crate) fn raise() {
    let w = window();
    w.set_visible(true);
    w.set_minimized(false);
    w.set_focus();
}

/// The window in front, with the cursor in quick capture.
fn summon(mut ui: Ui) {
    raise();
    ui.capture_focus += 1;
}
