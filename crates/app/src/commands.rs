//! What the page can ask for. All of it; the page has no other way out.
//!
//! Every command that changes a log answers with a [`View`], and the page draws that. The
//! page never works out for itself what an edit did.

use crate::menu::{self, Context};
use crate::network::Https;
use crate::settings::{credentials, password};
use crate::state::{App, Held, Problem, Stamp, lock};
use crate::windows;
use crate::wording::{self, name_of};
use adifmagic_core::adif::{self, Document, Record};
use adifmagic_core::files::write_atomically;
use adifmagic_core::log::{Found, Step, Touched};
use adifmagic_core::pota::{self, ParkReference, TargetProblem};
use adifmagic_core::qrz::{self, DEFAULT_PAUSE, FIELDS, Session, look_up_all};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Emitter, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

type Answer<T> = Result<T, Problem>;
type Shared<'a> = State<'a, App>;

/// Everything the page draws except the cells, which it asks for as it scrolls.
#[derive(Serialize)]
pub struct View {
    name: String,
    revision: u64,
    rows: usize,
    columns: Vec<String>,
    sorted_by: Option<String>,
    ascending: bool,
    dirty: bool,
    warning: Option<String>,
}

/// A changed log, and the one row to redraw if it was only one.
#[derive(Serialize)]
pub struct Changed {
    view: View,
    row: Option<usize>,
}

fn held<'a>(state: &'a App, window: &WebviewWindow) -> Answer<Held<'a>> {
    state.log(window.label()).ok_or_else(|| Problem::new("There is no log in this window.", ""))
}

fn view(window: &WebviewWindow, open: Held) -> View {
    let document = open.log.document();
    let view = View {
        name: name_of(&open.path),
        revision: open.log.revision(),
        rows: document.records.len(),
        columns: open.log.columns().to_vec(),
        sorted_by: open.log.sorted_by().map(|sort| sort.column.clone()),
        ascending: open.log.sorted_by().is_none_or(|sort| sort.ascending),
        dirty: open.log.is_dirty(),
        warning: wording::warning_summary(&document.warnings, document.suppressed_warnings),
    };
    drop(open);
    windows::show_title(window);
    view
}

/// Row numbers only mean something against the log they were read from. The page keeps
/// its commands in order, so this should never fail; if it does, refusing is better than
/// changing the wrong QSO.
fn check(open: &Held, revision: u64) -> Answer<()> {
    if open.log.revision() == revision {
        return Ok(());
    }
    Err(Problem::new("The log changed while that was happening.", "Nothing was done. Try again."))
}

// Looking

#[derive(Serialize)]
pub struct Screen {
    log: Option<View>,
    recent: Vec<String>,
    mac: bool,
}

#[tauri::command(async)]
pub fn screen(window: WebviewWindow, state: Shared) -> Screen {
    #[cfg(feature = "ui-test")]
    state.page_asked.store(true, Ordering::SeqCst);
    let recent = lock(&state.settings).recent.iter().map(|path| name_of(path)).collect();
    let log = state.log(window.label()).map(|open| view(&window, open));
    Screen { log, recent, mac: cfg!(target_os = "macos") }
}

#[derive(Serialize)]
pub struct Rows {
    revision: u64,
    cells: Vec<Vec<String>>,
}

/// A page of cells, in column order. An absent field and an empty one both come out as
/// "": the difference is real, and is the core's to keep, but there is nothing to draw.
#[tauri::command(async)]
pub fn rows(window: WebviewWindow, state: Shared, start: usize, end: usize) -> Answer<Rows> {
    let open = held(&state, &window)?;
    let records = &open.log.document().records;
    let cells = |r: &Record| {
        let cell = |column: &String| r.get(column).unwrap_or_default().to_string();
        open.log.columns().iter().map(cell).collect()
    };
    let wanted = records.iter().skip(start).take(end.saturating_sub(start));
    Ok(Rows { revision: open.log.revision(), cells: wanted.map(cells).collect() })
}

/// The longest value near the top of each column, for choosing widths. A sample, because
/// the operator can drag them and a contest log is long.
#[tauri::command(async)]
pub fn widest(window: WebviewWindow, state: Shared) -> Answer<Vec<String>> {
    let open = held(&state, &window)?;
    let sample = &open.log.document().records;
    let sample = &sample[..sample.len().min(200)];
    let longest = |column: &String| {
        let values = sample.iter().filter_map(|record| record.get(column));
        values.max_by_key(|value| value.chars().count()).unwrap_or_default()
    };
    Ok(open.log.columns().iter().map(|c| longest(c).chars().take(200).collect()).collect())
}

#[tauri::command(async)]
pub fn context(window: WebviewWindow, context: Context) {
    menu::refresh(&window, context);
}

#[tauri::command(async)]
pub fn typing(window: WebviewWindow, state: Shared, on: bool) {
    lock(&state.typing).insert(window.label().into(), on);
}

#[tauri::command(async)]
pub fn menu_action(window: WebviewWindow, id: String) {
    menu::run(&window.app_handle().clone(), Some(window), &id);
}

#[tauri::command(async)]
pub fn open_recent(window: WebviewWindow, index: usize) {
    menu::run(&window.app_handle().clone(), Some(window), &format!("recent-{index}"));
}

// Editing

#[tauri::command(async)]
pub fn set_value(
    window: WebviewWindow,
    state: Shared,
    row: usize,
    column: String,
    value: String,
    revision: u64,
) -> Answer<Changed> {
    let mut open = held(&state, &window)?;
    check(&open, revision)?;
    let columns = open.log.columns().len();
    open.log.set_value(row, &column, &value);
    let only = (open.log.columns().len() == columns).then_some(row);
    Ok(Changed { view: view(&window, open), row: only })
}

/// Ascending first, and the other way on a second click.
#[tauri::command(async)]
pub fn sort(window: WebviewWindow, state: Shared, column: String) -> Answer<View> {
    let mut open = held(&state, &window)?;
    let ascending =
        open.log.sorted_by().is_none_or(|sort| sort.column != column || !sort.ascending);
    open.log.sort(&column, ascending);
    Ok(view(&window, open))
}

#[tauri::command(async)]
pub fn undo(window: WebviewWindow, state: Shared) -> Answer<Changed> {
    step_back(&window, held(&state, &window)?, true)
}

#[tauri::command(async)]
pub fn redo(window: WebviewWindow, state: Shared) -> Answer<Changed> {
    step_back(&window, held(&state, &window)?, false)
}

fn step_back(window: &WebviewWindow, mut open: Held, back: bool) -> Answer<Changed> {
    let columns = open.log.columns().to_vec();
    let touched = if back { open.log.undo() } else { open.log.redo() };
    let row = match touched {
        Some(Touched::Row(row)) if open.log.columns() == columns => Some(row),
        _ => None,
    };
    Ok(Changed { view: view(window, open), row })
}

#[tauri::command(async)]
pub fn delete_rows(
    window: WebviewWindow,
    state: Shared,
    rows: BTreeSet<usize>,
    revision: u64,
) -> Answer<View> {
    let mut open = held(&state, &window)?;
    check(&open, revision)?;
    open.log.delete_rows(&rows);
    Ok(view(&window, open))
}

#[tauri::command(async)]
pub fn delete_column(window: WebviewWindow, state: Shared, column: String) -> Answer<View> {
    let mut open = held(&state, &window)?;
    open.log.delete_column(&column);
    Ok(view(&window, open))
}

// The clipboard. Rows travel as ADIF, the one format this app speaks (§3).

fn with_clipboard<T>(
    state: &App,
    act: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
) -> Answer<T> {
    let refused =
        |e: arboard::Error| Problem::new("The clipboard is not available.", e.to_string());
    let mut slot = lock(&state.clipboard);
    if slot.is_none() {
        *slot = Some(arboard::Clipboard::new().map_err(refused)?);
    }
    act(slot.as_mut().expect("filled above")).map_err(refused)
}

#[tauri::command(async)]
pub fn clipboard_write(state: Shared, text: String) -> Answer<()> {
    with_clipboard(&state, |clipboard| clipboard.set_text(text))
}

/// Text, or "" when the clipboard holds none.
#[tauri::command(async)]
pub fn clipboard_read(state: Shared) -> Answer<String> {
    with_clipboard(&state, |clipboard| match clipboard.get_text() {
        Err(arboard::Error::ContentNotAvailable) => Ok(String::new()),
        text => text,
    })
}

#[tauri::command(async)]
pub fn copy_rows(
    window: WebviewWindow,
    state: Shared,
    rows: BTreeSet<usize>,
    revision: u64,
) -> Answer<()> {
    let open = held(&state, &window)?;
    check(&open, revision)?;
    let all = &open.log.document().records;
    let records = rows.iter().filter_map(|row| all.get(*row)).cloned().collect();
    // No header: this is a piece of a log, and may be pasted into one that has its own.
    let piece = Document { records, ..Document::default() };
    drop(open);
    let text = String::from_utf8_lossy(&adif::write(&piece)).into_owned();
    with_clipboard(&state, |clipboard| clipboard.set_text(text))
}

#[derive(Serialize)]
pub struct Pasted {
    view: View,
    /// First row and how many. None of either means the clipboard held no QSOs.
    start: usize,
    count: usize,
}

/// Puts the clipboard's QSOs in before row `at`.
#[tauri::command(async)]
pub fn paste_rows(window: WebviewWindow, state: Shared, at: usize) -> Answer<Pasted> {
    // Anything may be on the clipboard. What does not parse is not an error, just no QSOs.
    let parsed = adif::parse(clipboard_read(state.clone())?.as_bytes());
    let records = parsed.map(|document| document.records).unwrap_or_default();
    let mut open = held(&state, &window)?;
    let landed = if records.is_empty() { at..at } else { open.log.insert(records, at) };
    Ok(Pasted { view: view(&window, open), start: landed.start, count: landed.len() })
}

#[tauri::command(async)]
pub fn popup_rows(window: WebviewWindow, state: Shared, count: usize) -> Answer<()> {
    let text = clipboard_read(state).unwrap_or_default();
    let holds_qsos = text.as_bytes().windows(5).any(|five| five.eq_ignore_ascii_case(b"<EOR>"));
    menu::popup_rows(&window, count, holds_qsos).map_err(no_menu)
}

#[tauri::command(async)]
pub fn popup_column(window: WebviewWindow, column: String) -> Answer<()> {
    menu::popup_column(&window, &column).map_err(no_menu)
}

fn no_menu(error: tauri::Error) -> Problem {
    Problem::new("The menu could not be shown.", error.to_string())
}

// Find

#[derive(Serialize)]
pub struct Hit {
    row: Option<usize>,
    ordinal: Option<usize>,
    total: usize,
}

impl From<Found> for Hit {
    fn from(found: Found) -> Hit {
        Hit { row: found.row, ordinal: found.ordinal, total: found.total }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Stay,
    Next,
    Previous,
}

#[tauri::command(async)]
pub fn find(
    window: WebviewWindow,
    state: Shared,
    text: String,
    from: Option<usize>,
    step: Direction,
) -> Answer<Hit> {
    let step = match step {
        Direction::Stay => Step::Stay,
        Direction::Next => Step::Next,
        Direction::Previous => Step::Previous,
    };
    Ok(held(&state, &window)?.log.find(&text, from, step).into())
}

#[derive(Serialize)]
pub struct Replaced {
    view: View,
    count: usize,
}

/// Replaces in the given rows, or in every row that matches when there are none given.
#[tauri::command(async)]
pub fn replace(
    window: WebviewWindow,
    state: Shared,
    text: String,
    replacement: String,
    rows: Option<BTreeSet<usize>>,
) -> Answer<Replaced> {
    let mut open = held(&state, &window)?;
    let rows = rows.unwrap_or_else(|| open.log.matching_rows(&text));
    let count = open.log.replace(&text, &replacement, &rows);
    Ok(Replaced { view: view(&window, open), count })
}

// Files

#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Saved,
    Cancelled,
    /// Something else has written to the file since. Ask, then save again with `anyway`.
    ChangedOnDisk,
}

#[derive(Serialize)]
pub struct Save {
    outcome: Outcome,
    view: View,
}

#[tauri::command(async)]
pub fn save(window: WebviewWindow, state: Shared, anyway: bool) -> Answer<Save> {
    let mut open = held(&state, &window)?;
    if !anyway && Stamp::of(&open.path) != open.stamp {
        return Ok(Save { outcome: Outcome::ChangedOnDisk, view: view(&window, open) });
    }
    let path = open.path.clone();
    write_log(&mut open, path)?;
    Ok(Save { outcome: Outcome::Saved, view: view(&window, open) })
}

/// Clean only once the bytes are on disk; a failed save leaves the log edited.
fn write_log(open: &mut Held, path: PathBuf) -> Answer<()> {
    write_atomically(&path, &adif::write(open.log.document())).map_err(|e| {
        Problem::new(
            format!("{} could not be saved.", name_of(&path)),
            format!("{e}\n\nThe file on disk is as it was, and your changes are still here."),
        )
    })?;
    open.path = path.canonicalize().unwrap_or(path);
    open.stamp = Stamp::of(&open.path);
    open.log.mark_saved();
    Ok(())
}

#[tauri::command(async)]
pub fn save_as(window: WebviewWindow, state: Shared) -> Answer<Save> {
    let path = held(&state, &window)?.path.clone();
    // Not held while the panel is up: the other windows need the logs too.
    let Some(target) = pick_target(&window, &state, &path) else {
        return Ok(Save {
            outcome: Outcome::Cancelled,
            view: view(&window, held(&state, &window)?),
        });
    };
    let app = window.app_handle();
    if windows::window_showing(app, &target).is_some_and(|w| w.label() != window.label()) {
        return Err(Problem::new(
            format!("{} is open in another window.", name_of(&target)),
            "Saving over it would lose what is there. Close it first, or choose another name.",
        ));
    }
    let mut open = held(&state, &window)?;
    write_log(&mut open, target)?;
    let path = open.path.clone();
    let view = view(&window, open);
    windows::remember(app, &path);
    Ok(Save { outcome: Outcome::Saved, view })
}

fn pick_target(window: &WebviewWindow, state: &App, path: &std::path::Path) -> Option<PathBuf> {
    #[cfg(feature = "ui-test")]
    if let Some(path) = lock(&state.picks).pop() {
        return Some(path);
    }
    let _ = state;
    let mut panel =
        window.dialog().file().set_parent(window).set_title("Save As").set_file_name(name_of(path));
    if let Some(folder) = path.parent() {
        panel = panel.set_directory(folder);
    }
    panel.blocking_save_file()?.into_path().ok()
}

/// Back to what is on disk. The log in memory stays unless the file still opens.
#[tauri::command(async)]
pub fn revert(window: WebviewWindow, state: Shared) -> Answer<View> {
    let path = held(&state, &window)?.path.clone();
    let mut fresh = windows::read(&path)?;
    let mut open = held(&state, &window)?;
    fresh.log.follow(&open.log);
    *open = fresh;
    Ok(view(&window, open))
}

/// The page has asked whatever it had to ask.
#[tauri::command(async)]
pub fn close_window(window: WebviewWindow) {
    let _ = window.destroy();
}

#[tauri::command(async)]
pub fn review_answer(window: WebviewWindow, state: Shared, agreed: bool) {
    windows::answer_review(&state, window.label(), agreed);
}

// Duplicates

#[derive(Serialize)]
pub struct Line {
    row: usize,
    text: String,
}

#[tauri::command(async)]
pub fn duplicates(window: WebviewWindow, state: Shared, fields: Vec<String>) -> Answer<Vec<Line>> {
    let open = held(&state, &window)?;
    let document = open.log.document();
    let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
    let mut lines = Vec::new();
    for group in document.duplicate_groups(&fields) {
        for row in group.duplicates {
            let text = wording::duplicate(document, row, group.original, &fields);
            lines.push(Line { row, text });
        }
    }
    Ok(lines)
}

// POTA. Writes new files and never touches the open log (§6.1, decision 15).

#[derive(Serialize)]
pub struct Parks {
    parks: Vec<String>,
    /// Those that do not look like references. Queried, never refused (§10.2).
    odd: Vec<String>,
    /// QSOs that already carry a reference.
    existing: usize,
}

#[tauri::command(async)]
pub fn pota_parks(window: WebviewWindow, state: Shared, text: String) -> Answer<Parks> {
    let open = held(&state, &window)?;
    let parks = ParkReference::list(&text);
    let texts = |odd_only: bool| {
        let wanted = parks.iter().filter(|park| !odd_only || !park.is_well_formed());
        wanted.map(|park| park.text().to_string()).collect()
    };
    let existing = pota::records_with_reference(open.log.document());
    Ok(Parks { parks: texts(false), odd: texts(true), existing })
}

#[derive(Serialize)]
pub struct Destination {
    folder: PathBuf,
    folder_name: String,
    names: Vec<String>,
    has_callsign: bool,
}

/// Asks where the files go and proposes what to call them. `None` if the panel is closed.
#[tauri::command(async)]
pub fn pota_destination(
    window: WebviewWindow,
    state: Shared,
    parks: Vec<String>,
) -> Answer<Option<Destination>> {
    let title = match parks.len() {
        1 => "Where should the stamped log go?".into(),
        n => format!("Where should the {n} park files go?"),
    };
    let start = held(&state, &window)?.path.parent().map(PathBuf::from);
    let Some(folder) = pick_folder(&window, &state, &title, start) else { return Ok(None) };
    let open = held(&state, &window)?;
    let document = open.log.document();
    let (call, date) = (pota::callsign(document), pota::earliest_date(document));
    let name = |park: &String| pota::filename(call.unwrap_or(""), &ParkReference::new(park), date);
    Ok(Some(Destination {
        folder_name: name_of(&folder),
        names: parks.iter().map(name).collect(),
        has_callsign: call.is_some(),
        folder,
    }))
}

fn pick_folder(
    window: &WebviewWindow,
    state: &App,
    title: &str,
    start: Option<PathBuf>,
) -> Option<PathBuf> {
    #[cfg(feature = "ui-test")]
    if let Some(path) = lock(&state.picks).pop() {
        return Some(path);
    }
    let _ = state;
    let mut panel = window.dialog().file().set_parent(window).set_title(title);
    if let Some(start) = start {
        panel = panel.set_directory(start);
    }
    panel.blocking_pick_folder()?.into_path().ok()
}

#[derive(Deserialize)]
pub struct Stamping {
    parks: Vec<String>,
    names: Vec<String>,
    folder: PathBuf,
    replace_existing: bool,
    overwrite: bool,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Stamped {
    Written,
    /// A name that cannot be used. Back to the names, as they were typed.
    BadName {
        problem: Problem,
    },
    /// These are there already. Ask, then call again with `overwrite`.
    Exists {
        names: Vec<String>,
    },
}

#[tauri::command(async)]
pub fn pota_write(window: WebviewWindow, state: Shared, request: Stamping) -> Answer<Stamped> {
    let Stamping { parks, names, folder, replace_existing, overwrite } = request;
    let program = lock(&state.settings).write_my_sig;
    let open = held(&state, &window)?;
    let targets = match pota::resolve_targets(&names, &folder, Some(&open.path)) {
        Ok(targets) => targets,
        Err(problem) => return Ok(Stamped::BadName { problem: explain(problem) }),
    };
    drop(open);
    // §6.1 covers every log that is open, not only this window's.
    let app = window.app_handle();
    if let Some(target) = targets.iter().find(|t| windows::window_showing(app, t).is_some()) {
        let problem = Problem::new(
            format!("{} is open in another window.", name_of(target)),
            "Writing it would replace that log. Close it first, or give the output a different \
             name.",
        );
        return Ok(Stamped::BadName { problem });
    }
    let clashes: Vec<String> =
        targets.iter().filter(|target| target.exists()).map(|target| name_of(target)).collect();
    if !clashes.is_empty() && !overwrite {
        return Ok(Stamped::Exists { names: clashes });
    }

    let parks: Vec<ParkReference> = parks.iter().map(|park| ParkReference::new(park)).collect();
    let open = held(&state, &window)?;
    let outputs = pota::split(open.log.document(), &parks, replace_existing, program);
    drop(open);
    let outcome = pota::write_outputs(&outputs, &targets);

    // Shown rather than announced: the next step is uploading them.
    if !outcome.written.is_empty() && cfg!(not(feature = "ui-test")) {
        let _ = window.opener().reveal_items_in_dir(&outcome.written);
    }
    match &outcome.failure {
        None => Ok(Stamped::Written),
        Some((target, error)) => Err(Problem::new(
            format!("{} could not be written.", name_of(target)),
            format!("{error}\n\n{}", wording::account_of_disk(&outcome, targets.len())),
        )),
    }
}

fn explain(problem: TargetProblem) -> Problem {
    match problem {
        TargetProblem::SourceFile(name) => Problem::new(
            format!("{name} is the log you have open."),
            "Writing it would replace the log the QSOs came from. Give the output a different \
             name, or choose another folder.",
        ),
        TargetProblem::DuplicateName(name) => Problem::new(
            format!("Two of these files are both called {name}."),
            "One would be written over the other. Give each park its own name.",
        ),
        TargetProblem::EmptyName { line } => Problem::new(
            format!("Filename {line} is empty."),
            "Every park needs a name to be written under.",
        ),
    }
}

// QRZ (§10.4)

#[derive(Serialize)]
pub struct Lookup {
    configured: bool,
    store: &'static str,
    callsigns: usize,
    fields: Vec<&'static str>,
    chosen: Vec<String>,
}

/// No rows means the whole log.
fn chosen_rows(open: &Held, rows: BTreeSet<usize>) -> BTreeSet<usize> {
    if rows.is_empty() { (0..open.log.document().records.len()).collect() } else { rows }
}

#[tauri::command(async)]
pub fn qrz_prepare(window: WebviewWindow, state: Shared, rows: BTreeSet<usize>) -> Answer<Lookup> {
    let settings = lock(&state.settings).clone();
    let account = credentials(&settings.qrz_username)
        .map_err(|why| Problem::new("The QRZ password could not be read.", why))?;
    let open = held(&state, &window)?;
    let rows = chosen_rows(&open, rows);
    Ok(Lookup {
        configured: account.is_some(),
        store: password::STORE,
        callsigns: qrz::callsigns(open.log.document(), &rows).len(),
        fields: FIELDS.to_vec(),
        chosen: settings.qrz_fields,
    })
}

#[derive(Serialize)]
pub struct Proposal {
    outcome: String,
    found_any: bool,
    fills: Vec<String>,
}

/// Runs the lookup and keeps what it proposes. Nothing is written until `qrz_fill`.
#[tauri::command(async)]
pub fn qrz_lookup(
    window: WebviewWindow,
    state: Shared,
    rows: BTreeSet<usize>,
    fields: Vec<String>,
) -> Answer<Proposal> {
    // Before anything else. The password store can stop to ask the operator something, and
    // Stop is already on the screen.
    let cancel = Arc::new(AtomicBool::new(false));
    lock(&state.cancel_lookup).insert(window.label().into(), cancel.clone());
    let proposal = look_up(&window, &state, rows, fields, &cancel);
    lock(&state.cancel_lookup).remove(window.label());
    proposal
}

fn look_up(
    window: &WebviewWindow,
    state: &App,
    rows: BTreeSet<usize>,
    fields: Vec<String>,
    cancel: &AtomicBool,
) -> Answer<Proposal> {
    let _ = state.change_settings(|settings| settings.qrz_fields = fields.clone());
    let username = lock(&state.settings).qrz_username.clone();
    let account = credentials(&username)
        .map_err(|why| Problem::new("The QRZ password could not be read.", why))?
        .ok_or_else(|| Problem::new("No QRZ account has been entered.", ""))?;

    let open = held(state, window)?;
    let rows = chosen_rows(&open, rows);
    let revision = open.log.revision();
    let callsigns = qrz::callsigns(open.log.document(), &rows);
    drop(open);

    let mut session = Session::new(account, Https::new());
    let app = window.app_handle();
    let result = look_up_all(
        &callsigns,
        &mut session,
        DEFAULT_PAUSE,
        || cancel.load(Ordering::Relaxed),
        |done, total| {
            let _ = app.emit_to(window.label(), "lookup", (done, total));
        },
    );

    let mut open = held(state, window)?;
    check(&open, revision)?;
    let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
    let document = open.log.document();
    let fills = qrz::proposed_fills(document, &rows, &result.found, Some(&fields));
    let lines = fills.iter().map(|fill| wording::fill(document, fill)).collect();
    open.proposed = Some((revision, fills));
    Ok(Proposal {
        outcome: wording::lookup_outcome(&result),
        found_any: !result.found.is_empty(),
        fills: lines,
    })
}

#[tauri::command(async)]
pub fn qrz_cancel(window: WebviewWindow, state: Shared) {
    if let Some(cancel) = lock(&state.cancel_lookup).get(window.label()) {
        cancel.store(true, Ordering::Relaxed);
    }
}

/// Writes the proposals the operator left ticked, by their place in the list.
#[tauri::command(async)]
pub fn qrz_fill(window: WebviewWindow, state: Shared, chosen: Vec<usize>) -> Answer<View> {
    let mut open = held(&state, &window)?;
    let Some((revision, fills)) = open.proposed.take() else {
        return Err(Problem::new("There is nothing to fill in.", ""));
    };
    check(&open, revision)?;
    let fills: Vec<_> = chosen.iter().filter_map(|index| fills.get(*index)).cloned().collect();
    open.log.fill(&fills);
    Ok(view(&window, open))
}

// Settings

#[derive(Serialize)]
pub struct Preferences {
    username: String,
    /// Whether there is anything to remove. The password itself never comes back.
    stored: bool,
    status: String,
    write_my_sig: bool,
}

#[tauri::command(async)]
pub fn preferences(state: Shared) -> Preferences {
    let settings = lock(&state.settings).clone();
    let username = settings.qrz_username;
    let (stored, status) = match credentials(&username) {
        Ok(Some(_)) => {
            (true, format!("A password is stored in {} for {username}.", password::STORE))
        }
        Ok(None) => (
            !username.is_empty(),
            "No password is stored. The lookup is unavailable and the app stays offline.".into(),
        ),
        // Not "none stored": there is an account, and its password would not come out.
        Err(why) => (true, why),
    };
    Preferences { username, stored, status, write_my_sig: settings.write_my_sig }
}

#[tauri::command(async)]
pub fn store_qrz(state: Shared, username: String, secret: String) -> Answer<Preferences> {
    let username = username.trim().to_string();
    if username.is_empty() || secret.is_empty() {
        return Err(Problem::new("Enter both a username and a password.", ""));
    }
    let refused = |why| Problem::new("The password was not stored.", why);
    password::store(&username, &secret).map_err(refused)?;
    let before = lock(&state.settings).qrz_username.clone();
    state.change_settings(|settings| settings.qrz_username = username.clone())?;
    if !before.is_empty() && before != username {
        // Otherwise it would sit there, for an account the app no longer uses.
        let _ = password::remove(&before);
    }
    Ok(preferences(state))
}

#[tauri::command(async)]
pub fn remove_qrz(state: Shared) -> Answer<Preferences> {
    let username = lock(&state.settings).qrz_username.clone();
    if !username.is_empty() {
        password::remove(&username)
            .map_err(|why| Problem::new("The password was not removed.", why))?;
        state.change_settings(|settings| settings.qrz_username.clear())?;
    }
    Ok(preferences(state))
}

#[tauri::command(async)]
pub fn set_write_my_sig(state: Shared, on: bool) -> Answer<()> {
    state.change_settings(|settings| settings.write_my_sig = on)
}
