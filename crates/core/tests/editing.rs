//! What an edit does to the data, and to the bytes it was not supposed to touch.

mod common;
use adifmagic_core::adif::{Document, DuplicateGroup, FindMatches};
use common::*;

// Changing a value

#[test]
fn an_edit_changes_one_value_and_its_length() {
    for (source, column, value, expected) in [
        (
            "<CALL:5>W1ABC <BAND:3>20M <MODE:3>FT8 <EOR>\n",
            "CALL",
            "K2XYZ",
            "<CALL:5>K2XYZ <BAND:3>20M <MODE:3>FT8 <EOR>\n",
        ),
        ("<call:5>W1ABC <band:3>20M <eor>\n", "CALL", "K2XYZ", "<call:5>K2XYZ <band:3>20M <eor>\n"),
        ("<CALL:5>W1ABC<EOR>\n", "CALL", "VE7ABCD", "<CALL:7>VE7ABCD<EOR>\n"),
        // LENGTH counts characters: the ö is one, though it is two bytes.
        ("<NAME:3>Bob<EOR>\n", "NAME", "Jörg", "<NAME:4>Jörg<EOR>\n"),
        ("<CALL:5>W1ABC <COMMENT:5>Hello <EOR>\n", "COMMENT", "", "<CALL:5>W1ABC <EOR>\n"),
    ] {
        let mut d = parse(source);
        let original = d.records[0].clone();
        set(&mut d, 0, column, value);
        assert_eq!(text(&d), expected);

        // Undo puts the whole record back, and with it the exact bytes.
        d.records[0] = original;
        assert_eq!(text(&d), source);
    }
}

#[test]
fn an_edit_that_changes_nothing_is_not_an_edit() {
    let source = "<CALL:5>W1ABC <COMMENT:0> <EOR>\n";
    let d = parse(source);
    for (column, value) in [("CALL", "W1ABC"), ("COMMENT", ""), ("NOTES", "")] {
        assert_eq!(d.record_with_value(0, column, value, None), None, "{column}");
    }
    assert_eq!(text(&d), source);
}

#[test]
fn a_row_that_does_not_exist_is_refused() {
    assert_eq!(parse("<CALL:5>W1ABC<EOR>\n").record_with_value(7, "CALL", "X", None), None);
}

// Adding a field

#[test]
fn an_added_field_fits_in() {
    for (source, expected) in [
        // Only the one record, at the end when nothing says otherwise.
        (
            "<CALL:5>W1ABC <EOR>\n<CALL:5>K2XYZ <EOR>\n",
            "<CALL:5>W1ABC <MY_SIG_INFO:7>US-1234 <EOR>\n<CALL:5>K2XYZ <EOR>\n",
        ),
        // Spelled the way the rest of the file spells it.
        (
            "<call:5>W1ABC <eor>\n<call:5>K2XYZ <my_sig_info:7>US-0001 <eor>\n",
            "<call:5>W1ABC <my_sig_info:7>US-1234 <eor>\n\
             <call:5>K2XYZ <my_sig_info:7>US-0001 <eor>\n",
        ),
        // Separated the way this record separates its fields.
        (
            "<CALL:5>W1ABC<BAND:3>20M<EOR>\n",
            "<CALL:5>W1ABC<BAND:3>20M<MY_SIG_INFO:7>US-1234<EOR>\n",
        ),
    ] {
        let mut d = parse(source);
        set(&mut d, 0, "MY_SIG_INFO", "US-1234");
        assert_eq!(text(&d), expected);
    }
}

#[test]
fn clearing_and_retyping_restores_the_exact_bytes() {
    let source = "<call:5>W1ABC <gridsquare:4>EN53 <mode:3>FT8 <eor>\n\
                  <call:5>K2XYZ <gridsquare:4>EM10 <mode:3>FT8 <eor>\n";
    let mut d = parse(source);
    set(&mut d, 0, "GRIDSQUARE", "");
    assert_eq!(d.column_names(), ["CALL", "GRIDSQUARE", "MODE"], "the column stays put");
    set(&mut d, 0, "GRIDSQUARE", "EN53");
    assert_eq!(text(&d), source);
}

#[test]
fn a_field_only_one_record_had_needs_the_grids_order_to_come_back() {
    let source = "<CALL:5>W1ABC <STATE:2>MI <MODE:3>FT8 <EOR>\n<CALL:5>K2XYZ <MODE:3>FT8 <EOR>\n";
    let mut d = parse(source);
    let grid = d.column_names();
    set(&mut d, 0, "STATE", "");
    assert_eq!(d.column_names(), ["CALL", "MODE"], "the column has left the file");

    let guessed = d.record_with_value(0, "STATE", "MI", None).unwrap();
    assert_eq!(names(&guessed), ["CALL", "MODE", "STATE"], "nothing to take a place from");

    d.records[0] = d.record_with_value(0, "STATE", "MI", Some(&grid)).unwrap();
    assert_eq!(text(&d), source);
}

// Columns

#[test]
fn column_order_is_merged_and_stable() {
    let d = parse(
        "<CALL:5>W1ABC <MODE:3>FT8 <EOR>\n<CALL:5>K2XYZ <MY_SIG_INFO:7>US-1234 <MODE:3>FT8 <EOR>\n",
    );
    assert_eq!(d.column_names(), ["CALL", "MY_SIG_INFO", "MODE"]);

    let d = parse(
        "<CALL:5>W1ABC <MODE:3>FT8 <BAND:3>20m <EOR>\n\
         <BAND:3>40m <CALL:5>K2XYZ <MODE:3>FT8 <EOR>\n\
         <MODE:2>CW <BAND:3>15m <CALL:5>W3GHI <EOR>\n",
    );
    assert_eq!(d.column_names(), ["CALL", "MODE", "BAND"], "the first layout stands");
}

#[test]
fn deleting_a_column_takes_every_copy_and_nothing_else() {
    let d = parse(
        "ADIF export <EOH>\n\
         <call:5>W1ABC <Comment:2>hi <mode:3>FT8 <eor>\n\
         <call:5>K2XYZ <mode:3>FT8 <eor>\n\
         <call:5>W3ABC <COMMENT:0> <comment:1>x <mode:3>FT8 <eor>\n",
    );
    assert_eq!(
        text_with(&d, d.records_without_column("comment")),
        "ADIF export <EOH>\n\
         <call:5>W1ABC <mode:3>FT8 <eor>\n\
         <call:5>K2XYZ <mode:3>FT8 <eor>\n\
         <call:5>W3ABC <mode:3>FT8 <eor>\n"
    );
    assert_eq!(d.records_without_column("STATE"), d.records);
}

// Sorting

fn multi_date_log() -> Document {
    parse(
        "<CALL:5>W1ABC <QSO_DATE:8>20260213 <TIME_ON:6>222730 <EOR>\n\
         <CALL:5>K2XYZ <QSO_DATE:8>20260209 <TIME_ON:6>222045 <EOR>\n\
         <CALL:5>W3GHI <QSO_DATE:8>20260213 <TIME_ON:6>101500 <EOR>\n\
         <CALL:5>N4JKL <QSO_DATE:8>20260209 <TIME_ON:6>222345 <EOR>\n",
    )
}

#[test]
fn sorting_is_stable_in_both_directions() {
    let mut d = multi_date_log();
    let up = d.records_sorted("QSO_DATE", true);
    assert_eq!(calls(&up), ["K2XYZ", "N4JKL", "W1ABC", "W3GHI"]);
    let down = d.records_sorted("QSO_DATE", false);
    assert_eq!(calls(&down), ["W1ABC", "W3GHI", "K2XYZ", "N4JKL"]);

    // By time and then by date: the time order has to survive the second sort.
    d.records = d.records_sorted("TIME_ON", true);
    assert_eq!(calls(&d.records_sorted("QSO_DATE", true)), ["K2XYZ", "N4JKL", "W3GHI", "W1ABC"]);
}

#[test]
fn sorting_ignores_case_and_gathers_blanks() {
    let d = parse(
        "<CALL:1>b <EOR>\n<CALL:1>z <EOR>\n<CALL:1>é <EOR>\n<CALL:1>A <EOR>\n<MODE:2>CW <EOR>\n\
         <CALL:1>C <EOR>\n<CALL:1>f <EOR>\n",
    );
    assert_eq!(calls(&d.records_sorted("CALL", true)), ["", "A", "b", "C", "é", "f", "z"]);
}

#[test]
fn sorting_rewrites_no_record() {
    let d = multi_date_log();
    let lines = |text: String| {
        let mut lines: Vec<String> = text.lines().map(Into::into).collect();
        lines.sort();
        lines
    };
    assert_eq!(lines(text_with(&d, d.records_sorted("CALL", false))), lines(text(&d)));
}

#[test]
fn sorting_a_file_without_a_final_newline_fuses_nothing() {
    for ending in ["\n", "\r\n"] {
        let d = parse(&format!("<CALL:5>W2DEF <EOR>{ending}<CALL:5>W1ABC <EOR>"));
        assert_eq!(
            text_with(&d, d.records_sorted("CALL", true)),
            format!("<CALL:5>W1ABC <EOR>{ending}<CALL:5>W2DEF <EOR>")
        );
    }
    // A log on one line never kept the convention, so none is imposed.
    let source = "<CALL:5>W2DEF<EOR><CALL:5>W1ABC<EOR>";
    let d = parse(source);
    assert_eq!(text(&d), source);
    let sorted = text_with(&d, d.records_sorted("CALL", true));
    assert_eq!(sorted, "<CALL:5>W1ABC<EOR><CALL:5>W2DEF<EOR>");
}

// Rows

#[test]
fn deleting_removes_exactly_the_rows_asked_for() {
    let d = parse(
        "<CALL:1>A <EOR>\n<CALL:1>B <EOR>\n<CALL:1>C <EOR>\n<CALL:1>D <EOR>\n<CALL:1>E <EOR>\n",
    );
    assert_eq!(calls(&d.records_without_rows(&rows([1, 3]))), ["A", "C", "E"]);
    assert_eq!(d.records_without_rows(&rows([])), d.records);
    assert_eq!(d.records_without_rows(&rows([99])), d.records);

    let d = parse("<ADIF_VER:5>3.1.6\n<EOH>\n<CALL:5>W1ABC<EOR>\n");
    assert_eq!(text_with(&d, d.records_without_rows(&rows([0]))), "<ADIF_VER:5>3.1.6\n<EOH>\n");
}

// The clipboard carries QSOs as headerless ADIF text.

#[test]
fn copied_records_paste_back_unchanged() {
    let d = parse(
        "<ADIF_VER:5>3.1.6\n<EOH>\n<call:5>W1ABC <comment:0> <mode:3>FT8 <EOR>\n\
         <call:5>K2XYZ <mode:3>FT8 <EOR>\n",
    );
    let copied = text(&Document { records: d.records.clone(), ..Document::default() });
    assert!(!copied.to_uppercase().contains("<EOH>"));
    assert_eq!(parse(&copied).records, d.records);

    // The last QSO of a file with no final newline still brings a separator with it.
    let source = parse("<CALL:5>W1ABC <EOR>\n<CALL:5>W2DEF <EOR>");
    let mut target = parse("<CALL:5>W3GHI <EOR>\n<CALL:5>W4JKL <EOR>\n");
    target.records.insert(1, source.records[1].clone());
    assert_eq!(text(&target), "<CALL:5>W3GHI <EOR>\n<CALL:5>W2DEF <EOR>\n<CALL:5>W4JKL <EOR>\n");
}

#[test]
fn pasted_prose_holds_no_records() {
    for text in ["just some text someone copied", "https://pota.app/#/park/US-1234", ""] {
        assert!(parse(text).records.is_empty());
    }
}

// Duplicates. Every row reported here is a row about to be deleted.

const DEFAULT: [&str; 4] = ["QSO_DATE", "CALL", "BAND", "MODE"];

#[test]
fn duplicates_keep_the_earliest() {
    let d = parse(
        "<CALL:5>W1ABC <BAND:3>20M <EOR>\n<CALL:5>K2XYZ <BAND:3>20M <EOR>\n\
         <CALL:5>w1abc <BAND:3>20m <EOR>\n<CALL:5>K2XYZ <BAND:3>20M <EOR>\n\
         <CALL:5>W1ABC <BAND:3>20M <EOR>\n",
    );
    let group = |original, duplicates: &[usize]| DuplicateGroup {
        original,
        duplicates: duplicates.to_vec(),
    };
    assert_eq!(d.duplicate_groups(&["CALL", "BAND"]), [group(0, &[2, 4]), group(1, &[3])]);

    let kept = d.records_without_rows(&d.duplicate_rows(&["CALL", "BAND"]));
    assert_eq!(calls(&kept), ["W1ABC", "K2XYZ"]);
    let after = Document { records: kept, ..d };
    assert!(after.duplicate_rows(&["CALL", "BAND"]).is_empty());
}

#[test]
fn a_difference_in_any_compared_field_is_a_different_contact() {
    let d = parse(
        "<CALL:5>W1ABC <QSO_DATE:8>20260209 <BAND:3>20M <MODE:3>FT8 <EOR>\n\
         <CALL:5>W1ABC <QSO_DATE:8>20260209 <BAND:3>40M <MODE:3>FT8 <EOR>\n\
         <CALL:5>W1ABC <QSO_DATE:8>20260210 <BAND:3>20M <MODE:3>FT8 <EOR>\n\
         <CALL:5>W1ABC <QSO_DATE:8>20260209 <BAND:3>20M <MODE:3>FT4 <EOR>\n",
    );
    assert!(d.duplicate_rows(&DEFAULT).is_empty());
    assert!(parse("").duplicate_rows(&DEFAULT).is_empty());
}

#[test]
fn comparing_blanks_and_nothing() {
    let d = parse("<CALL:5>W1ABC <EOR>\n<CALL:5>W1ABC <BAND:0> <EOR>\n<CALL:5>K2XYZ <EOR>\n");
    assert_eq!(d.duplicate_rows(&["CALL", "BAND"]), rows([1]), "absent equals empty");
    assert_eq!(d.duplicate_rows(&["NOTES"]), rows([1, 2]), "a field nobody has matches all");
    assert!(d.duplicate_groups(&[]).is_empty(), "no fields must not mean the whole log");
}

#[test]
fn the_two_encodings_of_an_accent_are_the_same_text() {
    let d = parse("<NAME:4>Jörg <EOR>\n<NAME:5>Jo\u{308}rg <EOR>\n<NAME:4>Jorg <EOR>\n");
    assert_eq!(d.duplicate_rows(&["NAME"]), rows([1]));
}

#[test]
fn a_separator_inside_a_value_cannot_fake_a_match() {
    let d = parse("<CALL:1>A <COMMENT:3>B|C <EOR>\n<CALL:3>A|B <COMMENT:1>C <EOR>\n");
    assert!(d.duplicate_rows(&["CALL", "COMMENT"]).is_empty());
}

// Find

fn found(d: &Document, text: &str) -> Vec<usize> {
    d.find(text).rows
}

#[test]
fn find_searches_values_in_every_column() {
    let d = parse(
        "<CALL:5>W1ABC <BAND:3>20M <COMMENT:5>first <EOR>\n<CALL:5>K2XYZ <BAND:3>40M <EOR>\n\
         <CALL:5>W3ABC <BAND:3>20M <EOR>\n<CALL:5>K4GHI <BAND:3>40M <EOR>\n",
    );
    assert_eq!(found(&d, "ABC"), [0, 2]);
    assert_eq!(found(&d, "40m"), [1, 3]);
    assert_eq!(found(&d, "first"), [0]);
    assert_eq!(found(&d, "XY"), [1]);
    for nothing in ["", "ZZZZ", "CALL", "\u{301}"] {
        assert!(found(&d, nothing).is_empty(), "{nothing:?}");
    }
}

#[test]
fn find_sees_through_accents_but_not_different_letters() {
    let d = parse("<CALL:5>DL1AB <COMMENT:14>Grüße aus Köln <EOR>\n<COMMENT:5>plain <EOR>\n");
    for query in ["grusse", "GRUSSE", "Grüße", "gruße", "russ", "koln"] {
        assert_eq!(found(&d, query), [0], "{query}");
    }
    for query in ["grasse", "kolner"] {
        assert!(found(&d, query).is_empty(), "{query}");
    }
    // The voicing mark makes a different letter, not an accented one.
    assert!(found(&parse("<NAME:1>が<EOR>"), "か").is_empty());
    assert!(found(&parse("<NAME:2>か\u{3099}<EOR>"), "か").is_empty());
    assert!(found(&parse("<NAME:1>ı<EOR>"), "i").is_empty());
}

#[test]
fn stepping_wraps_at_both_ends() {
    let m = FindMatches { rows: vec![1, 4, 7] };
    let next: Vec<_> = [None, Some(1), Some(2), Some(7), Some(9)].map(|r| m.next(r)).into();
    assert_eq!(next, [Some(1), Some(4), Some(4), Some(1), Some(1)]);
    let previous: Vec<_> = [None, Some(7), Some(5), Some(1), Some(0)].map(|r| m.previous(r)).into();
    assert_eq!(previous, [Some(7), Some(4), Some(4), Some(7), Some(7)]);
    assert_eq!([m.ordinal(1), m.ordinal(7), m.ordinal(5)], [Some(1), Some(3), None]);

    let one = FindMatches { rows: vec![2] };
    assert_eq!((one.next(Some(2)), one.previous(Some(2))), (Some(2), Some(2)));
    let none = FindMatches::default();
    assert_eq!((none.next(None), none.next(Some(3)), none.previous(Some(3))), (None, None, None));
}

// Replace

#[test]
fn replace_changes_what_find_showed_in_the_rows_asked_for() {
    let d = parse(
        "<CALL:5>W1ABC <MY_SIG_INFO:7>US-1234 <COMMENT:10>US-1234 ok <EOR>\n\
         <CALL:5>K2XYZ <MY_SIG_INFO:7>US-1234 <EOR>\n\
         <CALL:5>W3ABC <MY_SIG_INFO:7>US-9999 <EOR>\n",
    );
    assert_eq!(
        text_with(&d, d.records_replacing("us-1234", "US-56789", &rows([0]))),
        "<CALL:5>W1ABC <MY_SIG_INFO:8>US-56789 <COMMENT:11>US-56789 ok <EOR>\n\
         <CALL:5>K2XYZ <MY_SIG_INFO:7>US-1234 <EOR>\n\
         <CALL:5>W3ABC <MY_SIG_INFO:7>US-9999 <EOR>\n"
    );
    for (text, wanted) in [("", rows([0, 1])), ("ZZZ", rows([0, 1])), ("US", rows([7, 99]))] {
        assert_eq!(d.records_replacing(text, "X", &wanted), d.records);
    }
}

#[test]
fn replace_keeps_the_shape_of_what_it_touches() {
    for (source, find, with, expected) in [
        (
            "<call:005:S>W1ABC <qso_date:008:D>20260815 <EOR>\n",
            "W1ABC",
            "W1ABCD",
            "<call:6:S>W1ABCD <qso_date:008:D>20260815 <EOR>\n",
        ),
        // Names are never touched.
        (
            "<CALL:5>W1ABC <COMMENT:4>call <EOR>\n",
            "call",
            "QSO",
            "<CALL:5>W1ABC <COMMENT:3>QSO <EOR>\n",
        ),
        // Emptied means removed, as clearing the cell does; an untouched `:0` stays.
        (
            "<CALL:5>W1ABC <MODE:3>FT8 <COMMENT:0> <EOR>\n",
            "ft8",
            "",
            "<CALL:5>W1ABC <COMMENT:0> <EOR>\n",
        ),
        ("<A:4>aaaa <EOR>\n", "aa", "a", "<A:2>aa <EOR>\n"),
        // A free-standing accent goes with its letter, and `ß` is replaced whole.
        ("<A:6>cafe\u{301}s <EOR>\n", "e", "X", "<A:5>cafXs <EOR>\n"),
        ("<A:5>Straß <EOR>\n", "ss", "SS", "<A:6>StraSS <EOR>\n"),
        ("<A:5>Straß <EOR>\n", "s", "z", "<A:5>ztraß <EOR>\n"),
    ] {
        let d = parse(source);
        assert_eq!(text_with(&d, d.records_replacing(find, with, &rows([0]))), expected);
    }
}
