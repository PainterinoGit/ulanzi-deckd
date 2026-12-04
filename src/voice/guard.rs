//! A second, tiny deckd that only waits for the first one to end. Its standard input is the line between them:
//! "done" means deckd put the microphone back itself; an end without it means deckd died.
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const OPTION: &str = "--voice-guard";
const DONE: &str = "done";

/// The guard mode: waits for the end of `input`.
pub fn run(mut input: impl Read, restore: impl FnOnce()) {
    let mut said = Vec::new();
    let _ = input.read_to_end(&mut said);
    if said.trim_ascii() != DONE.as_bytes() {
        restore();
    }
}

/// The running guard, held by the deckd it watches.
pub struct Guard(Child);

impl Guard {
    pub fn start(exe: &std::path::Path) -> std::io::Result<Guard> {
        Command::new(exe).arg(OPTION).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(Guard)
    }

    /// deckd ends cleanly: the guard leaves without doing anything. Waits for that, so that it is gone before a
    /// restarted deckd takes the microphone again.
    pub fn release(mut self) {
        if let Some(mut line) = self.0.stdin.take() {
            let _ = writeln!(line, "{DONE}");
        }
        let until = Instant::now() + Duration::from_secs(2);
        while matches!(self.0.try_wait(), Ok(None)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_restores_when_deckd_vanishes() {
        for said in ["", "do", "something else\n"] {
            let mut restored = false;
            run(said.as_bytes(), || restored = true);
            assert!(restored, "{said:?}");
        }
    }

    #[test]
    fn guard_does_nothing_after_done() {
        run("done\n".as_bytes(), || panic!("deckd ended cleanly"));
    }
}
