//! The §11 gate, over every fixture.

mod common;
use adifmagic_core::adif::{Document, Field, parse, write};
use common::{Fixture, fixtures, fixtures_in, names};

/// Files whose defect the writer has to correct, so their bytes change at that spot.
const REPAIRED: [&str; 9] = [
    "bad-length-short.adi",
    "bad-length-long.adi",
    "huge-length.adi",
    "length-as-bytes.adi",
    "truncated.adi",
    "truncated-tag.adi",
    "unparseable-length.adi",
    "tag-inside-value.adi",
    "truncated-terminator.adi",
];

/// Irregular enough to warn about, yet written back byte for byte.
const WARNS_ONLY: [&str; 5] = [
    "duplicate-field.adi",
    "html-error-page.adi",
    "separator-between-fields.adi",
    "stray-bracket.adi",
    "text-between-fields.adi",
];

const FATAL: &str = "invalid-utf8.adi";

fn repaired(f: &Fixture) -> bool {
    REPAIRED.contains(&f.name.as_str())
}

fn warns(f: &Fixture) -> bool {
    repaired(f) || WARNS_ONLY.contains(&f.name.as_str())
}

fn openable() -> impl Iterator<Item = (Fixture, Document)> {
    fixtures().into_iter().filter(|f| f.name != FATAL).map(|f| {
        let document = parse(&f.bytes).unwrap();
        (f, document)
    })
}

#[test]
fn unedited_files_are_byte_identical() {
    for (f, document) in openable().filter(|(f, _)| !repaired(f)) {
        assert!(write(&document) == f.bytes, "{} changed", f.name);
    }
}

#[test]
fn only_malformed_files_warn() {
    for (f, document) in openable() {
        assert_eq!(!document.warnings.is_empty(), warns(&f), "{}: {:?}", f.name, document.warnings);
    }
}

#[test]
fn parsing_is_stable_across_a_write() {
    // LENGTH's spelling is set aside: a wrong one is exactly what the writer corrects.
    let fields = |d: &Document| -> Vec<Vec<Field>> {
        let plain = |f: &Field| Field { length_spelling: None, ..f.clone() };
        d.records.iter().map(|r| r.fields.iter().map(plain).collect()).collect()
    };
    let terminators = |d: &Document| -> Vec<String> {
        d.records.iter().map(|r| r.terminator_spelling.clone()).collect()
    };
    for (f, first) in openable() {
        let second = parse(&write(&first)).unwrap();
        assert_eq!(fields(&first), fields(&second), "{}", f.name);
        assert_eq!(terminators(&first), terminators(&second), "{}", f.name);
        assert_eq!(first.header, second.header, "{}", f.name);
        assert_eq!(first.byte_order_mark, second.byte_order_mark, "{}", f.name);
    }
}

#[test]
fn writing_is_idempotent() {
    for (f, document) in openable() {
        let once = write(&document);
        assert!(once == write(&parse(&once).unwrap()), "{}", f.name);
    }
}

#[test]
fn no_field_is_lost() {
    for (f, before) in openable() {
        let after = parse(&write(&before)).unwrap();
        let all = |d: &Document| -> Vec<_> { d.records.iter().map(names).collect() };
        assert_eq!(all(&before), all(&after), "{}", f.name);
    }
}

#[test]
fn invalid_utf8_refuses_to_open_with_an_offset() {
    assert_eq!(parse(&common::fixture(FATAL)).unwrap_err().byte_offset, 31);
}

/// If the folder moved, every loop above would pass over nothing.
#[test]
fn the_corpus_is_present() {
    assert!(!fixtures_in("real").is_empty());
    assert!(fixtures_in("synthetic").len() >= 20);
    for name in REPAIRED.iter().chain(&WARNS_ONLY).chain([&FATAL]) {
        assert!(fixtures().iter().any(|f| f.name == *name), "{name} is missing");
    }
    // A checkout that converted line endings would leave this file without any CRLF.
    assert!(common::fixture("crlf.adi").windows(2).any(|w| w == b"\r\n"));
}
