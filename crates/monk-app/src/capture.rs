//! Quick capture: put a thought into the vault in one step.

use chrono::Local;
use monk_core::CaptureMode;
use monk_vault::Saved;
use serde::Serialize;

use crate::{App, AppError, slash_path};

/// Where a capture went.
#[derive(Debug, Clone, Serialize)]
pub struct CaptureOutcome {
    /// The note the text went into.
    pub path: String,
    /// `true` when a new note was created, `false` when appended.
    pub created: bool,
}

pub(crate) fn capture(app: &App, text: &str) -> Result<CaptureOutcome, AppError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(AppError::Invalid("nothing to capture".into()));
    }
    let now = Local::now();
    match app.config.app.capture {
        CaptureMode::Note => {
            // Title: the first line, shortened; the full text is the body.
            let first = text.lines().next().unwrap_or_default();
            let mut title: String = first
                .trim_start_matches('#')
                .trim()
                .chars()
                .take(60)
                .collect();
            if title.is_empty() {
                title = now.format("Capture %Y-%m-%d %H%M").to_string();
            }
            let body = format!(
                "---\ncreated: {}\n---\n{text}\n",
                now.format("%Y-%m-%dT%H:%M")
            );
            let path = app
                .vault
                .create_note(&slash_path(&app.config.app.inbox), &title, &body)?;
            app.note_written(&path, &body);
            Ok(CaptureOutcome {
                path,
                created: true,
            })
        }
        CaptureMode::Daily => {
            let doc = app.daily(None)?;
            let entry = format!("- {} {}", now.format("%H:%M"), text.replace('\n', "\n  "));
            let mut current = doc;
            for _ in 0..5 {
                let mut new = current.text.clone();
                if !new.is_empty() && !new.ends_with('\n') {
                    new.push('\n');
                }
                new.push_str(&entry);
                new.push('\n');
                match app.save(&current.path, Some(&current.hash), &new)? {
                    Saved::Written { .. } => {
                        return Ok(CaptureOutcome {
                            path: current.path,
                            created: false,
                        });
                    }
                    Saved::Conflict { .. } => current = app.read(&current.path)?,
                }
            }
            Err(AppError::Invalid(format!(
                "{} keeps changing; capture not saved",
                current.path
            )))
        }
    }
}
