//! Writing a file without ever leaving half of one behind.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// Writes to a temporary file beside the target and renames it into place, so a full
/// disk or a pulled plug leaves the old file as it was (§6.4).
pub fn write_atomically(target: &Path, bytes: &[u8]) -> io::Result<()> {
    // Through a symlink to the real file; renaming onto the link would replace the link.
    let target = fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
    if target.is_dir() {
        return Err(io::Error::new(io::ErrorKind::IsADirectory, "a folder has that name"));
    }

    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = format!(".adifmagic-{}-{unique}.tmp", std::process::id());
    let temporary = target.with_file_name(name);

    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(bytes)?;
        if let Ok(existing) = fs::metadata(&target) {
            file.set_permissions(existing.permissions())?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
