use super::model::{Document, Record};
use super::text::Needle;
use std::collections::BTreeSet;

/// Rows holding some text, and how to step through them.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FindMatches {
    /// Ascending.
    pub rows: Vec<usize>,
}

impl FindMatches {
    /// The first match strictly after `row`, wrapping. `None` starts at the top.
    pub fn next(&self, after: Option<usize>) -> Option<usize> {
        let later = after.and_then(|row| self.rows.iter().find(|r| **r > row));
        later.or(self.rows.first()).copied()
    }

    /// The last match strictly before `row`, wrapping. `None` starts at the bottom.
    pub fn previous(&self, before: Option<usize>) -> Option<usize> {
        let earlier = before.and_then(|row| self.rows.iter().rfind(|r| **r < row));
        earlier.or(self.rows.last()).copied()
    }

    /// The "3" in "3 of 7". `None` when the row is not a match.
    pub fn ordinal(&self, row: usize) -> Option<usize> {
        self.rows.iter().position(|r| *r == row).map(|i| i + 1)
    }
}

impl Document {
    /// Rows holding `text` in any value, ignoring case and accents. Field names are not
    /// searched: typing `CALL` should not find the whole log.
    pub fn find(&self, text: &str) -> FindMatches {
        let needle = Needle::new(text);
        let holds = |r: &Record| r.fields.iter().any(|f| !needle.matches(&f.value).is_empty());
        let rows = self.records.iter().enumerate().filter(|(_, r)| holds(r));
        FindMatches { rows: rows.map(|(row, _)| row).collect() }
    }

    /// The records with `text` replaced in the given rows, matching exactly as `find`
    /// does. Fields that do not change keep every byte; one replaced down to nothing is
    /// removed, the same as clearing the cell (decision 2).
    pub fn records_replacing(
        &self,
        text: &str,
        replacement: &str,
        rows: &BTreeSet<usize>,
    ) -> Vec<Record> {
        let needle = Needle::new(text);
        let mut records = self.records.clone();
        for row in rows {
            let Some(record) = records.get_mut(*row) else { continue };
            record.fields.retain_mut(|field| {
                let found = needle.matches(&field.value);
                if found.is_empty() {
                    return true;
                }
                for range in found.into_iter().rev() {
                    field.value.replace_range(range, replacement);
                }
                !field.value.is_empty()
            });
        }
        records
    }
}
