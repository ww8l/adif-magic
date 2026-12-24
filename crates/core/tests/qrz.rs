//! The QRZ lookup, on scripted answers. Nothing here opens a connection; this crate has
//! no way to.

mod common;
use adifmagic_core::qrz::*;
use common::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// Answers from a script; the last answer repeats. Records what would have been sent.
struct Script {
    answers: Vec<Result<String, Error>>,
    urls: RefCell<Vec<String>>,
}

impl Script {
    fn new(answers: impl IntoIterator<Item = Result<String, Error>>) -> Self {
        Script { answers: answers.into_iter().collect(), urls: RefCell::default() }
    }

    fn requests(&self) -> usize {
        self.urls.borrow().len()
    }
}

impl Transport for &Script {
    fn get(&self, url: &str) -> Result<Vec<u8>, Error> {
        let index = self.requests().min(self.answers.len() - 1);
        self.urls.borrow_mut().push(url.into());
        self.answers[index].clone().map(String::into_bytes)
    }
}

const KEY: &str = "3bd4a1e6f8c0d2b5a7e9f1c3d5b7a9e1"; // invented, not captured

fn document(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n\
         <QRZDatabase version=\"1.34\" xmlns=\"http://xmldata.qrz.com\">\n{body}\n</QRZDatabase>\n"
    )
}

fn signed_in(key: &str) -> Result<String, Error> {
    Ok(document(&format!("<Session><Key>{key}</Key><Count>127</Count></Session>")))
}

fn refused(message: &str) -> Result<String, Error> {
    Ok(document(&format!("<Session><Error>{message}</Error></Session>")))
}

fn station_with_key(call: &str, key: &str) -> Result<String, Error> {
    Ok(document(&format!(
        "<Callsign><call>{call}</call><fname>John Q</fname><name>Public</name>\
         <name_fmt>John Q Public</name_fmt><addr1>123 Main Street</addr1>\
         <addr2>Springfield</addr2><state>MA</state><country>United States</country>\
         <land>United States</land><county>Hampden</county><grid>FN32aa</grid>\
         <dxcc>291</dxcc><cqzone>5</cqzone><ituzone>8</ituzone><class>E</class></Callsign>\
         <Session><Key>{key}</Key></Session>"
    )))
}

fn station(call: &str) -> Result<String, Error> {
    station_with_key(call, KEY)
}

fn sparse() -> String {
    document(
        "<Callsign><call>K2XYZ</call><fname></fname><name>Springfield Radio Club</name>\
         <addr2>   </addr2><dxcc>291</dxcc></Callsign><Session><Key>k</Key></Session>",
    )
}

fn credentials(username: &str, password: &str) -> Credentials {
    Credentials { username: username.into(), password: password.into() }
}

fn session(script: &Script) -> Session<&Script> {
    Session::new(credentials("ww8l", "hunter2"), script)
}

fn record(elements: &[(&str, &str)]) -> Callsign {
    let elements = elements.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Callsign { elements }
}

fn w1abc() -> Callsign {
    parse_response(station("W1ABC").unwrap().as_bytes()).unwrap().callsign.unwrap()
}

// Reading responses

#[test]
fn responses_are_read() {
    let r = parse_response(signed_in("abc123").unwrap().as_bytes()).unwrap();
    assert_eq!((r.session_key.as_deref(), r.error, r.callsign), (Some("abc123"), None, None));

    let r = parse_response(refused("Username/password incorrect").unwrap().as_bytes()).unwrap();
    assert_eq!(r.error.as_deref(), Some("Username/password incorrect"));
    assert_eq!(r.session_key, None);

    let r = parse_response(station("W1ABC").unwrap().as_bytes()).unwrap();
    assert_eq!(r.session_key.as_deref(), Some(KEY));
    let found = r.callsign.unwrap();
    assert_eq!([found.get("call"), found.get("GRID")], [Some("W1ABC"), Some("FN32aa")]);
    assert_eq!(found.get("class"), Some("E"), "elements we have no use for are kept");

    let r = parse_response(b"<QRZDatabase><SESSION><KEY>k</KEY></SESSION></QRZDatabase>").unwrap();
    assert_eq!(r.session_key.as_deref(), Some("k"), "whatever the case");

    let r = parse_response(
        b"<QRZDatabase><Callsign><name>Smith &amp; <![CDATA[Sons]]></name></Callsign></QRZDatabase>",
    );
    assert_eq!(r.unwrap().callsign.unwrap().get("name"), Some("Smith & Sons"));

    let found = parse_response(sparse().as_bytes()).unwrap().callsign.unwrap();
    assert_eq!([found.get("fname"), found.get("addr2")], [None, None], "blank is absent");
}

#[test]
fn anything_that_is_not_qrz_is_refused() {
    let whole = station("W1ABC").unwrap();
    for body in [
        "",
        &whole[..180],
        "<html><body>403 Forbidden</body></html>",
        "<!DOCTYPE html><html><p>Log in to the hotel wifi",
        "<rss><channel><title>x</title></channel></rss>",
    ] {
        let result = parse_response(body.as_bytes());
        assert!(matches!(result, Err(Error::MalformedResponse(_))), "{body:?}");
    }
    assert!(parse_response(b"<QRZDatabase>\xFF</QRZDatabase>").is_err());
}

// Mapping to ADIF

#[test]
fn a_full_record_maps_to_the_documented_fields() {
    let expected = [
        ("NAME", "John Q Public"),
        ("QTH", "Springfield"),
        ("STATE", "MA"),
        ("CNTY", "MA,Hampden"),
        ("GRIDSQUARE", "FN32aa"),
        ("COUNTRY", "United States"),
        ("DXCC", "291"),
        ("CQZ", "5"),
        ("ITUZ", "8"),
    ];
    // Exactly these: the street address is in the record and must never be offered.
    assert_eq!(mapped_values(&w1abc()), expected.map(|(k, v)| (k, v.to_string())));
    assert_eq!(w1abc().get("addr1"), Some("123 Main Street"));
}

#[test]
fn partial_records_map_sensibly() {
    let name = |elements: &[(&str, &str)]| record(elements).full_name();
    assert_eq!(name(&[("fname", "Jane"), ("name", "Doe")]).as_deref(), Some("Jane Doe"));
    assert_eq!(name(&[("name", "Radio Club")]).as_deref(), Some("Radio Club"));
    assert_eq!(name(&[("fname", "Jane")]).as_deref(), Some("Jane"));
    assert_eq!(name(&[]), None);
    assert_eq!(record(&[("county", "Hampden")]).county(), None, "ADIF wants a state too");
    let abroad = record(&[("land", "United States"), ("country", "Germany")]);
    assert_eq!(abroad.country(), Some("United States"));
    assert_eq!(record(&[("country", "Germany")]).country(), Some("Germany"));
}

// The session

#[test]
fn one_sign_in_serves_many_lookups_and_refreshed_keys_are_adopted() {
    let script =
        Script::new([signed_in("first"), station_with_key("W1ABC", "second"), station("K2XYZ")]);
    let mut s = session(&script);
    assert_eq!(s.lookup(" W1ABC ").unwrap().get("call"), Some("W1ABC"));
    s.lookup("K2XYZ").unwrap();
    assert_eq!(
        *script.urls.borrow(),
        [
            "https://xmldata.qrz.com/xml/current/?agent=ADIFMagic1.0;password=hunter2;username=ww8l",
            "https://xmldata.qrz.com/xml/current/?callsign=W1ABC;s=first",
            "https://xmldata.qrz.com/xml/current/?callsign=K2XYZ;s=second",
        ]
    );
}

#[test]
fn an_expired_session_is_renewed_exactly_once() {
    let script = Script::new([
        signed_in("stale"),
        refused("Invalid session key"),
        signed_in("fresh"),
        station("W1ABC"),
    ]);
    assert!(session(&script).lookup("W1ABC").is_ok());
    assert_eq!(script.requests(), 4);

    let script = Script::new([refused("Session Timeout")]);
    let error = session(&script).lookup("W1ABC").unwrap_err();
    assert_eq!(error, Error::SessionExpired("Session Timeout".into()));
    assert_eq!(script.requests(), 2);

    // The same when signing in works and the lookup itself never does.
    let stale = || refused("Session Timeout");
    let script = Script::new([signed_in("a"), stale(), signed_in("b"), stale(), signed_in("c")]);
    assert!(session(&script).lookup("W1ABC").is_err());
    assert_eq!(script.requests(), 4);
}

#[test]
fn signing_out_forgets_the_key() {
    let script = Script::new([signed_in("a"), station("W1ABC"), signed_in("b"), station("W1ABC")]);
    let mut s = session(&script);
    s.lookup("W1ABC").unwrap();
    s.sign_out();
    s.lookup("W1ABC").unwrap();
    assert_eq!(script.requests(), 4);
}

#[test]
fn failures_are_told_apart() {
    type Case = (&'static str, fn(String) -> Error);
    let cases: [Case; 9] = [
        ("Username/password incorrect", Error::BadCredentials),
        ("A subscription is required to access this data", Error::SubscriptionRequired),
        ("Session Timeout", Error::SessionExpired),
        ("Excessive queries in a 24 hour period", Error::RateLimited),
        ("You have exceeded the maximum number of queries", Error::RateLimited),
        ("Rate limit reached, try again later", Error::RateLimited),
        ("Too many requests", Error::RateLimited),
        ("Daily limit reached", Error::RateLimited),
        ("Cannot connect to the database", Error::ServiceError),
    ];
    for (message, kind) in cases {
        assert_eq!(classify(message, Some("W1ABC")), kind(message.into()));
    }
    let missing = classify("Not found: ZZ9ZZZ", Some("ZZ9ZZZ"));
    assert_eq!(missing, Error::CallsignNotFound("ZZ9ZZZ".into()));

    let one = String::new;
    for error in [
        Error::CallsignNotFound(one()),
        Error::ServiceError(one()),
        Error::MalformedResponse(one()),
    ] {
        assert!(!error.stops_batch());
    }
    for error in [
        Error::NotConfigured,
        Error::BadCredentials(one()),
        Error::SubscriptionRequired(one()),
        Error::SessionExpired(one()),
        Error::RateLimited(one()),
        Error::TransportFailure(one()),
    ] {
        assert!(error.stops_batch());
    }
}

#[test]
fn a_bad_password_is_sent_once() {
    let script = Script::new([refused("Username/password incorrect")]);
    let error = session(&script).lookup("W1ABC").unwrap_err();
    assert!(matches!(error, Error::BadCredentials(_)));
    assert_eq!(script.requests(), 1);
}

#[test]
fn an_answer_with_no_record_and_no_reason_is_an_error() {
    let script = Script::new([signed_in("k"), signed_in("k")]);
    assert!(matches!(session(&script).lookup("W1ABC"), Err(Error::ServiceError(_))));
}

#[test]
fn nothing_is_sent_without_something_worth_sending() {
    let script = Script::new([signed_in("k")]);
    for (username, password) in [("", ""), ("   ", "x"), ("ww8l", "")] {
        let mut s = Session::new(credentials(username, password), &script);
        assert_eq!(s.lookup("W1ABC"), Err(Error::NotConfigured));
    }
    let blank = session(&script).lookup("   ");
    assert_eq!(blank, Err(Error::CallsignNotFound("(blank)".into())));
    assert_eq!(script.requests(), 0);
}

#[test]
fn awkward_passwords_survive_the_trip() {
    let query = |value| request_url(&[("password", value)]).split_once('?').unwrap().1.to_string();
    assert_eq!(query("a;b&c=d e+f"), "password=a%3Bb%26c%3Dd%20e%2Bf");
    assert_eq!(query("påssword"), "password=p%C3%A5ssword");
}

#[test]
fn secrets_are_never_printed() {
    let printed = format!("{:?}", credentials("ww8l", "hunter2"));
    assert!(printed.contains("ww8l") && !printed.contains("hunter2"));

    let response = parse_response(signed_in(KEY).unwrap().as_bytes()).unwrap();
    assert!(!format!("{response:?}").contains(KEY));

    let script = Script::new([Err(Error::TransportFailure("could not connect".into()))]);
    let error = session(&script).lookup("W1ABC").unwrap_err();
    assert!(!format!("{error} {error:?}").contains("hunter2"));
}

// Batches

fn run(calls: &[&str], script: &Script) -> BatchResult {
    let calls: Vec<String> = calls.iter().map(|c| c.to_string()).collect();
    look_up_all(&calls, &mut session(script), Duration::ZERO, || false, |_, _| {})
}

#[test]
fn a_batch_collects_answers_and_carries_on_past_a_missing_callsign() {
    let script = Script::new([signed_in("k"), refused("Not found: ZZ9ZZZ"), station("W1ABC")]);
    let mut progress = Vec::new();
    let result = look_up_all(
        &["ZZ9ZZZ".into(), "W1ABC".into()],
        &mut session(&script),
        Duration::ZERO,
        || false,
        |done, total| progress.push((done, total)),
    );
    assert_eq!(result.found.keys().collect::<Vec<_>>(), ["W1ABC"]);
    assert_eq!(result.failures, [("ZZ9ZZZ".into(), Error::CallsignNotFound("ZZ9ZZZ".into()))]);
    assert_eq!((result.stopped_early, result.was_cancelled), (None, false));
    assert!(result.not_attempted.is_empty());
    assert_eq!(progress, [(1, 2), (2, 2)]);
}

#[test]
fn a_failure_that_would_repeat_stops_the_batch_and_keeps_what_was_found() {
    let offline = Error::TransportFailure("offline".into());
    let limited = "Excessive queries in a 24 hour period";
    for (answer, expected) in
        [(Err(offline.clone()), offline), (refused(limited), Error::RateLimited(limited.into()))]
    {
        let script = Script::new([signed_in("k"), station("W1ABC"), answer]);
        let result = run(&["W1ABC", "K2XYZ", "N3DEF"], &script);
        assert!(result.found.contains_key("W1ABC"));
        assert_eq!(result.stopped_early, Some(expected));
        assert_eq!(result.not_attempted, ["K2XYZ", "N3DEF"]);
        assert_eq!(script.requests(), 3);
    }
    let script = Script::new([refused("Username/password incorrect")]);
    assert_eq!(run(&["W1ABC", "K2XYZ"], &script).not_attempted, ["W1ABC", "K2XYZ"]);
    assert_eq!(script.requests(), 1);
}

#[test]
fn an_empty_batch_sends_nothing() {
    let script = Script::new([signed_in("k")]);
    assert_eq!(run(&[], &script), BatchResult::default());
    assert_eq!(script.requests(), 0);
}

/// Cancels on a given request and then fails it, as a real client does.
struct Cancelling<'a> {
    calls: Cell<usize>,
    cancelled: &'a Cell<bool>,
    fail: bool,
}

impl Transport for Cancelling<'_> {
    fn get(&self, _: &str) -> Result<Vec<u8>, Error> {
        self.calls.set(self.calls.get() + 1);
        if self.calls.get() == if self.fail { 3 } else { 2 } {
            self.cancelled.set(true);
            if self.fail {
                return Err(Error::TransportFailure("cancelled".into()));
            }
        }
        station("W1ABC").map(String::into_bytes)
    }
}

#[test]
fn cancelling_is_reported_as_cancelling_whenever_it_lands() {
    // Mid-request, where it looks like the network failing, and between requests.
    for fail in [true, false] {
        let cancelled = Cell::new(false);
        let transport = Cancelling { calls: Cell::new(0), cancelled: &cancelled, fail };
        let result = look_up_all(
            &["W1ABC".into(), "K2XYZ".into(), "N3DEF".into()],
            &mut Session::new(credentials("ww8l", "secret"), transport),
            Duration::ZERO,
            || cancelled.get(),
            |_, _| {},
        );
        assert!(result.was_cancelled);
        assert_eq!(result.stopped_early, None);
        assert!(result.found.contains_key("W1ABC"));
        assert_eq!(result.not_attempted, ["K2XYZ", "N3DEF"]);
    }
}

// Proposals: §6.3, the rule that matters

fn results() -> HashMap<String, Callsign> {
    HashMap::from([("W1ABC".into(), w1abc())])
}

#[test]
fn callsigns_are_asked_for_once_from_the_rows_selected() {
    let d = parse(
        "<CALL:5>W1ABC <EOR>\n<CALL:5>K2XYZ <EOR>\n<CALL:6> w1abc <EOR>\n<CALL:0> <EOR>\n\
         <BAND:3>20M <EOR>\n<CALL:5>N3DEF <EOR>\n",
    );
    assert_eq!(callsigns(&d, &rows([0, 1, 2, 3, 4, 99])), ["W1ABC", "K2XYZ"]);
    assert_eq!(callsigns(&d, &rows([1, 5])), ["K2XYZ", "N3DEF"]);
}

#[test]
fn a_value_already_there_is_never_proposed_over() {
    let d = parse(
        "<CALL:5>W1ABC <NAME:4>Jack <STATE:1>  <QTH:1>\n<CNTY:0> <EOR>\n<CALL:6>ZZ9ZZZ <EOR>\n\
         <CALL:5>w1abc <EOR>\n",
    );
    let fills = proposed_fills(&d, &rows([0, 1, 2, 9]), &results(), None);
    let fields = |row| -> Vec<&str> {
        fills.iter().filter(|f| f.row == row).map(|f| f.field.as_str()).collect()
    };
    // A corrected name, a single space and a newline are all values. `CNTY:0` is blank.
    assert_eq!(fields(0), ["CNTY", "GRIDSQUARE", "COUNTRY", "DXCC", "CQZ", "ITUZ"]);
    assert!(fields(1).is_empty(), "QRZ had nothing for this one");
    assert_eq!(fields(2), FIELDS, "every row with that station, in listing order");
}

#[test]
fn the_field_list_narrows_proposals() {
    let d = parse("<CALL:5>W1ABC <EOR>\n");
    let count = |fields: &[&str]| proposed_fills(&d, &rows([0]), &results(), Some(fields)).len();
    assert_eq!([count(&["GRIDSQUARE", "STATE"]), count(&[])], [2, 0]);
}

#[test]
fn fills_land_as_if_typed() {
    let source = "<call:5>K2XYZ <name:4>Kate <band:3>20M <comment:0> <eor>\n\
                  <call:5>W1ABC <band:3>20M <eor>\n";
    let d = parse(source);
    let fills = proposed_fills(&d, &rows([1]), &results(), Some(&["NAME", "GRIDSQUARE"]));
    assert_eq!(
        text_with(&d, records_applying(&d, &fills)),
        "<call:5>K2XYZ <name:4>Kate <band:3>20M <comment:0> <eor>\n\
         <call:5>W1ABC <name:13>John Q Public <band:3>20M <GRIDSQUARE:6>FN32aa <eor>\n"
    );
    assert_eq!(records_applying(&d, &[]), d.records);
    let stale = ProposedFill { row: 7, field: "NAME".into(), value: "Nobody".into() };
    assert_eq!(records_applying(&d, &[stale]), d.records);
}

// §6.5, as a test and not only a comment

fn rust_sources(folder: &Path, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
        if entry.is_dir() {
            rust_sources(&entry, out);
        } else if entry.extension().is_some_and(|e| e == "rs") {
            out.push((entry.display().to_string(), fs::read_to_string(&entry).unwrap()));
        }
    }
}

/// QRZ is the only host in the source. A second one is a decision to have out loud
/// (decision 17), not a line to slip in.
#[test]
fn there_is_one_network_destination() {
    let mut sources = Vec::new();
    for package in fs::read_dir(repo().join("crates")).unwrap().map(|e| e.unwrap().path()) {
        if package.join("src").is_dir() {
            rust_sources(&package.join("src"), &mut sources);
        }
    }
    assert!(sources.len() > 10, "the source moved and this is checking nothing");
    for (file, source) in sources {
        for line in source.lines().filter(|line| !line.trim_start().starts_with("//")) {
            for rest in line.split("://").skip(1) {
                assert!(rest.starts_with("xmldata.qrz.com/"), "{file}: {line}");
            }
        }
    }
    assert!(BASE_URL.starts_with("https://"), "credentials travel in the URL");
}

/// And this crate could not reach even that one.
#[test]
fn the_core_depends_on_no_network_code() {
    let manifest = fs::read_to_string(repo().join("crates/core/Cargo.toml")).unwrap();
    let dependencies = manifest.split("[dependencies]").nth(1).unwrap();
    let names: Vec<&str> = dependencies
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(name, _)| name.trim())
        .collect();
    assert_eq!(names, ["roxmltree", "unicode-normalization"]);
    let mut sources = Vec::new();
    rust_sources(&repo().join("crates/core/src"), &mut sources);
    assert!(sources.iter().all(|(_, source)| !source.contains("std::net")));
}
