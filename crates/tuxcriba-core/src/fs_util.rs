//! Crash-safe file writing.
//!
//! Writes go to a unique temporary file in the destination directory, are
//! flushed with `sync_all()`, and are then atomically swapped into place.
//! This is the building block for both config files (M0) and document pairs
//! (M2), where `.tux` and its `.txt` twin must never be left half-written.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Error, Result};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `bytes` to `path` atomically, including a file and parent-dir sync.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path.file_name().ok_or_else(|| {
        Error::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "destination has no file name",
        ))
    })?;
    let temp = parent.join(format!(
        "{}.tmp-{}-{}",
        file_name.to_string_lossy(),
        std::process::id(),
        nonce
    ));

    let result = (|| -> Result<()> {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        atomic_replace(&temp, path)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Atomically replace `destination` with `temp`, then sync the parent directory.
///
/// On Windows `fs::rename` fails when the destination exists, so `MoveFileExW`
/// with `MOVEFILE_REPLACE_EXISTING` is used instead.
pub fn atomic_replace(temp: &Path, destination: &Path) -> Result<()> {
    replace_file(temp, destination)?;
    sync_parent_dir(destination);
    Ok(())
}

#[cfg(windows)]
fn replace_file(temp: &Path, destination: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let to_wide = |p: &Path| -> Vec<u16> {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let src = to_wide(temp);
    let dst = to_wide(destination);

    // SAFETY: both pointers are nul-terminated UTF-16 strings valid for this call.
    let ok = unsafe {
        MoveFileExW(
            src.as_ptr(),
            dst.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        return Err(Error::Io(std::io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn replace_file(temp: &Path, destination: &Path) -> Result<()> {
    fs::rename(temp, destination)?;
    Ok(())
}

#[cfg(windows)]
fn sync_parent_dir(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let Some(parent) = path.parent() else { return };
    let wide: Vec<u16> = parent
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: `wide` is nul-terminated; all handles are closed below.
    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        );
        if handle != INVALID_HANDLE_VALUE {
            let _ = FlushFileBuffers(handle);
            let _ = CloseHandle(handle);
        }
    }
}

#[cfg(not(windows))]
fn sync_parent_dir(path: &Path) {
    if let Some(parent) = path.parent() {
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_creates_and_overwrites_file() {
        let dir = std::env::temp_dir().join(format!("tuxcriba-atomic-{}", std::process::id()));
        let file = dir.join("sample.toml");

        atomic_write(&file, b"first").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"first");
        atomic_write(&file, b"second version").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"second version");

        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");

        fs::remove_dir_all(&dir).unwrap();
    }
}
