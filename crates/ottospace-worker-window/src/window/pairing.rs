//! A pairing, run as `ottospace-worker pair <addr>`: its output read into what the window shows
//! (the code, what the worker allows, the main's name and digits, the outcome), and Allow or
//! Reject written to it.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

pub(crate) enum Line {
    Out(String),
    Err(String),
    Done,
}

pub(crate) struct Pairing {
    pub(crate) addr: String,
    pub(crate) code: Option<String>,
    pub(crate) allows: Vec<String>,
    pub(crate) main: Option<String>,
    pub(crate) digits: Option<String>,
    pub(crate) answered: bool,
    /// Paired (`true`), or why not.
    pub(crate) outcome: Option<(bool, String)>,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    lines: Option<super::Lines>,
    error: Option<String>,
}

impl Pairing {
    pub(crate) fn start(worker: std::io::Result<PathBuf>, addr: &str) -> Self {
        let mut p = Self::new(addr);
        let spawned = worker.and_then(|w| {
            Command::new(w)
                .args(["pair", addr])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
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
            addr: addr.into(),
            code: None,
            allows: Vec::new(),
            main: None,
            digits: None,
            answered: false,
            outcome: None,
            child: None,
            stdin: None,
            lines: None,
            error: None,
        }
    }

    /// What the child wrote since.
    pub(crate) fn drain(&mut self) {
        let Some(lines) = self.lines.take() else { return };
        let mut done = false;
        for line in lines.try_iter() {
            match line {
                Line::Out(text) => {
                    // Kept in the window's log too.
                    eprintln!("pair: {text}");
                    self.read(&text);
                }
                Line::Err(text) => self.error = Some(text.trim_start_matches("ottospace-worker: ").to_string()),
                Line::Done => done = true,
            }
        }
        if done {
            let ok = self.child.as_mut().and_then(|c| c.wait().ok()).is_some_and(|s| s.success());
            if self.outcome.is_none() {
                let why = self.error.clone().unwrap_or_else(|| "the pairing ended".into());
                self.outcome = Some((ok, if ok { "paired".into() } else { why }));
            }
        } else {
            self.lines = Some(lines);
        }
    }

    /// One line of `pair`'s output.
    fn read(&mut self, line: &str) {
        // The prompt has no newline: the next line follows it.
        let line = line.trim_start_matches("Allow? [y/N] ");
        if let Some(code) = line.strip_prefix("Pairing code: ") {
            self.code = Some(code.trim().into());
        } else if let Some(allow) = line.strip_prefix("  ") {
            self.allows.push(allow.into());
        } else if let Some(main) = line.strip_prefix("Main: ") {
            self.main = Some(main.into());
        } else if let Some(digits) = line.strip_prefix("Digits: ") {
            self.digits = digits.split_whitespace().next().map(str::to_string);
        } else if let Some(rest) = line.strip_prefix("Paired with ") {
            let name = rest.split(". ").next().unwrap_or(rest);
            self.outcome =
                Some((true, format!("Paired with {name}. The worker dials it once it runs (Start worker).")));
        }
    }

    pub(crate) fn answer(&mut self, allow: bool) {
        self.answered = true;
        if let Some(stdin) = &mut self.stdin {
            let _ = stdin.write_all(if allow { b"y\n" } else { b"n\n" });
        }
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
            "Main: bryans-mac",
            "Digits: 482913  (the main shows the same six?)",
        ] {
            p.read(line);
        }
        assert_eq!(p.code.as_deref(), Some("4F7K-Q2MZ-8XHC"));
        assert_eq!(p.allows, ["folder app: /work (read only)", "shell: ask (no local prompt yet: refused)"]);
        assert_eq!((p.main.as_deref(), p.digits.as_deref()), (Some("bryans-mac"), Some("482913")));
        p.read("Allow? [y/N] Paired with bryans-mac. Start the worker: ottospace-worker run");
        assert!(p.outcome.as_ref().is_some_and(|(ok, text)| *ok && text.starts_with("Paired with bryans-mac.")));
    }
}
