//! A pairing, run as `ottospace-worker pair <addr>`: its output read into what the window shows
//! (the code, what the worker allows, the main's name and digits, the outcome), and Allow or
//! Reject written to it.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

pub(crate) enum Line {
    /// A line, and when it was read: the code's expiry counts from then.
    Out(String, std::time::Instant),
    Err(String),
    Done,
}

/// Each pairing's `id`.
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(crate) struct Pairing {
    pub(crate) id: u64,
    pub(crate) addr: String,
    pub(crate) code: Option<String>,
    /// When the code was made: it is spent `WINDOW_MS` later.
    pub(crate) code_at: Option<std::time::Instant>,
    pub(crate) allows: Vec<String>,
    pub(crate) main: Option<String>,
    pub(crate) digits: Option<String>,
    /// Why it can't reach the Mac's pairing yet, as `pair` last said; gone once the Mac answers.
    pub(crate) waiting: Option<String>,
    pub(crate) answered: bool,
    /// Answered Allow: the digits stay, and the Mac's Pair is next.
    pub(crate) allowed: bool,
    /// The box beside `SHELL_BY_MAIN`: unchecked, Allow first turns it off.
    pub(crate) shell_by_main: bool,
    /// Paired (`true`), or why not.
    pub(crate) outcome: Option<(bool, String)>,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    lines: Option<super::Lines>,
    error: Option<String>,
    /// The main `pair` said it paired with: shown once it exits 0.
    paired: Option<String>,
    /// Output streams closed: both, and then the outcome is known.
    closed: u8,
}

impl Pairing {
    pub(crate) fn start(worker: std::io::Result<PathBuf>, addr: &str) -> Self {
        let mut p = Self::new(addr);
        let spawned = worker.and_then(|w| {
            let mut command = Command::new(w);
            // Windows: no console window over this one (`CREATE_NO_WINDOW`).
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
            command.args(["pair", addr]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        });
        match spawned {
            Ok(mut child) => {
                let (stdin, lines) = super::lines_of(&mut child);
                (p.stdin, p.lines, p.child) = (stdin, Some(lines), Some(child));
            }
            Err(e) => p.outcome = Some((false, format!("ottospace-worker: {e}"))),
        }
        p
    }

    fn new(addr: &str) -> Self {
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            addr: addr.into(),
            code: None,
            code_at: None,
            allows: Vec::new(),
            main: None,
            digits: None,
            waiting: None,
            answered: false,
            allowed: false,
            shell_by_main: true,
            outcome: None,
            child: None,
            stdin: None,
            lines: None,
            error: None,
            paired: None,
            closed: 0,
        }
    }

    /// What the child wrote since.
    pub(crate) fn drain(&mut self) {
        let Some(lines) = self.lines.take() else { return };
        for line in lines.try_iter() {
            match line {
                Line::Out(text, at) => self.read_at(&text, at),
                Line::Err(text) => self.error = Some(text.trim_start_matches("ottospace-worker: ").to_string()),
                Line::Done => self.closed += 1,
            }
        }
        // Both streams closed: every line read, the reason included. Paired only if it exits 0.
        if self.closed == 2 {
            let ok = self.child.as_mut().and_then(|c| c.wait().ok()).is_some_and(|s| s.success());
            self.outcome = Some(match (&self.paired, ok) {
                (Some(name), true) => (true, format!("Paired with {name}. A running worker dials it now.")),
                _ => (false, self.error.clone().unwrap_or_else(|| "the pairing ended".into())),
            });
        } else {
            self.lines = Some(lines);
        }
    }

    fn read_at(&mut self, line: &str, at: std::time::Instant) {
        self.read(line);
        if line.starts_with("Pairing code: ") {
            self.code_at = Some(at);
        }
    }

    /// One line of `pair`'s output.
    fn read(&mut self, line: &str) {
        // The prompt has no newline: the next line follows it.
        let line = line.trim_start_matches("Allow? [y/N] ");
        if let Some(code) = line.strip_prefix("Pairing code: ") {
            (self.code, self.code_at) = (Some(code.trim().into()), Some(std::time::Instant::now()));
        } else if let Some(allow) = line.strip_prefix("  ") {
            self.allows.push(allow.into());
        } else if let Some(why) = line.strip_prefix("Waiting: ") {
            self.waiting = Some(why.into());
        } else if let Some(main) = line.strip_prefix("Main: ") {
            (self.main, self.waiting) = (Some(main.into()), None);
        } else if let Some(digits) = line.strip_prefix("Digits: ") {
            self.digits = digits.split_whitespace().next().map(str::to_string);
        } else if let Some(rest) = line.strip_prefix("Paired with ") {
            self.paired = rest.split(". ").next().map(str::to_string);
        }
    }

    /// Not ended yet: the policy it showed must hold until it does.
    pub(crate) fn open(&self) -> bool {
        self.outcome.is_none()
    }

    pub(crate) fn answer(&mut self, allow: bool) {
        // Once: an Allow after Doesn't match (or twice) is no answer.
        if self.answered {
            return;
        }
        (self.answered, self.allowed) = (true, allow);
        if let Some(stdin) = &mut self.stdin {
            let _ = stdin.write_all(if allow { b"y\n" } else { b"n\n" });
        }
    }

    /// A test run's pairing, no worker run: `pair`'s lines, then `=allowed`, `=paired <name>` or
    /// `=failed <why>`. Pictures each screen (`windows.yml`).
    pub(crate) fn fixture(addr: &str, script: &str) -> Self {
        let mut p = Self::new(addr);
        for line in script.lines() {
            match line.split_once(' ').unwrap_or((line, "")) {
                ("=allowed", _) => (p.answered, p.allowed) = (true, true),
                ("=paired", name) => (p.answered, p.allowed, p.paired) = (true, true, Some(name.into())),
                ("=failed", why) => p.outcome = Some((false, why.into())),
                _ => p.read(line),
            }
        }
        if let Some(name) = &p.paired {
            p.outcome = Some((true, format!("Paired with {name}.")));
        }
        p
    }

    pub(crate) fn cancel(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Pairing {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_output_reads_into_the_screen() {
        let mut p = Pairing::new("127.0.0.1:7000");
        for line in [
            "Pairing code: 4F7K-Q2MZ-8XHC",
            "Type it on the main (Add worker). This worker will allow:",
            "  folder app: /work (read only)",
            "  shell: ask (no local prompt yet: refused)",
            "Waiting: 192.168.1.20:7879 refused the connection",
            "Main: bryans-mac",
            "Digits: 482913  (the main shows the same six?)",
        ] {
            p.read(line);
        }
        assert_eq!(p.code.as_deref(), Some("4F7K-Q2MZ-8XHC"));
        assert_eq!(p.allows, ["folder app: /work (read only)", "shell: ask (no local prompt yet: refused)"]);
        assert_eq!((p.main.as_deref(), p.digits.as_deref()), (Some("bryans-mac"), Some("482913")));
        assert_eq!(p.waiting, None, "the Mac answered: no longer waiting");
        p.read("Allow? [y/N] Paired with bryans-mac. A running worker dials it now; else: ottospace-worker run");
        assert_eq!(p.paired.as_deref(), Some("bryans-mac"));
        assert!(p.outcome.is_none(), "paired once `pair` exits 0, not on a line");
        assert!(p.open(), "open: no policy saved until it ends");
        p.outcome = Some((false, "rejected".into()));
        assert!(!p.open());
    }

    #[test]
    fn a_fixture_draws_each_screen_without_a_worker() {
        let p = Pairing::fixture("192.0.2.10:7879", "Pairing code: A-B-C\nMain: studio-mac\nDigits: 482913\n=allowed");
        assert!(p.code_at.is_some() && p.allowed && p.child.is_none());
        let p = Pairing::fixture("a", "Main: studio-mac\n=paired studio-mac");
        assert_eq!(p.outcome, Some((true, "Paired with studio-mac.".into())));
        let p = Pairing::fixture("a", "=failed no answer");
        assert_eq!(p.outcome, Some((false, "no answer".into())));
    }
}
