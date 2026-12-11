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

/// Focus the Search pane's field, its text selected, once it is drawn:
/// Ctrl+Shift+F works whether the pane was showing or not.
pub(crate) fn focus_search() {
    document::eval(
        "setTimeout(() => { const f = document.querySelector('.panel input.search'); \
           if (f) { f.focus(); f.select(); } }, 0);",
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

/// Answer a reset of the code editor's hidden textarea
/// (`monk_editor::engine::input::Reset`): if it still holds `expect`, make
/// it hold `value` (all selected for a mirror) and report `ack:<gen>`;
/// otherwise report `nack:<gen>:<what it holds>`. Reports go through the
/// hidden `input.code-report`, in order with the textarea's own input.
/// Focus is left where it is (`select()` would take it from the find bar).
pub(crate) fn code_reset(generation: u64, expect: &str, value: &str, select_all: bool) {
    let expect = serde_json::Value::from(expect).to_string();
    let value = serde_json::Value::from(value).to_string();
    document::eval(&format!(
        "const t = document.querySelector('textarea.code-input'); \
         const r = document.querySelector('input.code-report'); \
         if (t && r) {{ const send = (v) => {{ r.value = v; \
             r.dispatchEvent(new Event('input', {{ bubbles: true }})); }}; \
           if (t.value === {expect}) {{ t.value = {value}; \
             if ({select_all}) t.setSelectionRange(0, t.value.length); \
             else t.setSelectionRange(t.value.length, t.value.length); \
             send('ack:{generation}'); }} \
           else send('nack:{generation}:' + t.value); }}"
    ));
}

/// Once per page: clicks and drags over the code view report where they
/// land, as `c:<line>:<seg byte or e>:<UTF-16 units>:<count>:<shift>:<alt>`
/// and `d:<line>:<seg>:<units>`, through `input.code-report`. The page
/// knows which text node was hit (`caretRangeFromPoint`); each segment
/// carries its byte offset in the line (`data-at`) and each line its
/// number (`data-line`). Focus stays in the hidden textarea.
pub(crate) fn watch_code() {
    document::eval(
        "if (!window.monkCode) { window.monkCode = true; \
           const send = (v) => { const r = document.querySelector('input.code-report'); \
             if (r) { r.value = v; r.dispatchEvent(new Event('input', { bubbles: true })); } }; \
           const pos = (e) => { const line = e.target.closest && e.target.closest('.code-line'); \
             if (!line) return null; const n = line.dataset.line; \
             if (e.target.closest('.gutter')) return n + ':0:0'; \
             const r = document.caretRangeFromPoint ? document.caretRangeFromPoint(e.clientX, e.clientY) : null; \
             if (r) { const c = r.startContainer; const el = c.nodeType === 3 ? c.parentElement : c; \
               const seg = el && el.closest && el.closest('[data-at]'); \
               if (seg && seg.closest('.code-line') === line) \
                 return n + ':' + seg.dataset.at + ':' + (c.nodeType === 3 ? r.startOffset : 0); } \
             return n + ':e:0'; }; \
           let down = false; let queued = null; \
           document.addEventListener('mousedown', (e) => { \
             if (e.button !== 0 || !e.target.closest || !e.target.closest('.code-lines')) return; \
             const p = pos(e); if (!p) return; e.preventDefault(); down = true; \
             send('c:' + p + ':' + e.detail + ':' + (e.shiftKey ? 1 : 0) + ':' + (e.altKey ? 1 : 0) + ':' + ((e.ctrlKey || e.metaKey) ? 1 : 0)); \
             document.querySelector('textarea.code-input')?.focus({ preventScroll: true }); }); \
           document.addEventListener('mousemove', (e) => { \
             if (!down) return; if (!(e.buttons & 1)) { down = false; return; } \
             const p = pos(e); if (!p || queued !== null) { queued = p ?? queued; return; } \
             queued = p; requestAnimationFrame(() => { send('d:' + queued); queued = null; }); }); \
           document.addEventListener('mouseup', () => { down = false; }); \
           let rest = null; let shown = false; let last = ''; \
           document.addEventListener('mousemove', (e) => { \
             if (down || !e.target.closest) return; \
             if (e.target.closest('.code-hover, .code-list')) { clearTimeout(rest); return; } \
             clearTimeout(rest); \
             if (!e.target.closest('.code-text')) { if (shown) { shown = false; last = ''; send('hx'); } return; } \
             rest = setTimeout(() => { const p = pos(e); \
               if (!p || p.indexOf(':e:') >= 0) { if (shown) { shown = false; last = ''; send('hx'); } return; } \
               if (p !== last) { last = p; shown = true; send('h:' + p); } }, 450); }); \
           document.addEventListener('mouseleave', () => { clearTimeout(rest); if (shown) { shown = false; last = ''; send('hx'); } }); }",
    );
}

/// Put the keyboard back in the code view.
pub(crate) fn code_focus() {
    document::eval(
        "document.querySelector('textarea.code-input')?.focus({ preventScroll: true });",
    );
}

/// Scroll the code view so the line `top` pixels down is in view, with a
/// margin, and keep the hidden textarea focused.
pub(crate) fn code_reveal(top: f64, focus: bool) {
    let focus = if focus {
        "document.querySelector('textarea.code-input')?.focus({ preventScroll: true });"
    } else {
        ""
    };
    document::eval(&format!(
        "const v = document.querySelector('.code-view'); \
         if (v) {{ const m = 60; \
           if ({top} < v.scrollTop + m) v.scrollTop = Math.max(0, {top} - m); \
           else if ({top} + 20 > v.scrollTop + v.clientHeight - m) v.scrollTop = {top} + 20 - v.clientHeight + m; }} \
         {focus}"
    ));
}
