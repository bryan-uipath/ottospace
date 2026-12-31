//! Factories' logs on disk: `<home>/factory-runs/<file's name>-<hash of its path>/log.jsonl`, an `Entry` a line,
//! each synced before it is so (`factory_log`). Only the end of the file is ever written.

use std::fs::File;
use std::fs::TryLockError;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use ottospace_core::factory_log::{Entry, State};

/// A log open to be written: locked while it is, so one Taloplex alone writes it.
pub struct Log {
    path: PathBuf,
    /// None: no packet yet, so no file.
    file: Option<File>,
    /// Where the last whole entry ends.
    end: u64,
    /// Its number.
    last: u64,
}

impl Log {
    /// The log of the factory whose file is `of`, under `dir`, and what it says. A last line with no newline
    /// (a crash mid-write) was never so, and is dropped; any other that does not read is an error, the file left alone.
    pub fn open(dir: &Path, of: &str) -> Result<(Log, Vec<Entry>), String> {
        let path = path(dir, of);
        let mut log = Log { path, file: None, end: 0, last: 0 };
        let mut file = match locked(&log.path, false)? {
            Some(file) => file,
            None => return Ok((log, Vec::new())),
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(said)?;
        let whole = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        // Each with its newline: an empty one reads as nothing, an error.
        let lines = bytes[..whole].split_inclusive(|byte| *byte == b'\n').enumerate();
        let read = |(at, line): (usize, &[u8])| {
            serde_json::from_slice(line).map_err(|_| format!("line {} of its log does not read", at + 1))
        };
        let entries = lines.map(read).collect::<Result<Vec<Entry>, String>>()?;
        // One that does not add up is left as it is, a torn end too.
        State::replay(&entries)?;
        if whole < bytes.len() {
            file.set_len(whole as u64).and_then(|()| file.sync_all()).map_err(said)?;
        }
        (log.file, log.end) = (Some(file), whole as u64);
        log.last = entries.last().map_or(0, |entry| entry.n);
        Ok((log, entries))
    }

    /// On disk when it returns. Failed (a full disk), nothing of it is left.
    pub fn append(&mut self, entry: &Entry) -> Result<(), String> {
        // Two made at once have one number: the second would break the log for good.
        if entry.n != self.last + 1 {
            return Err("something else was written first: try again".into());
        }
        let mut line = serde_json::to_vec(entry).map_err(|error| error.to_string())?;
        line.push(b'\n');
        if self.file.is_none() {
            let dir = self.path.parent().unwrap_or(&self.path);
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(said)?;
            let file = locked(&self.path, true)?.ok_or("its log is gone")?;
            // Another's, made since: not held, so it can be read.
            if file.metadata().map_err(said)?.len() > 0 {
                return Err("something else changed its log".into());
            }
            self.file = Some(file);
            // Its name in the folder is on disk too.
            File::open(dir).and_then(|dir| dir.sync_all()).map_err(said)?;
        }
        let Some(file) = &mut self.file else { return Ok(()) };
        if file.metadata().map_err(said)?.len() != self.end {
            return Err("something else changed its log".into());
        }
        if let Err(error) = file.write_all(&line).and_then(|()| file.sync_data()) {
            // Not taken back: nothing more is written after it.
            if file.set_len(self.end).and_then(|()| file.sync_data()).is_err() {
                self.end = u64::MAX;
            }
            return Err(said(error));
        }
        self.end += line.len() as u64;
        self.last = entry.n;
        Ok(())
    }
}

/// Unlocked, not only closed: a program being started may hold a copy of the file for a moment, and its lock.
impl Drop for Log {
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            let _ = file.unlock();
        }
    }
}

fn path(dir: &Path, of: &str) -> PathBuf {
    let stem = Path::new(of).file_stem().unwrap_or_default().to_string_lossy();
    let hash = ottospace_routines::hash(of);
    dir.join(format!("{stem}-{}", &hash[..12])).join("log.jsonl")
}

/// None: there is none, and none is to be made.
fn locked(path: &Path, make: bool) -> Result<Option<File>, String> {
    let mut open = File::options();
    open.read(true).append(true).create(make).mode(0o600).custom_flags(libc::O_NOFOLLOW);
    let file = match open.open(path) {
        Err(error) if !make && error.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => file.map_err(said)?,
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Err("another Taloplex has its log open".into()),
        Err(TryLockError::Error(error)) => Err(said(error)),
    }
}

/// Never the path: what is said reaches socket replies.
fn said(error: io::Error) -> String {
    format!("its log: {}", error.kind())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn add(state: &mut State, log: &mut Log, title: &str) {
        let entry = state.add("todo", title, 5).unwrap();
        log.append(&entry).unwrap();
        state.apply(&entry).unwrap();
    }

    #[test]
    fn two_entries_of_one_number_are_not_both_written() {
        let dir = Scratch::path("factory-log-twice");
        let (mut log, _) = Log::open(dir.as_ref(), "/f/a.yml").unwrap();
        let mut state = State::default();
        let twice = [state.add("todo", "a", 5).unwrap(), state.add("todo", "b", 5).unwrap()];
        log.append(&twice[0]).unwrap();
        assert!(log.append(&twice[1]).unwrap_err().contains("try again"));
        state.apply(&twice[0]).unwrap();
        add(&mut state, &mut log, "b");
        drop(log);
        assert_eq!(State::replay(&Log::open(dir.as_ref(), "/f/a.yml").unwrap().1).unwrap(), state);
    }

    #[test]
    fn a_log_opens_as_it_was_left() {
        let dir = Scratch::path("factory-log-kept");
        let (mut log, read) = Log::open(dir.as_ref(), "/f/a.yml").unwrap();
        assert!(read.is_empty() && !dir.as_ref().exists(), "nothing written for a factory with no work");
        let mut state = State::default();
        add(&mut state, &mut log, "a");
        add(&mut state, &mut log, "b");
        assert!(Log::open(dir.as_ref(), "/f/a.yml").is_err(), "one writer");
        assert!(Log::open(dir.as_ref(), "/g/a.yml").unwrap().1.is_empty(), "another file of that name has its own");
        drop(log);
        // A crash in the middle of a line, and of a character.
        let path = path(dir.as_ref(), "/f/a.yml");
        let mut torn = std::fs::read(&path).unwrap();
        torn.extend_from_slice(&"{\"n\":3,\"é".as_bytes()[..9]);
        std::fs::write(&path, torn).unwrap();
        let (mut log, read) = Log::open(dir.as_ref(), "/f/a.yml").unwrap();
        assert_eq!(State::replay(&read).unwrap(), state);
        add(&mut state, &mut log, "c");
        drop(log);
        assert_eq!(State::replay(&Log::open(dir.as_ref(), "/f/a.yml").unwrap().1).unwrap(), state);
    }

    #[test]
    fn a_log_that_does_not_read_is_left_as_it_is() {
        let dir = Scratch::path("factory-log-broken");
        let (mut log, _) = Log::open(dir.as_ref(), "/f/a.yml").unwrap();
        add(&mut State::default(), &mut log, "a");
        let path = path(dir.as_ref(), "/f/a.yml");
        // Written to behind its back: refused, not mixed.
        let bad = [std::fs::read(&path).unwrap(), b"not json\n".to_vec()].concat();
        std::fs::write(&path, &bad).unwrap();
        assert!(log.append(&State::default().add("todo", "b", 6).unwrap()).is_err());
        drop(log);
        assert_eq!(Log::open(dir.as_ref(), "/f/a.yml").err().as_deref(), Some("line 2 of its log does not read"));
        assert_eq!(std::fs::read(&path).unwrap(), bad);
    }

    #[test]
    fn a_log_with_a_gap_and_a_torn_end_is_not_cut() {
        let dir = Scratch::path("factory-log-gap");
        let path = path(dir.as_ref(), "/f/a.yml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let line = |n: u64| {
            format!("{{\"n\":{n},\"at\":1,\"t\":\"added\",\"packet\":{n},\"station\":\"s\",\"title\":\"a\"}}\n")
        };
        for text in [format!("{}{}{{\"n", line(1), line(3)), format!("{}\n{}", line(1), line(2)), "\n".into()] {
            std::fs::write(&path, &text).unwrap();
            assert!(Log::open(dir.as_ref(), "/f/a.yml").is_err(), "{text}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }
}
