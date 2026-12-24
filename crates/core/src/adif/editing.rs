//! What an edit *means* to the data. Get it wrong and a saved file quietly differs from
//! the one that was opened, so it lives with the round-trip tests and not in the app.
//!
//! Everything here is pure: it returns new records and leaves the document alone, which
//! is what lets the app put undo around the assignment.

use super::model::{Document, Record, cell, normalize};
use super::text::sort_key;
use std::collections::BTreeSet;

impl Document {
    /// The record that results from setting one cell, or `None` if nothing changes.
    ///
    /// Clearing a cell that held a value removes the field. Clearing an empty one is not
    /// an edit, so an untouched `<COMMENT:0>` survives. Typing where there is no field
    /// adds one, spelled and placed the way the rest of the file has it.
    ///
    /// `column_order` is the grid's own order. Without it, a field only this record
    /// carried has no remembered place once cleared, and retyping it lands at the end.
    pub fn record_with_value(
        &self,
        row: usize,
        column: &str,
        value: &str,
        column_order: Option<&[String]>,
    ) -> Option<Record> {
        let mut record = self.records.get(row)?.clone();
        if cell(&record, column) == value {
            return None;
        }

        let key = normalize(column);
        match record.fields.iter().position(|f| f.is_named(&key)) {
            Some(at) if value.is_empty() => {
                record.fields.remove(at);
            }
            Some(at) => record.fields[at].value = value.into(),
            None => {
                let at = match column_order {
                    Some(order) => position(&key, &record, order),
                    None => position(&key, &record, &self.column_names()),
                };
                record.insert_field(&self.spelling(column), value, at);
            }
        }
        Some(record)
    }

    /// How this file spells a field name, from the first record that carries it.
    pub fn spelling(&self, column: &str) -> String {
        let key = normalize(column);
        self.records
            .iter()
            .flat_map(|record| &record.fields)
            .find(|field| field.is_named(&key))
            .map_or_else(|| key.clone(), |field| field.spelling.clone())
    }

    /// The records reordered by one column, compared as text, ignoring case. Ties keep
    /// their order in both directions, so sorting by time and then by date works.
    pub fn records_sorted(&self, column: &str, ascending: bool) -> Vec<Record> {
        let order = self.sorted_order(column, ascending);
        order.into_iter().map(|row| self.records[row].clone()).collect()
    }

    /// The same order as row numbers: which row goes first, which second, and so on.
    pub fn sorted_order(&self, column: &str, ascending: bool) -> Vec<usize> {
        let mut keyed: Vec<(String, usize)> =
            self.records.iter().map(|r| sort_key(&cell(r, column))).zip(0..).collect();
        keyed.sort_by(|a, b| {
            let order = a.0.cmp(&b.0);
            if ascending { order } else { order.reverse() }
        });
        keyed.into_iter().map(|(_, row)| row).collect()
    }

    /// The records without the given rows. Rows that do not exist are ignored.
    pub fn records_without_rows(&self, rows: &BTreeSet<usize>) -> Vec<Record> {
        let kept = self.records.iter().enumerate().filter(|(i, _)| !rows.contains(i));
        kept.map(|(_, record)| record.clone()).collect()
    }

    /// The records with a column removed from every QSO: every copy, whatever its
    /// spelling, zero-length ones included. A copy left behind would bring the column
    /// back on the next open.
    pub fn records_without_column(&self, column: &str) -> Vec<Record> {
        let key = normalize(column);
        let mut records = self.records.clone();
        for record in &mut records {
            record.fields.retain(|field| !field.is_named(&key));
        }
        records
    }
}

/// Where a field belongs in a record: before the first field that follows it in `order`,
/// or at the end when `order` has never heard of it.
fn position(key: &str, record: &Record, order: &[String]) -> usize {
    let end = record.fields.len();
    let Some(target) = order.iter().position(|name| name == key) else { return end };
    let later = &order[target + 1..];
    record
        .fields
        .iter()
        .position(|field| later.iter().any(|name| field.is_named(name)))
        .unwrap_or(end)
}
