//! The only JavaScript in Monk: two fire-and-forget scripts, for what
//! Dioxus has no Rust API for (editing a textarea in place, and focus).
//! Neither returns a value: results of `eval` can be lost in Dioxus
//! desktop 0.7. Positions are numbers and text is a JSON string literal,
//! both formatted by Rust.

use dioxus::prelude::*;

/// Replace UTF-16 units `from..to` of the editing textarea with `insert`,
/// put the caret at `caret`, and fire `input` so Rust reads the result.
/// Done in the page, in one go, so letters typed meanwhile are kept.
pub fn replace_in_editor(from: usize, to: usize, insert: &str, caret: usize) {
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
pub fn refocus() {
    document::eval(
        "setTimeout(() => { const a = document.activeElement; \
           if (!a || a === document.body) document.querySelector('.app')?.focus(); }, 0);",
    );
}
