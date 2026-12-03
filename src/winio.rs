//! A device or pipe opened as an overlapped file: reads can time out, and a read waiting
//! in one thread does not block a write from another (synchronous handles serialize them).
use windows_sys::Win32::Foundation::HANDLE;

pub struct OverlappedFile {
    handle: HANDLE,
    event: HANDLE,
    /// How long a write may take before it counts as failed.
    write_timeout_ms: u32,
}

const WRITE_TIMEOUT_MS: u32 = 5000;
/// How long Windows gets to confirm that it gave up an operation.
const CANCEL_WAIT_MS: u32 = 2000;

// The handle and event are only used through &mut self; sending them to another thread is fine.
unsafe impl Send for OverlappedFile {}

fn new_event() -> anyhow::Result<HANDLE> {
    // Manual-reset event: the overlapped result tells completion, the event only wakes the wait.
    let event = unsafe { windows_sys::Win32::System::Threading::CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    anyhow::ensure!(!event.is_null(), "CreateEvent failed: {}", std::io::Error::last_os_error());
    Ok(event)
}

impl OverlappedFile {
    pub fn open(path: &str) -> anyhow::Result<Self> {
        use windows_sys::Win32::Foundation::*;
        use windows_sys::Win32::Storage::FileSystem::*;
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let handle = unsafe {
            CreateFileW(wide.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(), OPEN_EXISTING,
                // SQOS: a pipe server may identify us but not impersonate us (ignored for devices).
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, std::ptr::null_mut())
        };
        if handle == INVALID_HANDLE_VALUE {
            anyhow::bail!("open {path} failed: {}", std::io::Error::last_os_error());
        }
        match new_event() {
            Ok(event) => Ok(OverlappedFile { handle, event, write_timeout_ms: WRITE_TIMEOUT_MS }),
            Err(e) => {
                unsafe { CloseHandle(handle) };
                Err(e)
            }
        }
    }

    /// Second handle to the same file with its own event, e.g. for a reader thread.
    pub fn try_clone(&self) -> anyhow::Result<Self> {
        use windows_sys::Win32::Foundation::*;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut handle = std::ptr::null_mut();
        let ok = unsafe { DuplicateHandle(GetCurrentProcess(), self.handle, GetCurrentProcess(), &mut handle, 0, 0, DUPLICATE_SAME_ACCESS) };
        anyhow::ensure!(ok != 0, "DuplicateHandle failed: {}", std::io::Error::last_os_error());
        match new_event() {
            Ok(event) => Ok(OverlappedFile { handle, event, write_timeout_ms: WRITE_TIMEOUT_MS }),
            Err(e) => {
                unsafe { CloseHandle(handle) };
                Err(e)
            }
        }
    }

    pub fn raw(&self) -> HANDLE {
        self.handle
    }

    /// Starts `op` overlapped on a buffer and waits up to `timeout_ms` (u32::MAX = forever); Ok(0) on timeout.
    /// Never waits longer than that: when Windows cannot even cancel (a device that stopped answering), the
    /// buffer and the operation's record are given up for good and an error is returned.
    fn io(&mut self, timeout_ms: u32, buf: &mut Vec<u8>,
          op: impl FnOnce(HANDLE, &mut [u8], *mut windows_sys::Win32::System::IO::OVERLAPPED) -> i32) -> anyhow::Result<usize> {
        use windows_sys::Win32::Foundation::*;
        use windows_sys::Win32::System::IO::*;
        use windows_sys::Win32::System::Threading::{ResetEvent, WaitForSingleObject};
        // On the heap: Windows may keep writing to both after this call returned (see the end).
        let mut ov: Box<OVERLAPPED> = Box::new(unsafe { std::mem::zeroed() });
        ov.hEvent = self.event;
        unsafe { ResetEvent(self.event) };
        if op(self.handle, buf, &mut *ov) == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_IO_PENDING {
                anyhow::bail!("I/O failed: {}", std::io::Error::from_raw_os_error(err as i32));
            }
            if unsafe { WaitForSingleObject(self.event, timeout_ms) } == WAIT_TIMEOUT {
                // Data arriving during the cancel still completes and is returned below.
                unsafe { CancelIoEx(self.handle, &*ov) };
                if unsafe { WaitForSingleObject(self.event, CANCEL_WAIT_MS) } == WAIT_TIMEOUT {
                    std::mem::forget(std::mem::take(buf));
                    std::mem::forget(ov);
                    // The event stays signalled by that operation one day: this handle gets a fresh one.
                    self.event = new_event()?;
                    anyhow::bail!("I/O timed out and could not be cancelled (device not answering)");
                }
            }
        }
        let mut n = 0u32;
        if unsafe { GetOverlappedResult(self.handle, &*ov, &mut n, 1) } == 0 {
            match unsafe { GetLastError() } {
                ERROR_OPERATION_ABORTED => return Ok(0),
                ERROR_MORE_DATA => {} // message-mode pipe: the rest comes with the next read
                err => anyhow::bail!("I/O failed: {}", std::io::Error::from_raw_os_error(err as i32)),
            }
        }
        Ok(n as usize)
    }

    pub fn write_all(&mut self, data: &[u8]) -> anyhow::Result<()> {
        use windows_sys::Win32::Storage::FileSystem::WriteFile;
        let mut done = 0;
        while done < data.len() {
            let mut rest = data[done..].to_vec();
            let n = self.io(self.write_timeout_ms, &mut rest, |h, b, ov| unsafe { WriteFile(h, b.as_ptr(), b.len() as u32, std::ptr::null_mut(), ov) })?;
            anyhow::ensure!(n > 0, "write timed out: nothing is taking the data");
            done += n;
        }
        Ok(())
    }

    pub fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: u32) -> anyhow::Result<usize> {
        use windows_sys::Win32::Storage::FileSystem::ReadFile;
        let mut own = vec![0u8; buf.len()];
        let n = self.io(timeout_ms, &mut own, |h, b, ov| unsafe { ReadFile(h, b.as_mut_ptr(), b.len() as u32, std::ptr::null_mut(), ov) })?;
        buf[..n].copy_from_slice(&own[..n]);
        Ok(n)
    }
}

impl std::io::Read for OverlappedFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.read_timeout(buf, u32::MAX).map_err(std::io::Error::other)
    }
}

impl std::io::Write for OverlappedFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.write_all(buf).map(|_| buf.len()).map_err(std::io::Error::other)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for OverlappedFile {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        unsafe {
            CloseHandle(self.handle);
            CloseHandle(self.event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// A deck that stops taking data (seen after the PC dozed off) must not hold the deck loop for ever.
    #[test]
    fn write_gives_up_when_nothing_is_taken() {
        use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows_sys::Win32::System::Pipes::*;
        let name = format!(r"\\.\pipe\deckd-test-full-{}", std::process::id());
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // A server that never reads: its buffer fills and the write cannot finish.
        let server = unsafe { CreateNamedPipeW(wide.as_ptr(), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, 1, 16, 16, 0, std::ptr::null()) };
        assert_ne!(server, windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE);
        let mut w = OverlappedFile::open(&name).unwrap();
        w.write_timeout_ms = 300;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let r = w.write_all(&[7u8; 1 << 20]);
            tx.send(r.map_err(|e| e.to_string())).unwrap();
        });
        let r = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("the write never came back");
        assert!(r.unwrap_err().contains("timed out"));
        unsafe { windows_sys::Win32::Foundation::CloseHandle(server) };
    }

    /// The bug this module fixes: a reader blocked on the pipe must not block a writer on the same pipe.
    #[test]
    fn write_while_other_handle_reads() {
        use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows_sys::Win32::System::Pipes::*;
        let name = format!(r"\\.\pipe\deckd-test-{}", std::process::id());
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let server = unsafe { CreateNamedPipeW(wide.as_ptr(), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, 1, 4096, 4096, 0, std::ptr::null()) };
        assert_ne!(server, windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE);
        let mut w = OverlappedFile::open(&name).unwrap();
        let mut r = w.try_clone().unwrap();
        let reader = std::thread::spawn(move || {
            let mut b = [0u8; 4];
            r.read(&mut b).unwrap_or(0)
        });
        std::thread::sleep(std::time::Duration::from_millis(100)); // reader is now waiting
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            w.write_all(b"ping").unwrap();
            tx.send(()).unwrap();
            w // keep the handle alive until the test ends
        });
        rx.recv_timeout(std::time::Duration::from_secs(2)).expect("write blocked by the pending read");
        // Answer from the server side so the reader finishes.
        let mut n = 0;
        let mut buf = [0u8; 4];
        unsafe {
            windows_sys::Win32::Storage::FileSystem::ReadFile(server, buf.as_mut_ptr(), 4, &mut n, std::ptr::null_mut());
            windows_sys::Win32::Storage::FileSystem::WriteFile(server, b"pong".as_ptr(), 4, &mut n, std::ptr::null_mut());
        }
        assert_eq!(&buf, b"ping");
        assert_eq!(reader.join().unwrap(), 4);
        unsafe { windows_sys::Win32::Foundation::CloseHandle(server) };
    }
}
