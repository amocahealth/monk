//! Hover previews of links, with show and hide delays.

use std::time::Duration;

use dioxus::prelude::*;

use crate::state::{Hover, Ui};

/// How long the pointer rests on a link before its preview shows, and
/// how long the preview stays after the pointer leaves (to reach it).
const HOVER_SHOW: Duration = Duration::from_millis(450);

const HOVER_HIDE: Duration = Duration::from_millis(250);

/// The pointer is on link `target`: preview it if it stays.
pub(crate) fn hover_link(mut ui: Ui, target: &str, x: f64, y: f64) {
    let generation = *ui.hover_gen.peek() + 1;
    ui.hover_gen.set(generation);
    let hover = Hover {
        target: target.to_owned(),
        x,
        y,
    };
    ui.spawn(async move {
        tokio::time::sleep(HOVER_SHOW).await;
        if *ui.hover_gen.peek() == generation {
            ui.hover.set(Some(hover));
        }
    });
}

/// The pointer left the link or the preview: hide it unless it comes back.
pub(crate) fn unhover(mut ui: Ui) {
    let generation = *ui.hover_gen.peek() + 1;
    ui.hover_gen.set(generation);
    ui.spawn(async move {
        tokio::time::sleep(HOVER_HIDE).await;
        if *ui.hover_gen.peek() == generation && ui.hover.peek().is_some() {
            ui.hover.set(None);
        }
    });
}

/// The pointer reached the preview: keep it.
pub(crate) fn keep_hover(mut ui: Ui) {
    ui.hover_gen.with_mut(|g| *g += 1);
}
