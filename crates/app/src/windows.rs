//! Opening, closing and quitting.
//!
//! The rule for all of it: a log with changes in it is never let go without asking.

use crate::menu;
use crate::settings::Frame;
use crate::state::{App, OpenLog, Problem, Stamp, lock};
use crate::wording::name_of;
use adifmagic_core::log::Log;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

const SETTINGS: &str = "settings";

fn is_ours(url: &tauri::Url) -> bool {
    url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost")
}

fn builder<'a>(
    app: &'a AppHandle,
    label: &str,
    page: &str,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title("WW8L ADIF Magic")
        // The page never goes anywhere, and neither does a link in it (§6.5).
        .on_navigation(is_ours)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        // Windows: F5 would reload the page, and a cell being typed in would be lost.
        .browser_accelerator_keys(false)
}

/// Opens a window on the welcome screen, or on whatever `opening` puts in it.
fn new_window(app: &AppHandle, opening: Option<OpenLog>) -> tauri::Result<WebviewWindow> {
    let state = app.state::<App>();
    let label = format!("log-{}", state.next_window.fetch_add(1, Ordering::Relaxed));
    if let Some(open) = opening {
        // Before the window exists, so that the page finds it on its first look.
        lock(&state.logs).insert(label.clone(), open);
    }

    let taken: Vec<(f64, f64)> = log_windows(app).iter().filter_map(place).collect();
    // Copied out first: `is_visible` waits for the main thread, which takes this lock
    // whenever a window moves.
    let saved = *lock(&state.frame);
    let mut frame = saved.filter(|frame| is_visible(app, frame));
    if let Some(frame) = &mut frame {
        while taken.iter().any(|(x, y)| (x - frame.x).abs() < 8.0 && (y - frame.y).abs() < 8.0) {
            frame.x += 24.0;
            frame.y += 24.0;
        }
    }

    let window = builder(app, &label, "index.html").min_inner_size(480.0, 240.0).visible(false);
    let window = match frame {
        Some(f) => window.inner_size(f.width, f.height).position(f.x, f.y),
        None => window.inner_size(1000.0, 600.0).center(),
    };
    let built = window.build().inspect_err(|_| {
        lock(&state.logs).remove(&label);
    })?;
    #[cfg(windows)]
    end_session::watch(&built);
    show_title(&built);
    *lock(&state.front) = Some(label);
    built.show()?;
    built.set_focus()?;
    Ok(built)
}

fn place(window: &WebviewWindow) -> Option<(f64, f64)> {
    let scale = window.scale_factor().ok()?;
    let at: LogicalPosition<f64> = window.outer_position().ok()?.to_logical(scale);
    Some((at.x, at.y))
}

/// Whether enough of the title bar would be on a screen to take hold of. A frame saved
/// against a display that has gone is not.
fn is_visible(app: &AppHandle, frame: &Frame) -> bool {
    app.available_monitors().unwrap_or_default().iter().any(|monitor| {
        let scale = monitor.scale_factor();
        let at: LogicalPosition<f64> = monitor.position().to_logical(scale);
        let size: LogicalSize<f64> = monitor.size().to_logical(scale);
        frame.x + frame.width > at.x + 80.0
            && frame.x < at.x + size.width - 80.0
            && frame.y >= at.y
            && frame.y < at.y + size.height - 40.0
    })
}

pub fn log_windows(app: &AppHandle) -> Vec<WebviewWindow> {
    let mut found: Vec<_> =
        app.webview_windows().into_values().filter(|w| w.label() != SETTINGS).collect();
    found.sort_by_key(|w| w.label().to_string());
    found
}

pub fn show_title(window: &WebviewWindow) {
    let state = window.state::<App>();
    let title = match state.log(window.label()) {
        Some(open) if open.log.is_dirty() => format!("{} (edited)", name_of(&open.path)),
        Some(open) => name_of(&open.path),
        None => "WW8L ADIF Magic".into(),
    };
    let _ = window.set_title(&title);
}

// Opening

/// The window a menu item is meant for.
pub fn front(app: &AppHandle) -> Option<WebviewWindow> {
    let label = lock(&app.state::<App>().front).clone()?;
    app.get_webview_window(&label)
}

/// Reads and parses. The stamp is taken first: a write that lands in between is then
/// noticed at the next save.
pub fn read(path: &Path) -> Result<OpenLog, Problem> {
    let path = &path.canonicalize().unwrap_or_else(|_| path.into());
    let name = name_of(path);
    let stamp = Stamp::of(path);
    let bytes = fs::read(path)
        .map_err(|e| Problem::new(format!("{name} could not be opened."), e.to_string()))?;
    let log = Log::open(&bytes).map_err(|e| {
        let detail = format!(
            "{e} Opening it would mean guessing at what those bytes mean. Repair the file in a \
             text editor first."
        );
        Problem::new(format!("{name} could not be opened."), detail)
    })?;
    Ok(OpenLog { log, path: path.clone(), stamp, proposed: None })
}

/// The window already showing this file, if there is one. Two windows on one file would
/// each save over the other's changes.
pub fn window_showing(app: &AppHandle, path: &Path) -> Option<WebviewWindow> {
    let path = path.canonicalize().unwrap_or_else(|_| path.into());
    let state = app.state::<App>();
    let logs = lock(&state.logs);
    let label = logs.iter().find(|(_, open)| open.path == path)?.0.clone();
    drop(logs);
    app.get_webview_window(&label)
}

fn open(app: &AppHandle, path: &Path) -> Result<(), Problem> {
    let state = app.state::<App>();
    // One at a time, from the question whether it is open to the window that shows it. A
    // double-click asks twice, and both would find that it is not.
    let _turn = lock(&state.opening);
    if let Some(window) = window_showing(app, path) {
        let _ = window.unminimize();
        let _ = window.set_focus();
        return Ok(());
    }
    let opened = read(path)?;
    remember(app, &opened.path);

    let empty = log_windows(app).into_iter().find(|w| state.log(w.label()).is_none());
    match empty {
        Some(window) => {
            lock(&state.logs).insert(window.label().into(), opened);
            show_title(&window);
            let _ = window.unminimize();
            let _ = window.set_focus();
            let _ = app.emit_to(window.label(), "opened", ());
        }
        None => {
            new_window(app, Some(opened))
                .map_err(|e| Problem::new("A window could not be opened.", e.to_string()))?;
        }
    }
    Ok(())
}

pub fn remember(app: &AppHandle, path: &Path) {
    // Losing the list of recent files is not worth interrupting anyone over.
    let _ = app.state::<App>().change_settings(|settings| settings.remember(path));
    let _ = menu::show_recent(app);
}

/// Opens files off the main thread: Windows deadlocks if a window is built on it from
/// inside an event.
pub fn open_later(app: &AppHandle, paths: Vec<PathBuf>) {
    let app = app.clone();
    std::thread::spawn(move || {
        for path in paths {
            if let Err(problem) = open(&app, &path) {
                complain(&app, &problem);
            }
        }
        // Started for a file that would not open. With no window at all the app could not
        // be used, and on Windows and Linux could not be ended either.
        if log_windows(&app).is_empty() {
            show_welcome(&app);
        }
    });
}

/// For a problem with no page to show it in.
fn complain(app: &AppHandle, problem: &Problem) {
    let text = format!("{}\n\n{}", problem.title, problem.detail);
    app.dialog().message(text).title("WW8L ADIF Magic").kind(MessageDialogKind::Error).show(|_| {});
}

/// Nothing is greyed out on the Mac: a logger's choice of extension proves nothing
/// (decision 13). Elsewhere the extensions are a filter the operator can switch off.
pub fn choose_and_open(app: &AppHandle, window: Option<WebviewWindow>) {
    #[cfg(feature = "ui-test")]
    if let Some(path) = lock(&app.state::<App>().picks).pop() {
        return open_later(app, vec![path]);
    }
    let mut panel = app.dialog().file().set_title("Open a log");
    if !cfg!(target_os = "macos") {
        panel = panel
            .add_filter("ADIF logs", &["adi", "adif", "txt", "ADI", "ADIF", "TXT"])
            .add_filter("All files", &["*"]);
    }
    if let Some(window) = &window {
        panel = panel.set_parent(window);
    }
    let app = app.clone();
    panel.pick_files(move |chosen| {
        let paths = chosen.unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok());
        open_later(&app, paths.collect());
    });
}

pub fn show_welcome(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<App>();
        let _turn = lock(&state.opening);
        if log_windows(&app).is_empty()
            && let Err(error) = new_window(&app, None)
        {
            complain(&app, &Problem::new("A window could not be opened.", error.to_string()));
        }
    });
}

pub fn show_settings(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(window) = app.get_webview_window(SETTINGS) {
            let _ = window.set_focus();
            return;
        }
        // A window takes the keyboard while it is being made, before its events reach
        // `on_event`, so nothing else would record this.
        let state = app.state::<App>();
        let before = lock(&state.front).replace(SETTINGS.into());
        let window = builder(&app, SETTINGS, "settings.html")
            .title("Settings")
            .inner_size(480.0, 440.0)
            .resizable(false)
            .maximizable(false)
            .center()
            .build();
        match window {
            #[cfg(not(target_os = "macos"))]
            Ok(window) => drop(window.remove_menu()),
            #[cfg(target_os = "macos")]
            Ok(_) => {}
            Err(error) => {
                *lock(&state.front) = before;
                complain(&app, &Problem::new("Settings could not be opened.", error.to_string()))
            }
        }
    });
}

// Closing

pub fn on_event(window: &tauri::Window, event: &WindowEvent) {
    let app = window.app_handle();
    let state = app.state::<App>();
    let label = window.label();
    match event {
        WindowEvent::Focused(true) => *lock(&state.front) = Some(label.into()),
        WindowEvent::Destroyed => {
            lock(&state.front).take_if(|front| front == label);
        }
        _ => {}
    }
    if label == SETTINGS {
        return;
    }
    match event {
        // The page finishes any edit in progress, asks if it must, and then calls
        // `close_window`.
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = app.emit_to(label, "action", "close");
        }
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            if let Some(frame) = frame(window) {
                *lock(&state.frame) = Some(frame);
            }
        }
        WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) => {
            open_later(app, paths.clone());
        }
        WindowEvent::Destroyed => {
            lock(&state.logs).remove(label);
            lock(&state.typing).remove(label);
            if let Some(cancel) = lock(&state.cancel_lookup).remove(label) {
                cancel.store(true, Ordering::Relaxed);
            }
            answer_review(&state, label, true);
            save_frame(&state);
            if log_windows(app).iter().all(|w| w.label() == label) {
                menu::no_window(app);
            }
        }
        _ => {}
    }
}

fn frame(window: &tauri::Window) -> Option<Frame> {
    let unusual = [window.is_minimized(), window.is_maximized(), window.is_fullscreen()];
    if unusual.into_iter().any(|is| is.unwrap_or(true)) {
        return None;
    }
    let scale = window.scale_factor().ok()?;
    let at: LogicalPosition<f64> = window.outer_position().ok()?.to_logical(scale);
    let size: LogicalSize<f64> = window.inner_size().ok()?.to_logical(scale);
    (size.width >= 480.0 && size.height >= 240.0).then_some(Frame {
        x: at.x,
        y: at.y,
        width: size.width,
        height: size.height,
    })
}

pub fn save_frame(state: &App) {
    let frame = *lock(&state.frame);
    if frame != lock(&state.settings).frame {
        let _ = state.change_settings(|settings| settings.frame = frame);
    }
}

// Quitting

#[cfg(target_os = "macos")]
pub fn anything_unsaved(app: &AppHandle) -> bool {
    let state = app.state::<App>();
    log_windows(app).iter().any(|window| state.has_unsaved(window.label()))
}

/// Asks each window with unsaved changes in turn, and quits only if none says no. No
/// window closes until all of them have answered, and one that is edited after answering
/// is asked again.
pub fn quit(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<App>();
        if state.quitting.swap(true, Ordering::SeqCst) {
            return;
        }
        // The state each window may be left in, for those told not to save.
        let mut settled: HashMap<String, u64> = HashMap::new();
        let agreed = loop {
            let unsettled = |window: &WebviewWindow| {
                let label = window.label();
                state.has_unsaved(label)
                    && (state.is_typing(label)
                        || settled.get(label) != state.revision(label).as_ref())
            };
            let Some(window) = log_windows(&app).into_iter().find(unsettled) else { break true };
            let (answer, answered) = mpsc::channel();
            *lock(&state.review) = Some((window.label().into(), answer));
            let _ = window.unminimize();
            let _ = window.set_focus();
            let _ = app.emit_to(window.label(), "action", "review");
            if !answered.recv().unwrap_or(false) {
                break false;
            }
            if let Some(revision) = state.revision(window.label()) {
                settled.insert(window.label().into(), revision);
            }
        };
        *lock(&state.review) = None;
        state.quitting.store(false, Ordering::SeqCst);
        if agreed {
            save_frame(&state);
            app.exit(0);
        }
    });
}

pub fn answer_review(state: &App, label: &str, agreed: bool) {
    let mut review = lock(&state.review);
    if review.as_ref().is_some_and(|(asked, _)| asked == label)
        && let Some((_, answer)) = review.take()
    {
        let _ = answer.send(agreed);
    }
}

/// Quit in the Dock, logging out and shutting down all arrive as `terminate:`, which
/// Tauri obeys without a word. This puts the question back.
#[cfg(target_os = "macos")]
pub mod terminate {
    use super::{AppHandle, anything_unsaved, quit};
    use objc2::ffi::class_addMethod;
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::{MainThreadMarker, sel};
    use objc2_app_kit::NSApplication;
    use std::sync::OnceLock;

    static APP: OnceLock<AppHandle> = OnceLock::new();
    const CANCEL: usize = 0;
    const NOW: usize = 1;

    extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        match APP.get() {
            Some(app) if anything_unsaved(app) => {
                quit(app);
                CANCEL
            }
            _ => NOW,
        }
    }

    /// Call on the main thread, once the app's delegate exists.
    pub fn install(app: &AppHandle) {
        let Some(main) = MainThreadMarker::new() else { return };
        let _ = APP.set(app.clone());
        let application = NSApplication::sharedApplication(main);
        let Some(delegate) = application.delegate() else { return };
        let object: &AnyObject = (*delegate).as_ref();
        // SAFETY: the function has the signature `applicationShouldTerminate:` calls for,
        // and "Q@:@" describes it: returns NSUInteger, takes self, _cmd and one object.
        // If the class ever gains its own version, this leaves that one alone.
        unsafe {
            let imp: Imp = std::mem::transmute(
                should_terminate as extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize,
            );
            let class = std::ptr::from_ref(object.class()).cast_mut();
            class_addMethod(class, sel!(applicationShouldTerminate:), imp, c"Q@:@".as_ptr());
        }
        // Set again, because AppKit may have noted which methods it had.
        application.setDelegate(Some(&delegate));
    }
}

/// Windows asks every window before it signs out, restarts or shuts down, and tao answers
/// yes for all of them. A window with unsaved changes says no here, and Windows then shows
/// its name and the reason, with Cancel and "anyway" as the choices.
#[cfg(windows)]
pub mod end_session {
    use super::{App, Manager, WebviewWindow, lock, name_of};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_ENDSESSION, WM_NCDESTROY, WM_QUERYENDSESSION,
    };
    use windows::core::HSTRING;

    const ID: usize = 0x5757_384c;

    /// A window can only be watched from the thread that made it, which is the main one.
    pub fn watch(window: &WebviewWindow) {
        let watched = window.clone();
        let _ = window.run_on_main_thread(move || {
            let Ok(handle) = watched.hwnd() else { return };
            let data = Box::into_raw(Box::new(watched));
            // SAFETY: the box lives until `WM_NCDESTROY`, the last message a window gets,
            // or is taken back here if the window is not being watched after all.
            unsafe {
                if !SetWindowSubclass(handle, Some(answer), ID, data as usize).as_bool() {
                    drop(Box::from_raw(data));
                }
            }
        });
    }

    unsafe extern "system" fn answer(
        handle: HWND,
        message: u32,
        wide: WPARAM,
        long: LPARAM,
        _: usize,
        data: usize,
    ) -> LRESULT {
        let window = data as *mut WebviewWindow;
        // SAFETY: `data` is the box from `watch`, freed only in the last arm.
        unsafe {
            match message {
                WM_QUERYENDSESSION => {
                    if let Some(reason) = reason(&*window) {
                        let _ = ShutdownBlockReasonCreate(handle, &HSTRING::from(reason));
                        return LRESULT(0);
                    }
                }
                // Someone chose Cancel, or another app said no.
                WM_ENDSESSION if wide.0 == 0 => {
                    let _ = ShutdownBlockReasonDestroy(handle);
                }
                WM_NCDESTROY => {
                    let _ = RemoveWindowSubclass(handle, Some(answer), ID);
                    drop(Box::from_raw(window));
                }
                _ => {}
            }
            DefSubclassProc(handle, message, wide, long)
        }
    }

    fn reason(window: &WebviewWindow) -> Option<String> {
        let state = window.state::<App>();
        if !state.has_unsaved(window.label()) {
            return None;
        }
        let name = lock(&state.logs).get(window.label()).map(|open| name_of(&open.path))?;
        // Windows refuses a reason of more than 256 characters.
        let name: String = name.chars().take(100).collect();
        Some(format!("{name} has changes that have not been saved."))
    }
}
