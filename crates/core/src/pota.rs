//! Parks on the Air: stamping references, naming the output files, and writing them.

use crate::adif::{self, Document, trim};
use crate::files::write_atomically;
use std::collections::HashSet;
use std::io;
use std::path::{Component, Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

/// The field POTA's uploader reads the park reference from.
pub const REFERENCE_FIELD: &str = "MY_SIG_INFO";
/// Its optional companion, off by default (§10.2).
pub const PROGRAM_FIELD: &str = "MY_SIG";
pub const PROGRAM_VALUE: &str = "POTA";

/// A park reference such as `US-1234`, exactly as typed less surrounding whitespace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParkReference(String);

impl ParkReference {
    pub fn new(text: &str) -> Self {
        ParkReference(trim(text).into())
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    /// Whether it matches POTA's current shape. Advice to show, never a reason to refuse:
    /// their scheme has changed before.
    pub fn is_well_formed(&self) -> bool {
        let Some((prefix, digits)) = self.0.split_once('-') else { return false };
        (1..=4).contains(&prefix.chars().count())
            && prefix.chars().all(char::is_alphanumeric)
            && (4..=5).contains(&digits.chars().count())
            && digits.chars().all(char::is_numeric)
    }

    /// Splits what the operator typed on commas, semicolons and whitespace, dropping
    /// repeats: the same park twice would write the same file twice.
    pub fn list(input: &str) -> Vec<ParkReference> {
        let mut seen = HashSet::new();
        input
            .split([',', ' ', '\t', '\n', '\r', ';'])
            .map(ParkReference::new)
            .filter(|park| !park.0.is_empty() && seen.insert(park.0.to_uppercase()))
            .collect()
    }
}

/// A stamped document, and what stamping did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamped {
    pub filled: usize,
    /// QSOs that already carried a reference and were left alone (§6.3).
    pub preserved: usize,
    pub document: Document,
}

fn set(document: &mut Document, row: usize, column: &str, value: &str) -> bool {
    match document.record_with_value(row, column, value, None) {
        Some(record) => {
            document.records[row] = record;
            true
        }
        None => false,
    }
}

/// Fills the park into every QSO without one. Never overwrites, even a reference that
/// disagrees: the operator put it there.
pub fn stamp(document: &Document, park: &ParkReference, write_program: bool) -> Stamped {
    let mut out = Stamped { filled: 0, preserved: 0, document: document.clone() };
    for row in 0..out.document.records.len() {
        if !out.document.records[row].is_blank(REFERENCE_FIELD) {
            out.preserved += 1;
        } else if set(&mut out.document, row, REFERENCE_FIELD, park.text()) {
            out.filled += 1;
        }
        if write_program && out.document.records[row].is_blank(PROGRAM_FIELD) {
            set(&mut out.document, row, PROGRAM_FIELD, PROGRAM_VALUE);
        }
    }
    out
}

/// One document per park, with every QSO in each: a contact made inside three parks
/// counts for all three. The source is untouched (§6.1).
///
/// `replace_existing` is the one overwrite §6.3 permits, and the app has to ask first,
/// using `records_with_reference`. It writes through the existing field so the file's
/// spelling and field order survive.
pub fn split(
    document: &Document,
    parks: &[ParkReference],
    replace_existing: bool,
    write_program: bool,
) -> Vec<Document> {
    parks
        .iter()
        .map(|park| {
            let mut source = document.clone();
            if replace_existing {
                for row in 0..source.records.len() {
                    if !source.records[row].is_blank(REFERENCE_FIELD) {
                        set(&mut source, row, REFERENCE_FIELD, park.text());
                    }
                }
            }
            stamp(&source, park, write_program).document
        })
        .collect()
}

pub fn records_with_reference(document: &Document) -> usize {
    document.records.iter().filter(|r| !r.is_blank(REFERENCE_FIELD)).count()
}

// Filenames

/// `CALL@REFERENCE YYYYMMDD.adi`, POTA's convention (§10.2).
pub fn filename(callsign: &str, park: &ParkReference, date: &str) -> String {
    let (call, park) = (sanitize(callsign), sanitize(park.text()));
    if date.is_empty() {
        format!("{call}@{park}.adi")
    } else {
        format!("{call}@{park} {}.adi", sanitize(date))
    }
}

/// The operator's callsign: `STATION_CALLSIGN`, else `OPERATOR`, else ask.
pub fn callsign(document: &Document) -> Option<&str> {
    ["STATION_CALLSIGN", "OPERATOR"].iter().find_map(|field| {
        document.records.iter().filter_map(|r| r.get(field)).find(|v| !v.is_empty())
    })
}

/// The earliest `QSO_DATE`, or "". No guessing about logs that span days (decision 12).
pub fn earliest_date(document: &Document) -> &str {
    let dates = document.records.iter().filter_map(|r| r.get("QSO_DATE"));
    dates.filter(|date| !date.is_empty()).min().unwrap_or_default()
}

/// Replaces characters a filename cannot hold: `WW8L/P` becomes `WW8L-P`.
///
/// Windows forbids more than the Mac does, and `:` there quietly writes to a hidden
/// stream instead of failing. One rule everywhere means a file named on one system can be
/// copied to another.
pub fn sanitize(text: &str) -> String {
    let forbidden = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    text.chars().map(|c| if forbidden(c) { '-' } else { c }).collect()
}

// Where outputs may land

/// Why a set of typed filenames was refused. The wording is the app's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetProblem {
    /// Nothing left once trimmed. Counted from 1.
    EmptyName { line: usize },
    /// Two names for the same file: the second would silently win.
    DuplicateName(String),
    /// The log that is open (§6.1).
    SourceFile(String),
}

/// Resolves typed names against the chosen folder, or refuses the first problem.
pub fn resolve_targets(
    names: &[String],
    folder: &Path,
    source: Option<&Path>,
) -> Result<Vec<PathBuf>, TargetProblem> {
    let source = source.map(identity);
    let mut seen = HashSet::new();
    let mut targets = Vec::new();

    for (index, typed) in names.iter().enumerate() {
        // Windows drops trailing dots and spaces from a name, so `a.adi.` and `a.adi`
        // are one file there. Dropping them first lets the checks below see that.
        let name = sanitize(trim(typed)).trim_end_matches(['.', ' ']).to_string();
        if name.is_empty() {
            return Err(TargetProblem::EmptyName { line: index + 1 });
        }
        let target = folder.join(&name);
        let key = identity(&target);
        if Some(&key) == source.as_ref() {
            return Err(TargetProblem::SourceFile(name));
        }
        if !seen.insert(key) {
            return Err(TargetProblem::DuplicateName(name));
        }
        targets.push(target);
    }
    Ok(targets)
}

/// What "the same file" means for paths that may not exist: symlinks and `..` resolved,
/// case and accent encoding ignored. On Linux that calls some different files the same,
/// which is the safe mistake; the other one writes over a log.
fn identity(path: &Path) -> String {
    let mut real = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                real.pop();
            }
            other => {
                real.push(other);
                if let Ok(resolved) = real.canonicalize() {
                    real = resolved;
                }
            }
        }
    }
    real.to_string_lossy().nfc().collect::<String>().to_lowercase()
}

// Writing the set

/// Which files exist after a run. A value, not an error: some of a set can be on disk
/// when the rest failed, and the operator has to be told which.
#[derive(Debug)]
pub struct WriteOutcome {
    pub written: Vec<PathBuf>,
    pub failure: Option<(PathBuf, io::Error)>,
    pub not_attempted: Vec<PathBuf>,
}

/// Writes each document to the target in the same position, stopping at the first
/// failure. Those are about the destination, so the rest would fail the same way.
pub fn write_outputs(documents: &[Document], targets: &[PathBuf]) -> WriteOutcome {
    let mut written = Vec::new();
    for (index, (document, target)) in documents.iter().zip(targets).enumerate() {
        if let Err(error) = write_atomically(target, &adif::write(document)) {
            return WriteOutcome {
                written,
                failure: Some((target.clone(), error)),
                not_attempted: targets[index + 1..].to_vec(),
            };
        }
        written.push(target.clone());
    }
    WriteOutcome { written, failure: None, not_attempted: Vec::new() }
}
