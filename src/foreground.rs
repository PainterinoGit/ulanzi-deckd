//! Which program is in front, and which programs have a window: for the pages that follow a program.

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Exe file name of the window's process; None when Windows does not say.
fn exe(window: HWND) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    // SAFETY: the buffer and its length belong together; the handle is closed again.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
    }
    String::from_utf16_lossy(&path[..len as usize]).rsplit('\\').next().map(str::to_string)
}

pub fn current() -> Option<String> {
    // SAFETY: no arguments; a null window is checked.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() { None } else { exe(window) }
}

/// By name, once each, without Windows' own window hosts: not programs anyone would give a page.
fn tidy(mut found: Vec<String>) -> Vec<String> {
    found.retain(|n| !["TextInputHost.exe", "ApplicationFrameHost.exe"].iter().any(|h| h.eq_ignore_ascii_case(n)));
    found.sort_by_key(|n| n.to_lowercase());
    found.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());
    found
}

/// Programs with a window on the desktop or the taskbar, by name.
pub fn open() -> Vec<String> {
    unsafe extern "system" fn each(window: HWND, found: LPARAM) -> windows_sys::core::BOOL {
        // SAFETY: `found` is the vector below, which outlives the enumeration.
        let found = unsafe { &mut *(found as *mut Vec<String>) };
        let listed = unsafe {
            IsWindowVisible(window) != 0 && GetWindowTextLengthW(window) > 0 && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
        };
        if listed {
            found.extend(exe(window));
        }
        1
    }
    let mut found: Vec<String> = Vec::new();
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(each), &mut found as *mut Vec<String> as LPARAM) };
    tidy(found)
}

#[cfg(test)]
mod tests {
    #[test]
    fn list_without_windows_hosts_sorted_once_each() {
        let found = ["obs64.exe", "TextInputHost.exe", "Photoshop.exe", "applicationframehost.exe", "OBS64.exe"];
        assert_eq!(super::tidy(found.map(String::from).to_vec()), ["obs64.exe", "Photoshop.exe"]);
    }
}
