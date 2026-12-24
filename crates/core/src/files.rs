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

    // Replacing a file needs leave to change its folder and none to change the file, so a
    // log somebody has protected has to be noticed here.
    match OpenOptions::new().write(true).open(&target) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            return Err(io::Error::new(e.kind(), "the file is read-only"));
        }
        Err(e) => return Err(e),
    }

    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = format!(".adifmagic-{}-{unique}.tmp", std::process::id());
    let temporary = target.with_file_name(name);

    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(bytes)?;
        if let Ok(existing) = fs::metadata(&target) {
            keep_what_is_attached(&target, &existing, &file);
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

/// Carries over what belongs to the file and is not in it: Finder tags and comments, and
/// when it was made. Not every disk can hold these, and that is no reason not to save.
#[cfg(target_os = "macos")]
fn keep_what_is_attached(target: &Path, existing: &fs::Metadata, file: &fs::File) {
    use std::os::darwin::fs::FileTimesExt;
    use std::os::fd::AsRawFd;

    const ACCESS_LIST: u32 = 1 << 0;
    const ATTRIBUTES: u32 = 1 << 2;
    unsafe extern "C" {
        fn fcopyfile(from: i32, to: i32, state: *mut std::ffi::c_void, flags: u32) -> i32;
    }
    if let Ok(old) = fs::File::open(target) {
        // SAFETY: both files are open for the length of the call, and a null state is
        // documented as meaning none.
        unsafe {
            fcopyfile(
                old.as_raw_fd(),
                file.as_raw_fd(),
                std::ptr::null_mut(),
                ACCESS_LIST | ATTRIBUTES,
            )
        };
    }
    if let Ok(made) = existing.created() {
        let _ = file.set_times(fs::FileTimes::new().set_created(made));
    }
}

#[cfg(not(target_os = "macos"))]
fn keep_what_is_attached(_: &Path, _: &fs::Metadata, _: &fs::File) {}
