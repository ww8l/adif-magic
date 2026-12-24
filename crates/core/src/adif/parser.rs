use super::model::{Document, ParseError, Record, normalize};
use super::scanner::{ScanResult, Scanner};
use super::writer::render;

/// Parses ADI bytes. The only failure is invalid UTF-8 (decision 6); everything else is
/// recovered and recorded as a warning (§6.4).
pub fn parse(bytes: &[u8]) -> Result<Document, ParseError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|error| ParseError { byte_offset: error.valid_up_to() })?;

    let (text, byte_order_mark) = match text.strip_prefix('\u{FEFF}') {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    let mut document = Document { byte_order_mark, ..Document::default() };
    if text.is_empty() {
        return Ok(document);
    }

    let mut scanner = Scanner::new(text, bytes.len() - text.len());

    // The first terminator decides whether there is a header. §8's "first character is
    // `<`, so no header" misreads a file that opens with `<EOH>`.
    let first = scanner.scan_to_terminator();
    if first.terminator_spelling.as_deref().is_some_and(|t| normalize(t) == "EOH") {
        document.header = Some(render_header(&first));
    } else {
        push(&mut document, first);
    }
    while !scanner.is_at_end() {
        let result = scanner.scan_to_terminator();
        push(&mut document, result);
    }

    document.warnings = scanner.warnings;
    document.suppressed_warnings = scanner.suppressed;
    lift_final_separator(&mut document);
    Ok(document)
}

/// Adds a scanned record. Stray text before its first field has nowhere structural to
/// live, so it joins whatever came before.
fn push(document: &mut Document, result: ScanResult) {
    if !result.leading_text.is_empty() {
        match document.records.last_mut() {
            Some(record) => record.trailing_text.push_str(&result.leading_text),
            None => document.header.get_or_insert_default().push_str(&result.leading_text),
        }
    }
    if result.is_empty() {
        return;
    }
    document.records.push(Record {
        fields: result.fields,
        is_truncated: result.terminator_spelling.is_none(),
        terminator_spelling: result.terminator_spelling.unwrap_or_else(|| "EOR".into()),
        trailing_text: result.trailing_text,
    });
}

/// Moves "the file ends without a line break" off the last record and onto the document,
/// giving that record the separator the others use. Does nothing for a log written on one
/// line: it never kept the convention, so there is nothing to restore (§6.2a).
fn lift_final_separator(document: &mut Document) {
    let Some((last, others)) = document.records.split_last_mut() else { return };
    if !last.trailing_text.is_empty() {
        return;
    }
    let Some(example) = others.iter().find(|r| !r.trailing_text.is_empty()) else { return };
    let ending = if example.trailing_text.contains("\r\n") { "\r\n" } else { "\n" };
    last.trailing_text = ending.into();
    document.ends_without_final_separator = true;
}

fn render_header(result: &ScanResult) -> String {
    let mut out = result.leading_text.clone();
    for field in &result.fields {
        render(field, &mut out);
        out.push_str(&field.trailing_text);
    }
    if let Some(terminator) = &result.terminator_spelling {
        out.push_str(&format!("<{terminator}>"));
    }
    out.push_str(&result.trailing_text);
    out
}
