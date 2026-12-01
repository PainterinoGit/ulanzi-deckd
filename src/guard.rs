//! Ulanzi Studio and deckd must not drive the deck at the same time.

/// Names of all running processes (Toolhelp snapshot).
pub fn process_names() -> Vec<String> {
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
            names.push(String::from_utf16_lossy(&e.szExeFile[..len]));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    names
}

pub fn ulanzi_running() -> bool {
    process_names().iter().any(|n| n.eq_ignore_ascii_case("UlanziDeck.exe"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn sees_own_process() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_string_lossy().to_string();
        assert!(super::process_names().iter().any(|n| n.eq_ignore_ascii_case(&me)), "{me} not listed");
    }
}
