//! One open log: the document, the grid's column order, and undo.
//!
//! No windows and no wording beyond the names undo shows. It is here rather than in the
//! app because undo makes a promise about bytes: edit, undo, save, and the file must be
//! identical to the one that was opened (§6.2a).

use crate::adif::{self, Document, FindMatches, ParseError, Record, normalize};
use crate::qrz::{ProposedFill, records_applying};
use std::collections::BTreeSet;
use std::ops::Range;

/// The column the records are in order by. Undoable like the records, so the header's
/// arrow never claims an order that has been undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: String,
    pub ascending: bool,
}

/// Which way a find steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Typing: a selected row that matches stays put.
    Stay,
    Next,
    Previous,
}

/// Where a find landed. `ordinal` is the "3" in "3 of 7".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Found {
    pub row: Option<usize>,
    pub ordinal: Option<usize>,
    pub total: usize,
}

/// What an undo or redo touched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touched {
    Row(usize),
    All,
}

/// Whole records, never just the text of a cell: a field carries its place, its spelling
/// and its separator, and a cleared field put back from its text alone would lose them.
#[derive(Debug)]
enum Saved {
    Row(usize, Record),
    All(Vec<Record>),
}

/// The other side of an edit. Undo and redo are the same operation: swap this with what
/// is there now.
#[derive(Debug)]
struct Change {
    name: String,
    saved: Saved,
    columns: Vec<String>,
    sorted_by: Option<Sort>,
    revision: u64,
}

#[derive(Debug)]
pub struct Log {
    document: Document,
    /// Only grows, except when a column is deleted. A column whose last value is cleared
    /// has to keep its place, or retyping the value would add the field somewhere else.
    columns: Vec<String>,
    sorted_by: Option<Sort>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    /// Names the current state. Undo brings back the old number, which is how undoing
    /// every edit since a save makes the log clean again.
    revision: u64,
    last_revision: u64,
    saved_revision: u64,
    matches: Option<(String, u64, FindMatches)>,
}

impl Log {
    pub fn open(bytes: &[u8]) -> Result<Log, ParseError> {
        let document = adif::parse(bytes)?;
        Ok(Log {
            columns: document.column_names(),
            document,
            sorted_by: None,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            last_revision: 0,
            saved_revision: 0,
            matches: None,
        })
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn sorted_by(&self) -> Option<&Sort> {
        self.sorted_by.as_ref()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    /// Call only once the bytes are on disk.
    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
    }

    pub fn undo_name(&self) -> Option<&str> {
        self.undo.last().map(|change| change.name.as_str())
    }

    pub fn redo_name(&self) -> Option<&str> {
        self.redo.last().map(|change| change.name.as_str())
    }

    // Edits. Each says whether it changed anything; one that did not leaves no undo.

    /// Sets one cell. What that means to the record is `Document::record_with_value`'s.
    pub fn set_value(&mut self, row: usize, column: &str, value: &str) -> bool {
        let Some(record) = self.document.record_with_value(row, column, value, Some(&self.columns))
        else {
            return false;
        };
        // Typing into the sorted column can put the row out of order without moving it.
        let sorted_by = self.sorted_by.clone().filter(|sort| {
            record.get(&sort.column) == self.document.records[row].get(&sort.column)
        });
        let name = format!("Edit {}", normalize(column));
        self.commit(name, Saved::Row(row, record), None, sorted_by);
        true
    }

    /// Reorders the records themselves. A sort is an edit: it changes what Save writes.
    pub fn sort(&mut self, column: &str, ascending: bool) -> bool {
        let sort = Sort { column: normalize(column), ascending };
        let records = self.document.records_sorted(column, ascending);
        self.replace_all(format!("Sort by {}", sort.column), records, None, Some(sort))
    }

    pub fn delete_rows(&mut self, rows: &BTreeSet<usize>) -> bool {
        let count = rows.range(..self.document.records.len()).count();
        let name = counted("Delete", count);
        let records = self.document.records_without_rows(rows);
        self.replace_all(name, records, None, self.sorted_by.clone())
    }

    /// Inserts QSOs and says where they landed. Adds, never overwrites (§6.3).
    pub fn insert(&mut self, records: Vec<Record>, at: usize) -> Range<usize> {
        let at = at.min(self.document.records.len());
        let landed = at..at + records.len();
        let name = counted("Paste", records.len());
        let mut all = self.document.records.clone();
        all.splice(at..at, records);
        self.replace_all(name, all, None, None);
        landed
    }

    /// Replaces text in the given rows as one edit. Returns how many QSOs changed.
    pub fn replace(&mut self, text: &str, replacement: &str, rows: &BTreeSet<usize>) -> usize {
        let records = self.document.records_replacing(text, replacement, rows);
        let changed = self.document.records.iter().zip(&records).filter(|(a, b)| a != b).count();
        let sorted_by = self.sorted_by.clone().filter(|sort| {
            let mut pairs = self.document.records.iter().zip(&records);
            pairs.all(|(old, new)| old.get(&sort.column) == new.get(&sort.column))
        });
        self.replace_all("Replace".into(), records, None, sorted_by);
        changed
    }

    /// Removes a column from every QSO and from the grid.
    pub fn delete_column(&mut self, column: &str) -> bool {
        let key = normalize(column);
        let records = self.document.records_without_column(&key);
        let columns = self.columns.iter().filter(|name| **name != key).cloned().collect();
        let sorted_by = self.sorted_by.clone().filter(|sort| sort.column != key);
        self.replace_all(format!("Delete Column {key}"), records, Some(columns), sorted_by)
    }

    /// Writes the confirmed QRZ values, as one edit.
    pub fn fill(&mut self, fills: &[ProposedFill]) -> bool {
        // Checked again here: the cell may have been typed into since it was proposed.
        let blank = |fill: &&ProposedFill| {
            self.document.records.get(fill.row).is_some_and(|r| r.is_blank(&fill.field))
        };
        let fills: Vec<ProposedFill> = fills.iter().filter(blank).cloned().collect();
        let records = records_applying(&self.document, &fills);
        self.replace_all("Fill from QRZ".into(), records, None, self.sorted_by.clone())
    }

    pub fn undo(&mut self) -> Option<Touched> {
        let mut change = self.undo.pop()?;
        let touched = self.swap(&mut change);
        self.redo.push(change);
        Some(touched)
    }

    pub fn redo(&mut self) -> Option<Touched> {
        let mut change = self.redo.pop()?;
        let touched = self.swap(&mut change);
        self.undo.push(change);
        Some(touched)
    }

    // Find

    /// Searches, or reuses the last search if neither the text nor the log has changed,
    /// and steps from `from`, the selected row.
    pub fn find(&mut self, text: &str, from: Option<usize>, step: Step) -> Found {
        let matches = self.matches(text);
        let row = match step {
            Step::Next => matches.next(from),
            Step::Previous => matches.previous(from),
            Step::Stay => match from {
                Some(row) if matches.ordinal(row).is_some() => Some(row),
                _ => matches.next(from),
            },
        };
        let ordinal = row.and_then(|row| matches.ordinal(row));
        Found { row, ordinal, total: matches.rows.len() }
    }

    pub fn matching_rows(&mut self, text: &str) -> BTreeSet<usize> {
        self.matches(text).rows.iter().copied().collect()
    }

    fn matches(&mut self, text: &str) -> &FindMatches {
        let current = |m: &(String, u64, FindMatches)| m.0 == text && m.1 == self.revision;
        let fresh = match self.matches.take().filter(current) {
            Some(matches) => matches,
            None => (text.into(), self.revision, self.document.find(text)),
        };
        &self.matches.insert(fresh).2
    }

    // The one way the document changes

    fn replace_all(
        &mut self,
        name: String,
        records: Vec<Record>,
        columns: Option<Vec<String>>,
        sorted_by: Option<Sort>,
    ) -> bool {
        // A column with every value already cleared is in the grid and in no record, so
        // deleting it changes the order alone. Still an edit.
        let reordered = columns.as_ref().is_some_and(|new| *new != self.columns);
        if records == self.document.records && !reordered {
            // Already in this order, but the operator did ask, so the arrow should say so.
            if self.sorted_by != sorted_by && sorted_by.is_some() {
                self.sorted_by = sorted_by;
            }
            return false;
        }
        self.commit(name, Saved::All(records), columns, sorted_by);
        true
    }

    fn commit(
        &mut self,
        name: String,
        saved: Saved,
        columns: Option<Vec<String>>,
        sorted_by: Option<Sort>,
    ) {
        self.last_revision += 1;
        let columns = columns.unwrap_or_else(|| self.columns.clone());
        let mut change = Change { name, saved, columns, sorted_by, revision: self.last_revision };
        self.swap(&mut change);
        self.learn_columns(match &change.saved {
            Saved::Row(row, _) => Some(*row),
            Saved::All(_) => None,
        });
        self.undo.push(change);
        self.redo.clear();
    }

    fn swap(&mut self, change: &mut Change) -> Touched {
        std::mem::swap(&mut self.columns, &mut change.columns);
        std::mem::swap(&mut self.sorted_by, &mut change.sorted_by);
        std::mem::swap(&mut self.revision, &mut change.revision);
        match &mut change.saved {
            Saved::Row(row, record) => {
                if let Some(current) = self.document.records.get_mut(*row) {
                    std::mem::swap(current, record);
                }
                Touched::Row(*row)
            }
            Saved::All(records) => {
                std::mem::swap(&mut self.document.records, records);
                Touched::All
            }
        }
    }

    /// Adds any column the records have gained, where the records put it. After a one-row
    /// edit, looks at that row before paying for a walk of the whole log.
    fn learn_columns(&mut self, edited: Option<usize>) {
        if let Some(record) = edited.and_then(|row| self.document.records.get(row))
            && record.fields.iter().all(|field| self.columns.contains(&field.name()))
        {
            return;
        }
        let mut at = 0;
        for name in self.document.column_names() {
            match self.columns.iter().position(|known| *known == name) {
                Some(known) => at = known + 1,
                None => {
                    self.columns.insert(at, name);
                    at += 1;
                }
            }
        }
    }
}

fn counted(verb: &str, count: usize) -> String {
    if count == 1 { format!("{verb} QSO") } else { format!("{verb} {count} QSOs") }
}
