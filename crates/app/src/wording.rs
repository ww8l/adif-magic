//! What the app says. Kept away from the windows so that a test can read it.

use adifmagic_core::adif::{Document, Warning, WarningKind};
use adifmagic_core::pota::WriteOutcome;
use adifmagic_core::qrz::{BatchResult, Error, ProposedFill};
use std::path::{Path, PathBuf};

pub fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// One line for the banner. `suppressed` is what the parser's cap dropped; leaving it out
/// would understate a badly damaged file.
pub fn warning_summary(warnings: &[Warning], suppressed: usize) -> Option<String> {
    let first = warnings.first()?;
    let text = format!("{} At byte {}.", sentence(&first.kind), first.byte_offset);
    Some(match warnings.len() - 1 + suppressed {
        0 => text,
        1 => format!("{text} (and 1 other problem)"),
        others => format!("{text} (and {others} other problems)"),
    })
}

fn sentence(kind: &WarningKind) -> String {
    use WarningKind as K;
    match kind {
        K::LengthInterpretedAsBytes { field, declared, actual } => format!(
            "{field} declared a length of {declared}, which matched only when read as bytes \
             rather than characters ({actual} characters). The value was read correctly and \
             will be written with a corrected length."
        ),
        K::LengthMismatch { field, declared, recovered } => format!(
            "{field} declared a length of {declared} but held {recovered} characters. The \
             value was recovered by reading to the next field."
        ),
        K::UnparseableLength { field, declared, recovered } => format!(
            "{field} declared a length of {}, which is not a number. The field was kept and \
             its {recovered}-character value recovered by reading to the next field.",
            quoted(declared)
        ),
        K::UnexpectedTextBetweenFields { text } => format!(
            "Unexpected text between fields: {}. It belongs to no field and has been left \
             where it was.",
            quoted(text)
        ),
        K::Resynchronized { skipped } => {
            format!("{skipped} characters could not be read as ADIF and were skipped.")
        }
        K::TruncatedFinalRecord { field_count } => format!(
            "The file ends before the last QSO's <EOR>. Its {field_count} {} kept.",
            if *field_count == 1 { "field was" } else { "fields were" }
        ),
        K::TruncatedTag { partial } => format!("The file ends inside the tag {}.", quoted(partial)),
        K::DuplicateFieldInRecord { field } => format!(
            "One QSO carries {field} twice. Both copies are kept and both will be written \
             back, but the grid shows and edits only the first, so clearing that cell \
             reveals the second rather than emptying it."
        ),
    }
}

fn quoted(text: &str) -> String {
    let clean = text.replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t");
    match clean.char_indices().nth(40) {
        Some((at, _)) => format!("\"{}…\"", &clean[..at]),
        None => format!("\"{clean}\""),
    }
}

/// `#12  W1ABC · 20260209 · 20m · FT8  (same as #3)`. Row numbers are the grid's.
pub fn duplicate(document: &Document, row: usize, original: usize, fields: &[&str]) -> String {
    let record = &document.records[row];
    let values = fields.iter().filter_map(|f| record.get(f)).filter(|value| !value.is_empty());
    let values = values.collect::<Vec<_>>().join(" · ");
    format!("#{}  {values}  (same as #{})", row + 1, original + 1)
}

/// `#12  W1ABC  GRIDSQUARE → FN32aa`
pub fn fill(document: &Document, fill: &ProposedFill) -> String {
    let call = document.records.get(fill.row).and_then(|r| r.get("CALL")).unwrap_or_default();
    format!("#{}  {call}  {} → {}", fill.row + 1, fill.field, fill.value)
}

/// What a QRZ batch managed. Every failure is named (§10.4).
pub fn lookup_outcome(result: &BatchResult) -> String {
    let callsigns = |n: usize| if n == 1 { "1 callsign".into() } else { format!("{n} callsigns") };
    let (found, left) = (result.found.len(), result.not_attempted.len());
    let mut parts = Vec::new();

    if let Some(error) = &result.stopped_early {
        let were = if left == 1 { "was" } else { "were" };
        parts.push(ended(format!("The lookup stopped after {}. {error}", callsigns(found))));
        if left > 0 {
            parts.push(format!("{} {were} not looked up.", callsigns(left)));
        }
    } else if result.was_cancelled {
        let total = found + result.failures.len() + left;
        parts.push(format!("Stopped after {} of {}.", total - left, callsigns(total)));
    }

    let unknown: Vec<&str> = result
        .failures
        .iter()
        .filter(|(_, error)| matches!(error, Error::CallsignNotFound(_)))
        .map(|(call, _)| call.as_str())
        .collect();
    if !unknown.is_empty() {
        parts.push(format!("QRZ has no record of {}.", unknown.join(", ")));
    }
    for (call, error) in &result.failures {
        if !matches!(error, Error::CallsignNotFound(_)) {
            parts.push(ended(format!("{call}: {error}")));
        }
    }
    parts.join(" ")
}

/// Ends a sentence that QRZ or the system may or may not have ended itself.
fn ended(text: String) -> String {
    if text.ends_with(['.', '!', '?']) { text } else { text + "." }
}

/// What is on disk after a set of files failed part way, by name: the next attempt will
/// ask about files the operator does not know they have.
pub fn account_of_disk(outcome: &WriteOutcome, total: usize) -> String {
    let names = |paths: &[PathBuf]| paths.iter().map(|p| name_of(p)).collect::<Vec<_>>().join(", ");
    match outcome.written.len() {
        0 if total == 1 => "Nothing was written.".into(),
        0 => format!("None of the {total} files were written."),
        1 => format!(
            "1 of the {total} files was written and is still there: {}. Delete it before \
             trying again, or the next attempt will ask whether to replace it.",
            names(&outcome.written)
        ),
        n => format!(
            "{n} of the {total} files were written and are still there: {}. Delete them \
             before trying again, or the next attempt will ask whether to replace them.",
            names(&outcome.written)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adifmagic_core::adif::parse;

    #[test]
    fn the_banner_counts_every_problem_including_the_suppressed() {
        assert_eq!(warning_summary(&[], 0), None);
        let warning = Warning { kind: WarningKind::Resynchronized { skipped: 4 }, byte_offset: 9 };
        let one = "4 characters could not be read as ADIF and were skipped. At byte 9.";
        let summary = |n: usize, more| warning_summary(&vec![warning.clone(); n], more).unwrap();
        assert_eq!(summary(1, 0), one);
        assert_eq!(summary(2, 0), format!("{one} (and 1 other problem)"));
        assert_eq!(summary(2, 5000), format!("{one} (and 5001 other problems)"));
    }

    #[test]
    fn long_stray_text_is_cut_between_characters() {
        assert_eq!(quoted("a\r\nb"), "\"a\\r\\nb\"");
        assert_eq!(quoted(&"é".repeat(50)), format!("\"{}…\"", "é".repeat(40)));
    }

    #[test]
    fn a_batch_names_everything_that_went_wrong() {
        let mut result = BatchResult::default();
        assert_eq!(lookup_outcome(&result), "");
        result.found.insert("W1AW".into(), Default::default());
        result.failures = vec![
            ("X1X".into(), Error::CallsignNotFound("X1X".into())),
            ("W9ZZ".into(), Error::ServiceError("odd".into())),
        ];
        let failures = "QRZ has no record of X1X. W9ZZ: QRZ reported: odd.";
        assert_eq!(lookup_outcome(&result), failures);

        result.not_attempted = vec!["K1A".into()];
        result.was_cancelled = true;
        assert_eq!(lookup_outcome(&result), format!("Stopped after 3 of 4 callsigns. {failures}"));

        result.failures.clear();
        result.was_cancelled = false;
        result.stopped_early = Some(Error::RateLimited("slow down".into()));
        assert_eq!(
            lookup_outcome(&result),
            "The lookup stopped after 1 callsign. QRZ is limiting lookups from this account: \
             slow down. 1 callsign was not looked up."
        );
    }

    #[test]
    fn rows_are_numbered_as_the_grid_numbers_them() {
        let log = parse(b"<CALL:4>W1AW<EOR><CALL:4>W1AW<BAND:3>20m<EOR>").unwrap();
        assert_eq!(duplicate(&log, 1, 0, &["CALL", "BAND", "X"]), "#2  W1AW · 20m  (same as #1)");
        let proposed = ProposedFill { row: 1, field: "NAME".into(), value: "Hiram".into() };
        assert_eq!(fill(&log, &proposed), "#2  W1AW  NAME → Hiram");
    }
}
