//! Ulanzi Studio and deckd must not drive the deck at the same time.

/// Names of all running processes (Toolhelp snapshot).
pub fn process_names() -> Vec<String> {
    processes().into_iter().map(|(_, n)| n).collect()
}

/// (pid, exe name) of all running processes.
fn processes() -> Vec<(u32, String)> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut names = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap as isize == -1 {
            return names;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            names.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..len])));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    names
}

pub fn ulanzi_running() -> bool {
    process_names().iter().any(|n| n.eq_ignore_ascii_case("UlanziDeck.exe"))
}

/// Process access for quitting Ulanzi Studio (faked in tests).
pub trait Procs {
    /// Asks every Ulanzi Studio window to close (like clicking X).
    fn close_windows(&mut self);
    fn running(&mut self) -> bool;
    /// Hard stop, only after closing did not work.
    fn terminate(&mut self);
}

/// Closes Ulanzi Studio politely, waits up to `timeout`, then stops it; true when it is gone.
pub fn quit_with(p: &mut dyn Procs, timeout: std::time::Duration) -> bool {
    p.close_windows();
    let until = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < until {
        if !p.running() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    p.terminate();
    std::thread::sleep(std::time::Duration::from_millis(300));
    !p.running()
}

/// The real Ulanzi Studio processes.
pub struct UlanziProcs;

fn ulanzi_pids() -> Vec<u32> {
    processes().into_iter().filter(|(_, n)| n.eq_ignore_ascii_case("UlanziDeck.exe")).map(|(p, _)| p).collect()
}

impl Procs for UlanziProcs {
    fn close_windows(&mut self) {
        use windows_sys::Win32::Foundation::*;
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        unsafe extern "system" fn each(hwnd: HWND, pids: LPARAM) -> windows_sys::core::BOOL {
            let pids = unsafe { &*(pids as *const Vec<u32>) };
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pids.contains(&pid) {
                unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
            }
            1
        }
        let pids = ulanzi_pids();
        unsafe { EnumWindows(Some(each), &pids as *const Vec<u32> as LPARAM) };
    }
    fn running(&mut self) -> bool {
        !ulanzi_pids().is_empty()
    }
    fn terminate(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        for pid in ulanzi_pids() {
            unsafe {
                let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
                if !h.is_null() {
                    TerminateProcess(h, 1);
                    CloseHandle(h);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake { alive: bool, closes_on_request: bool, terminated: bool, polls: u32 }
    impl Procs for Fake {
        fn close_windows(&mut self) {
            if self.closes_on_request {
                self.alive = false;
            }
        }
        fn running(&mut self) -> bool {
            self.polls += 1;
            self.alive
        }
        fn terminate(&mut self) {
            self.terminated = true;
            self.alive = false;
        }
    }

    #[test]
    fn quit_ulanzi_closes_politely_first() {
        let mut f = Fake { alive: true, closes_on_request: true, terminated: false, polls: 0 };
        assert!(quit_with(&mut f, std::time::Duration::from_millis(500)));
        assert!(!f.terminated);
    }

    #[test]
    fn quit_ulanzi_terminates_after_timeout() {
        let mut f = Fake { alive: true, closes_on_request: false, terminated: false, polls: 0 };
        let t = std::time::Instant::now();
        assert!(quit_with(&mut f, std::time::Duration::from_millis(300)));
        assert!(f.terminated && t.elapsed() >= std::time::Duration::from_millis(300));
    }

    #[test]
    fn sees_own_process() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_string_lossy().to_string();
        assert!(super::process_names().iter().any(|n| n.eq_ignore_ascii_case(&me)), "{me} not listed");
    }
}
