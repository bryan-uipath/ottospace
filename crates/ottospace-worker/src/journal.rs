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
        let jobs = Jobs::replay(&read(&path)?);
        let mut text = Vec::new();
        for r in jobs.compact() {
            serde_json::to_writer(&mut text, &r)?;
            text.push(b'\n');
        }
        home::write_private(&path, &text)?;
        let file = OpenOptions::new().append(true).mode(0o600).open(&path)?;
        Ok((Self { file }, jobs))
    }

    /// Written and synced: then the worker may act on it. Failed (a full disk), nothing of it is
    /// left: the next record would join its part into a line no replay reads.
    pub(crate) fn append(&mut self, record: &Record) -> io::Result<()> {
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        let end = self.file.metadata()?.len();
        let written = self.file.write_all(&line).and_then(|()| self.file.sync_data());
        if written.is_err() {
            let _ = self.file.set_len(end);
        }
        written
    }
}

/// The records of `path`; none if it is missing. Only a last line with no newline (torn by a
/// crash) is dropped: any other unreadable line is an error, never a journal emptied.
fn read(path: &PathBuf) -> io::Result<Vec<Record>> {
    let bytes = match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    let mut lines: Vec<&[u8]> = bytes.split(|b| *b == b'\n').collect();
    // After the last newline: empty, or a torn record.
    lines.pop();
    lines
        .into_iter()
        .filter(|line| !line.is_empty())
        .map(|line| {
            serde_json::from_slice(line)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_torn_tail_is_dropped_and_a_bad_line_is_an_error() {
        let scratch = crate::paths::Scratch(
            std::env::temp_dir().join(format!("ottospace-worker-journal-{}", std::process::id())),
        );
        let dir = &scratch.0;
        fs::create_dir_all(dir).unwrap();
        let path = dir.join("journal.jsonl");
        let good = serde_json::to_string(&Record::Forgot { main: [1; 32], at: 5 }).unwrap();
        // Torn inside a multibyte character: the rest still reads.
        let mut torn = format!("{good}\n").into_bytes();
        torn.extend_from_slice(&"{\"x\":\"é".as_bytes()[..6]);
        fs::write(&path, &torn).unwrap();
        let read_torn = read(&path).map(|r| r.len());
        fs::write(&path, format!("{good}\nnot json\n{good}\n")).unwrap();
        let read_bad = read(&path).is_err();
        assert_eq!(read_torn.unwrap(), 1);
        assert!(read_bad, "a bad line is an error");
        assert!(read(&dir.join("none")).unwrap().is_empty());
    }
}
