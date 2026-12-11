//! The only JavaScript in Monk: fire-and-forget scripts, for what Dioxus
//! has no Rust API for (editing a textarea in place, its selection, where
//! a click put the caret, and focus, and keys pressed with focus lost).
//! Neither returns a value: results of `eval` can be lost in Dioxus
//! desktop 0.7. Positions are numbers and text is a JSON string literal,
//! both formatted by Rust.

use dioxus::prelude::*;

/// Replace UTF-16 units `from..to` of the editing textarea with `insert`,
/// put the caret at `caret`, and fire `input` so Rust reads the result.
/// Done in the page, in one go, so letters typed meanwhile are kept.
pub(crate) fn replace_in_editor(from: usize, to: usize, insert: &str, caret: usize) {
    // A JSON string is a valid JavaScript string literal.
    let insert = serde_json::Value::from(insert).to_string();
    document::eval(&format!(
        "const t = document.querySelector('textarea.edit'); \
         if (t) {{ t.focus(); t.setRangeText({insert}, {from}, {to}); \
           t.setSelectionRange({caret}, {caret}); \
           t.dispatchEvent(new Event('input', {{ bubbles: true }})); }}"
    ));
}

/// Give focus back to the window's root, so the keyboard shortcuts work,
/// if it was lost to the page body (the focused element went away). Focus
/// in a field is left alone.
pub(crate) fn refocus() {
    document::eval(
        "setTimeout(() => { const a = document.activeElement; \
           if (!a || a === document.body) document.querySelector('.app')?.focus(); }, 0);",
    );
}

/// Once per page: a key pressed while focus is on the page body (the
/// focused element went away, as a button does when what it did removes
/// it) is given to the window's root, so the shortcuts and Escape still
/// work. Removing a focused element fires no event to catch earlier.
pub(crate) fn keep_keys() {
    document::eval(
        "if (!window.monkKeys) { window.monkKeys = true; \
           document.addEventListener('keydown', (e) => { \
             if (e.target !== document.body) return; \
             const root = document.querySelector('.app, .welcome'); \
             if (!root) return; \
             e.preventDefault(); e.stopImmediatePropagation(); \
             root.focus({ preventScroll: true }); \
             root.dispatchEvent(new KeyboardEvent('keydown', { key: e.key, code: e.code, \
               ctrlKey: e.ctrlKey, metaKey: e.metaKey, altKey: e.altKey, shiftKey: e.shiftKey, \
               repeat: e.repeat, bubbles: true, cancelable: true })); \
           }); }",
    );
}

/// Select UTF-16 units `from..to` of the editing textarea (`from == to`
/// puts the caret there), for Vim's caret and Visual selection.
pub(crate) fn select_in_editor(from: usize, to: usize) {
    document::eval(&format!(
        "const t = document.querySelector('textarea.edit'); \
         if (t) {{ t.focus(); t.setSelectionRange({from}, {to}); }}"
    ));
}

/// Report where a click or a navigation key puts the caret in the source
/// textarea: its UTF-16 offset, after `m:` (mouse) or `k:` (key), goes into
/// the hidden `input.caret-report`, whose `input` event Rust reads. Added
/// once per textarea.
pub(crate) fn watch_caret() {
    document::eval(
        "const t = document.querySelector('textarea.edit.source'); \
         const h = document.querySelector('input.caret-report'); \
         if (t && h && !t.dataset.caretWatch) { t.dataset.caretWatch = '1'; \
           const nav = ['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End','PageUp','PageDown']; \
           const send = (k) => { h.value = k + ':' + t.selectionStart; \
             h.dispatchEvent(new Event('input', { bubbles: true })); }; \
           t.addEventListener('mouseup', () => send('m')); \
           t.addEventListener('keyup', (e) => { if (nav.includes(e.key)) send('k'); }); }",
    );
}
