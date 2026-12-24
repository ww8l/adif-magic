//! What the app remembers between launches, and the QRZ password, which is not in it.

use adifmagic_core::files::write_atomically;
use adifmagic_core::qrz::{Credentials, FIELDS};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const RECENT_LIMIT: usize = 10;
/// What someone looking through their password store will search for.
const SERVICE: &str = "com.ww8l.adifmagic.qrz";

/// A window's place, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Ordinary preferences. There is no password field, and there must never be one (§6.5).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub qrz_username: String,
    pub qrz_fields: Vec<String>,
    /// Also write MY_SIG = POTA (§10.2). Off unless asked for.
    pub write_my_sig: bool,
    pub recent: Vec<PathBuf>,
    pub frame: Option<Frame>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            qrz_username: String::new(),
            qrz_fields: FIELDS.map(String::from).to_vec(),
            write_my_sig: false,
            recent: Vec::new(),
            frame: None,
        }
    }
}

impl Settings {
    /// A missing or damaged file means the defaults. Nothing in it is worth refusing to
    /// start over.
    pub fn load(path: &Path) -> Settings {
        Settings::read(path).unwrap_or_default()
    }

    /// `None` for a missing or damaged file.
    pub fn read(path: &Path) -> Option<Settings> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        write_atomically(path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn remember(&mut self, path: &Path) {
        // Linux allows names that are not text. JSON cannot hold one, and one in the list
        // would stop every setting from being saved.
        if path.to_str().is_none() {
            return;
        }
        self.recent.retain(|known| known != path);
        self.recent.insert(0, path.into());
        self.recent.truncate(RECENT_LIMIT);
    }
}

/// The system's own password store: Keychain, Credential Manager or Secret Service. If it
/// refuses, the password is not kept and the user is told. There is no fallback to a file.
pub mod password {
    use super::SERVICE;
    use keyring::{Entry, Error};

    #[cfg(target_os = "macos")]
    pub const STORE: &str = "your Keychain";
    #[cfg(windows)]
    pub const STORE: &str = "Windows Credential Manager";
    #[cfg(not(any(target_os = "macos", windows)))]
    pub const STORE: &str = "your desktop's password store";

    fn explain(verb: &str, error: Error) -> String {
        // Only the kinds that carry no secret are quoted; `BadEncoding` holds the bytes.
        let reason = match error {
            Error::PlatformFailure(cause) | Error::NoStorageAccess(cause) => cause.to_string(),
            Error::TooLong(what, limit) => format!("the {what} is longer than {limit} characters"),
            Error::Invalid(what, why) => format!("the {what} {why}"),
            _ => "it gave an answer that could not be used".into(),
        };
        format!("Could not {verb} the password in {STORE}: {reason}")
    }

    /// `None` when there is none, which is what a fresh install looks like. A store that
    /// refuses is an error, so nobody is told to retype a password that is already there.
    pub fn read(account: &str) -> Result<Option<String>, String> {
        match Entry::new(SERVICE, account).and_then(|entry| entry.get_password()) {
            Ok(password) => Ok(Some(password)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(explain("read", error)),
        }
    }

    pub fn store(account: &str, password: &str) -> Result<(), String> {
        let entry = Entry::new(SERVICE, account);
        entry.and_then(|e| e.set_password(password)).map_err(|e| explain("store", e))
    }

    pub fn remove(account: &str) -> Result<(), String> {
        match Entry::new(SERVICE, account).and_then(|entry| entry.delete_credential()) {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(explain("remove", error)),
        }
    }
}

/// Both halves of the QRZ account, or `None` when the app has not been given one.
pub fn credentials(username: &str) -> Result<Option<Credentials>, String> {
    if username.trim().is_empty() {
        return Ok(None);
    }
    Ok(password::read(username)?
        .map(|password| Credentials { username: username.into(), password })
        .filter(Credentials::is_usable))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_a_damaged_file_means_defaults() {
        let folder =
            std::env::temp_dir().join(format!("adifmagic-settings-{}", std::process::id()));
        let path = folder.join("nested/settings.json");
        assert_eq!(Settings::load(&path), Settings::default());

        let mut settings = Settings { qrz_username: "WW8L".into(), ..Settings::default() };
        settings.remember(Path::new("/logs/a.adi"));
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);

        fs::write(&path, "{not json").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        fs::write(&path, r#"{"write_my_sig": true, "from_a_newer_version": 1}"#).unwrap();
        assert!(Settings::load(&path).write_my_sig);
        fs::remove_dir_all(&folder).unwrap();
    }

    /// Uses the real password store, under a name of its own, and cleans up. Not run by
    /// default: a machine with nobody logged in to it has no store to use.
    #[test]
    #[ignore]
    fn the_password_store_keeps_replaces_and_forgets() {
        let account = "adifmagic-self-test";
        password::remove(account).unwrap();
        assert_eq!(password::read(account), Ok(None));
        password::store(account, "one").unwrap();
        password::store(account, "zwei ü;&").unwrap();
        assert_eq!(password::read(account), Ok(Some("zwei ü;&".into())));
        password::remove(account).unwrap();
        password::remove(account).unwrap();
        assert_eq!(password::read(account), Ok(None));
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_text_does_not_stop_settings_from_saving() {
        use std::os::unix::ffi::OsStrExt;
        let mut settings = Settings::default();
        settings.remember(Path::new(std::ffi::OsStr::from_bytes(b"/logs/caf\xe9.adi")));
        assert!(settings.recent.is_empty());
        assert!(serde_json::to_vec(&settings).is_ok());
    }

    #[test]
    fn recent_files_are_newest_first_without_repeats_and_do_not_pile_up() {
        let mut settings = Settings::default();
        for n in 0..12 {
            settings.remember(Path::new(&format!("/logs/{n}.adi")));
        }
        settings.remember(Path::new("/logs/5.adi"));
        assert_eq!(settings.recent.len(), RECENT_LIMIT);
        assert_eq!(settings.recent[0], Path::new("/logs/5.adi"));
        assert_eq!(settings.recent.iter().filter(|p| p.ends_with("5.adi")).count(), 1);
    }
}
