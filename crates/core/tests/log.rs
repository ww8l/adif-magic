//! Undo, dirty state and the grid's column order.

use adifmagic_core::adif::{self, Record};
use adifmagic_core::log::{Found, Log, Sort, Step, Touched};
use adifmagic_core::qrz::ProposedFill;
use std::collections::BTreeSet;

const SOURCE: &str = "made by hand\r\n<EOH>\r\n\
    <call:5>W1ABC <Band:3>20m <COMMENT:0> <MODE:3>FT8 <eor>\r\n\
    <call:5>K2XYZ <Band:3>40m <MODE:2>CW <NOTES:4>hi\r\n <eor>\r\n\
    <call:4>N0AA <Band:3>10m <MODE:3>SSB <eor>";

fn open() -> Log {
    Log::open(SOURCE.as_bytes()).unwrap()
}

fn text(log: &Log) -> String {
    String::from_utf8(adif::write(log.document())).unwrap()
}

fn calls(log: &Log) -> Vec<&str> {
    log.document().records.iter().map(|r| r.get("CALL").unwrap_or("")).collect()
}

fn rows(rows: &[usize]) -> BTreeSet<usize> {
    rows.iter().copied().collect()
}

fn pasted() -> Vec<Record> {
    adif::parse(b"<CALL:4>VE3X<SIG:4>POTA<EOR>").unwrap().records
}

/// Every edit the app can make, by name.
type Edit = (&'static str, fn(&mut Log));
const EDITS: [Edit; 9] = [
    ("Edit CALL", |log| assert!(log.set_value(0, "CALL", "W1AW"))),
    ("Edit BAND", |log| assert!(log.set_value(1, "BAND", ""))),
    ("Edit GRIDSQUARE", |log| assert!(log.set_value(2, "gridsquare", "FN32"))),
    ("Sort by CALL", |log| assert!(log.sort("CALL", true))),
    ("Delete 2 QSOs", |log| assert!(log.delete_rows(&rows(&[0, 2])))),
    ("Paste QSO", |log| assert_eq!(log.insert(pasted(), 1), 1..2)),
    ("Replace", |log| assert_eq!(log.replace("0m", "0M", &rows(&[0, 1])), 2)),
    ("Delete Column MODE", |log| assert!(log.delete_column("mode"))),
    ("Fill from QRZ", |log| assert!(log.fill(&[fill(0, "NAME", "Hiram")]))),
];

fn fill(row: usize, field: &str, value: &str) -> ProposedFill {
    ProposedFill { row, field: field.into(), value: value.into() }
}

#[test]
fn every_edit_undoes_to_identical_bytes_and_redoes() {
    for (name, edit) in EDITS {
        let mut log = open();
        let columns = log.columns().to_vec();
        assert_eq!(text(&log), SOURCE);
        edit(&mut log);
        let (edited, edited_columns) = (text(&log), log.columns().to_vec());
        assert_ne!(edited, SOURCE, "{name}");
        assert_eq!(log.undo_name(), Some(name));
        assert!(log.is_dirty(), "{name}");

        assert!(log.undo().is_some());
        assert_eq!(text(&log), SOURCE, "{name}");
        assert_eq!(log.columns(), columns, "{name}");
        assert!(!log.is_dirty(), "{name}");
        assert_eq!((log.undo_name(), log.redo_name()), (None, Some(name)));

        assert!(log.redo().is_some());
        assert_eq!(text(&log), edited, "{name}");
        assert_eq!(log.columns(), edited_columns, "{name}");
        assert!(log.is_dirty(), "{name}");
    }
}

#[test]
fn a_long_run_of_edits_unwinds_and_rewinds_through_every_state() {
    let mut log = open();
    let mut states = vec![text(&log)];
    log.set_value(0, "CALL", "W1AW");
    states.push(text(&log));
    log.sort("CALL", false);
    states.push(text(&log));
    log.delete_column("BAND");
    states.push(text(&log));
    log.insert(pasted(), 99);
    states.push(text(&log));
    log.set_value(3, "BAND", "6m");
    states.push(text(&log));
    log.delete_rows(&rows(&[1]));
    states.push(text(&log));

    for state in states.iter().rev().skip(1) {
        log.undo();
        assert_eq!(&text(&log), state);
    }
    assert_eq!(log.undo(), None);
    for state in &states[1..] {
        log.redo();
        assert_eq!(&text(&log), state);
    }
    assert_eq!(log.redo(), None);
}

#[test]
fn an_edit_that_changes_nothing_is_not_an_edit() {
    let mut log = open();
    assert!(!log.set_value(0, "CALL", "W1ABC"));
    assert!(!log.set_value(0, "COMMENT", ""), "an empty field that is there stays there");
    assert!(!log.set_value(99, "CALL", "W1AW"));
    assert!(!log.delete_rows(&rows(&[99])));
    assert_eq!(log.replace("nowhere", "x", &rows(&[0, 1, 2])), 0);
    assert!(!log.fill(&[]));
    assert!(!log.is_dirty());
    assert_eq!(log.undo_name(), None);
}

#[test]
fn a_new_edit_forgets_what_was_undone() {
    let mut log = open();
    log.set_value(0, "CALL", "W1AW");
    log.undo();
    log.set_value(1, "CALL", "K1TTT");
    assert_eq!(log.redo_name(), None);
    assert_eq!(calls(&log), ["W1ABC", "K1TTT", "N0AA"]);
}

#[test]
fn dirty_follows_the_saved_state_and_not_the_number_of_edits() {
    let mut log = open();
    log.set_value(0, "CALL", "W1AW");
    log.mark_saved();
    assert!(!log.is_dirty());
    log.undo();
    assert!(log.is_dirty(), "the file now holds the edit that was undone");
    log.redo();
    assert!(!log.is_dirty());

    // A different edit from the same place is not the saved state, however many undos in.
    log.undo();
    log.set_value(0, "CALL", "W1XX");
    assert!(log.is_dirty());
}

#[test]
fn a_cleared_column_keeps_its_place_and_a_deleted_one_gets_it_back() {
    let mut log = open();
    log.set_value(1, "NOTES", "");
    assert!(log.columns().contains(&"NOTES".to_string()));
    log.set_value(1, "NOTES", "back");
    assert!(text(&log).contains("<MODE:2>CW <NOTES:4>back <eor>"), "{}", text(&log));

    // Cleared, so it is in the grid and in no record. Deleting it is still an edit.
    let mut log = open();
    log.set_value(1, "NOTES", "");
    let before = log.columns().to_vec();
    assert!(log.delete_column("NOTES"));
    assert!(!log.columns().contains(&"NOTES".to_string()));
    log.undo();
    assert_eq!(log.columns(), before);
}

#[test]
fn pasted_fields_become_columns_and_undo_takes_them_away() {
    let mut log = open();
    log.insert(pasted(), 0);
    assert_eq!(log.columns(), ["CALL", "BAND", "COMMENT", "MODE", "NOTES", "SIG"]);
    log.undo();
    assert_eq!(log.columns(), ["CALL", "BAND", "COMMENT", "MODE", "NOTES"]);
}

#[test]
fn the_sort_arrow_goes_when_the_order_does() {
    let by_call = Sort { column: "CALL".into(), ascending: true };
    let sorted = || {
        let mut log = open();
        log.sort("call", true);
        assert_eq!(calls(&log), ["K2XYZ", "N0AA", "W1ABC"]);
        assert_eq!(log.sorted_by(), Some(&by_call));
        log
    };

    let mut log = sorted();
    log.set_value(0, "MODE", "FT4");
    assert_eq!(log.sorted_by(), Some(&by_call), "another column does not disturb it");
    log.delete_rows(&rows(&[1]));
    assert_eq!(log.sorted_by(), Some(&by_call));
    log.set_value(0, "CALL", "ZZ9");
    assert_eq!(log.sorted_by(), None);
    log.undo();
    assert_eq!(log.sorted_by(), Some(&by_call), "undo brings the order back, and the arrow");

    let mut log = sorted();
    log.insert(pasted(), 0);
    assert_eq!(log.sorted_by(), None);

    let mut log = sorted();
    log.replace("K2", "K3", &rows(&[0]));
    assert_eq!(log.sorted_by(), None);

    let mut log = sorted();
    log.delete_column("CALL");
    assert_eq!(log.sorted_by(), None);

    let mut log = sorted();
    log.undo();
    assert_eq!((calls(&log), log.sorted_by()), (vec!["W1ABC", "K2XYZ", "N0AA"], None));
}

#[test]
fn undo_says_what_to_redraw() {
    let mut log = open();
    log.set_value(1, "CALL", "W1AW");
    log.sort("CALL", true);
    assert_eq!(log.undo(), Some(Touched::All));
    assert_eq!(log.undo(), Some(Touched::Row(1)));
}

#[test]
fn a_fill_never_overwrites_a_cell_typed_since_it_was_proposed() {
    let mut log = open();
    let proposed = [fill(0, "NAME", "From QRZ"), fill(1, "NAME", "Also")];
    log.set_value(0, "NAME", "By hand");
    assert!(log.fill(&proposed));
    assert_eq!(log.document().records[0].get("NAME"), Some("By hand"));
    assert_eq!(log.document().records[1].get("NAME"), Some("Also"));
}

#[test]
fn find_steps_wraps_and_notices_edits() {
    let mut log = open();
    let found = |row, ordinal, total| Found { row: Some(row), ordinal: Some(ordinal), total };
    assert_eq!(log.find("0m", None, Step::Next), found(0, 1, 3));
    assert_eq!(log.find("0m", Some(0), Step::Next), found(1, 2, 3));
    assert_eq!(log.find("0m", Some(2), Step::Next), found(0, 1, 3));
    assert_eq!(log.find("0m", Some(0), Step::Previous), found(2, 3, 3));
    assert_eq!(log.find("0m", Some(1), Step::Stay), found(1, 2, 3), "typing stays put");
    assert_eq!(log.find("w", Some(0), Step::Stay), found(0, 1, 2));
    assert_eq!(log.find("cw", Some(0), Step::Stay), found(1, 1, 1));
    assert_eq!(log.find("nowhere", Some(0), Step::Next), Found::default());

    log.set_value(1, "BAND", "6m");
    assert_eq!(log.find("0m", Some(0), Step::Next), found(2, 2, 2));
    assert_eq!(log.matching_rows("0m"), rows(&[0, 2]));
}

/// Undo keeps only what an edit touched. The plain functions that build whole new lists
/// say what the result should have been.
#[test]
fn small_undo_steps_give_the_same_rows_as_whole_copies() {
    let source: String =
        (0..40).map(|n| format!("<CALL:3>K{:02} <BAND:1>{}<EOR>\n", n * 17 % 40, n % 3)).collect();
    let mut log = Log::open(source.as_bytes()).unwrap();
    let mut states = vec![source];
    for (turn, gone) in [vec![0, 1, 39], vec![3, 5, 6, 30], vec![35], vec![]].iter().enumerate() {
        let gone = rows(gone);
        let wanted = log.document().records_without_rows(&gone);
        assert_eq!(log.delete_rows(&gone), !gone.is_empty());
        assert_eq!(log.document().records, wanted);
        states.push(text(&log));

        let column = ["BAND", "CALL"][turn % 2];
        let wanted = log.document().records_sorted(column, turn < 2);
        log.sort(column, turn < 2);
        assert_eq!(log.document().records, wanted);
        states.push(text(&log));

        let mut wanted = log.document().records.clone();
        let at = turn * 10;
        wanted.splice(at..at, [pasted(), pasted()].concat());
        assert_eq!(log.insert([pasted(), pasted()].concat(), at), at..at + 2);
        assert_eq!(log.document().records, wanted);
        states.push(text(&log));
    }
    states.dedup();
    for state in states.iter().rev().skip(1) {
        assert!(log.undo().is_some());
        assert_eq!(&text(&log), state);
    }
    assert_eq!(log.undo(), None);
    for state in &states[1..] {
        assert!(log.redo().is_some());
        assert_eq!(&text(&log), state);
    }
}

#[test]
fn a_reverted_log_never_reuses_a_revision() {
    let mut before = open();
    before.set_value(0, "CALL", "W1AW");
    before.undo();
    let mut after = open();
    after.follow(&before);
    assert!(after.revision() > 1);
    assert!(!after.is_dirty());
    after.set_value(0, "CALL", "W1AW");
    assert!(after.is_dirty());
    after.undo();
    assert!(!after.is_dirty());
}
