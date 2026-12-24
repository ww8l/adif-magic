//! Lets a script drive the real windows. Compiled only with the `ui-test` feature, which
//! Scripts/ui-test.sh turns on and nothing else does.

use crate::state::{App, lock};
use crate::windows::log_windows;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

pub fn start(app: &AppHandle) {
    let Some(script) = std::env::var_os("ADIFMAGIC_UI_TEST") else { return };
    let script = std::fs::read_to_string(script).expect("the test script");
    let app = app.clone();
    std::thread::spawn(move || {
        let ready = || app.state::<App>().page_asked.load(Ordering::SeqCst);
        // A web view's first start on a slow machine takes many seconds.
        for _ in 0..600 {
            if ready() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        match log_windows(&app).into_iter().next() {
            Some(window) if ready() => {
                // For the window to come to the front and the page to draw.
                std::thread::sleep(Duration::from_millis(1500));
                window.eval(&script).expect("the script starts");
                std::thread::sleep(Duration::from_secs(120));
                eprintln!("the test script did not finish");
            }
            Some(_) => eprintln!("there is a window, and its page never loaded"),
            None => eprintln!("no window appeared"),
        }
        app.exit(2);
    });
}

/// Answers the next file panel.
#[tauri::command(async)]
pub fn test_pick(state: State<App>, path: PathBuf) {
    lock(&state.picks).push(path);
}

#[tauri::command(async)]
pub fn test_read(path: PathBuf) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn test_write(path: PathBuf, text: String) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn test_done(app: AppHandle, passed: bool, report: String) {
    println!("{report}");
    app.exit(if passed { 0 } else { 1 });
}

/// Presses Command and a key, by handing the app the event a keyboard would: the web view
/// sees it first and the menu bar second, as in real use. Made by Core Graphics and only
/// then turned into AppKit's kind, because AppKit does not match Shift on one of its own.
#[cfg(target_os = "macos")]
#[tauri::command]
pub fn test_key(key: String, shift: bool, option: bool) {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{MainThreadMarker, class, msg_send};
    use objc2_app_kit::NSApplication;
    use std::ffi::c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreateKeyboardEvent(
            source: *const c_void,
            key: u16,
            down: bool,
        ) -> *mut AnyObject;
        fn CGEventSetFlags(event: *mut AnyObject, flags: u64);
        fn CFRelease(object: *const c_void);
    }

    let code = match key.to_lowercase().as_str() {
        "a" => 0,
        "f" => 3,
        "z" => 6,
        "x" => 7,
        "c" => 8,
        "v" => 9,
        "\u{8}" => 51,
        other => panic!("no key code for {other}"),
    };
    let flags = 1 << 20 | u64::from(shift) << 17 | u64::from(option) << 19;
    let application = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    // SAFETY: a CGEvent is an object as far as the Objective-C runtime is concerned, the
    // event is not null, and it is released once.
    unsafe {
        let made = CGEventCreateKeyboardEvent(std::ptr::null(), code, true);
        CGEventSetFlags(made, flags);
        let event: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), performSelector: objc2::sel!(eventWithCGEvent:), withObject: made];
        if let Some(event) = event {
            let _: () = msg_send![&application, sendEvent: &*event];
        }
        CFRelease(made.cast());
    }
}

/// Chooses an item of the next right-click menu, once it is open. Made-up keys do not reach
/// a menu that is being tracked, so this asks the menu itself, through AppKit.
#[cfg(target_os = "macos")]
#[tauri::command]
pub fn test_popup(item: isize) {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ClassBuilder, NSObject, Sel};
    use objc2::{ClassType, class, msg_send, sel};
    use std::sync::Once;
    use std::sync::atomic::{AtomicIsize, Ordering};

    static WANTED: AtomicIsize = AtomicIsize::new(-1);
    static ONCE: Once = Once::new();

    extern "C-unwind" fn opened(this: &AnyObject, _: Sel, note: &AnyObject) {
        if WANTED.load(Ordering::SeqCst) < 0 {
            return;
        }
        // SAFETY: ordinary messages with the types AppKit documents, on the main thread.
        // Common modes, because the run loop is in the menu's own mode while it is open.
        unsafe {
            let menu: Retained<AnyObject> = msg_send![note, object];
            let mode: Retained<AnyObject> = msg_send![class!(NSString), stringWithUTF8String: c"kCFRunLoopCommonModes".as_ptr()];
            let modes: Retained<AnyObject> = msg_send![class!(NSArray), arrayWithObject: &*mode];
            let _: () = msg_send![this, performSelector: sel!(choose:), withObject: &*menu,
                afterDelay: 0.2f64, inModes: &*modes];
        }
    }
    extern "C-unwind" fn choose(_: &AnyObject, _: Sel, menu: &AnyObject) {
        let item = WANTED.swap(-1, Ordering::SeqCst);
        // SAFETY: as above.
        unsafe {
            let _: () = msg_send![menu, cancelTrackingWithoutAnimation];
            let _: () = msg_send![menu, performActionForItemAtIndex: item];
        }
    }

    WANTED.store(item, Ordering::SeqCst);
    ONCE.call_once(|| {
        let mut builder = ClassBuilder::new(c"UiTestMenuWatcher", NSObject::class()).unwrap();
        // SAFETY: both methods take one object and return nothing, as declared.
        unsafe {
            builder.add_method(sel!(opened:), opened as extern "C-unwind" fn(_, _, _));
            builder.add_method(sel!(choose:), choose as extern "C-unwind" fn(_, _, _));
            let watcher: Retained<AnyObject> = msg_send![builder.register(), new];
            let name: Retained<AnyObject> = msg_send![class!(NSString),
                stringWithUTF8String: c"NSMenuDidBeginTrackingNotification".as_ptr()];
            let center: Retained<AnyObject> =
                msg_send![class!(NSNotificationCenter), defaultCenter];
            let anything: Option<&AnyObject> = None;
            let _: () = msg_send![&*center, addObserver: &*watcher, selector: sel!(opened:),
                name: &*name, object: anything];
            // Needed until the app ends.
            std::mem::forget(watcher);
        }
    });
}

/// Every window's label.
#[tauri::command(async)]
pub fn test_windows(app: AppHandle) -> Vec<String> {
    app.webview_windows().into_keys().collect()
}

/// Runs a script in another window.
#[tauri::command(async)]
pub fn test_eval(app: AppHandle, label: String, script: String) {
    app.get_webview_window(&label).expect("a window of that name").eval(script).unwrap();
}

/// Asks a window whether Windows may sign out, then says that it will not after all.
/// Answers with the reason for a no.
#[cfg(windows)]
#[tauri::command(async)]
pub fn test_sign_out(window: tauri::WebviewWindow) -> Option<String> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Shutdown::ShutdownBlockReasonQuery;
    use windows::Win32::UI::WindowsAndMessaging::{
        ENDSESSION_LOGOFF, SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION,
    };
    use windows::core::PWSTR;

    let handle = window.hwnd().unwrap();
    let why = LPARAM(ENDSESSION_LOGOFF as isize);
    // SAFETY: plain messages to a window that exists, and a buffer of the length given.
    unsafe {
        let yes = SendMessageW(handle, WM_QUERYENDSESSION, Some(WPARAM(0)), Some(why)).0 != 0;
        let mut text = [0u16; 300];
        let mut length = text.len() as u32;
        let reason = ShutdownBlockReasonQuery(handle, Some(PWSTR(text.as_mut_ptr())), &mut length);
        SendMessageW(handle, WM_ENDSESSION, Some(WPARAM(0)), Some(why));
        if yes {
            return None;
        }
        reason.expect("a reason for the no");
        Some(PWSTR(text.as_mut_ptr()).to_string().unwrap())
    }
}

/// What a menu item says, and whether it can be chosen.
#[tauri::command(async)]
pub fn test_menu(app: AppHandle, id: String) -> (String, bool) {
    crate::menu::shown(&app, &id)
}
