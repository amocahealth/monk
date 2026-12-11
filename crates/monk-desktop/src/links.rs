//! `monk://` links that reach a running app. On macOS the system sends them
//! as "open URL" events instead of arguments (the bundle declares the scheme
//! in `CFBundleURLTypes`); the event loop's handler, [`on_event`], queues
//! them here, and the window [`take`]s them with the links other
//! `monk-app`s hand over (`monk_app::handoff`).

use std::sync::Mutex;

use dioxus::desktop::tao::event::Event;

static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The links an event carries, as the system gave them.
pub(crate) fn opened<T>(event: &Event<'_, T>) -> Vec<String> {
    match event {
        Event::Opened { urls } => urls.iter().map(|u| u.as_str().to_owned()).collect(),
        _ => Vec::new(),
    }
}

/// The event loop's handler: keep the links an event carries for the
/// window.
pub(crate) fn on_event<T>(event: &Event<'_, T>) {
    let links = opened(event);
    if !links.is_empty() {
        queue().extend(links);
    }
}

/// The links queued since the last call, oldest first.
pub(crate) fn take() -> Vec<String> {
    std::mem::take(&mut *queue())
}

fn queue() -> std::sync::MutexGuard<'static, Vec<String>> {
    OPENED.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_url_events_reach_the_window_unchanged() {
        let urls = [
            "monk://open?vault=My%20Notes&note=Books/Dune",
            "monk://open?vault=%2FUsers%2Fme%2FNotes&file=A%20B.md",
        ];
        let event: Event<'_, ()> = Event::Opened {
            urls: urls.iter().map(|u| url::Url::parse(u).unwrap()).collect(),
        };
        assert_eq!(opened(&event), urls);
        on_event(&event);
        on_event(&Event::<()>::MainEventsCleared);
        assert_eq!(take(), urls);
        assert!(take().is_empty());
    }
}
