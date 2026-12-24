//! What the parser understood. The round trip alone would pass a parser that treated the
//! file as one opaque blob.

mod common;
use adifmagic_core::adif::{self, Document, Record, WARNING_LIMIT, WarningKind as W};
use common::*;
use std::time::Instant;

fn kinds(document: &Document) -> Vec<W> {
    document.warnings.iter().map(|w| w.kind.clone()).collect()
}

fn spellings(record: &Record) -> Vec<&str> {
    record.fields.iter().map(|f| f.spelling.as_str()).collect()
}

// Structure

#[test]
fn header_is_kept_verbatim() {
    let d = parse("Some comment\n<ADIF_VER:5>3.1.6\n<EOH>\n<CALL:5>W1ABC<EOR>\n");
    assert_eq!(d.header.as_deref(), Some("Some comment\n<ADIF_VER:5>3.1.6\n<EOH>\n"));
    assert_eq!(d.records.len(), 1);
}

#[test]
fn a_headerless_file_does_not_gain_a_header() {
    let d = parse_fixture("no-header.adi");
    assert_eq!(d.header, None);
    assert_eq!(d.records.len(), 2);
    assert!(!text(&d).to_uppercase().contains("<EOH>"));
}

#[test]
fn a_file_opening_with_eoh_has_an_empty_header() {
    let d = parse_fixture("bare-eor.adi");
    assert_eq!(d.header.as_deref(), Some("<EOH>\n"));
    let counts: Vec<usize> = d.records.iter().map(|r| r.fields.len()).collect();
    assert_eq!(counts, [0, 1, 0]);
}

#[test]
fn an_empty_file_is_an_empty_document() {
    assert_eq!(parse(""), Document::default());
}

// Fields

#[test]
fn casing_is_preserved_and_lookup_ignores_it() {
    let d = parse_fixture("mixed-case.adi");
    let first = &d.records[0];
    assert_eq!(spellings(first)[..2], ["call", "QSL_RCVD"]);
    assert_eq!(first.fields[0].name(), "CALL");
    for name in ["call", "CALL", "Call"] {
        assert_eq!(first.get(name), Some("W1ABC"));
    }
    assert_eq!(d.records[1].fields[0].spelling, "Call");
    assert_eq!(d.column_names(), ["CALL", "QSL_RCVD", "MODE"]);
}

#[test]
fn a_zero_length_field_is_present_and_blank() {
    let d = parse_fixture("zero-length-field.adi");
    let r = &d.records[0];
    assert_eq!(r.get("COMMENT"), Some(""));
    assert!(r.has_field("COMMENT") && r.is_blank("COMMENT"));
    assert_eq!(r.get("NOTES"), None);
    assert!(!r.has_field("NOTES") && r.is_blank("NOTES"));
}

#[test]
fn type_indicators_survive() {
    let d = parse_fixture("type-indicators.adi");
    let r = &d.records[0];
    let types: Vec<_> = r.fields[..3].iter().map(|f| f.type_indicator()).collect();
    assert_eq!(types, [Some('S'), Some('D'), Some('N')]);
    assert_eq!(r.get("QSO_DATE"), Some("20260101"));
}

#[test]
fn values_may_hold_brackets_and_newlines() {
    let d = parse_fixture("angle-bracket-in-value.adi");
    assert_eq!(d.records[0].get("COMMENT"), Some("rig <3 antenna"));
    assert_eq!(d.records[0].get("MODE"), Some("FT8"));

    let d = parse_fixture("newline-in-value.adi");
    assert_eq!(d.records[0].get("NOTES"), Some("line one\nline two\nend"));
    assert_eq!(d.records[0].get("MODE"), Some("FT8"));
}

#[test]
fn unknown_app_and_userdef_fields_are_kept() {
    let d = parse_fixture("userdef-and-app.adi");
    let r = &d.records[0];
    assert_eq!(r.get("APP_UNKNOWN_THING"), Some("hello"));
    assert_eq!(r.get("SWEATERSIZE"), Some("M"));
    assert_eq!(r.get("NOT_A_REAL_FIELD"), Some("xyz"));

    let header = d.header_fields();
    let userdefs: Vec<_> = header.iter().filter(|f| f.name().starts_with("USERDEF")).collect();
    assert_eq!(userdefs.len(), 2);
    assert_eq!(userdefs[0].value, "SweaterSize,{S,M,L}");
}

#[test]
fn an_odd_field_name_with_an_honest_length_is_still_a_field() {
    let d = parse("<EOH>\n<MY-FIELD:3>abc<CALL:5>W1ABC<EOR>\n");
    assert_eq!(spellings(&d.records[0]), ["MY-FIELD", "CALL"]);
    assert!(d.warnings.is_empty());
}

// Columns

#[test]
fn columns_are_merged_from_every_record() {
    let d = parse_fixture("sparse-fields.adi");
    assert_eq!(d.column_names(), ["CALL", "RST_SENT", "GRIDSQUARE", "MODE"]);
    assert_eq!(d.records[1].get("RST_SENT"), None);
}

#[test]
fn records_keep_their_own_field_order() {
    let d = parse_fixture("varying-field-order.adi");
    assert_eq!(names(&d.records[0]), ["CALL", "MODE", "BAND"]);
    assert_eq!(names(&d.records[1]), ["BAND", "CALL", "MODE"]);
    assert_eq!(names(&d.records[2]), ["MODE", "BAND", "CALL"]);
}

// Recovery

#[test]
fn wrong_lengths_recover_the_whole_value_and_nothing_more() {
    let d = parse_fixture("bad-length-short.adi");
    assert_eq!(d.records[0].get("CALL"), Some("W1ABC"));
    assert_eq!(d.records[0].get("MODE"), Some("FT8"));
    let field = "CALL".to_string();
    assert_eq!(kinds(&d), [W::LengthMismatch { field, declared: 3, recovered: 5 }]);

    // Resynchronizing from the end of the declared length would eat MODE entirely.
    let d = parse_fixture("bad-length-long.adi");
    assert_eq!(d.records[0].get("CALL"), Some("W1ABC"));
    assert_eq!(d.records[0].get("MODE"), Some("FT8"));
    assert_eq!(d.records[0].fields.len(), 2);
}

#[test]
fn a_byte_counted_length_is_recognised() {
    let d = parse_fixture("length-as-bytes.adi");
    assert_eq!(d.records[0].get("COMMENT"), Some("Grüße"));
    assert_eq!(d.records[0].get("MODE"), Some("FT8"));
    assert!(matches!(kinds(&d)[..], [W::LengthInterpretedAsBytes { .. }]));
}

#[test]
fn stray_text_between_fields_is_not_part_of_the_value() {
    let d = parse_fixture("text-between-fields.adi");
    assert_eq!(d.records[0].get("CALL"), Some("W1ABC"));
    assert_eq!(d.records[0].get("MODE"), Some("FT8"));
}

#[test]
fn a_separator_between_fields_is_not_part_of_the_value() {
    let d = parse_fixture("separator-between-fields.adi");
    assert_eq!(d.records.len(), 1);
    let r = &d.records[0];
    assert_eq!(
        [r.get("CALL"), r.get("GRIDSQUARE"), r.get("MODE")],
        [Some("W1ABC"), Some("DN70"), Some("FT8")]
    );
    let lengths: Vec<_> = r.fields.iter().map(|f| f.length_spelling.as_deref()).collect();
    assert_eq!(lengths, [Some("5"), Some("4"), Some("3")]);
    let comma = || W::UnexpectedTextBetweenFields { text: ",".into() };
    assert_eq!(kinds(&d), [comma(), comma()]);
}

#[test]
fn a_truncated_final_record_is_kept() {
    let d = parse_fixture("truncated.adi");
    assert_eq!(d.records.len(), 2);
    assert_eq!(d.records[1].get("CALL"), Some("W2DEF"));
    assert!(d.records[1].is_truncated);
}

#[test]
fn a_file_ending_mid_tag_does_not_invent_a_terminator() {
    let again = adif::parse(&adif::write(&parse_fixture("truncated-tag.adi"))).unwrap();
    assert!(again.records.iter().all(|r| r.terminator_spelling.to_uppercase() == "EOR"));
}

#[test]
fn a_file_cut_off_inside_its_last_eor_is_completed_not_doubled() {
    let d = parse_fixture("truncated-terminator.adi");
    assert_eq!(d.records.len(), 1);
    assert_eq!(d.records[0].get("CALL"), Some("W1ABC"));
    assert!(!d.records[0].is_truncated);
    assert!(kinds(&d).iter().any(|k| matches!(k, W::TruncatedTag { .. })));
    assert!(text(&d).ends_with("<CALL:5>W1ABC<EOR>"));

    // Opening what was written finds nothing left to complain about.
    let again = parse(&text(&d));
    assert!(again.warnings.is_empty());
    assert_eq!(again.records.len(), 1);
}

#[test]
fn a_length_that_is_not_a_number_keeps_the_field() {
    let d = parse_fixture("unparseable-length.adi");
    assert_eq!(d.records.len(), 1);
    assert_eq!(spellings(&d.records[0]), ["CALL", "MODE"]);
    assert_eq!(d.records[0].get("CALL"), Some("W1ABC"));
    let (field, declared) = ("CALL".into(), "x".into());
    assert_eq!(kinds(&d), [W::UnparseableLength { field, declared, recovered: 5 }]);
}

/// The Swift core lost this field: to Swift, a colon and an accent are one character.
#[test]
fn an_accent_after_the_colon_does_not_hide_the_field() {
    let d = parse("<CALL:\u{301}5>W1ABC <EOR>\n");
    assert_eq!(calls(&d.records), ["W1ABC"]);
}

/// A byte count that only fits by running to the end of a cut-off file is not trusted.
#[test]
fn a_length_overrunning_a_cut_off_file_does_not_take_the_whitespace_too() {
    let d = parse("<NAME:8>Grüße\n");
    assert_eq!(d.records[0].get("NAME"), Some("Grüße"));
    assert!(matches!(kinds(&d)[0], W::LengthMismatch { declared: 8, recovered: 5, .. }));
}

#[test]
fn an_enormous_length_recovers_instead_of_overflowing() {
    let d = parse_fixture("huge-length.adi");
    assert_eq!(d.records.len(), 2);
    assert_eq!(d.records[1].get("CALL"), Some("W2DEF"));
    assert_eq!(d.records[1].get("MODE"), Some("FT8"));
    let (field, declared) = ("CALL".into(), i64::MAX as usize);
    assert_eq!(kinds(&d), [W::LengthMismatch { field, declared, recovered: 5 }]);

    let d = parse(&format!("<PROGRAMID:{}>x<EOH>\n<CALL:5>W1ABC<EOR>\n", i64::MAX));
    assert_eq!(calls(&d.records), ["W1ABC"]);
}

#[test]
fn a_stray_bracket_does_not_rename_the_next_field() {
    let d = parse_fixture("stray-bracket.adi");
    assert_eq!(spellings(&d.records[0]), ["CALL", "MODE"]);
    assert_eq!(d.records[0].get("MODE"), Some("FT8"));
    assert_eq!(kinds(&d), [W::Resynchronized { skipped: 1 }]);
}

#[test]
fn a_tag_another_tag_interrupts_is_not_a_field() {
    let source = "<EOH>\n<X:3<MODE:3>FT8<EOR>\n";
    let d = parse(source);
    assert_eq!(spellings(&d.records[0]), ["MODE"]);
    assert_eq!(kinds(&d), [W::Resynchronized { skipped: 4 }]);
    assert_eq!(text(&d), source);
}

#[test]
fn a_stray_tag_does_not_end_the_record() {
    let d = parse_fixture("tag-inside-value.adi");
    assert_eq!(calls(&d.records), ["W1ABC"]);
    assert!(kinds(&d).contains(&W::UnexpectedTextBetweenFields { text: "<b>".into() }));
}

#[test]
fn an_html_error_page_invents_no_columns() {
    let d = parse_fixture("html-error-page.adi");
    assert!(d.column_names().is_empty());
    assert!(!d.warnings.is_empty());
}

#[test]
fn resynchronizing_reports_all_it_skipped() {
    let source = "Test header\n<EOH>\n<a href=\"http://x/y\">W1ABC<CALL:5>K2XYZ<EOR>\n";
    let d = parse(source);
    assert_eq!(calls(&d.records), ["K2XYZ"]);
    assert_eq!(kinds(&d), [W::Resynchronized { skipped: 26 }]);
    assert_eq!(text(&d), source);
}

#[test]
fn a_repeated_field_says_so() {
    let d = parse_fixture("duplicate-field.adi");
    assert_eq!(d.records[0].fields.len(), 2);
    assert_eq!(d.records[0].get("CALL"), Some("W1ABC"));
    assert_eq!(kinds(&d), [W::DuplicateFieldInRecord { field: "CALL".into() }]);
}

#[test]
fn warnings_are_capped_but_counted() {
    let html: String = (0..5000).map(|i| format!("<p>line {i}</p>\n")).collect();
    let d = parse(&html);
    assert_eq!(d.warnings.len(), WARNING_LIMIT);
    assert!(d.warnings.len() + d.suppressed_warnings > 5000);
    assert_eq!(text(&d), html);
}

/// Each of these was, or could be, quadratic. Four times the input must cost nowhere near
/// sixteen times as long; the ceiling is loose so a busy runner cannot fail it.
#[test]
fn recovery_is_linear() {
    for unit in ["<>", "<A:99999999>x", "<a b>", "<CALL:x>y"] {
        let seconds = |count: usize| {
            let source =
                format!("<EOH>\n{}<CALL:5>W1ABC<EOR>\n", format!("{unit}<EOR>").repeat(count));
            let start = Instant::now();
            parse(&source);
            start.elapsed().as_secs_f64()
        };
        seconds(1000);
        let (small, large) = (seconds(5000), seconds(20_000));
        assert!(large < f64::max(small * 8.0, 0.5), "{unit}: {small}s then {large}s");
    }
}

// Spelling and length

#[test]
fn odd_spellings_of_length_and_type_survive() {
    let bytes = fixture("odd-tag-spellings.adi");
    let d = adif::parse(&bytes).unwrap();
    assert!(d.warnings.is_empty());
    assert_eq!(adif::write(&d), bytes);

    let fields = &d.records[0].fields;
    let lengths: Vec<_> = fields.iter().map(|f| f.length_spelling.as_deref().unwrap()).collect();
    assert_eq!(lengths, ["005", "8", "3", "3", "+3"]);
    let types: Vec<_> = fields.iter().map(|f| f.type_spelling.as_deref()).collect();
    assert_eq!(types, [None, Some("DATE"), Some("S:X"), Some(""), None]);
    let indicators: Vec<_> = fields.iter().map(|f| f.type_indicator()).collect();
    assert_eq!(indicators, [None, Some('D'), Some('S'), None, None]);
}

#[test]
fn an_edited_cell_gets_a_fresh_length() {
    let mut d = parse("<EOH>\n<CALL:005>W1ABC<EOR>\n");
    set(&mut d, 0, "CALL", "W1ABCD");
    assert_eq!(text(&d), "<EOH>\n<CALL:6>W1ABCD<EOR>\n");
}

// Offsets name a byte of the file, not a character and not a byte of what is left of it.

#[test]
fn offsets_count_bytes_from_the_start_of_the_file() {
    let offset = |d: Document| d.warnings[0].byte_offset;
    assert_eq!(offset(parse_fixture("length-as-bytes.adi")), 30);
    assert_eq!(offset(parse("<EOH>\n<COMMENT:5>Grüße <CALL:3>W1ABC<EOR>\n")), 33);
    assert_eq!(offset(parse("\u{FEFF}Test header\n<EOH>\n<CALL:3>W1ABC<EOR>\n")), 29);
    assert_eq!(offset(parse("some preamble text 12345\n<CALL:3>W1ABC<EOR>\n")), 33);
}

// Encoding

#[test]
fn illegal_utf8_is_located_exactly() {
    let offset = |bytes: &[u8]| adif::parse(bytes).err().map(|e| e.byte_offset);
    assert_eq!(offset(b"<EOH>\n\xFF"), Some(6));
    assert_eq!(offset(&[0x41, 0xC0, 0x80]), Some(1), "overlong");
    assert_eq!(offset(&[0x41, 0xED, 0xA0, 0x80]), Some(1), "surrogate");
    assert_eq!(offset(&[0x41, 0xC3, 0xA9]), None);
}

#[test]
fn a_bom_is_preserved() {
    let d = parse_fixture("bom.adi");
    assert!(d.byte_order_mark);
    assert_eq!(adif::write(&d)[..3], [0xEF, 0xBB, 0xBF]);
}

// The real thing

#[test]
fn the_ft8cn_log_parses_exactly() {
    let d = parse_fixture("FT8CN6469053684847039306.txt");
    assert_eq!(d.records.len(), 66);
    assert_eq!(d.header.as_deref(), Some("FT8CN ADIF Export<eoh>\n"));
    assert!(d.warnings.is_empty());
    assert_eq!(d.suppressed_warnings, 0);
    assert!(d.records.iter().all(|r| r.fields.len() == 16 && !r.has_field("MY_SIG_INFO")));

    let first = &d.records[0];
    assert_eq!(first.get("CALL"), Some("W9AV"));
    assert_eq!(first.get("STATION_CALLSIGN"), Some("WW8L"));
    assert_eq!(first.get("QSO_DATE"), Some("20260209"));
    assert_eq!(first.get("COMMENT"), Some("Distance: 1361 km, QSO by FT8CN"));
    assert_eq!(spellings(first)[..2], ["call", "QSL_RCVD"]);
    assert!(first.fields.iter().all(|f| f.trailing_text == " "));
    assert_eq!(first.terminator_spelling, "eor");

    let mut stamped = first.clone();
    stamped.append_field("MY_SIG_INFO", "US-1234");
    let written = text(&Document { records: vec![stamped], ..Document::default() });
    assert!(written.contains("<MY_SIG_INFO:7>US-1234 <eor>"));
}
