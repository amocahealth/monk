//! Link and tag completion while typing.

use chrono::Local;
use dioxus::prelude::*;
use monk_editor::path::base_name;
use monk_editor::slash::{self, complete_cite, complete_link, insert_snippet};
use monk_editor::{Change, byte_to_utf16, fuzzy::fuzzy_filter};

use crate::bridge;
use crate::session::Session;
use crate::state::{Completion, CompletionAction, CompletionItem, CompletionKind, Ui};

/// Work out which menu (if any) belongs at `cursor` in the open note.
pub(crate) fn complete_at(s: &Session, mut ui: Ui, cursor: usize) {
    let Some(note) = ui.note() else { return };
    let text = &note.text;
    let completion = if let Some(trigger) = slash::slash_trigger(text, cursor) {
        let mut items: Vec<CompletionItem> =
            slash::match_slash(&trigger.query, trigger.at_line_start)
                .into_iter()
                .map(|i| CompletionItem {
                    label: i.label.to_owned(),
                    detail: i.detail.to_owned(),
                    action: CompletionAction::Slash(i),
                })
                .collect();
        let q = trigger.query.to_lowercase();
        items.extend(
            s.app
                .templates()
                .into_iter()
                .filter(|t| base_name(t).to_lowercase().contains(&q))
                .map(|t| CompletionItem {
                    label: format!("Template: {}", base_name(&t)),
                    detail: t.clone(),
                    action: CompletionAction::Template(t),
                }),
        );
        Some((CompletionKind::Slash(trigger), items))
    } else if let Some((open, query)) = slash::link_trigger(text, cursor) {
        let notes = ui.notes.peek();
        let items = fuzzy_filter(
            query,
            &notes,
            |n| {
                let mut keys = vec![n.title.as_str(), n.path.as_str()];
                keys.extend(n.aliases.iter().map(String::as_str));
                keys
            },
            20,
        )
        .into_iter()
        .map(|n| CompletionItem {
            label: n.title.clone(),
            detail: n.path.clone(),
            action: CompletionAction::Link(base_name(&n.path).to_owned()),
        })
        .collect();
        Some((CompletionKind::Link { open }, items))
    } else if let Some((open, query)) = slash::cite_trigger(text, cursor) {
        let keys = s.app.citekeys();
        let items = fuzzy_filter(
            query,
            &keys,
            |k| vec![k.key.as_str(), k.short.as_str(), k.title.as_str()],
            20,
        )
        .into_iter()
        .map(|k| CompletionItem {
            label: k.key.clone(),
            detail: format!("{} \u{00b7} {}", k.short, k.title),
            action: CompletionAction::Cite(k.key.clone()),
        })
        .collect();
        Some((CompletionKind::Cite { open }, items))
    } else if let Some((start, query)) = slash::tag_trigger(text, cursor)
        && !query.is_empty()
    {
        let q = query.to_lowercase();
        let items = s
            .app
            .tags()
            .into_iter()
            .filter(|(t, _)| t.to_lowercase().starts_with(&q) && t.as_str() != query)
            .take(20)
            .map(|(t, n)| CompletionItem {
                label: format!("#{t}"),
                detail: format!("{n}"),
                action: CompletionAction::Tag(t),
            })
            .collect();
        Some((CompletionKind::Tag { start }, items))
    } else {
        None
    };
    ui.completion.set(completion.and_then(|(kind, items)| {
        (!items.is_empty()).then_some(Completion {
            kind,
            cursor,
            items,
            selected: 0,
        })
    }));
}

/// Apply the menu's item `index`.
pub(crate) fn accept_completion(s: &Session, mut ui: Ui, index: usize) {
    let Some(c) = ui.completion.peek().clone() else {
        return;
    };
    let Some(item) = c.items.get(index).cloned() else {
        return;
    };
    let Some(note) = ui.note() else { return };
    let now = Local::now();
    let (today, time) = (
        now.format("%Y-%m-%d").to_string(),
        now.format("%H:%M").to_string(),
    );
    // Replace the whole word typed after the trigger, even if letters came
    // in after the menu last looked at the caret.
    let limit = ui.edit.peek().as_ref().map_or(note.text.len(), |e| e.to);
    let part = match c.kind {
        CompletionKind::Slash(_) => slash::is_slash_char,
        CompletionKind::Link { .. } => slash::is_link_char,
        CompletionKind::Tag { .. } => slash::is_tag_char,
        CompletionKind::Cite { .. } => slash::is_cite_char,
    };
    let end = slash::word_end(&note.text, c.cursor, limit, part);
    let (change, cursor) = match (&c.kind, &item.action) {
        (CompletionKind::Slash(t), CompletionAction::Slash(i)) => {
            slash::apply_slash(t, i, end, &today, &time)
        }
        (CompletionKind::Slash(t), CompletionAction::Template(path)) => {
            let title = base_name(&note.path).to_owned();
            let body = match s.app.read(path) {
                Ok(doc) => monk_app::render_template(&doc.text, &title, &now),
                Err(e) => return ui.error(format!("cannot read {path}: {e}")),
            };
            insert_snippet(t.slash, end, &body)
        }
        (CompletionKind::Link { open }, CompletionAction::Link(target)) => {
            complete_link(&note.text, *open, end, target)
        }
        (CompletionKind::Cite { open }, CompletionAction::Cite(key)) => {
            complete_cite(&note.text, *open, end, key)
        }
        (CompletionKind::Tag { start }, CompletionAction::Tag(tag)) => {
            (Change::new(*start, end, tag.clone()), start + tag.len())
        }
        _ => return,
    };
    ui.completion.set(None);
    // The textarea holds the truth while editing (it may already have
    // letters Rust has not seen), so the change is made there, and its
    // `input` event brings the result back through `edit_region`, which
    // opens the next menu if there is one (`/link` leaves `[[`).
    let Some(edit) = ui.edit.peek().clone() else {
        return;
    };
    if change.from < edit.from || change.to > edit.to {
        return;
    }
    let region = &note.text[edit.from..edit.to];
    let (from, to) = (change.from - edit.from, change.to - edit.from);
    let expected = Change::new(from, to, change.insert.as_str()).apply(region);
    let caret = cursor - edit.from;
    bridge::replace_in_editor(
        byte_to_utf16(region, from),
        byte_to_utf16(region, to),
        &change.insert,
        byte_to_utf16(&expected, caret),
    );
    if let Some(e) = &mut *ui.edit.write() {
        e.expect = Some((expected, caret));
    }
}
