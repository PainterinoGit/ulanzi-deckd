//! The processes plugins run in: Node, or the plugin's own program. A job object ends a plugin and its helpers together with deckd.
use super::Plugin;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The configured path, else Node on PATH, else the one Ulanzi Studio ships.
pub fn find_node(configured: &str, path_var: &str, ulanzi: &[PathBuf]) -> Option<PathBuf> {
    // Only full paths on PATH: "." must not pick up a node.exe lying around.
    let on_path = std::env::split_paths(path_var).filter(|d| d.is_absolute()).map(|d| d.join("node.exe"));
    let configured = Some(PathBuf::from(configured)).filter(|p| p.is_absolute());
    configured.into_iter().chain(on_path).chain(ulanzi.iter().cloned()).find(|p| p.is_file())
}

/// Where else there may be a Node.js: Ulanzi Studio's, then the one deckd downloaded.
pub fn ulanzi_nodes() -> Vec<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles"].iter().filter_map(std::env::var_os)
        .map(|d| PathBuf::from(d).join(r"Ulanzi Studio\nodejs\node.exe")).chain(super::node::own()).collect()
}

/// The TCP ports these processes listen on, IPv4 and IPv6.
pub fn listening(pids: &[u32]) -> Vec<u16> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID};
    // 2 = AF_INET, 23 = AF_INET6
    let v4 = table(2, |t| unsafe {
        let all = t as *const MIB_TCPTABLE_OWNER_PID;
        std::slice::from_raw_parts((*all).table.as_ptr(), (*all).dwNumEntries as usize).iter().map(|r| (r.dwOwningPid, r.dwLocalPort)).collect()
    });
    let v6 = table(23, |t| unsafe {
        let all = t as *const MIB_TCP6TABLE_OWNER_PID;
        std::slice::from_raw_parts((*all).table.as_ptr(), (*all).dwNumEntries as usize).iter().map(|r| (r.dwOwningPid, r.dwLocalPort)).collect()
    });
    let mut ports: Vec<u16> = v4.into_iter().chain(v6).filter(|(pid, _)| pids.contains(pid)).map(|(_, p)| u16::from_be(p as u16)).collect();
    ports.sort();
    ports.dedup();
    ports
}

/// (process, port) of every listening socket of one address family.
fn table(family: u32, read: impl Fn(*const u32) -> Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_LISTENER};
    let mut size = 0u32;
    let mut buffer: Vec<u32> = Vec::new();
    // The table may grow between asking for its size and reading it.
    for _ in 0..5 {
        let into = if buffer.is_empty() { std::ptr::null_mut() } else { buffer.as_mut_ptr() as _ };
        match unsafe { GetExtendedTcpTable(into, &mut size, 0, family, TCP_TABLE_OWNER_PID_LISTENER, 0) } {
            0 if !buffer.is_empty() => return read(buffer.as_ptr()),
            // ERROR_INSUFFICIENT_BUFFER
            122 => buffer = vec![0u32; size as usize / 4 + 64],
            _ => break,
        }
        size = (buffer.len() * 4) as u32;
    }
    Vec::new()
}

/// The job object of one plugin or of the plugin browser: closing its last handle ends every process in it.
struct Job(windows_sys::Win32::Foundation::HANDLE);

// A job handle may be used and closed from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

impl Job {
    /// Every process in it.
    fn pids(&self) -> Vec<u32> {
        use windows_sys::Win32::System::JobObjects::{JobObjectBasicProcessIdList, QueryInformationJobObject, JOBOBJECT_BASIC_PROCESS_ID_LIST};
        // Room for far more processes than a plugin or the browser has.
        let mut buffer = [0usize; 258];
        let size = std::mem::size_of_val(&buffer) as u32;
        if unsafe { QueryInformationJobObject(self.0, JobObjectBasicProcessIdList, buffer.as_mut_ptr() as _, size, std::ptr::null_mut()) } == 0 {
            return Vec::new();
        }
        let list = buffer.as_ptr() as *const JOBOBJECT_BASIC_PROCESS_ID_LIST;
        let ids = unsafe { std::slice::from_raw_parts((*list).ProcessIdList.as_ptr(), ((*list).NumberOfProcessIdsInList as usize).min(256)) };
        ids.iter().map(|id| *id as u32).collect()
    }
}

pub struct Process {
    child: std::process::Child,
    /// Only `Drop` takes it; `member` looks at it without keeping it.
    job: Option<std::sync::Arc<Job>>,
}

fn kill_on_close_job(child: &std::process::Child) -> std::io::Result<windows_sys::Win32::Foundation::HANDLE> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::*;
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = std::mem::size_of_val(&limits) as u32;
        if SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as _, size) == 0
            || AssignProcessToJobObject(job, child.as_raw_handle() as _) == 0
        {
            let e = std::io::Error::last_os_error();
            CloseHandle(job);
            return Err(e);
        }
        Ok(job)
    }
}

impl Process {
    /// `node <program> 127.0.0.1 <port> de` (Elgato: named arguments; without `node` the program itself), without a
    /// window; what the plugin prints is dropped.
    pub fn spawn(node: Option<&Path>, plugin: &Plugin, port: u16) -> std::io::Result<Process> {
        Process::command(Process::line(node, plugin, port))
    }

    fn line(node: Option<&Path>, plugin: &Plugin, port: u16) -> std::process::Command {
        use std::process::Stdio;
        let mut command = std::process::Command::new(node.unwrap_or(&plugin.code));
        if node.is_some() {
            command.arg(&plugin.code);
        }
        if plugin.elgato {
            command.args(super::elgato::args(plugin, port));
        } else {
            command.args(["127.0.0.1", &port.to_string(), crate::config::tr("de", "en")]);
        }
        command.current_dir(&plugin.dir)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        command
    }

    /// Starts `command` without a console, in a job of its own.
    pub fn command(mut command: std::process::Command) -> std::io::Result<Process> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut child = command.creation_flags(CREATE_NO_WINDOW).spawn()?;
        // shortcut: a helper started in the instant before this would escape; start suspended if that ever shows.
        match kill_on_close_job(&child) {
            Ok(job) => Ok(Process { child, job: Some(std::sync::Arc::new(Job(job))) }),
            Err(e) => {
                let _ = child.kill();
                Err(e)
            }
        }
    }

    pub fn take_stdin(&mut self) -> Option<std::process::ChildStdin> {
        self.child.stdin.take()
    }

    pub fn take_stderr(&mut self) -> Option<std::process::ChildStderr> {
        self.child.stderr.take()
    }

    /// The exit code, once it has ended.
    pub fn code(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten().and_then(|s| s.code())
    }

    /// Whether it or one it started still runs.
    pub fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(|j| !j.pids().is_empty())
    }

    /// Tells whether a process is this one or one it started.
    pub fn member(&self) -> std::sync::Arc<dyn Fn(u32) -> bool + Send + Sync> {
        let job = self.job.as_ref().map(std::sync::Arc::downgrade).unwrap_or_default();
        std::sync::Arc::new(move |pid| job.upgrade().is_some_and(|j| j.pids().contains(&pid)))
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// The ports the plugin and its helpers listen on.
    pub fn ports(&self) -> Vec<u16> {
        listening(&self.pids())
    }

    /// Private memory of the plugin and its helpers, in bytes.
    pub fn memory(&self) -> u64 {
        use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        let mut pids = self.pids();
        pids.sort_unstable();
        pids.dedup();
        pids.into_iter().map(|pid| unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return 0;
            }
            let mut m: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
            let size = std::mem::size_of_val(&m) as u32;
            let got = K32GetProcessMemoryInfo(process, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size);
            windows_sys::Win32::Foundation::CloseHandle(process);
            if got != 0 { m.PrivateUsage as u64 } else { 0 }
        }).sum()
    }

    /// The plugin and every helper in its job (the plugin itself is listed twice).
    fn pids(&self) -> Vec<u32> {
        std::iter::once(self.pid()).chain(self.job.iter().flat_map(|j| j.pids())).collect()
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Closing the last handle of the job ends every process in it.
        self.job = None;
        let _ = self.child.wait();
    }
}

/// When to start a plugin again after it ended on its own.
#[derive(Default)]
pub struct Restart {
    tries: usize,
    started: Option<Instant>,
    gave_up: bool,
}

impl Restart {
    /// Tries used since the last good run.
    pub fn tries(&self) -> usize {
        self.tries
    }

    pub fn gave_up(&self) -> bool {
        self.gave_up
    }

    /// The plugin runs since `now`.
    pub fn began(&mut self, now: Instant) {
        self.started = Some(now);
    }

    /// None: three tries are used up. Running for five minutes earns them back.
    pub fn next(&mut self, now: Instant) -> Option<Instant> {
        if self.started.take().is_some_and(|s| now.saturating_duration_since(s) >= Duration::from_secs(300)) {
            self.tries = 0;
        }
        let Some(&pause) = [1, 5, 30].get(self.tries) else {
            self.gave_up = true;
            return None;
        };
        self.tries += 1;
        Some(now + Duration::from_secs(pause))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;

    #[test]
    fn node_order() {
        let root = temp("plug-node");
        let make = |d: &str| {
            std::fs::create_dir_all(root.join(d)).unwrap();
            std::fs::write(root.join(d).join("node.exe"), "").unwrap();
            root.join(d).join("node.exe")
        };
        let (own, path, ulanzi) = (make("own"), make("path"), make("ulanzi"));
        let var = std::env::join_paths([root.join("empty"), root.join("path")]).unwrap().into_string().unwrap();
        let list = [ulanzi.clone()];
        assert_eq!(find_node(own.to_str().unwrap(), &var, &list), Some(own));
        assert_eq!(find_node(r"C:\no\node.exe", &var, &list), Some(path.clone()));
        assert_eq!(find_node("", &var, &list), Some(path));
        assert_eq!(find_node("", ".", &list), Some(ulanzi), "relative PATH entries are ignored");
        assert_eq!(find_node("", "", &[]), None);
    }

    #[test]
    fn finds_the_ports_a_process_listens_on() {
        let v4 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let v6 = std::net::TcpListener::bind("[::1]:0").unwrap();
        let found = listening(&[std::process::id()]);
        for l in [&v4, &v6] {
            assert!(found.contains(&l.local_addr().unwrap().port()), "{found:?}");
        }
        assert!(listening(&[]).is_empty());
    }

    #[test]
    fn restart_gives_up_after_three() {
        let (mut r, mut t) = (Restart::default(), Instant::now());
        for pause in [1, 5, 30] {
            let at = r.next(t).unwrap();
            assert_eq!(at - t, Duration::from_secs(pause));
            t = at + Duration::from_secs(2);
        }
        assert_eq!(r.next(t), None);
        r.began(t);
        let later = t + Duration::from_secs(300);
        assert_eq!(r.next(later), Some(later + Duration::from_secs(1)));
    }

    #[test]
    fn only_a_long_run_earns_tries_back() {
        let (mut r, t) = (Restart::default(), Instant::now());
        r.next(t);
        // Never ran since: time passing alone earns nothing.
        let later = t + Duration::from_secs(1000);
        assert_eq!(r.next(later), Some(later + Duration::from_secs(5)));
        r.next(later);
        assert_eq!(r.next(later), None);
        assert!(r.gave_up());
    }

    #[test]
    fn a_program_runs_without_node() {
        let dir = PathBuf::from(r"C:\p\x.sdPlugin");
        let plugin = Plugin { id: "a".into(), name: String::new(), version: String::new(), code: dir.join("x.exe"), dir, actions: vec![], html: false, elgato: true, problem: None };
        let line = Process::line(None, &plugin, 4711);
        assert_eq!(line.get_program(), plugin.code.as_os_str());
        assert_eq!(line.get_args().take(2).collect::<Vec<_>>(), ["-port", "4711"]);
        assert_eq!(line.get_current_dir(), Some(plugin.dir.as_path()));
    }

    fn alive(pid: &str) -> bool {
        let out = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).contains(pid)
    }

    #[test]
    #[ignore = "needs Node.js: cargo test job_ends_child_processes -- --ignored"]
    fn job_ends_child_processes() {
        let node = find_node("", &std::env::var("PATH").unwrap(), &ulanzi_nodes()).expect("Node.js");
        let dir = temp("plug-job");
        std::fs::write(dir.join("app.js"), r#"
            const { spawn } = require("child_process"), fs = require("fs");
            const c = spawn(process.execPath, ["-e", "setInterval(() => {}, 1000)"]);
            setTimeout(() => fs.writeFileSync("pids", `${process.pid} ${c.pid} ${process.argv.slice(2).join(",")}`), 200);
            setInterval(() => {}, 1000);
        "#).unwrap();
        let plugin = Plugin { id: "a".into(), name: String::new(), version: String::new(), dir: dir.clone(), code: dir.join("app.js"), actions: vec![], html: false, elgato: false, problem: None };
        let mut p = Process::spawn(Some(&node), &plugin, 4711).unwrap();
        let since = Instant::now();
        let text = loop {
            match std::fs::read_to_string(dir.join("pids")) {
                Ok(t) if !t.is_empty() => break t,
                _ => assert!(since.elapsed() < Duration::from_secs(10), "the script did not run"),
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let part: Vec<&str> = text.split(' ').collect();
        assert_eq!(part[2], format!("127.0.0.1,4711,{}", crate::config::tr("de", "en")));
        assert!(!p.exited() && alive(part[0]) && alive(part[1]));
        drop(p);
        std::thread::sleep(Duration::from_millis(500));
        assert!(!alive(part[0]) && !alive(part[1]));
    }
}
