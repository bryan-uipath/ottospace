//! The job journal on disk: `journal.jsonl`, a `Record` a line, each synced before the worker acts
//! on it. Compacted when opened. A torn last line (a crash mid-write) is dropped: its act never ran.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use ottospace_worker_core::jobs::{Jobs, Record};

use crate::home::{self, Home};

pub(crate) struct Journal {
    file: File,
}

impl Journal {
    /// The journal, and the table it replays to.
    pub(crate) fn open(home: &Home) -> io::Result<(Self, Jobs)> {
        let path = home.path("journal.jsonl");
        let jobs = Jobs::replay(&read(&path));
        let mut text = Vec::new();
        for r in jobs.compact() {
            serde_json::to_writer(&mut text, &r)?;
            text.push(b'\n');
        }
        home::write_private(&path, &text)?;
        let file = OpenOptions::new().append(true).mode(0o600).open(&path)?;
        Ok((Self { file }, jobs))
    }

    /// Written and synced: then the worker may act on it.
    pub(crate) fn append(&mut self, record: &Record) -> io::Result<()> {
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.sync_data()
    }
}

/// The records of `path`; none if it is missing.
fn read(path: &PathBuf) -> Vec<Record> {
    let text = fs::read_to_string(path).unwrap_or_default();
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}
