//! Tray icon: shows that deckd runs and what works; its menu sends commands to the main loop.
use crate::status::{Part, Shared, Status};
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayCmd {
    EditKeys,
    OpenSetup,
    OpenUlanzi,
    TakeOverProfile,
    OpenLog,
    ToggleDetailedLog,
    BugReport,
    ToggleAutostart,
    Quit,
}

/// Menu rows: (command, text, checked). No command = disabled status line; text "-" = separator.
pub fn menu_items(s: &Status, autostart_on: bool, detailed: bool) -> Vec<(Option<TrayCmd>, String, bool)> {
    vec![
        (None, s.summary(), false),
        (None, "-".into(), false),
        (Some(TrayCmd::EditKeys), "Edit keys …".into(), false),
        (Some(TrayCmd::OpenSetup), "Set up …".into(), false),
        (Some(TrayCmd::OpenUlanzi), "Open Ulanzi Studio (edit keys)".into(), false),
        (Some(TrayCmd::TakeOverProfile), "Take over Ulanzi profile …".into(), false),
        (Some(TrayCmd::OpenLog), "Open log".into(), false),
        (Some(TrayCmd::ToggleDetailedLog), "Detailed logging (until restart)".into(), detailed),
        (Some(TrayCmd::BugReport), "Create bug report …".into(), false),
        (Some(TrayCmd::ToggleAutostart), "Start with Windows".into(), autostart_on),
        (None, "-".into(), false),
        (Some(TrayCmd::Quit), "Quit".into(), false),
    ]
}

/// Ulanzi Studio's exe from the saved autostart entry (`"C:\...\UlanziDeck.exe" --autorun`), else the default path.
pub fn ulanzi_exe(backup_text: Option<&str>) -> PathBuf {
    let from_backup = backup_text.map(str::trim).filter(|t| !t.is_empty()).map(|t| match t.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or_default().to_string(),
        // Unquoted: everything up to ".exe".
        None => t.find(".exe").map_or(t.to_string(), |i| t[..i + 4].to_string()),
    });
    PathBuf::from(from_backup.unwrap_or_else(|| r"C:\Program Files (x86)\Ulanzi Studio\UlanziDeck.exe".into()))
}

const WM_TRAY: u32 = WM_APP + 1;
/// Ask the tray thread to show the icon again (after a failed restart).
const WM_RESTORE: u32 = WM_APP + 2;
const TRAY_ID: u32 = 1;
const TIMER_ID: usize = 1;
static HWND_TRAY: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

struct Ctx {
    status: Shared,
    autostart: fn() -> bool,
    tx: Sender<TrayCmd>,
    icon_on: HICON,
    icon_off: HICON,
}

thread_local! {
    static CTX: std::cell::RefCell<Option<Ctx>> = const { std::cell::RefCell::new(None) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn copy_into(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

/// 32 px deck glyph: dark rounded square with a 3×2 key grid, keys lit (on) or grey (off).
fn make_icon(on: bool) -> HICON {
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
    const N: usize = 32;
    let key = if on { 0xFF22C55Eu32 } else { 0xFF6B7280 };
    let mut px = vec![0u32; N * N];
    for y in 0..N {
        for x in 0..N {
            let inside = x >= 2 && x < N - 2 && y >= 6 && y < N - 6 && !((x < 4 || x >= N - 4) && (y < 8 || y >= N - 8));
            if !inside {
                continue;
            }
            let (kx, ky) = ((x as i32 - 5) % 8, (y as i32 - 9) % 8);
            let is_key = x >= 5 && x < 29 && y >= 9 && y < 25 && kx < 6 && ky < 6;
            px[y * N + x] = if is_key { key } else { 0xFF111118 };
        }
    }
    let mask = vec![0u8; N * N / 8];
    unsafe {
        let color = CreateBitmap(N as i32, N as i32, 1, 32, px.as_ptr() as _);
        let mask_bmp = CreateBitmap(N as i32, N as i32, 1, 1, mask.as_ptr() as _);
        let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask_bmp, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        DeleteObject(color);
        DeleteObject(mask_bmp);
        icon
    }
}

fn nid(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = hwnd;
    n.uID = TRAY_ID;
    n
}

fn refresh(hwnd: HWND, add: bool) {
    CTX.with(|c| {
        let c = c.borrow();
        let Some(c) = c.as_ref() else { return };
        let s = c.status.lock().expect("status lock").clone();
        let mut n = nid(hwnd);
        n.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        n.uCallbackMessage = WM_TRAY;
        n.hIcon = if s.deck == Part::Ok { c.icon_on } else { c.icon_off };
        copy_into(&mut n.szTip, &format!("deckd – {}", s.summary()));
        unsafe { Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &n) };
    });
}

fn show_menu(hwnd: HWND) {
    let (items, tx) = CTX.with(|c| {
        let c = c.borrow();
        let c = c.as_ref().expect("tray context");
        let s = c.status.lock().expect("status lock").clone();
        (menu_items(&s, (c.autostart)(), crate::log::detailed()), c.tx.clone())
    });
    unsafe {
        let menu = CreatePopupMenu();
        for (i, (cmd, text, checked)) in items.iter().enumerate() {
            if text == "-" {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                continue;
            }
            let mut flags = MF_STRING;
            if cmd.is_none() {
                flags |= MF_GRAYED;
            }
            if *checked {
                flags |= MF_CHECKED;
            }
            AppendMenuW(menu, flags, i + 1, wide(text).as_ptr());
        }
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        // Without this the menu does not close when clicking elsewhere.
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        if chosen > 0 {
            if let Some((Some(cmd), _, _)) = items.get(chosen as usize - 1) {
                let _ = tx.send(*cmd);
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                show_menu(hwnd);
            }
            0
        }
        // Log-off or shutdown ends deckd without warning: the real microphone first.
        WM_ENDSESSION => {
            if wparam != 0 {
                crate::voice::end_of_session();
            }
            0
        }
        WM_TIMER => {
            refresh(hwnd, false);
            0
        }
        WM_RESTORE => {
            refresh(hwnd, true);
            if let Some((title, text)) = take_notice() {
                notify(&title, &text);
            }
            0
        }
        // Explorer restarted (crash, update): the icon is gone and must be added again.
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::SeqCst) => {
            refresh(hwnd, true);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Starts the tray thread; menu choices arrive on the returned channel.
pub fn start(status: Shared, autostart: fn() -> bool) -> Receiver<TrayCmd> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let class = wide("deckd-tray");
        let hinst = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::SeqCst);
        // Hidden top-level window (never shown): a message-only window would miss the TaskbarCreated broadcast.
        let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null());
        if hwnd.is_null() {
            tracing::warn!("tray: window failed: {}", std::io::Error::last_os_error());
            return;
        }
        CTX.with(|c| *c.borrow_mut() = Some(Ctx { status, autostart, tx, icon_on: make_icon(true), icon_off: make_icon(false) }));
        // Icon left behind by a crashed predecessor (same window class and id): remove it first.
        Shell_NotifyIconW(NIM_DELETE, &nid(hwnd));
        refresh(hwnd, true);
        // Only now: notify() before this point keeps its text instead of sending it to no icon.
        HWND_TRAY.store(hwnd, Ordering::SeqCst);
        if let Some((title, text)) = take_notice() {
            notify(&title, &text);
        }
        SetTimer(hwnd, TIMER_ID, 2000, None);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    rx
}

/// Balloon notification (problems the user should act on).
pub fn notify(title: &str, text: &str) {
    let hwnd = HWND_TRAY.load(Ordering::SeqCst);
    if hwnd.is_null() {
        // Icon not there yet (first start opens the page right away): shown once it is.
        set_notice(Some((title.into(), text.into())));
        return;
    }
    let mut n = nid(hwnd);
    n.uFlags = NIF_INFO;
    copy_into(&mut n.szInfoTitle, title);
    copy_into(&mut n.szInfo, text);
    n.dwInfoFlags = NIIF_WARNING;
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) };
}

static NOTICE: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

fn set_notice(n: Option<(String, String)>) {
    *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = n;
}

fn take_notice() -> Option<(String, String)> {
    NOTICE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// The tray window (null before the tray thread is up), e.g. as clipboard owner.
pub fn hwnd() -> HWND {
    HWND_TRAY.load(Ordering::SeqCst)
}

/// Held while something runs that must not run twice; released on drop.
pub struct Claim(&'static std::sync::atomic::AtomicBool);

impl Drop for Claim {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub fn claim(busy: &'static std::sync::atomic::AtomicBool) -> Option<Claim> {
    (!busy.swap(true, Ordering::SeqCst)).then(|| Claim(busy))
}

/// Yes/No question; blocks the calling thread, so not for the deck loop.
pub fn ask(title: &str, text: &str) -> bool {
    let (title, text) = (wide(title), wide(text));
    let flags = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST;
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), flags) == IDYES }
}

/// Removes the icon (before exit or restart); Windows does not do it for us.
pub fn remove() {
    let hwnd = HWND_TRAY.load(Ordering::SeqCst);
    if !hwnd.is_null() {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid(hwnd)) };
    }
}

/// Shows the icon again after `remove` (restart failed, deckd keeps running), then this notice.
/// The tray thread does both in order: a balloon sent before the icon exists is lost.
pub fn restore(title: &str, text: &str) {
    set_notice(Some((title.into(), text.into())));
    let hwnd = HWND_TRAY.load(Ordering::SeqCst);
    if !hwnd.is_null() {
        unsafe { PostMessageW(hwnd, WM_RESTORE, 0, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_has_status_line_first() {
        let s = Status::default();
        let m = menu_items(&s, false, false);
        assert_eq!(m[0], (None, s.summary(), false));
        assert!(m.iter().any(|(c, _, _)| *c == Some(TrayCmd::Quit)));
        assert!(m.iter().any(|(c, t, _)| c.is_none() && t == "-"));
    }

    #[test]
    fn detailed_log_item_has_checkmark() {
        let m = menu_items(&Status::default(), false, true);
        let i = m.iter().position(|(c, _, _)| *c == Some(TrayCmd::OpenLog)).unwrap();
        assert_eq!(m[i + 1], (Some(TrayCmd::ToggleDetailedLog), "Detailed logging (until restart)".to_string(), true));
        assert!(!menu_items(&Status::default(), false, false)[i + 1].2);
    }

    #[test]
    fn bug_report_item_follows_detailed_log() {
        let m = menu_items(&Status::default(), false, false);
        let i = m.iter().position(|(c, _, _)| *c == Some(TrayCmd::ToggleDetailedLog)).unwrap();
        assert_eq!(m[i + 1], (Some(TrayCmd::BugReport), "Create bug report …".to_string(), false));
    }

    #[test]
    fn only_one_claim_at_a_time() {
        static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let first = claim(&BUSY).expect("free");
        assert!(claim(&BUSY).is_none(), "second click while the question is open");
        drop(first);
        assert!(claim(&BUSY).is_some());
    }

    #[test]
    fn edit_keys_item() {
        let m = menu_items(&Status::default(), false, false);
        let i = m.iter().position(|(c, _, _)| *c == Some(TrayCmd::OpenSetup)).unwrap();
        assert_eq!(m[i - 1], (Some(TrayCmd::EditKeys), "Edit keys …".to_string(), false));
    }

    #[test]
    fn take_over_item() {
        let m = menu_items(&Status::default(), false, false);
        let i = m.iter().position(|(c, _, _)| *c == Some(TrayCmd::OpenUlanzi)).unwrap();
        assert_eq!(m[i + 1], (Some(TrayCmd::TakeOverProfile), "Take over Ulanzi profile …".to_string(), false));
    }

    #[test]
    fn menu_checks_autostart() {
        let s = Status { deck: Part::Ok, ..Default::default() };
        let row = |on| menu_items(&s, on, false).into_iter().find(|(c, _, _)| *c == Some(TrayCmd::ToggleAutostart)).unwrap().2;
        assert!(row(true));
        assert!(!row(false));
    }

    #[test]
    fn notices_wait_for_the_icon() {
        set_notice(Some(("t".into(), "x".into())));
        assert_eq!(take_notice(), Some(("t".into(), "x".into())));
        assert_eq!(take_notice(), None);
        // The tray thread is not running in tests: notify must keep the text for when the icon appears.
        notify("deckd setup", "open http://127.0.0.1");
        assert_eq!(take_notice(), Some(("deckd setup".into(), "open http://127.0.0.1".into())));
    }

    #[test]
    fn ulanzi_path_from_backup() {
        assert_eq!(ulanzi_exe(Some(r#""C:\X\UlanziDeck.exe" --autorun"#)), PathBuf::from(r"C:\X\UlanziDeck.exe"));
        assert_eq!(ulanzi_exe(Some(r"C:\Y\UlanziDeck.exe --autorun")), PathBuf::from(r"C:\Y\UlanziDeck.exe"));
        assert_eq!(ulanzi_exe(None), PathBuf::from(r"C:\Program Files (x86)\Ulanzi Studio\UlanziDeck.exe"));
    }
}
