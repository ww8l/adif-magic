//! Everything the app holds while it runs.

use crate::settings::{Frame, Settings};
use adifmagic_core::log::Log;
use adifmagic_core::qrz::ProposedFill;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

/// Something that went wrong, for the page to show. `detail` may be empty.
#[derive(Clone, Debug, Serialize)]
pub struct Problem {
    pub title: String,
    pub detail: String,
}

impl Problem {
    pub fn new(title: impl Into<String>, detail: impl Into<String>) -> Problem {
        Problem { title: title.into(), detail: detail.into() }
    }
}

/// Enough about a file on disk to notice that something else has written to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp(u64, Option<SystemTime>);

impl Stamp {
    pub fn of(path: &Path) -> Option<Stamp> {
        let found = fs::metadata(path).ok()?;
        Some(Stamp(found.len(), found.modified().ok()))
    }
}

/// One log in one window.
pub struct OpenLog {
    pub log: Log,
    pub path: PathBuf,
    /// The file as this app last read or wrote it.
    pub stamp: Option<Stamp>,
    /// QRZ values waiting for the operator's yes, and the revision they were for.
    pub proposed: Option<(u64, Vec<ProposedFill>)>,
}

#[derive(Default)]
pub struct App {
    /// By window label. A window with no entry is showing the welcome screen.
    pub logs: Mutex<HashMap<String, OpenLog>>,
    /// Windows with a cell being typed in, which the log does not know about yet.
    pub typing: Mutex<HashMap<String, bool>>,
    /// The window the menu bar speaks for: the last one to have the keyboard. Asking which
    /// has it now finds none while a panel or another app does, and the command is lost.
    pub front: Mutex<Option<String>>,
    pub settings: Mutex<Settings>,
    pub settings_path: PathBuf,
    pub frame: Mutex<Option<Frame>>,
    pub next_window: AtomicUsize,
    /// Held while a file is being opened or the welcome window made. Never taken on the
    /// main thread, which opening waits for.
    pub opening: Mutex<()>,
    pub cancel_lookup: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// Set while quitting asks each window in turn.
    pub quitting: AtomicBool,
    pub review: Mutex<Option<(String, Sender<bool>)>>,
    /// Kept for the life of the app: on Linux the text goes when its owner does.
    pub clipboard: Mutex<Option<arboard::Clipboard>>,
    /// Files the test script has chosen in place of the system's panels.
    #[cfg(feature = "ui-test")]
    pub picks: Mutex<Vec<PathBuf>>,
    /// A page has loaded far enough to ask what to show.
    #[cfg(feature = "ui-test")]
    pub page_asked: AtomicBool,
}

impl App {
    pub fn log(&self, label: &str) -> Option<Held<'_>> {
        let logs = lock(&self.logs);
        logs.contains_key(label).then(|| Held { logs, label: label.into() })
    }

    pub fn has_unsaved(&self, label: &str) -> bool {
        lock(&self.logs).get(label).is_some_and(|open| open.log.is_dirty()) || self.is_typing(label)
    }

    pub fn is_typing(&self, label: &str) -> bool {
        lock(&self.typing).get(label).copied().unwrap_or(false)
    }

    pub fn revision(&self, label: &str) -> Option<u64> {
        lock(&self.logs).get(label).map(|open| open.log.revision())
    }

    /// Changes what is on disk, not only what this copy of the app remembers. On Windows and
    /// Linux several can run at once, and each would put back what another had changed.
    pub fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<(), Problem> {
        let mut settings = lock(&self.settings);
        if let Some(latest) = Settings::read(&self.settings_path) {
            *settings = latest;
        }
        change(&mut settings);
        settings
            .save(&self.settings_path)
            .map_err(|e| Problem::new("The settings could not be saved.", e.to_string()))
    }
}

/// A panic elsewhere should not take every other window's log with it (§6.4).
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One window's log, locked.
pub struct Held<'a> {
    logs: MutexGuard<'a, HashMap<String, OpenLog>>,
    label: String,
}

impl std::ops::Deref for Held<'_> {
    type Target = OpenLog;
    fn deref(&self) -> &OpenLog {
        &self.logs[&self.label]
    }
}

impl std::ops::DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut OpenLog {
        self.logs.get_mut(&self.label).expect("checked when it was locked")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_copies_of_the_app_keep_each_others_settings() {
        let settings_path =
            std::env::temp_dir().join(format!("adifmagic-copies-{}.json", std::process::id()));
        let copy = || App { settings_path: settings_path.clone(), ..App::default() };
        let (one, two) = (copy(), copy());
        two.change_settings(|settings| settings.qrz_username = "WW8L".into()).unwrap();
        one.change_settings(|settings| settings.write_my_sig = true).unwrap();
        let kept = Settings::load(&settings_path);
        assert_eq!((kept.qrz_username.as_str(), kept.write_my_sig), ("WW8L", true));
        fs::remove_file(&settings_path).unwrap();
    }

    #[test]
    fn a_file_changed_or_removed_elsewhere_is_noticed() {
        let path = std::env::temp_dir().join(format!("adifmagic-stamp-{}", std::process::id()));
        fs::write(&path, "one").unwrap();
        let before = Stamp::of(&path);
        assert!(before.is_some());
        assert_eq!(Stamp::of(&path), before);
        fs::write(&path, "three").unwrap();
        assert_ne!(Stamp::of(&path), before);
        fs::remove_file(&path).unwrap();
        assert_eq!(Stamp::of(&path), None);
    }
}
