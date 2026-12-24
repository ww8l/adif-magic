#![allow(dead_code)]
use adifmagic_core::adif::{self, Document, Record};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn parse(text: &str) -> Document {
    adif::parse(text.as_bytes()).expect("valid UTF-8")
}

pub fn text(document: &Document) -> String {
    String::from_utf8(adif::write(document)).unwrap()
}

/// The document written with other records in it.
pub fn text_with(document: &Document, records: Vec<Record>) -> String {
    text(&Document { records, ..document.clone() })
}

pub fn rows<const N: usize>(rows: [usize; N]) -> BTreeSet<usize> {
    rows.into()
}

pub fn names(record: &Record) -> Vec<String> {
    record.fields.iter().map(|f| f.name()).collect()
}

pub fn calls(records: &[Record]) -> Vec<&str> {
    records.iter().map(|r| r.get("CALL").unwrap_or_default()).collect()
}

/// Applies an edit that is expected to change something.
pub fn set(document: &mut Document, row: usize, column: &str, value: &str) {
    document.records[row] = document
        .record_with_value(row, column, value, None)
        .expect("an edit that changes something");
}

pub struct Fixture {
    pub name: String,
    pub bytes: Vec<u8>,
}

pub fn fixtures_in(folder: &str) -> Vec<Fixture> {
    let mut found: Vec<Fixture> = fs::read_dir(repo().join("fixtures").join(folder))
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_type().unwrap().is_file())
        .map(|entry| (entry.file_name().into_string().unwrap(), entry.path()))
        // Finder drops `.DS_Store` into any folder a person opens.
        .filter(|(name, _)| name != "README.md" && !name.starts_with('.'))
        .map(|(name, path)| Fixture { name, bytes: fs::read(path).unwrap() })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

pub fn fixtures() -> Vec<Fixture> {
    let mut all = fixtures_in("real");
    all.extend(fixtures_in("synthetic"));
    all
}

pub fn fixture(name: &str) -> Vec<u8> {
    let found = fixtures().into_iter().find(|f| f.name == name);
    found.unwrap_or_else(|| panic!("fixture {name} is missing")).bytes
}

pub fn parse_fixture(name: &str) -> Document {
    adif::parse(&fixture(name)).unwrap()
}
