use super::model::{Document, Field};

/// Serializes a document. For a well-formed file nobody edited, `write(parse(x)) == x`.
///
/// Deliberately absent: any output style, any normalizing of names, any reordering, and
/// any header for a file that came in without one.
pub fn write(document: &Document) -> Vec<u8> {
    let mut out = String::new();
    if document.byte_order_mark {
        out.push('\u{FEFF}');
    }
    out.push_str(document.header.as_deref().unwrap_or_default());

    for (index, record) in document.records.iter().enumerate() {
        for field in &record.fields {
            render(field, &mut out);
            out.push_str(&field.trailing_text);
        }
        out.push('<');
        out.push_str(&record.terminator_spelling);
        out.push('>');

        let is_last = index + 1 == document.records.len();
        if !(is_last && document.ends_without_final_separator) {
            out.push_str(&record.trailing_text);
        }
    }
    out.into_bytes()
}

/// Writes one field. The file's own spelling of LENGTH is used only while it still
/// describes the value; an edited cell gets a fresh count, in characters.
pub(super) fn render(field: &Field, out: &mut String) {
    let count = field.value.chars().count();
    let kept = field
        .length_spelling
        .as_ref()
        .filter(|text| text.parse::<i64>().is_ok_and(|n| usize::try_from(n) == Ok(count)));

    out.push('<');
    out.push_str(&field.spelling);
    out.push(':');
    match kept {
        Some(spelling) => out.push_str(spelling),
        None => out.push_str(&count.to_string()),
    }
    if let Some(kind) = &field.type_spelling {
        out.push(':');
        out.push_str(kind);
    }
    out.push('>');
    out.push_str(&field.value);
}
