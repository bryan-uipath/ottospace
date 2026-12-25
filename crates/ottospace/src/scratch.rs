//! Tests only: a file or folder in the system temp dir that goes when the test ends, pass or fail;
//! and the shell's own source, for a test of how it is written.

use std::path::{Path, PathBuf};

/// `$TMPDIR/<name>`, emptied now and removed on drop. Use it as a `&Path`.
pub struct Scratch(PathBuf);

impl Scratch {
    /// An empty folder.
    pub fn dir(name: &str) -> Self {
        let scratch = Self::path(name);
        std::fs::create_dir_all(&scratch.0).unwrap();
        scratch
    }

    /// A path with nothing at it yet: for a file.
    pub fn path(name: &str) -> Self {
        let scratch = Self(std::env::temp_dir().join(name));
        scratch.remove();
        scratch
    }

    fn remove(&self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        self.remove();
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

/// Every `.rs` file under `src`: its path from there, and its text.
pub fn sources() -> Vec<(String, String)> {
    fn files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = Vec::new();
    files(&src, &mut paths);
    assert!(paths.len() > 50, "the scan is broken");
    let read = |path: PathBuf| {
        let name = path.strip_prefix(&src).unwrap().to_string_lossy().into_owned();
        (name, std::fs::read_to_string(&path).unwrap())
    };
    paths.into_iter().map(read).collect()
}

/// The files, but `own`, where `count` finds more than `most` allows (none, for one not on it).
pub fn over(most: &[(&str, usize)], own: &str, count: impl Fn(&str) -> usize) -> Vec<String> {
    let judge = |(file, text): (String, String)| {
        let found = count(&text);
        let most = most.iter().find(|(of, _)| *of == file).map_or(0, |(_, most)| *most);
        (found > most && file != own).then(|| format!("(\"{file}\", {found}), was {most}"))
    };
    sources().into_iter().filter_map(judge).collect()
}
