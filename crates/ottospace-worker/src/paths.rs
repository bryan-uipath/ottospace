//! A permission request's files, resolved as the policy checks them: each path made canonical
//! (the deepest part that exists with its links resolved, then the rest as written), so a link
//! inside the folder that points out of it is seen as outside.

use std::path::{Component, Path, PathBuf};

use ottospace_core::escape::unescaped;

/// `path` (relative to `cwd` if it is relative) made canonical. `None` for a `..` past what
/// exists (it could climb out through a link), or nothing that exists at all.
pub(crate) fn canonical(cwd: &str, path: &str) -> Option<String> {
    let full = Path::new(cwd).join(path);
    let mut existing = full.clone();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let base = loop {
        if let Ok(found) = std::fs::canonicalize(&existing) {
            break found;
        }
        match existing.components().next_back()? {
            Component::Normal(name) => rest.push(name.to_os_string()),
            Component::CurDir => {}
            _ => return None,
        }
        existing = existing.parent()?.to_path_buf();
    };
    let mut out: PathBuf = base;
    out.extend(rest.iter().rev());
    out.to_str().map(str::to_string)
}

/// The files a permission request names, from its payload (`label: value` lines; Claude's
/// `input: {json}` and `blocked path:`), and whether it writes. `None`: no file found, so the
/// request cannot be checked against the folder (denied).
pub(crate) fn files(tool: &str, payload: &str) -> Option<(Vec<String>, bool)> {
    let mut found = Vec::new();
    for line in payload.lines() {
        let Some((label, value)) = line.split_once(": ") else { continue };
        let value = unescaped(value)?;
        match label {
            "blocked path" => found.push(value),
            "input" => {
                let input: serde_json::Value = serde_json::from_str(&value).ok()?;
                for key in ["file_path", "notebook_path", "path"] {
                    if let Some(path) = input[key].as_str() {
                        found.push(path.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    // A tool not known to only read is taken to write: the stricter.
    let write = !matches!(tool, "Read" | "Glob" | "Grep" | "LS" | "NotebookRead");
    (!found.is_empty()).then_some((found, write))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder under the temp dir, removed on drop.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_link_out_of_the_folder_is_outside() {
        let dir = Scratch(std::env::temp_dir().join(format!("ottospace-worker-paths-{}", std::process::id())));
        let (work, outside) = (dir.0.join("work"), dir.0.join("outside"));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, work.join("link")).unwrap();
        let work = std::fs::canonicalize(&work).unwrap();
        let w = work.to_str().unwrap();
        let resolved = canonical(w, "link/new.txt").unwrap();
        assert_eq!(Path::new(&resolved), std::fs::canonicalize(&outside).unwrap().join("new.txt"));
        assert!(!ottospace_core::paths::inside(w, &resolved), "a link out is outside");
        let inner = canonical(w, "src/a.rs").unwrap();
        assert!(ottospace_core::paths::inside(w, &inner), "a file not yet made, inside");
        assert_eq!(canonical(w, "src/../../x"), None, "a `..` past what exists");
        let up = canonical(w, "../work2/x").unwrap();
        assert!(!ottospace_core::paths::inside(w, &up), "a sibling with the same prefix");
    }

    #[test]
    fn a_requests_files_come_from_its_payload() {
        let edit = r#"input: {"file_path":"/w/a.rs","old_string":"x"}"#;
        assert_eq!(files("Edit", edit), Some((vec!["/w/a.rs".to_string()], true)));
        let read = "input: {\"file_path\":\"/etc/hosts\"}\nblocked path: /etc/hosts";
        assert_eq!(files("Read", read).map(|(f, w)| (f.len(), w)), Some((2, false)));
        assert_eq!(files("Edit", "input: {\"x\":1}"), None, "no file: unchecked, denied");
    }
}
