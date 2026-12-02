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

/// Like `single_instance`, but waits up to `timeout` for a predecessor that is just exiting (restart).
pub fn single_instance_wait(name: &str, timeout: std::time::Duration) -> Option<Instance> {
    let until = std::time::Instant::now() + timeout;
    loop {
        if let Some(i) = single_instance(name) {
            return Some(i);
        }
        if std::time::Instant::now() >= until {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Restart hand-over: releases the mutex, then `spawn`s the successor; if that fails, takes the mutex back.
/// true = the successor runs, this process should exit.
pub fn hand_over(instance: &mut Option<Instance>, name: &str, spawn: &dyn Fn() -> bool) -> bool {
    *instance = None; // closes the mutex handle
    if spawn() {
        return true;
    }
    *instance = single_instance(name);
    false
}

/// The exe to restart into: the copy "Start with Windows" just installed, else the running one
/// (a newer exe started from Downloads must not restart into an older installed copy).
pub fn restart_exe(copied_to: Option<std::path::PathBuf>, current: std::path::PathBuf) -> std::path::PathBuf {
    copied_to.unwrap_or(current)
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
    fn single_instance_wait_gets_mutex_after_release() {
        let name = format!("Local\\deckd-test-wait-{}", std::process::id());
        let first = single_instance(&name).unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            drop(first);
        });
        let got = single_instance_wait(&name, std::time::Duration::from_secs(1));
        assert!(got.is_some());
        t.join().unwrap();
    }

    #[test]
    fn single_instance_wait_times_out() {
        let name = format!("Local\\deckd-test-busy-{}", std::process::id());
        let _held = single_instance(&name).unwrap();
        let t = std::time::Instant::now();
        // The held mutex belongs to this process: CreateMutex reports ERROR_ALREADY_EXISTS, as for another deckd.
        assert!(single_instance_wait(&name, std::time::Duration::from_millis(300)).is_none());
        assert!(t.elapsed() >= std::time::Duration::from_millis(300));
    }

    #[test]
    fn restart_failure_keeps_running() {
        let name = format!("Local\\deckd-test-handover-{}", std::process::id());
        let mut inst = single_instance(&name);
        assert!(!hand_over(&mut inst, &name, &|| false));
        assert!(inst.is_some(), "spawn failed: this process holds the mutex again");
        assert!(single_instance(&name).is_none());
        assert!(hand_over(&mut inst, &name, &|| true));
        assert!(inst.is_none(), "successor started: mutex released for it");
        assert!(single_instance(&name).is_some());
    }

    #[test]
    fn restart_prefers_fresh_copy_then_current() {
        use std::path::PathBuf;
        let (cur, inst) = (PathBuf::from(r"C:\Downloads\deckd.exe"), PathBuf::from(r"C:\L\deckd\deckd.exe"));
        assert_eq!(restart_exe(Some(inst.clone()), cur.clone()), inst);
        assert_eq!(restart_exe(None, cur.clone()), cur);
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
