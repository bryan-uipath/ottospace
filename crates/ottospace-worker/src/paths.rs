//! A permission request's files, resolved as the policy checks them: each path made canonical
//! (the deepest part that exists with its links resolved, then the rest as written), so a link
//! inside the folder that points out of it is seen as outside. On Windows a canonical path is a
//! plain one (`C:\work`, `\\server\share\work`), never `\\?\`: every path the worker
//! compares (`ottospace_core::paths::inside`, by prefix kind) is one of these.

use std::path::{Component, Path, PathBuf};

use ottospace_core::escape::unescaped;

/// `path` with its links resolved, as text: it exists. Windows' `\\?\C:\x` is `C:\x`.
pub(crate) fn real(path: &Path) -> Option<String> {
    let found = std::fs::canonicalize(path).ok()?;
    plain(found.to_str()?)
}

/// A canonical path as a plain one: on Windows without its `\\?\` (a disk's) or `\\?\UNC\` (a
/// share's); any other verbatim or device path is refused.
#[cfg(windows)]
fn plain(path: &str) -> Option<String> {
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{share}"));
    }
    let disk = path.strip_prefix(r"\\?\")?;
    let b = disk.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && &b[1..3] == br":\").then(|| disk.to_string())
}

#[cfg(unix)]
fn plain(path: &str) -> Option<String> {
    Some(path.to_string())
}

/// Windows: whether `path` may reach the filesystem at all, by its text alone: a local disk's
/// absolute path (no share, so no SMB to another host; no verbatim or device path), every name as
/// Win32 keeps it (`ottospace_core::paths::inside`'s rules: no `..`, name ending in `.` or a space,
/// or device such as `NUL.txt`), and no stream (`.mcp.json::$DATA` is `.mcp.json`).
#[cfg(windows)]
fn local(path: &Path) -> bool {
    use std::path::Prefix;
    let mut parts = path.components();
    let disk = matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    let stream = parts.any(|c| matches!(c, Component::Normal(n) if n.to_str().is_none_or(|n| n.contains(':'))));
    disk && path.has_root() && !stream && path.to_str().is_some_and(|t| ottospace_core::paths::inside(t, t))
}

/// Windows: whether resolving `path` stays on local disks, asked before `canonicalize` (which would
/// follow a link to `\\host\share` and contact that host). Its drive is a local one (not a mapped
/// share); each part that exists is no reparse point, or a known local kind (`LOCAL_TAGS`), or a
/// link or junction whose target, read and never followed, is `target`-checked and itself
/// `stays_local`, at most 32 deep. Any error but "not found" refuses. Fails closed; what changes
/// between this check and the open is not seen (the link's owner could swap it).
#[cfg(windows)]
fn stays_local(path: &Path, depth: u32) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    /// `DRIVE_REMOVABLE`, `DRIVE_FIXED`, `DRIVE_CDROM`, `DRIVE_RAMDISK`; not `DRIVE_REMOTE` (4).
    const LOCAL_DRIVES: [u32; 4] = [2, 3, 5, 6];
    /// `FILE_ATTRIBUTE_REPARSE_POINT`.
    const REPARSE: u32 = 0x400;
    if depth > 32 || !local(path) {
        return false;
    }
    let mut parts = path.components();
    let Some(Component::Prefix(drive)) = parts.next() else { return false };
    let mut so_far = PathBuf::from(drive.as_os_str());
    so_far.push(r"\");
    // SAFETY: a NUL-terminated path.
    if !LOCAL_DRIVES.contains(&unsafe { GetDriveTypeW(crate::win::wide(&so_far).as_ptr()) }) {
        return false;
    }
    let names: Vec<_> = parts.skip(1).collect();
    for (i, name) in names.iter().enumerate() {
        let parent = so_far.clone();
        so_far.push(name);
        let meta = match std::fs::symlink_metadata(&so_far) {
            Ok(meta) => meta,
            // Not there: nothing past it to follow.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) => return false,
        };
        if meta.file_attributes() & REPARSE == 0 {
            continue;
        }
        match reparse_tag(&so_far) {
            Some(tag) if LOCAL_TAGS.contains(&tag) || tag & 0xFFFF_0FFF == CLOUD => continue,
            Some(SYMLINK | MOUNT_POINT) => {}
            _ => return false,
        }
        let Some(next) = std::fs::read_link(&so_far).ok().and_then(|t| target(&parent, &t, &names[i + 1..])) else {
            return false;
        };
        return stays_local(&next, depth + 1);
    }
    true
}

/// `IO_REPARSE_TAG_SYMLINK`, `IO_REPARSE_TAG_MOUNT_POINT` (a junction): followed by their target.
#[cfg(windows)]
const SYMLINK: u32 = 0xA000_000C;
#[cfg(windows)]
const MOUNT_POINT: u32 = 0xA000_0003;
/// Reparse points that stay on this disk, read as plain entries: dedup, WOF (compressed),
/// a Unix socket, OneDrive's, ProjFS (VFS for Git).
#[cfg(windows)]
const LOCAL_TAGS: [u32; 5] = [0x8000_0013, 0x8000_0017, 0x8000_0023, 0x8000_0021, 0x9000_001C];
/// `IO_REPARSE_TAG_CLOUD` and its sixteen variants (`0x9000_X01A`): OneDrive's placeholders.
#[cfg(windows)]
const CLOUD: u32 = 0x9000_001A;

/// The reparse tag of `path`'s entry, as its folder lists it (`FindFirstFileW`, no open).
#[cfg(windows)]
fn reparse_tag(path: &Path) -> Option<u32> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};
    // SAFETY: a NUL-terminated name and a buffer for one entry; the search closed.
    unsafe {
        let mut data: WIN32_FIND_DATAW = std::mem::zeroed();
        let find = FindFirstFileW(crate::win::wide(path).as_ptr(), &mut data);
        if find == INVALID_HANDLE_VALUE {
            return None;
        }
        FindClose(find);
        Some(data.dwReserved0)
    }
}

/// Where a link in `parent` to `target` leads, with `rest` after it; `None` unless the target is
/// a local disk's absolute path (`C:\x`, or verbatim `\\?\C:\x`) or a relative one (`..` taken by
/// its text: nothing above is a link). A share, `\\?\UNC\`, `\\?\Volume{…}`, `\\?\GLOBALROOT`,
/// `\\.\` or `\??\` device path, `\x` or `C:x`: `None`.
#[cfg(windows)]
fn target(parent: &Path, target: &Path, rest: &[Component]) -> Option<PathBuf> {
    use std::path::Prefix;
    let mut parts = target.components().peekable();
    let mut next = match parts.peek() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) if target.has_root() => {
                parts.next();
                parts.next();
                PathBuf::from(format!(r"{}:\", d as char))
            }
            _ => return None,
        },
        Some(Component::RootDir) => return None,
        _ => parent.to_path_buf(),
    };
    for c in parts.chain(rest.iter().copied()) {
        match c {
            Component::ParentDir => {
                next.pop();
            }
            Component::CurDir => {}
            Component::Normal(n) => next.push(n),
            Component::Prefix(_) | Component::RootDir => return None,
        }
    }
    Some(next)
}

/// A folder the local user grants, made canonical: it exists. On Windows `local` and
/// `stays_local` first, before anything is resolved; and what it resolves to is local too.
pub(crate) fn folder(path: &str) -> Option<String> {
    #[cfg(windows)]
    return stays_local(Path::new(path), 0)
        .then(|| real(Path::new(path)))
        .flatten()
        .filter(|real| local(Path::new(real)));
    // A relative path is no folder: never one read from `/` (`tmp` is not `/tmp`).
    #[cfg(unix)]
    Some(path).filter(|p| Path::new(p).is_absolute()).and_then(|p| canonical("/", p))
}

/// `path` (relative to `cwd` if it is relative) made canonical. `None` for a `..` past what
/// exists (it could climb out through a link), or nothing that exists at all. On Windows, before
/// any file is touched, `None` unless `cwd` and the path are `local` and the path is in `cwd` by
/// its text: what is outside is never resolved; and unless it `stays_local` (a share's host never
/// contacted, even through a link).
pub(crate) fn canonical(cwd: &str, path: &str) -> Option<String> {
    let full = Path::new(cwd).join(path);
    #[cfg(windows)]
    if !local(Path::new(cwd))
        || !local(&full)
        || !ottospace_core::paths::inside(cwd, full.to_str()?)
        || !stays_local(&full, 0)
    {
        return None;
    }
    #[cfg(target_os = "linux")]
    if through_proc(&full) {
        return None;
    }
    let mut existing = full.clone();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let base = loop {
        if let Ok(found) = std::fs::canonicalize(&existing) {
            break PathBuf::from(plain(found.to_str()?)?);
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
    let out = out.to_str()?.to_string();
    #[cfg(windows)]
    if !local(Path::new(&out)) {
        return None;
    }
    // In `cwd` only as the disk spells it: a case-sensitive folder may hold `App` and `app`, which
    // `inside` (folding case) takes for one.
    #[cfg(windows)]
    {
        let pre = if cwd.ends_with('\\') { cwd.to_string() } else { format!(r"{cwd}\") };
        if out != cwd && !out.starts_with(&pre) {
            return None;
        }
    }
    Some(out)
}

/// Whether `path` passes through `/proc`, by its name or a link's: `/proc/self/cwd` is one folder to
/// the worker and another to the CLI, so what the worker checks is not what the CLI opens.
#[cfg(target_os = "linux")]
fn through_proc(path: &Path) -> bool {
    let (mut at, mut links) = (PathBuf::from("/"), 0);
    let parts = |p: &Path| p.components().rev().map(|c| c.as_os_str().to_os_string()).collect::<Vec<_>>();
    // What is left to walk, the next one last.
    let mut left = parts(path);
    while let Some(part) = left.pop() {
        // `..` from what is already resolved; a `/` starts again.
        if part == ".." {
            at.pop();
        }
        if part == ".." || part == "." {
            continue;
        }
        at.push(part);
        if at.starts_with("/proc") {
            return true;
        }
        if let Ok(to) = std::fs::read_link(&at) {
            links += 1;
            // More than the system follows.
            if links > 40 {
                return true;
            }
            at.pop();
            left.extend(parts(&to));
        }
    }
    false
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
        // Glob's `pattern` and Grep's `glob` name files too, under the search root (Grep's
        // `pattern` is a regex).
        let pattern = if tool == "Glob" { &input["pattern"] } else { &input["glob"] };
        match pattern {
            serde_json::Value::Null => {}
            serde_json::Value::String(p) if pattern_ok(p) => {}
            serde_json::Value::String(_) => return Files::Unchecked,
            _ => return Files::Unchecked,
        }
        // Searches default to the folder.
        if found.is_empty() && matches!(tool, "Glob" | "Grep" | "LS") {
            found.push(".".into());
        }
    }
    // `~/x` or ` x`: the CLI may read another file than the one joined under the folder.
    if found.iter().any(|p| p.starts_with('~') || p.trim() != p) {
        return Files::Unchecked;
    }
    match found.is_empty() {
        true if in_files || known => Files::Unchecked,
        true => Files::None,
        false => Files::Paths(found, !READS.contains(&tool)),
    }
}

/// Whether a glob pattern can be checked: relative (under the search root, itself checked), and
/// each part a literal name (not `.` or `..`), `*`, `**`, or literal text with `*` and `?` whose
/// letters are not dots alone (`*.rs`, `foo?.txt`). An allowlist: anything else (`[`, `{`, `\`, a
/// root, `~`, a drive, `.*`) cannot be checked, so is denied.
fn pattern_ok(pattern: &str) -> bool {
    if pattern.is_empty() || pattern.starts_with(['/', '~']) || pattern.contains(['[', ']', '{', '}', '\\', ':']) {
        return false;
    }
    pattern.split('/').all(|part| {
        let literal: String = part.chars().filter(|c| !matches!(c, '*' | '?')).collect();
        let named = !literal.is_empty() && !literal.chars().all(|c| c == '.');
        matches!(part, "*" | "**") || named
    })
}

/// Runner settings and instructions a job could rewrite to widen what its next run may do:
/// `.claude/`, `.codex/`, `.mcp.json`, `CLAUDE.md`, `AGENTS.md`, `.git/` (hooks), at any depth.
pub(crate) fn runner_config(folder: &str, path: &str) -> bool {
    let Ok(rel) = Path::new(path).strip_prefix(folder) else { return false };
    rel.components().any(|c| match c {
        Component::Normal(name) => {
            // Folded as a case-insensitive disk may: `ſ` is `s` (APFS, NTFS), `ı` is `i` (NTFS),
            // so `.mcp.jſon` is `.mcp.json`.
            let name: String = name
                .to_string_lossy()
                .chars()
                .map(|c| match c {
                    'ſ' => 's',
                    'ı' => 'i',
                    '\u{212A}' => 'k',
                    c => c.to_ascii_lowercase(),
                })
                .collect();
            matches!(name.as_str(), ".claude" | ".codex" | ".git" | ".mcp.json" | "agents.md")
                || name.starts_with("claude.") && name.ends_with(".md")
                || name == "claude.md"
        }
        _ => false,
    })
}

/// A folder under the temp dir, removed on drop: a failed test leaves none behind.
#[cfg(test)]
pub(crate) struct Scratch(pub(crate) PathBuf);

#[cfg(test)]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link at `at` to the folder or file `target` (Windows: a symbolic link, as an admin or in
    /// developer mode, as on the runner).
    fn link(target: &Path, at: &Path, dir: bool) {
        #[cfg(unix)]
        let made = (dir, std::os::unix::fs::symlink(target, at)).1;
        #[cfg(windows)]
        let made = if dir {
            std::os::windows::fs::symlink_dir(target, at)
        } else {
            std::os::windows::fs::symlink_file(target, at)
        };
        made.unwrap();
    }

    #[test]
    fn a_link_out_of_the_folder_is_outside() {
        let dir = Scratch(std::env::temp_dir().join(format!("ottospace-worker-paths-{}", std::process::id())));
        let (work, outside) = (dir.0.join("work"), dir.0.join("outside"));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        link(&outside, &work.join("link"), true);
        let w = real(&work).unwrap();
        let w = w.as_str();
        // Unix: resolved to where it leads, which the policy finds outside. Windows: refused, as
        // what it resolves to is not in the folder as the disk spells it.
        #[cfg(unix)]
        {
            let resolved = canonical(w, "link/new.txt").unwrap();
            assert_eq!(Path::new(&resolved), Path::new(&real(&outside).unwrap()).join("new.txt"));
            assert!(!ottospace_core::paths::inside(w, &resolved), "a link out is outside");
        }
        #[cfg(windows)]
        assert_eq!(canonical(w, "link/new.txt"), None, "a link out is refused");
        let inner = canonical(w, "src/a.rs").unwrap();
        assert!(ottospace_core::paths::inside(w, &inner), "a file not yet made, inside");
        assert_eq!(canonical(w, "src/../../x"), None, "a `..` past what exists");
        link(&outside.join("gone/x.plist"), &work.join("dangling"), false);
        assert_eq!(canonical(w, "dangling"), None, "a dangling link: a write would follow it out");
        assert_eq!(canonical(w, "dangling/y"), None);
        #[cfg(unix)]
        {
            let up = canonical(w, "../work2/x").unwrap();
            assert!(!ottospace_core::paths::inside(w, &up), "a sibling with the same prefix");
        }
    }

    /// `l/code/app/f` with `l` a link to `/proc/self/cwd`: inside for a worker in `/`, and out of the
    /// folder for a CLI in it. Refused, however it gets there.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_link_through_proc_is_refused() {
        let dir = Scratch(std::env::temp_dir().join(format!("ottospace-worker-proc-{}", std::process::id())));
        std::fs::create_dir_all(dir.0.join("work/src")).unwrap();
        let w = real(&dir.0.join("work")).unwrap();
        let at = |name: &str| Path::new(&w).join(name);
        link(Path::new("/proc/self/cwd"), &at("l"), true);
        link(Path::new("./l"), &at("src/../two"), true);
        link(Path::new("/dev/fd"), &at("fds"), true);
        link(Path::new("./src"), &at("fine"), true);
        for bad in ["l", "l/x", "two/x", "src/../l/x", "fds/0", "/proc/self/cwd/x", "/proc/1/root"] {
            assert_eq!(canonical(&w, bad), None, "{bad}");
        }
        assert_eq!(folder("/proc/self/cwd"), None, "nor granted");
        assert_eq!(canonical(&w, "fine/new.rs"), Some(format!("{w}/src/new.rs")));
    }

    /// Windows: never `\\?\`; refused before any file is touched: what Win32 reads otherwise
    /// than its text (a stream, `..`, a name ending in `.` or a space, a device), a share or
    /// device path, and what is outside the folder by its text.
    #[cfg(windows)]
    #[test]
    fn a_windows_path_is_plain_and_refuses_what_win32_rewrites() {
        let dir = Scratch(std::env::temp_dir().join(format!("ottospace-worker-winpaths-{}", std::process::id())));
        std::fs::create_dir_all(dir.0.join("work")).unwrap();
        let w = real(&dir.0.join("work")).unwrap();
        assert!(!w.starts_with(r"\\") && w.as_bytes()[1] == b':', "{w}");
        assert_eq!(canonical(&w, r"src\a.rs"), Some(format!(r"{w}\src\a.rs")));
        for bad in [
            r"a*b\x",
            r".mcp.json::$DATA",
            r"a.rs:x",
            r"src\..\a.rs",
            r"..\work\a.rs",
            "C:a.rs",
            r".claude.\settings.json",
            r"CLAUDE.md ",
            r"src\NUL.txt",
            "con",
            r"COM1.log",
            r"lpt9",
            r"\\attacker\share\x",
            r"\\?\UNC\attacker\share\x",
            r"\\.\pipe\x",
            r"\\?\C:\x",
            r"\Windows\win.ini",
            r"D:\x",
        ] {
            assert_eq!(canonical(&w, bad), None, "{bad}");
        }
        assert_eq!(folder(&w), Some(w.clone()));
        for bad in [r"\\attacker\share", r"\\?\C:\Windows", r"C:\work.", "C:x", r"C:\NUL"] {
            assert_eq!(folder(bad), None, "{bad}");
        }
        // Links (made, never followed): to a share, refused unresolved, there or on the way; one
        // that stays on this disk, resolved. Making one needs the right (the runner has it).
        let (share, near) = (dir.0.join(r"work\share"), dir.0.join(r"work\near"));
        std::fs::create_dir_all(dir.0.join(r"work\sub")).unwrap();
        if std::os::windows::fs::symlink_dir(r"\\attacker.invalid\share", &share).is_ok() {
            std::os::windows::fs::symlink_dir(r"sub\..\share", &near).unwrap();
            assert_eq!(canonical(&w, r"share\x"), None, "a link to a share");
            for (i, to) in [
                r"\\?\UNC\attacker.invalid\share",
                r"\\.\pipe\x",
                r"\\?\Volume{00000000-0000-0000-0000-000000000000}\",
                r"\\?\GLOBALROOT\Device\Mup\attacker.invalid\share",
                r"\??\UNC\attacker.invalid\share",
            ]
            .into_iter()
            .enumerate()
            {
                let l = dir.0.join(format!(r"work\to{i}"));
                std::os::windows::fs::symlink_dir(to, &l).unwrap();
                assert_eq!(canonical(&w, &format!(r"to{i}\x")), None, "a link to {to}");
                std::fs::remove_dir(&l).unwrap();
            }
            assert_eq!(canonical(&w, r"near\x"), None, "a relative link to a link to a share");
            assert_eq!(folder(&format!(r"{w}\share")), None);
            std::fs::remove_dir(&near).unwrap();
            std::os::windows::fs::symlink_dir("sub", &near).unwrap();
            assert_eq!(canonical(&w, r"near\x"), Some(format!(r"{w}\sub\x")), "a link on this disk");
            std::fs::remove_dir(&near).unwrap();
            std::fs::remove_dir(&share).unwrap();
        } else {
            eprintln!("no right to make links: not tested");
        }
        // A case-sensitive folder holding `App` and `app`: one granted is not the other.
        let cs = dir.0.join("cs");
        std::fs::create_dir_all(&cs).unwrap();
        let on = std::process::Command::new("fsutil")
            .args(["file", "setCaseSensitiveInfo", cs.to_str().unwrap(), "enable"])
            .output()
            .is_ok_and(|o| o.status.success());
        if on && std::fs::create_dir(cs.join("App")).is_ok() && std::fs::create_dir(cs.join("app")).is_ok() {
            std::fs::write(cs.join(r"app\x"), "x").unwrap();
            let app = real(&cs.join("App")).unwrap();
            let theirs = format!(r"{}\app\x", real(&cs).unwrap());
            assert_eq!(canonical(&app, &theirs), None, "a sibling that differs by case");
            assert_eq!(canonical(&app, "y"), Some(format!(r"{app}\y")));
        } else {
            eprintln!("no case-sensitive folders here: not tested");
        }
    }

    /// Windows: a link's target, by its text: a local disk's absolute path (plain or verbatim) or a
    /// relative one leads on; every other form is refused.
    #[cfg(windows)]
    #[test]
    fn a_links_target_leads_on_only_to_a_local_disk() {
        let parent = Path::new(r"C:\w\a");
        let rest = [Component::Normal("x".as_ref())];
        let to = |t: &str| target(parent, Path::new(t), &rest).map(|p| p.to_str().unwrap().to_string());
        assert_eq!(to(r"C:\other").as_deref(), Some(r"C:\other\x"));
        assert_eq!(to(r"\\?\D:\other").as_deref(), Some(r"D:\other\x"));
        assert_eq!(to(r"..\b").as_deref(), Some(r"C:\w\b\x"));
        assert_eq!(to("b").as_deref(), Some(r"C:\w\a\b\x"));
        for bad in [
            r"\\host\share",
            r"\\?\UNC\host\share",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\",
            r"\\?\GLOBALROOT\Device\Mup\host",
            r"\\.\pipe\x",
            r"\\.\C:\x",
            r"\??\C:\x",
            r"\x",
            "C:x",
        ] {
            assert_eq!(to(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_requests_files_come_from_its_payload() {
        let edit = r#"input: {"file_path":"/w/a.rs","old_string":"x"}"#;
        assert_eq!(files("Edit", edit, true), Files::Paths(vec!["/w/a.rs".to_string()], true));
        let read = "input: {\"file_path\":\"/etc/hosts\"}\nblocked path: /etc/hosts";
        assert!(matches!(files("Read", read, true), Files::Paths(f, false) if f.len() == 2));
        assert_eq!(files("Edit", "input: {\"x\":1}", true), Files::Unchecked, "no file: unchecked, denied");
        assert_eq!(files("Edit", r#"input: {"file_path":["/a"]}"#, true), Files::Unchecked);
        for odd in ["~/.ssh/id_rsa", " a.rs", "a.rs\t"] {
            let edit = format!("input: {{\"file_path\":{}}}", serde_json::json!(odd));
            assert_eq!(files("Edit", &edit, true), Files::Unchecked, "{odd:?}: the CLI may read another");
        }
        assert_eq!(files("Bash", "blocked path: ~/x", false), Files::Unchecked);
    }

    #[test]
    fn only_patterns_of_the_allowlist_pass() {
        let glob = |p: &str| files("Glob", &format!("input: {{\"pattern\":{}}}", serde_json::json!(p)), true);
        for ok in ["src/**/*.rs", "*.md", "**/foo?.txt", "*", "**", ".github/*.yml", "a/*name*/b"] {
            assert_eq!(glob(ok), Files::Paths(vec![".".into()], false), "{ok}");
        }
        for bad in [
            "[.][.]/x", "{a,..}", ".*/x", "..", "/etc/*", "~/x", "a/[!x]", "**/..", "a//b", "?", "a/./b", "x\\y",
            "C:/x", "", "src/}", "?./y",
        ] {
            assert_eq!(glob(bad), Files::Unchecked, "{bad}");
        }
        // The search root is the path checked: here outside the folder, whatever the pattern.
        let rooted = files("Glob", r#"input: {"pattern":"*.conf","path":"/etc"}"#, true);
        assert_eq!(rooted, Files::Paths(vec!["/etc".into()], false));
        let grep = r#"input: {"pattern":"secret","glob":"/Users/me/**"}"#;
        assert_eq!(files("Grep", grep, true), Files::Unchecked, "a rooted glob");
        // Braces anywhere in a glob (Glob's `pattern`, Grep's `glob`): refused, never asked.
        for braced in ["*.{rs,toml}", "{a,b}/*.rs", "src/{x", "y}"] {
            assert_eq!(glob(braced), Files::Unchecked, "{braced}");
            let grep = format!("input: {{\"pattern\":\"x\",\"glob\":{}}}", serde_json::json!(braced));
            assert_eq!(files("Grep", &grep, true), Files::Unchecked, "{braced}");
        }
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
        assert!(runner_config("/w", "/w/.mcp.jſon") && runner_config("/w", "/w/sub/.gıt/hooks/x"));
        for p in ["/w/src/main.rs", "/w/README.md", "/x/.claude/settings.json"] {
            assert!(!runner_config("/w", p), "{p}");
        }
    }
}
