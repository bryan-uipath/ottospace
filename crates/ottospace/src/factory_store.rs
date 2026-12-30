//! Factories' logs on disk: `<home>/factory-runs/<file's name>-<hash of its path>/log.jsonl`, an `Entry` a line,
//! each synced before it is so (`factory_log`). Only the end of the file is ever written.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use ottospace_core::factory_log::Entry;
use sha2::{Digest, Sha256};

/// A log open to be written: locked while it is, so one Taloplex alone writes it.
pub struct Log {
    path: PathBuf,
    /// None: no packet yet, so no file.
    file: Option<File>,
    /// Where the last whole entry ends.
    end: u64,
}

impl Log {
    /// The log of the factory whose file is `of`, under `dir`, and what it says. A last line with no newline
    /// (a crash mid-write) was never so, and is dropped; any other that does not read is an error, the file left alone.
    pub fn open(dir: &Path, of: &str) -> Result<(Log, Vec<Entry>), String> {
        let path = path(dir, of);
        let mut log = Log { path, file: None, end: 0 };
        if !log.path.exists() {
            return Ok((log, Vec::new()));
        }
        let mut file = locked(&log.path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(said)?;
        let whole = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        let lines = bytes[..whole].split(|byte| *byte == b'\n').enumerate().filter(|(_, line)| !line.is_empty());
        let read = |(at, line): (usize, &[u8])| {
            serde_json::from_slice(line).map_err(|_| format!("line {} of its log does not read", at + 1))
        };
        let entries = lines.map(read).collect::<Result<Vec<Entry>, String>>()?;
        if whole < bytes.len() {
            file.set_len(whole as u64).and_then(|()| file.sync_all()).map_err(said)?;
        }
        (log.file, log.end) = (Some(file), whole as u64);
        Ok((log, entries))
    }

    /// On disk when it returns. Failed (a full disk), nothing of it is left.
    pub fn append(&mut self, entry: &Entry) -> Result<(), String> {
        let mut line = serde_json::to_vec(entry).map_err(|error| error.to_string())?;
        line.push(b'\n');
        if self.file.is_none() {
            let dir = self.path.parent().unwrap_or(&self.path);
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(said)?;
            self.file = Some(locked(&self.path)?);
            // Its name in the folder is on disk too.
            File::open(dir).and_then(|dir| dir.sync_all()).map_err(said)?;
        }
        let Some(file) = &mut self.file else { return Ok(()) };
        if file.metadata().map_err(said)?.len() != self.end {
            return Err("something else changed its log".into());
        }
        let written = file.seek(SeekFrom::Start(self.end)).and_then(|_| file.write_all(&line));
        if let Err(error) = written.and_then(|()| file.sync_data()) {
            let _ = file.set_len(self.end);
            return Err(said(error));
        }
        self.end += line.len() as u64;
        Ok(())
    }
}

/// Unlocked, not only closed: a program being started may hold a copy of the file for a moment, and its lock.
impl Drop for Log {
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
        }
    }
}

fn path(dir: &Path, of: &str) -> PathBuf {
    let stem = Path::new(of).file_stem().unwrap_or_default().to_string_lossy();
    let hash: String = Sha256::digest(of.as_bytes()).iter().take(6).map(|byte| format!("{byte:02x}")).collect();
    dir.join(format!("{stem}-{hash}")).join("log.jsonl")
}

fn locked(path: &Path) -> Result<File, String> {
    let mut open = File::options();
    open.read(true).write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW);
    let file = open.open(path).map_err(said)?;
    match unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } {
        0 => Ok(file),
        _ => Err("another Taloplex has its log open".into()),
    }
}

/// Never the path: what is said reaches socket replies.
fn said(error: io::Error) -> String {
    format!("its log: {}", error.kind())
}

#[cfg(test)]
mod tests {
    use ottospace_core::factory_log::State;

    use super::*;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        Scratch(std::env::temp_dir().join(format!("ottospace-factory-log-{name}-{}", std::process::id())))
    }

    fn add(state: &mut State, log: &mut Log, title: &str) {
        let entry = state.add("todo", title, 5).unwrap();
        log.append(&entry).unwrap();
        state.apply(&entry).unwrap();
    }

    #[test]
    fn a_log_opens_as_it_was_left() {
        let dir = scratch("kept");
        let (mut log, read) = Log::open(&dir.0, "/f/a.yml").unwrap();
        assert!(read.is_empty() && !dir.0.exists(), "nothing written for a factory with no work");
        let mut state = State::default();
        add(&mut state, &mut log, "a");
        add(&mut state, &mut log, "b");
        assert!(Log::open(&dir.0, "/f/a.yml").is_err(), "one writer");
        assert!(Log::open(&dir.0, "/g/a.yml").unwrap().1.is_empty(), "another file of that name has its own");
        drop(log);
        // A crash in the middle of a line, and of a character.
        let path = path(&dir.0, "/f/a.yml");
        let mut torn = std::fs::read(&path).unwrap();
        torn.extend_from_slice(&"{\"n\":3,\"é".as_bytes()[..9]);
        std::fs::write(&path, torn).unwrap();
        let (mut log, read) = Log::open(&dir.0, "/f/a.yml").unwrap();
        assert_eq!(State::replay(&read).unwrap(), state);
        add(&mut state, &mut log, "c");
        drop(log);
        assert_eq!(State::replay(&Log::open(&dir.0, "/f/a.yml").unwrap().1).unwrap(), state);
    }

    #[test]
    fn a_log_that_does_not_read_is_left_as_it_is() {
        let dir = scratch("broken");
        let (mut log, _) = Log::open(&dir.0, "/f/a.yml").unwrap();
        add(&mut State::default(), &mut log, "a");
        let path = path(&dir.0, "/f/a.yml");
        // Written to behind its back: refused, not mixed.
        let bad = [std::fs::read(&path).unwrap(), b"not json\n".to_vec()].concat();
        std::fs::write(&path, &bad).unwrap();
        assert!(log.append(&State::default().add("todo", "b", 6).unwrap()).is_err());
        drop(log);
        assert_eq!(Log::open(&dir.0, "/f/a.yml").err().as_deref(), Some("line 2 of its log does not read"));
        assert_eq!(std::fs::read(&path).unwrap(), bad);
    }
}
