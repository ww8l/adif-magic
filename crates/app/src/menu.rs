//! The menus, and where a chosen item goes.
//!
//! An item is an id. The few that need no log are handled here; the rest are sent to the
//! page in the window in front, which knows what is selected and whether text is being
//! typed. Keyboard shortcuts on Windows and Linux arrive from the page by the same route,
//! because the web view there gets the keys before the menu does.

use crate::state::{App, lock};
use crate::windows;
use crate::wording::name_of;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::menu::{AboutMetadata, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, Wry};

type Item = MenuItem<Wry>;

pub struct Items {
    by_id: HashMap<&'static str, Item>,
    recent: Submenu<Wry>,
    /// What the items say now, so that typing does not rewrite the menu bar.
    shown: Mutex<HashMap<&'static str, (String, bool)>>,
    turns: Mutex<HashMap<String, u64>>,
}

/// Id, title, and the shortcut on every system. Shift and Alt come after the main key.
const ITEMS: [(&str, &str, &str); 20] = [
    ("open", "Open…", "O"),
    ("close", "Close", "W"),
    ("save", "Save", "S"),
    ("save-as", "Save As…", "Shift+S"),
    ("revert", "Revert to Saved", ""),
    ("undo", "Undo", "Z"),
    ("redo", "Redo", "Shift+Z"),
    ("cut", "Cut", "X"),
    ("copy", "Copy", "C"),
    ("paste", "Paste", "V"),
    ("select-all", "Select All", "A"),
    ("delete", "Delete", "Backspace"),
    ("find", "Find", "F"),
    ("find-replace", "Find and Replace", "Alt+F"),
    ("find-next", "Find Next", "G"),
    ("find-previous", "Find Previous", "Shift+G"),
    ("duplicates", "Find Duplicates…", "D"),
    ("qrz", "Fill from QRZ…", "L"),
    ("pota", "Stamp Park Reference…", "P"),
    ("settings", "Settings…", ","),
];

/// On the Mac the menu owns the keys. Elsewhere it only shows them.
fn titled(title: &str, keys: &str) -> String {
    if cfg!(target_os = "macos") || keys.is_empty() {
        title.into()
    } else {
        format!("{title}\tCtrl+{keys}")
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let mut by_id = HashMap::new();
    for (id, title, keys) in ITEMS {
        let accelerator =
            (cfg!(target_os = "macos") && !keys.is_empty()).then(|| format!("Cmd+{keys}"));
        by_id.insert(id, MenuItem::with_id(app, id, titled(title, keys), true, accelerator)?);
    }
    let recent = Submenu::new(app, "Open Recent", true)?;
    let line = || PredefinedMenuItem::separator(app);
    let item = |id: &str| -> &dyn IsMenuItem<Wry> { &by_id[id] };
    let quit_keys = cfg!(target_os = "macos").then_some("Cmd+Q");
    let quit_name = if cfg!(target_os = "macos") { "Quit WW8L ADIF Magic" } else { "Exit" };
    // Not the predefined Quit, which ends the app without asking about unsaved logs.
    let quit = MenuItem::with_id(app, "quit", quit_name, true, quit_keys)?;
    let about = PredefinedMenuItem::about(
        app,
        Some("About WW8L ADIF Magic"),
        Some(AboutMetadata {
            name: Some("WW8L ADIF Magic".into()),
            version: Some(app.package_info().version.to_string()),
            copyright: Some("Copyright © 2026 Tim Annable. GPL-3.0-or-later. No warranty.".into()),
            ..Default::default()
        }),
    )?;

    let menu = Menu::new(app)?;
    #[cfg(target_os = "macos")]
    menu.append(&Submenu::with_items(
        app,
        "WW8L ADIF Magic",
        true,
        &[
            &about,
            &line()?,
            item("settings"),
            &line()?,
            &PredefinedMenuItem::hide(app, Some("Hide WW8L ADIF Magic"))?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &line()?,
            &quit,
        ],
    )?)?;

    let file = Submenu::with_items(
        app,
        "File",
        true,
        &[
            item("open"),
            &recent,
            &line()?,
            item("close"),
            item("save"),
            item("save-as"),
            item("revert"),
        ],
    )?;
    if !cfg!(target_os = "macos") {
        file.append_items(&[&line()?, item("settings"), &line()?, &quit])?;
    }
    menu.append(&file)?;
    menu.append(&Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            item("undo"),
            item("redo"),
            &line()?,
            item("cut"),
            item("copy"),
            item("paste"),
            item("select-all"),
            &line()?,
            item("delete"),
            &line()?,
            item("find"),
            item("find-replace"),
            item("find-next"),
            item("find-previous"),
            &line()?,
            item("duplicates"),
            item("qrz"),
        ],
    )?)?;
    menu.append(&Submenu::with_items(app, "POTA", true, &[item("pota")])?)?;
    #[cfg(target_os = "macos")]
    {
        let window = Submenu::with_items(
            app,
            "Window",
            true,
            &[
                &PredefinedMenuItem::minimize(app, None)?,
                &PredefinedMenuItem::maximize(app, Some("Zoom"))?,
            ],
        )?;
        menu.append(&window)?;
        window.set_as_windows_menu_for_nsapp()?;
    }
    #[cfg(not(target_os = "macos"))]
    menu.append(&Submenu::with_items(app, "Help", true, &[&about])?)?;

    app.set_menu(menu)?;
    app.manage(Items { by_id, recent, shown: Mutex::default(), turns: Mutex::default() });
    show_recent(app)
}

pub fn show_recent(app: &AppHandle) -> tauri::Result<()> {
    let recent = &app.state::<Items>().recent;
    while recent.remove_at(0)?.is_some() {}
    let paths = lock(&app.state::<App>().settings).recent.clone();
    for (index, path) in paths.iter().enumerate() {
        let id = format!("recent-{index}");
        recent.append(&MenuItem::with_id(app, id, name_of(path), true, None::<&str>)?)?;
    }
    if !paths.is_empty() {
        recent.append(&PredefinedMenuItem::separator(app)?)?;
    }
    let clear =
        MenuItem::with_id(app, "clear-recent", "Clear Menu", !paths.is_empty(), None::<&str>)?;
    recent.append(&clear)
}

/// What the page in front knows and the menu does not.
#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
pub struct Context {
    /// Counts up. Commands run side by side, so an older one can arrive second, and would
    /// leave the menu describing what was true before.
    turn: u64,
    /// Text is being typed, so the editing items mean the text.
    pub text: bool,
    pub selection: bool,
    /// A dialog is up. Only text editing goes on working.
    pub modal: bool,
}

pub fn refresh(window: &WebviewWindow, context: Context) {
    let app = window.app_handle();
    let state = app.state::<App>();
    if lock(&state.front).as_deref() != Some(window.label()) {
        return;
    }
    let items = app.state::<Items>();
    // Held to the end, so that two of these cannot interleave.
    let mut turns = lock(&items.turns);
    let latest = turns.entry(window.label().into()).or_default();
    if context.turn < *latest {
        return;
    }
    *latest = context.turn;
    let held = state.log(window.label());
    let (undo, redo) = match &held {
        Some(open) => (open.log.undo_name(), open.log.redo_name()),
        None => (None, None),
    };
    let Context { text, selection, modal, .. } = context;
    let grid = held.is_some() && !modal;
    let mut wanted: Vec<(&'static str, String, bool)> = Vec::new();
    for (id, title, keys) in ITEMS {
        let (title, enabled) = match id {
            "undo" if !text => (named(title, undo), grid && undo.is_some()),
            "redo" if !text => (named(title, redo), grid && redo.is_some()),
            "cut" | "copy" | "delete" => (title.into(), text || (grid && selection)),
            "undo" | "redo" | "paste" | "select-all" => (title.into(), text || grid),
            "open" | "settings" | "close" => (title.into(), !modal),
            _ => (title.into(), grid),
        };
        wanted.push((id, titled(&title, keys), enabled));
    }
    drop(held);

    let mut shown = lock(&items.shown);
    for (id, title, enabled) in wanted {
        let now = (title, enabled);
        if shown.get(id) != Some(&now) {
            let item = &items.by_id[id];
            let _ = item.set_text(&now.0);
            let _ = item.set_enabled(now.1);
            shown.insert(id, now);
        }
    }
}

fn named(verb: &str, edit: Option<&str>) -> String {
    edit.map_or_else(|| verb.into(), |edit| format!("{verb} {edit}"))
}

/// With no window in front there is nothing to save or undo.
pub fn no_window(app: &AppHandle) {
    let app = app.clone();
    // Not on the main thread. `refresh` holds `shown` while it waits for that thread.
    std::thread::spawn(move || {
        let items = app.state::<Items>();
        let mut shown = lock(&items.shown);
        shown.clear();
        for (id, item) in &items.by_id {
            let _ = item.set_enabled(matches!(*id, "open" | "settings"));
        }
    });
}

/// Carries out an item, whichever way it was chosen.
pub fn run(app: &AppHandle, window: Option<WebviewWindow>, id: &str) {
    let state = app.state::<App>();
    match id {
        "open" => windows::choose_and_open(app, window),
        "settings" => windows::show_settings(app),
        "quit" => windows::quit(app),
        "close" => {
            if let Some(window) = window {
                let _ = window.close();
            }
        }
        "clear-recent" => {
            let _ = state.change_settings(|settings| settings.recent.clear());
            let _ = show_recent(app);
        }
        _ => {
            if let Some(index) = id.strip_prefix("recent-").and_then(|n| n.parse::<usize>().ok()) {
                let path = lock(&state.settings).recent.get(index).cloned();
                if let Some(path) = path {
                    windows::open_later(app, vec![path]);
                }
            } else if let Some(window) = window {
                let _ = app.emit_to(window.label(), "action", id);
            }
        }
    }
}

/// The right-click menus. The ids are the menu bar's, so there is one meaning for each.
pub fn popup_rows(window: &WebviewWindow, count: usize, can_paste: bool) -> tauri::Result<()> {
    let app = window.app_handle();
    let menu = Menu::new(app)?;
    let some = count > 0;
    let what = match count {
        0 => String::new(),
        1 => " QSO".into(),
        n => format!(" {n} QSOs"),
    };
    for (id, title, enabled) in [
        ("cut", format!("Cut{what}"), some),
        ("copy", format!("Copy{what}"), some),
        ("paste", "Paste".into(), can_paste),
        ("", String::new(), false),
        ("delete", format!("Delete{what}"), some),
    ] {
        if id.is_empty() {
            menu.append(&PredefinedMenuItem::separator(app)?)?;
        } else {
            menu.append(&MenuItem::with_id(app, id, title, enabled, None::<&str>)?)?;
        }
    }
    window.popup_menu(&menu)
}

pub fn popup_column(window: &WebviewWindow, column: &str) -> tauri::Result<()> {
    let app = window.app_handle();
    let title = format!("Delete Column {column}");
    let item = MenuItem::with_id(app, "delete-column", title, true, None::<&str>)?;
    window.popup_menu(&Menu::with_items(app, &[&item])?)
}

#[cfg(feature = "ui-test")]
pub fn shown(app: &AppHandle, id: &str) -> (String, bool) {
    let item = &app.state::<Items>().by_id[id];
    (item.text().unwrap_or_default(), item.is_enabled().unwrap_or(false))
}
