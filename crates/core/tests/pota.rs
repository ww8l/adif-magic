mod common;
use adifmagic_core::adif::{self, Document};
use adifmagic_core::pota::*;
use common::*;
use std::fs;
use std::path::{Path, PathBuf};

fn park(text: &str) -> ParkReference {
    ParkReference::new(text)
}

fn listed(input: &str) -> Vec<String> {
    ParkReference::list(input).iter().map(|p| p.text().into()).collect()
}

#[test]
fn odd_references_are_flagged_but_kept_as_typed() {
    for text in ["US-1234", "VE-5093", "US-12345", "K-0001", "3B8-0001"] {
        assert!(park(text).is_well_formed(), "{text}");
    }
    for text in ["US1234", "US-12", "US-123456", "-1234", "US-", "hello", "US-12A4"] {
        assert!(!park(text).is_well_formed(), "{text}");
        assert_eq!(park(text).text(), text);
    }
}

#[test]
fn a_list_of_references_is_split_and_deduplicated() {
    for input in ["US-1234, US-5678", "US-1234 US-5678", "US-1234\nUS-5678", "US-1234;US-5678"] {
        assert_eq!(listed(input), ["US-1234", "US-5678"]);
    }
    assert_eq!(listed("US-1234, us-1234"), ["US-1234"]);
    assert!(listed("").is_empty() && listed("  ,  ").is_empty());
}

// Stamping

#[test]
fn stamping_fills_blanks_and_never_overwrites() {
    let source = "<CALL:5>W1ABC <MY_SIG_INFO:7>US-9999 <EOR>\n<CALL:5>K2XYZ <EOR>\n\
                  <CALL:5>W3GHI <MY_SIG_INFO:0> <EOR>\n";
    let d = parse(source);
    let out = stamp(&d, &park("US-1234"), false);
    assert_eq!((out.filled, out.preserved), (2, 1));
    let references: Vec<_> = out.document.records.iter().map(|r| r.get("MY_SIG_INFO")).collect();
    assert_eq!(references, [Some("US-9999"), Some("US-1234"), Some("US-1234")]);
    assert!(out.document.records.iter().all(|r| !r.has_field("MY_SIG")), "off by default");
    assert_eq!(text(&d), source, "§6.1: the source is untouched");

    let out = stamp(&d, &park("US-1234"), true);
    assert!(out.document.records.iter().all(|r| r.get("MY_SIG") == Some("POTA")));
}

#[test]
fn stamping_follows_the_file_and_loses_nothing() {
    let d = parse(
        "<ADIF_VER:5>3.1.6\n<EOH>\n\
         <call:5>W1ABC <my_sig_info:7>US-9999 <mode:3>FT8 <eor>\n\
         <call:5>K2XYZ <comment:0> <APP_X:3>abc <mode:3>FT8 <eor>\n",
    );
    assert_eq!(
        text(&stamp(&d, &park("US-1234"), false).document),
        "<ADIF_VER:5>3.1.6\n<EOH>\n\
         <call:5>W1ABC <my_sig_info:7>US-9999 <mode:3>FT8 <eor>\n\
         <call:5>K2XYZ <comment:0> <APP_X:3>abc <my_sig_info:7>US-1234 <mode:3>FT8 <eor>\n"
    );
}

#[test]
fn every_qso_appears_in_every_parks_file() {
    let source = "<CALL:5>W1ABC <BAND:3>20M <EOR>\n<CALL:5>K2XYZ <EOR>\n";
    let d = parse(source);
    let outputs = split(&d, &[park("US-1234"), park("US-5678")], true, false);
    assert_eq!(outputs.len(), 2);
    assert_eq!(text(&outputs[0]).replace("US-1234", "US-5678"), text(&outputs[1]));
    for (output, reference) in outputs.iter().zip(["US-1234", "US-5678"]) {
        assert_eq!(calls(&output.records), ["W1ABC", "K2XYZ"]);
        assert!(output.records.iter().all(|r| r.get("MY_SIG_INFO") == Some(reference)));
    }
    assert_eq!(text(&d), source);
}

#[test]
fn existing_references_are_replaced_only_when_asked_and_in_place() {
    let d = parse(
        "<call:5>W1ABC <my_sig_info:7>US-1111 <mode:3>FT8 <eor>\n<call:5>K2XYZ <mode:3>FT8 <eor>\n",
    );
    assert_eq!(records_with_reference(&d), 1);
    let written = |replace| text(&split(&d, &[park("US-2222")], replace, false)[0]);
    let second = "<call:5>K2XYZ <my_sig_info:7>US-2222 <mode:3>FT8 <eor>\n";
    assert_eq!(
        written(false),
        format!("<call:5>W1ABC <my_sig_info:7>US-1111 <mode:3>FT8 <eor>\n{second}")
    );
    assert_eq!(
        written(true),
        format!("<call:5>W1ABC <my_sig_info:7>US-2222 <mode:3>FT8 <eor>\n{second}")
    );

    // Even when no other record is left to copy the spelling or the place from.
    let d = parse("<call:5>W1ABC <my_sig_info:7>US-1111 <mode:3>FT8 <eor>\n");
    assert_eq!(
        text(&split(&d, &[park("US-2222")], true, false)[0]),
        "<call:5>W1ABC <my_sig_info:7>US-2222 <mode:3>FT8 <eor>\n"
    );
}

// Names

#[test]
fn filenames_follow_the_convention() {
    let name = |call, date| filename(call, &park("US-1234"), date);
    assert_eq!(name("W1XYZ", "20260811"), "W1XYZ@US-1234 20260811.adi");
    assert_eq!(name("WW8L/P", "20260811"), "WW8L-P@US-1234 20260811.adi");
    assert_eq!(name("WW8L", ""), "WW8L@US-1234.adi");
    assert_eq!(sanitize(r#"a/b\c:d*e?f"g<h>i|j"#), "a-b-c-d-e-f-g-h-i-j", "Windows forbids these");
}

#[test]
fn callsign_and_date_come_from_the_log() {
    let of = |text: &str| callsign(&parse(text)).map(String::from);
    let both = "<OPERATOR:4>K2ZZ <EOR>\n<STATION_CALLSIGN:4>WW8L <OPERATOR:4>K2ZZ <EOR>\n";
    assert_eq!(of(both).as_deref(), Some("WW8L"));
    assert_eq!(of("<OPERATOR:0> <EOR>\n<OPERATOR:4>K2ZZ <EOR>\n").as_deref(), Some("K2ZZ"));
    assert_eq!(of("<CALL:5>W1ABC <EOR>\n"), None);

    let d = parse("<QSO_DATE:8>20260213<EOR><QSO_DATE:0><EOR><QSO_DATE:8>20260209<EOR>");
    assert_eq!(earliest_date(&d), "20260209");
    assert_eq!(earliest_date(&parse("<CALL:5>W1ABC <EOR>\n")), "");
}

// Where outputs may land

const FOLDER: &str = "/Users/op/Logs";
const NAME: &str = "WW8L@US-1234 20260101.adi";

fn resolve(names: &[&str], source: Option<&str>) -> Result<Vec<PathBuf>, TargetProblem> {
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    resolve_targets(&names, Path::new(FOLDER), source.map(Path::new))
}

#[test]
fn names_resolve_in_order_inside_the_folder() {
    let folder = Path::new(FOLDER);
    assert_eq!(
        resolve(&["a.adi", "  b.adi "], None),
        Ok(vec![folder.join("a.adi"), folder.join("b.adi")])
    );
    assert_eq!(resolve(&["WW8L/P.adi"], None), Ok(vec![folder.join("WW8L-P.adi")]));
    assert_eq!(resolve(&["../x.adi"], None), Ok(vec![folder.join("..-x.adi")]));
    assert!(resolve(&[NAME], Some("/Users/op/Logs/FT8CN123.txt")).is_ok());
}

#[test]
fn the_open_log_is_refused_however_it_is_reached() {
    for source in ["/Users/op/Logs/", "/Users/op/Radio/../Logs/", "/Users/op/./logs/"] {
        let source = format!("{source}{NAME}");
        let refused = Err(TargetProblem::SourceFile(NAME.into()));
        assert_eq!(resolve(&[NAME], Some(&source)), refused, "{source}");
    }
    assert!(resolve(&["ww8l@us-1234 20260101.adi"], Some(&format!("{FOLDER}/{NAME}"))).is_err());
    assert!(resolve(&["e\u{301}.adi"], Some("/Users/op/Logs/é.adi")).is_err());
    // Windows opens `x.adi` for both of these.
    assert!(resolve(&["x.adi. "], Some("/Users/op/Logs/x.adi")).is_err());
}

#[test]
fn colliding_and_empty_names_are_refused() {
    let duplicate = Err(TargetProblem::DuplicateName(NAME.into()));
    assert_eq!(resolve(&[NAME, NAME], None), duplicate);
    // Two different parks, one filename once the slash is gone.
    let name = |reference| filename("WW8L", &park(reference), "20260101");
    assert_eq!(resolve(&[&name("US/1234"), &name("US-1234")], None), duplicate);
    assert_eq!(resolve(&[NAME, "   "], None), Err(TargetProblem::EmptyName { line: 2 }));
    assert_eq!(resolve(&[".."], None), Err(TargetProblem::EmptyName { line: 1 }));
}

// Writing

/// A folder of this test's own, removed when it goes out of scope.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("adifmagic-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<String> =
            entries.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn logs(calls: &[&str]) -> Vec<Document> {
    calls.iter().map(|c| parse(&format!("<CALL:{}>{c}<EOR>\n", c.len()))).collect()
}

#[test]
fn a_whole_set_is_written() {
    let folder = Folder::new("all");
    let targets = ["a.adi", "b.adi"].map(|n| folder.0.join(n));
    fs::write(&targets[1], "something longer that was here before").unwrap();
    let out = write_outputs(&logs(&["W1ABC", "W2DEF"]), &targets);
    assert!(out.failure.is_none() && out.not_attempted.is_empty());
    assert_eq!(out.written, targets);
    assert_eq!(fs::read(&targets[1]).unwrap(), b"<CALL:5>W2DEF<EOR>\n");
    assert_eq!(folder.names(), ["a.adi", "b.adi"], "no temporary files left");
}

#[test]
fn a_failure_partway_names_what_exists_and_what_does_not() {
    let folder = Folder::new("partial");
    let targets = ["a.adi", "b.adi", "c.adi"].map(|n| folder.0.join(n));
    fs::create_dir(&targets[1]).unwrap();
    let out = write_outputs(&logs(&["W1ABC", "W2DEF", "W3GHI"]), &targets);
    assert_eq!(out.written, targets[..1]);
    assert_eq!(out.failure.unwrap().0, targets[1]);
    assert_eq!(out.not_attempted, targets[2..]);
    assert_eq!(folder.names(), ["a.adi", "b.adi"], "the third was never made");
    assert_eq!(adif::parse(&fs::read(&targets[0]).unwrap()).unwrap().records.len(), 1);
}

#[cfg(unix)]
#[test]
fn links_are_followed_and_permissions_kept() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let folder = Folder::new("links");
    let (real, link) = (folder.0.join("real.adi"), folder.0.join("link.adi"));
    fs::write(&real, "old").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    symlink(&real, &link).unwrap();

    let refused = resolve_targets(&["link.adi".into()], &folder.0, Some(&real));
    assert_eq!(refused, Err(TargetProblem::SourceFile("link.adi".into())));

    assert!(write_outputs(&logs(&["W1ABC"]), std::slice::from_ref(&link)).failure.is_none());
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read(&real).unwrap(), b"<CALL:5>W1ABC<EOR>\n");
    assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o640);
}

#[cfg(unix)]
#[test]
fn a_read_only_file_is_refused_and_left_alone() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new("read-only");
    let target = folder.0.join("log.adi");
    fs::write(&target, "protected").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o444)).unwrap();
    if fs::OpenOptions::new().write(true).open(&target).is_ok() {
        return; // Running as root, who may write to anything.
    }
    let out = write_outputs(&logs(&["W1ABC"]), std::slice::from_ref(&target));
    assert_eq!(out.failure.unwrap().1.to_string(), "the file is read-only");
    assert_eq!(fs::read(&target).unwrap(), b"protected");
    assert_eq!(folder.names(), ["log.adi"]);
}

#[cfg(target_os = "macos")]
#[test]
fn finder_tags_and_the_creation_date_survive_a_save() {
    use std::os::darwin::fs::FileTimesExt;
    use std::process::Command;
    use std::time::{Duration, UNIX_EPOCH};
    const TAGS: &str = "com.apple.metadata:_kMDItemUserTags";
    let folder = Folder::new("tags");
    let target = folder.0.join("log.adi");
    fs::write(&target, "old").unwrap();
    let made = UNIX_EPOCH + Duration::from_secs(1_500_000_000);
    let file = fs::OpenOptions::new().write(true).open(&target).unwrap();
    file.set_times(fs::FileTimes::new().set_created(made)).unwrap();
    let xattr = |arguments: &[&str]| {
        let run = Command::new("/usr/bin/xattr").args(arguments).arg(&target).output().unwrap();
        assert!(run.status.success(), "{run:?}");
        String::from_utf8(run.stdout).unwrap().trim().to_string()
    };
    // `-w` takes the value before the file.
    xattr(&["-w", TAGS, "Activation"]);

    assert!(write_outputs(&logs(&["W1ABC"]), std::slice::from_ref(&target)).failure.is_none());
    assert_eq!(fs::read(&target).unwrap(), b"<CALL:5>W1ABC<EOR>\n");
    assert_eq!(xattr(&["-p", TAGS]), "Activation");
    let now = fs::metadata(&target).unwrap();
    assert_eq!(now.created().unwrap(), made);
    assert!(now.modified().unwrap() > made + Duration::from_secs(1), "but it was changed today");
}
