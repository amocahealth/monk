//! The app-wide look: theme, light or dark, accent, zoom and the sides.
//! A change is saved to `appearance.toml` (`monk_app::appearance`) and
//! takes effect at once; nothing here touches a vault.

use std::time::{Duration, Instant};

use dioxus::desktop::DesktopContext;
use dioxus::prelude::*;
use monk_app::appearance::{self, Appearance, Which};

use crate::state::Ui;

/// Change the look with `f`, save it, and apply what changed.
pub(crate) fn update(mut ui: Ui, f: impl FnOnce(&mut Appearance)) {
    let before = ui.appearance.peek().clone();
    let mut after = before.clone();
    f(&mut after);
    if after == before {
        return;
    }
    if let Err(e) = after.save(&ui.config_dir.peek()) {
        ui.error(format!("cannot save the appearance settings: {e}"));
    }
    let restyle =
        after.theme != before.theme || after.mode != before.mode || after.accent != before.accent;
    let zoom = after.zoom != before.zoom;
    ui.appearance.set(after);
    if restyle {
        reload_theme(ui);
    }
    if zoom {
        apply_zoom(ui);
    }
}

/// Work out the theme's CSS again, after a change or an install.
pub(crate) fn reload_theme(mut ui: Ui) {
    let look = ui.appearance.peek().clone();
    let dir = ui.config_dir.peek().clone();
    let vault = ui.vault_root.peek().clone();
    let (css, problem) = look.css(&dir, vault.as_deref());
    ui.theme_css.set(css);
    if let Some(p) = problem {
        ui.error(format!(
            "{p}; showing {} instead",
            monk_app::theme::BUILTINS[0].name
        ));
    }
}

/// Use theme `id`.
pub(crate) fn use_theme(ui: Ui, id: &str) {
    update(ui, |a| a.theme = id.to_owned());
}

/// System, then light, then dark.
pub(crate) fn cycle_mode(ui: Ui) {
    update(ui, |a| a.mode = a.mode.next());
    let mode = ui.appearance.peek().mode;
    ui.toast(format!("Appearance: {}", mode.label()), false);
}

/// Zoom to `z`, saved for every window.
pub(crate) fn set_zoom(ui: Ui, z: f64) {
    update(ui, |a| a.zoom = z);
    let z = ui.appearance.peek().zoom;
    // One zoom toast at a time: the newest level replaces the last.
    let mut toasts = ui.toasts;
    toasts.write().retain(|t| !t.text.starts_with("Zoom "));
    ui.toast(format!("Zoom {}", appearance::zoom_label(z)), false);
}

/// One step in (`true`) or out.
pub(crate) fn step_zoom(ui: Ui, zoom_in: bool) {
    let z = ui.appearance.peek().zoom;
    set_zoom(
        ui,
        if zoom_in {
            appearance::zoom_in(z)
        } else {
            appearance::zoom_out(z)
        },
    );
}

/// Ctrl+scroll: a step per gesture, not per wheel event.
pub(crate) fn wheel_zoom(mut ui: Ui, dy: f64) {
    let now = Instant::now();
    if ui
        .zoomed_at
        .peek()
        .is_some_and(|t| now.duration_since(t) < Duration::from_millis(120))
        || dy == 0.0
    {
        return;
    }
    ui.zoomed_at.set(Some(now));
    step_zoom(ui, dy < 0.0);
}

/// Set the window's zoom to the saved level. Nothing without a window
/// (the tests render without one).
pub(crate) fn apply_zoom(ui: Ui) {
    apply_zoom_level(ui.appearance.peek().zoom);
}

/// Set the window's zoom to `z`.
pub(crate) fn apply_zoom_level(z: f64) {
    if let Some(window) = try_consume_context::<DesktopContext>() {
        window.set_zoom_level(z);
    }
}

/// Show or hide a side.
pub(crate) fn toggle_side(ui: Ui, which: Which) {
    update(ui, |a| {
        let side = a.side(which);
        side.open = !side.open;
    });
}

/// A side's resize: started at pointer `x`.
pub(crate) fn resize_start(mut ui: Ui, which: Which, x: f64) {
    let width = match which {
        Which::Sidebar => ui.appearance.peek().sidebar.width,
        Which::Panel => ui.appearance.peek().panel.width,
    };
    ui.resizing.set(Some((which, x, width)));
}

/// The pointer moved to `x` while resizing: the width follows, unsaved.
pub(crate) fn resize_move(mut ui: Ui, x: f64) {
    let Some((which, from, width)) = *ui.resizing.peek() else {
        return;
    };
    let delta = match which {
        Which::Sidebar => x - from,
        Which::Panel => from - x,
    };
    let w = which.clamp(f64::from(width) + delta);
    let mut a = ui.appearance.write();
    a.side(which).width = w;
}

/// The drag ended: save the width.
pub(crate) fn resize_end(mut ui: Ui) {
    if ui.resizing.peek().is_none() {
        return;
    }
    ui.resizing.set(None);
    if let Err(e) = ui.appearance.peek().save(&ui.config_dir.peek()) {
        ui.error(format!("cannot save the appearance settings: {e}"));
    }
}

/// A side back to its default width.
pub(crate) fn reset_width(ui: Ui, which: Which) {
    update(ui, |a| a.side(which).width = which.bounds().2);
}
