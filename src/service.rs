//! Running as a background service: one instance only, bounded log.
use std::path::Path;

/// Holds the named mutex for the process lifetime.
pub struct Instance(#[allow(dead_code)] isize);

/// None when another deckd already holds `name` (autostart + manual start must not fight over the deck).
pub fn single_instance(name: &str) -> Option<Instance> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let h = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
    if h.is_null() {
        return None;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(h) };
        return None;
    }
    Some(Instance(h as isize))
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0 as _) };
    }
}

/// Moves a log over `max` bytes to `<name>.old.log` (one predecessor is kept).
pub fn rotate_log(path: &Path, max: u64) -> std::io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > max) {
        std::fs::rename(path, path.with_extension("old.log"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_instance_is_refused() {
        let name = format!("Local\\deckd-test-{}", std::process::id());
        let first = single_instance(&name);
        assert!(first.is_some());
        assert!(single_instance(&name).is_none());
        drop(first);
    }

    #[test]
    fn rotate_log_moves_big_file_and_keeps_small() {
        let dir = std::env::temp_dir().join(format!("deckd-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("deckd.log");
        std::fs::write(&log, vec![b'x'; 10]).unwrap();
        rotate_log(&log, 100).unwrap();
        assert!(log.exists() && !dir.join("deckd.old.log").exists());
        std::fs::write(&log, vec![b'x'; 200]).unwrap();
        rotate_log(&log, 100).unwrap();
        assert!(!log.exists());
        assert_eq!(std::fs::metadata(dir.join("deckd.old.log")).unwrap().len(), 200);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
