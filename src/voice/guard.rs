//! A second, tiny deckd that only waits for the first one to end. Its standard input is the line between them:
//! "done" means deckd put the microphone back itself; an end without it means deckd died.
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};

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

    /// deckd ends cleanly: the guard leaves without doing anything. Nobody waits for it (this runs on the deck
    /// loop): with "done" in the pipe it never restores, however late it reads it.
    pub fn release(mut self) {
        if let Some(mut line) = self.0.stdin.take() {
            let _ = writeln!(line, "{DONE}");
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
    fn release_does_not_hold_up_the_caller() {
        let slow = Command::new("ping").args(["-n", "4", "127.0.0.1"]).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let start = std::time::Instant::now();
        Guard(slow).release();
        assert!(start.elapsed() < std::time::Duration::from_millis(500), "{:?}", start.elapsed());
    }

    #[test]
    fn guard_does_nothing_after_done() {
        run("done\n".as_bytes(), || panic!("deckd ended cleanly"));
    }
}
