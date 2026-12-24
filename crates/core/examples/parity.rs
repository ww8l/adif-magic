//! Prints everything this core does to each file in a folder, one report per file.
//! Tests/parity/main.swift prints the same thing; Scripts/parity.sh compares them.

use adifmagic_core::adif::{self, Document, Record, WarningKind as W};
use adifmagic_core::pota::{self, ParkReference};
use std::collections::BTreeSet;
use std::path::Path;
use std::{env, fs};

fn show(text: &str) -> String {
    let escape = |c: char| match c {
        ' '..='~' if c != '\\' => c.to_string(),
        _ => format!("\\{{{:x}}}", c as u32),
    };
    format!("'{}'", text.chars().map(escape).collect::<String>())
}

fn show_option(text: Option<&str>) -> String {
    text.map_or("nil".into(), show)
}

fn show_kind(kind: &W) -> String {
    match kind {
        W::LengthInterpretedAsBytes { field, declared, actual } => {
            format!("bytes {} {declared} {actual}", show(field))
        }
        W::LengthMismatch { field, declared, recovered } => {
            format!("mismatch {} {declared} {recovered}", show(field))
        }
        W::UnparseableLength { field, declared, recovered } => {
            format!("unparseable {} {} {recovered}", show(field), show(declared))
        }
        W::UnexpectedTextBetweenFields { text } => format!("between {}", show(text)),
        W::Resynchronized { skipped } => format!("resync {skipped}"),
        W::TruncatedFinalRecord { field_count } => format!("truncated {field_count}"),
        W::TruncatedTag { .. } => "tag".into(),
        W::DuplicateFieldInRecord { field } => format!("duplicate {}", show(field)),
    }
}

fn written(document: &Document) -> String {
    show(std::str::from_utf8(&adif::write(document)).unwrap())
}

fn join(rows: impl IntoIterator<Item = usize>) -> String {
    rows.into_iter().map(|r| r.to_string()).collect::<Vec<_>>().join(" ")
}

fn report(d: &Document) -> Vec<String> {
    let mut out = Vec::new();
    let with = |records: Vec<Record>| written(&Document { records, ..d.clone() });

    out.push(format!("header {}", show_option(d.header.as_deref())));
    out.push(format!("bom {} unterminated {}", d.byte_order_mark, d.ends_without_final_separator));
    for w in &d.warnings {
        out.push(format!("warning {} {}", w.byte_offset, show_kind(&w.kind)));
    }
    out.push(format!("suppressed {}", d.suppressed_warnings));
    for (row, r) in d.records.iter().enumerate() {
        let (end, tail) = (show(&r.terminator_spelling), show(&r.trailing_text));
        out.push(format!("record {row} {end} {tail} {}", r.is_truncated));
        for f in &r.fields {
            out.push(format!(
                "field {} {} {} {} {}",
                show(&f.spelling),
                show(&f.value),
                show_option(f.length_spelling.as_deref()),
                show_option(f.type_spelling.as_deref()),
                show(&f.trailing_text)
            ));
        }
    }
    out.push(format!("written {}", written(d)));

    let columns = d.column_names();
    let shown: Vec<String> = columns.iter().map(|c| show(c)).collect();
    out.push(format!("columns {}", shown.join(" ")));
    for c in columns.iter().take(6) {
        out.push(format!("sorted up {} {}", show(c), with(d.records_sorted(c, true))));
        out.push(format!("sorted down {} {}", show(c), with(d.records_sorted(c, false))));
        out.push(format!("without {} {}", show(c), with(d.records_without_column(c))));
        out.push(format!("duplicates {} {}", show(c), join(d.duplicate_rows(&[c]))));
    }
    let all: BTreeSet<usize> = (0..d.records.len()).collect();
    for text in ["W1", "e", "ss", "8", "us-1234", "FT8", "O"] {
        out.push(format!("find {text} {}", join(d.find(text).rows)));
        out.push(format!("replace {text} {}", with(d.records_replacing(text, "Zz", &all))));
        out.push(format!("erase {text} {}", with(d.records_replacing(text, "", &all))));
    }
    for row in 0..d.records.len().min(3) {
        for c in columns.iter().take(4).map(String::as_str).chain(["MY_SIG_INFO"]) {
            for value in ["", "Jörg"] {
                let edited = d.record_with_value(row, c, value, None).map(|record| {
                    let mut records = d.records.clone();
                    records[row] = record;
                    with(records)
                });
                let edited = edited.unwrap_or("nil".into());
                out.push(format!("set {row} {} {} {edited}", show(c), show(value)));
            }
        }
    }
    for replace in [false, true] {
        let parks = ParkReference::list("US-1234, VE-5093");
        for (park, o) in parks.iter().zip(pota::split(d, &parks, replace, replace)) {
            out.push(format!("split {replace} {} {}", park.text(), written(&o)));
        }
    }
    out.push(format!("callsign {}", show_option(pota::callsign(d))));
    out.push(format!("date {}", show(pota::earliest_date(d))));
    out
}

fn main() {
    let arguments: Vec<String> = env::args().collect();
    let output = Path::new(&arguments[2]);
    for entry in fs::read_dir(&arguments[1]).unwrap().map(|e| e.unwrap()) {
        let lines = match adif::parse(&fs::read(entry.path()).unwrap()) {
            Ok(document) => report(&document),
            Err(error) => vec![format!("invalid {}", error.byte_offset)],
        };
        fs::write(output.join(entry.file_name()), lines.join("\n") + "\n").unwrap();
    }
}
