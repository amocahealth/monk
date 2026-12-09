//! Editing through a base's views: a table cell, a card dragged to another
//! board column, and the month grid a calendar view draws. Every edit is
//! one property of one note, written by [`App::set_property`] (hash-checked,
//! retried on a race), so a view never rewrites anything else.

use chrono::{Datelike, NaiveDate};
use monk_core::PropType;
use monk_vault::Saved;
use serde_json::Value;

use crate::props::parse_input;
use crate::{App, AppError};

/// `note.status` → `status`. Other keys (`file.*`, `formula.*`) are not
/// note properties and cannot be edited.
pub fn property_key(column: &str) -> Option<&str> {
    match column.split_once('.') {
        Some(("note", k)) => Some(k),
        Some(("file" | "formula" | "this", _)) => None,
        _ => Some(column),
    }
}

impl App {
    /// Write what was typed in a view's cell: `text` read as the property's
    /// type (its type in the vault, else what its value looks like).
    pub fn set_cell(&self, path: &str, column: &str, text: &str) -> Result<Saved, AppError> {
        let key = property_key(column)
            .ok_or_else(|| AppError::Invalid(format!("{column} cannot be edited")))?;
        let (current, _) = self.vault.read_text(path)?;
        let ty = self
            .property_fields(path, &current)
            .into_iter()
            .find(|f| f.key.eq_ignore_ascii_case(key))
            .map(|f| f.ty)
            .or_else(|| self.vault.schema().vault_type(key))
            .unwrap_or(PropType::Text);
        let value = parse_input(ty, text).map_err(AppError::Invalid)?;
        self.set_property(path, key, &value)
    }

    /// A board card dropped on another column: the group property gets
    /// the column's value (`null` for the "no value" column).
    pub fn move_card(&self, path: &str, group_by: &str, value: &Value) -> Result<Saved, AppError> {
        let key = property_key(group_by)
            .ok_or_else(|| AppError::Invalid(format!("cannot group-edit {group_by}")))?;
        self.set_property(path, key, value)
    }
}

/// The weeks of a month, Monday first; days outside the month are `None`.
pub fn month_grid(year: i32, month: u32) -> Vec<[Option<NaiveDate>; 7]> {
    let Some(first) = NaiveDate::from_ymd_opt(year, month, 1) else {
        return Vec::new();
    };
    let lead = first.weekday().num_days_from_monday() as usize;
    let mut weeks = Vec::new();
    let mut week = [None; 7];
    let mut day = first;
    let mut col = lead;
    while day.month() == month {
        week[col] = Some(day);
        col += 1;
        if col == 7 {
            weeks.push(week);
            week = [None; 7];
            col = 0;
        }
        match day.succ_opt() {
            Some(d) => day = d,
            None => break,
        }
    }
    if col > 0 {
        weeks.push(week);
    }
    weeks
}

/// The month after (`step` 1) or before (`step` -1) `year`/`month`.
pub fn shift_month(year: i32, month: u32, step: i32) -> (i32, u32) {
    let index = year * 12 + month as i32 - 1 + step;
    (index.div_euclid(12), index.rem_euclid(12) as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(property_key("note.status"), Some("status"));
        assert_eq!(property_key("rating"), Some("rating"));
        assert_eq!(property_key("file.name"), None);
        assert_eq!(property_key("formula.x"), None);
    }

    #[test]
    fn months() {
        // December 2026 starts on a Tuesday and has 31 days.
        let weeks = month_grid(2026, 12);
        assert_eq!(weeks.len(), 5);
        assert_eq!(weeks[0][0], None);
        assert_eq!(weeks[0][1], NaiveDate::from_ymd_opt(2026, 12, 1));
        assert_eq!(weeks[4][3], NaiveDate::from_ymd_opt(2026, 12, 31));
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
    }
}
