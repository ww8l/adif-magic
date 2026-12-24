//! WW8L ADIF Magic for macOS, Windows and Linux (decision 20).
//!
//! What an edit means to a log is the core's business. This is windows, menus, dialogs,
//! the password store and the one network connection.

// No console window beside the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod menu;
mod network;
mod settings;
mod state;
#[cfg(feature = "ui-test")]
mod ui_test;
mod windows;
mod wording;

use settings::Settings;
use state::{App, lock};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Manager, RunEvent};

/// Files the system asked for before the app was ready for them, which is when a Mac
/// delivers the one that launched it. `None` once `setup` has taken them.
struct Early(Mutex<Option<Vec<PathBuf>>>);

fn main() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::Builder::new().open_js_links_on_click(false).build())
        .manage(Early(Mutex::new(Some(Vec::new()))))
        .setup(|app| {
            let handle = app.handle();
            let settings_path = settings_path(handle)?;
            let settings = Settings::load(&settings_path);
            app.manage(App {
                frame: Mutex::new(settings.frame),
                settings: Mutex::new(settings),
                settings_path,
                ..App::default()
            });
            menu::build(handle)?;
            #[cfg(target_os = "macos")]
            windows::terminate::install(handle);
            #[cfg(feature = "ui-test")]
            ui_test::start(handle);

            let mut files: Vec<PathBuf> = std::env::args_os()
                .skip(1)
                .filter(|argument| !argument.to_string_lossy().starts_with('-'))
                .map(PathBuf::from)
                .collect();
            files.extend(lock(&app.state::<Early>().0).take().unwrap_or_default());
            if files.is_empty() {
                windows::show_welcome(handle);
            } else {
                windows::open_later(handle, files);
            }
            Ok(())
        })
        .on_menu_event(|app, event| {
            menu::run(app, windows::front(app), event.id().as_ref());
        })
        .on_window_event(windows::on_event)
        .invoke_handler(tauri::generate_handler![
            commands::screen,
            commands::rows,
            commands::widest,
            commands::context,
            commands::typing,
            commands::menu_action,
            commands::open_recent,
            commands::set_value,
            commands::sort,
            commands::undo,
            commands::redo,
            commands::delete_rows,
            commands::delete_column,
            commands::clipboard_write,
            commands::clipboard_read,
            commands::copy_rows,
            commands::paste_rows,
            commands::popup_rows,
            commands::popup_column,
            commands::find,
            commands::replace,
            commands::save,
            commands::save_as,
            commands::revert,
            commands::close_window,
            commands::review_answer,
            commands::duplicates,
            commands::pota_parks,
            commands::pota_destination,
            commands::pota_write,
            commands::qrz_prepare,
            commands::qrz_lookup,
            commands::qrz_cancel,
            commands::qrz_fill,
            commands::preferences,
            commands::store_qrz,
            commands::remove_qrz,
            commands::set_write_my_sig,
            #[cfg(feature = "ui-test")]
            ui_test::test_pick,
            #[cfg(feature = "ui-test")]
            ui_test::test_read,
            #[cfg(feature = "ui-test")]
            ui_test::test_write,
            #[cfg(feature = "ui-test")]
            ui_test::test_done,
            #[cfg(feature = "ui-test")]
            ui_test::test_menu,
            #[cfg(feature = "ui-test")]
            ui_test::test_windows,
            #[cfg(feature = "ui-test")]
            ui_test::test_eval,
            #[cfg(all(feature = "ui-test", windows))]
            ui_test::test_sign_out,
            #[cfg(all(feature = "ui-test", target_os = "macos"))]
            ui_test::test_key,
            #[cfg(all(feature = "ui-test", target_os = "macos"))]
            ui_test::test_popup,
        ]);

    let app = builder.build(tauri::generate_context!()).expect("the app could not start");
    app.run(|_app, event| match event {
        // The last window has closed. A Mac app stays; anything else is finished.
        RunEvent::ExitRequested { code: None, api, .. } if cfg!(target_os = "macos") => {
            api.prevent_exit();
        }
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => {
            let files: Vec<_> = urls.iter().filter_map(|url| url.to_file_path().ok()).collect();
            match lock(&_app.state::<Early>().0).as_mut() {
                Some(early) => early.extend(files),
                None => windows::open_later(_app, files),
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { has_visible_windows: false, .. } => windows::show_welcome(_app),
        _ => {}
    });
}

fn settings_path(app: &tauri::AppHandle) -> tauri::Result<PathBuf> {
    #[cfg(feature = "ui-test")]
    if let Some(path) = std::env::var_os("ADIFMAGIC_SETTINGS") {
        return Ok(path.into());
    }
    Ok(app.path().app_config_dir()?.join("settings.json"))
}
