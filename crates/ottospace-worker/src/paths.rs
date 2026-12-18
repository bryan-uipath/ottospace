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
        // There but not resolvable: a dangling link, which a write would follow out.
        if std::fs::symlink_metadata(&existing).is_ok() {
            return None;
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

/// The files a permission request names, as the policy checks them.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Files {
    /// Names no file: not a file tool, and no path-like key in its input.
    None,
    /// These paths (relative ones to the job's folder), and whether it writes.
    Paths(Vec<String>, bool),
    /// Names files the worker cannot check (an unknown tool's path, a pattern that climbs out):
    /// denied.
    Unchecked,
}

/// The file tools the worker knows every path argument of.
const KNOWN: [&str; 9] = ["Read", "Write", "Edit", "MultiEdit", "NotebookEdit", "NotebookRead", "Glob", "Grep", "LS"];

/// Those that only read. Any other tool is taken to write: the stricter.
const READS: [&str; 5] = ["Read", "Glob", "Grep", "LS", "NotebookRead"];

/// Keys that name a path in an input. In an unknown tool's input: unchecked, so denied.
const PATH_KEYS: [&str; 12] = [
    "file_path",
    "notebook_path",
    "path",
    "paths",
    "file",
    "files",
    "filename",
    "dir",
    "directory",
    "cwd",
    "root",
    "glob",
];

/// The files a permission request names, from its payload (`label: value` lines; Claude's
/// `input: {json}` and `blocked path:`). `in_files`: its station is Files, where naming no file
/// leaves the request unchecked.
pub(crate) fn files(tool: &str, payload: &str, in_files: bool) -> Files {
    let (mut found, mut input) = (Vec::new(), None);
    for line in payload.lines() {
        let Some((label, value)) = line.split_once(": ") else { continue };
        let Some(value) = unescaped(value) else { return Files::Unchecked };
        match label {
            "blocked path" => found.push(value),
            "input" => match serde_json::from_str::<serde_json::Value>(&value) {
                Ok(v) => input = Some(v),
                Err(_) => return Files::Unchecked,
            },
            _ => {}
        }
    }
    let input = input.unwrap_or_default();
    let known = KNOWN.contains(&tool);
    if !known && PATH_KEYS.iter().any(|k| !input[k].is_null()) {
        return Files::Unchecked;
    }
    if known {
        for key in ["file_path", "notebook_path", "path"] {
            match &input[key] {
                serde_json::Value::Null => {}
                serde_json::Value::String(path) => found.push(path.clone()),
                _ => return Files::Unchecked,
            }
        }
        // Glob's `pattern` and Grep's `glob` name files too (Grep's `pattern` is a regex).
        let pattern = if tool == "Glob" { &input["pattern"] } else { &input["glob"] };
        match pattern {
            serde_json::Value::Null => {}
            serde_json::Value::String(p) => match fixed(p) {
                Some(Some(prefix)) => found.push(prefix),
                Some(None) => {}
                None => return Files::Unchecked,
            },
            _ => return Files::Unchecked,
        }
        // Searches default to the folder.
        if found.is_empty() && matches!(tool, "Glob" | "Grep" | "LS") {
            found.push(".".into());
        }
    }
    match found.is_empty() {
        true if in_files || known => Files::Unchecked,
        true => Files::None,
        false => Files::Paths(found, !READS.contains(&tool)),
    }
}

/// A glob pattern's fixed part, to check as a path: `None`, it climbs (`..`); `Some(None)`, it is
/// relative (under the search's checked path); else an absolute pattern's part before its first
/// wildcard: `/w/src/**/*.rs` → `/w/src`.
fn fixed(pattern: &str) -> Option<Option<String>> {
    // Braces expand to anything (`{/etc,x}`, `{..,a}`); a part of wildcards and dots alone may
    // match `..` (`.*`, `[.][.]`): none can be checked.
    let dots = |c: &str| {
        let bare: String = c.chars().filter(|ch| !matches!(ch, '*' | '?' | '[' | ']')).collect();
        bare != c && !bare.is_empty() && bare.chars().all(|ch| ch == '.')
    };
    if pattern.contains(['{', '}']) || pattern.split('/').any(dots) {
        return None;
    }
    if Path::new(pattern).components().any(|c| c == Component::ParentDir) {
        return None;
    }
    if !pattern.starts_with('/') && !pattern.starts_with('~') {
        return Some(None);
    }
    if pattern.starts_with('~') {
        return None;
    }
    let wild = |c: &str| c.contains(['*', '?', '[', ']', '{', '}']);
    let prefix: PathBuf =
        Path::new(pattern).components().take_while(|c| !wild(&c.as_os_str().to_string_lossy())).collect();
    Some(Some(prefix.to_string_lossy().into_owned()))
}

/// Runner settings and instructions a job could rewrite to widen what its next run may do:
/// `.claude/`, `.codex/`, `.mcp.json`, `CLAUDE.md`, `AGENTS.md`, `.git/` (hooks), at any depth.
pub(crate) fn runner_config(folder: &str, path: &str) -> bool {
    let Ok(rel) = Path::new(path).strip_prefix(folder) else { return false };
    rel.components().any(|c| match c {
        Component::Normal(name) => {
            let name = name.to_string_lossy().to_ascii_lowercase();
            matches!(name.as_str(), ".claude" | ".codex" | ".git" | ".mcp.json" | "agents.md")
                || name.starts_with("claude.") && name.ends_with(".md")
                || name == "claude.md"
        }
        _ => false,
    })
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
        std::os::unix::fs::symlink(outside.join("gone/x.plist"), work.join("dangling")).unwrap();
        assert_eq!(canonical(w, "dangling"), None, "a dangling link: a write would follow it out");
        assert_eq!(canonical(w, "dangling/y"), None);
        let up = canonical(w, "../work2/x").unwrap();
        assert!(!ottospace_core::paths::inside(w, &up), "a sibling with the same prefix");
    }

    #[test]
    fn a_requests_files_come_from_its_payload() {
        let edit = r#"input: {"file_path":"/w/a.rs","old_string":"x"}"#;
        assert_eq!(files("Edit", edit, true), Files::Paths(vec!["/w/a.rs".to_string()], true));
        let read = "input: {\"file_path\":\"/etc/hosts\"}\nblocked path: /etc/hosts";
        assert!(matches!(files("Read", read, true), Files::Paths(f, false) if f.len() == 2));
        assert_eq!(files("Edit", "input: {\"x\":1}", true), Files::Unchecked, "no file: unchecked, denied");
        assert_eq!(files("Edit", r#"input: {"file_path":["/a"]}"#, true), Files::Unchecked);
    }

    #[test]
    fn patterns_are_checked_by_their_fixed_part() {
        let glob = |p: &str| files("Glob", &format!("input: {{\"pattern\":{}}}", serde_json::json!(p)), true);
        assert_eq!(glob("/etc/**/*.conf"), Files::Paths(vec!["/etc".into()], false));
        assert_eq!(glob("src/**/*.rs"), Files::Paths(vec![".".into()], false), "relative: under the folder");
        assert_eq!(glob("../**/*"), Files::Unchecked, "climbs out");
        assert_eq!(glob("src/../../x"), Files::Unchecked);
        assert_eq!(glob("~/.ssh/*"), Files::Unchecked);
        for braced in ["{/etc,x}/*", "{..,a}/*", "src/{a,b}.rs", "src/}"] {
            assert_eq!(glob(braced), Files::Unchecked, "{braced}");
        }
        for dotted in [".*/x", "[.][.]/x", "src/?./y", ".?"] {
            assert_eq!(glob(dotted), Files::Unchecked, "{dotted}");
        }
        assert_eq!(glob("src/*.rs"), Files::Paths(vec![".".into()], false));
        assert_eq!(glob(".github/*.yml"), Files::Paths(vec![".".into()], false), "a dotted name, not dots alone");
        let grep = r#"input: {"pattern":"secret","glob":"/Users/me/**"}"#;
        assert_eq!(files("Grep", grep, true), Files::Paths(vec!["/Users/me".into()], false));
        assert_eq!(
            files("Grep", r#"input: {"pattern":"/etc/passwd"}"#, true),
            Files::Paths(vec![".".into()], false),
            "a regex, not a path"
        );
    }

    #[test]
    fn an_unknown_tools_path_is_unchecked() {
        assert_eq!(files("mcp__fs__read", r#"input: {"path":"/etc/hosts"}"#, false), Files::Unchecked);
        assert_eq!(files("mcp__x__y", r#"input: {"directory":"/"}"#, false), Files::Unchecked);
        assert_eq!(files("Bash", r#"input: {"command":"ls"}"#, false), Files::None);
        assert_eq!(files("mcp__x__y", r#"input: {"q":"a"}"#, true), Files::Unchecked, "a file tool naming none");
    }

    #[test]
    fn runner_settings_are_found_at_any_depth() {
        for p in [
            "/w/.claude/settings.json",
            "/w/sub/.codex/config.toml",
            "/w/.mcp.json",
            "/w/CLAUDE.md",
            "/w/a/AGENTS.md",
            "/w/.git/hooks/pre-commit",
            "/w/CLAUDE.local.md",
        ] {
            assert!(runner_config("/w", p), "{p}");
        }
        for p in ["/w/src/main.rs", "/w/README.md", "/x/.claude/settings.json"] {
            assert!(!runner_config("/w", p), "{p}");
        }
    }
}
