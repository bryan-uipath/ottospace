//! Whether a path is inside a folder, by its text alone: no file is read, links are not followed
//! (the caller resolves them first). Fails closed.

/// A file or folder a runner loads by itself in a checkout, its settings, hooks and instructions, by its name:
/// what a job rewrites there widens what its next run may do. Folded as a case-insensitive disk may: `ſ` is `s`
/// (APFS, NTFS), `ı` is `i` (NTFS), so `.mcp.jſon` is `.mcp.json`.
pub fn runner_config(name: &str) -> bool {
    let fold = |c: char| match c {
        'ſ' => 's',
        'ı' => 'i',
        '\u{212A}' => 'k',
        c => c.to_ascii_lowercase(),
    };
    let name: String = name.chars().map(fold).collect();
    let named = [".claude", ".codex", ".agents", ".git", ".mcp.json", "agents.md", "agents.override.md"];
    named.contains(&name.as_str()) || name.starts_with("claude.") && name.ends_with(".md")
}

/// True if `path` is `cwd` or below it, part by part. A relative path is read from `cwd`; a `..`
/// anywhere counts as outside.
#[cfg(not(windows))]
pub fn inside(cwd: &str, path: &str) -> bool {
    let parts = |path: &str| -> Vec<String> {
        path.split('/').filter(|part| !part.is_empty() && *part != ".").map(str::to_string).collect()
    };
    let path = if path.starts_with('/') { parts(path) } else { parts(&format!("{cwd}/{path}")) };
    !path.iter().any(|part| part == "..") && path.starts_with(&parts(cwd))
}

/// As elsewhere, by Windows' own parse, ASCII compared without case (`C:\Work` is `c:/work`). Its
/// prefix (a drive, a UNC share, a verbatim or device path) and root must be `cwd`'s, kind and all:
/// `C:x`, `\x` (the drive's root) and `\\C:\x` (a share) are outside `C:\`. Fails closed, with no
/// file read: a name Win32 would rewrite (`work.`, `work `, `...`, a device such as `NUL.txt`) is
/// outside, and links and junctions are not followed.
#[cfg(windows)]
pub fn inside(cwd: &str, path: &str) -> bool {
    use std::path::{Component, Prefix};
    // A name's bytes to compare: ASCII folded if it is UTF-8, else as they are.
    let key = |name: &std::ffi::OsStr| match name.to_str() {
        Some(name) => name.to_ascii_lowercase().into_bytes(),
        None => name.as_encoded_bytes().to_vec(),
    };
    // Each part; the prefix as one, its kind first. `None`: a `..`, or a name Win32 rewrites.
    let parts = |path: &std::path::Path| -> Option<Vec<Vec<u8>>> {
        let mut parts = Vec::new();
        for component in path.components() {
            parts.push(match component {
                Component::Prefix(prefix) => {
                    let (kind, names) = match prefix.kind() {
                        Prefix::Disk(drive) => ("disk", vec![vec![drive.to_ascii_lowercase()]]),
                        Prefix::VerbatimDisk(drive) => ("verbatim disk", vec![vec![drive.to_ascii_lowercase()]]),
                        Prefix::UNC(server, share) => ("unc", vec![key(server), key(share)]),
                        Prefix::VerbatimUNC(server, share) => ("verbatim unc", vec![key(server), key(share)]),
                        Prefix::Verbatim(name) => ("verbatim", vec![key(name)]),
                        Prefix::DeviceNS(name) => ("device", vec![key(name)]),
                    };
                    // Each name after its length, so no two lists join alike.
                    let mut part = kind.as_bytes().to_vec();
                    for name in names {
                        part.extend((name.len() as u64).to_le_bytes());
                        part.extend(name);
                    }
                    part
                }
                Component::RootDir => b"\\".to_vec(),
                Component::CurDir => continue,
                Component::ParentDir => return None,
                Component::Normal(name) => {
                    let bytes = name.as_encoded_bytes();
                    if bytes.iter().all(|byte| *byte == b'.') || bytes.ends_with(b".") || bytes.ends_with(b" ") {
                        return None;
                    }
                    // A device's name, with any extension or stream: `NUL.txt`, `COM1:x`, `CON`; spaces
                    // before them are dropped (`NUL .txt`).
                    let named = key(name);
                    let stem = named.split(|byte| *byte == b'.' || *byte == b':').next().unwrap_or_default();
                    let stem = stem.trim_ascii_end();
                    let numbered = |of: &[u8]| {
                        stem.strip_prefix(of).is_some_and(|n| matches!(n, [b'0'..=b'9'] | [0xc2, 0xb9 | 0xb2 | 0xb3]))
                    };
                    let devices: [&[u8]; 6] = [b"con", b"prn", b"aux", b"nul", b"conin$", b"conout$"];
                    if devices.contains(&stem) || numbered(b"com") || numbered(b"lpt") {
                        return None;
                    }
                    key(name)
                }
            });
        }
        Some(parts)
    };
    let (cwd, path) = (std::path::Path::new(cwd), std::path::Path::new(path));
    let rooted = path.has_root() || matches!(path.components().next(), Some(Component::Prefix(_)));
    // Checked before the join too: joined to a verbatim `cwd`, `..` is resolved away unseen.
    let full = if rooted { path.to_path_buf() } else { cwd.join(path) };
    match (parts(cwd), parts(path), parts(&full)) {
        (Some(cwd), Some(_), Some(full)) => full.starts_with(&cwd),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_unix_path_is_inside_part_by_part() {
        assert!(
            inside("/work/app", "/work/app") && inside("/work/app", "./x") && !inside("/work/app", "/work/app-2/x")
        );
        assert!(!inside("/work/app", "src/../../etc") && !inside("/work/app", "/work/app/../x"));
        assert!(!inside("/work", "/work2/x"));
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_path_is_inside_only_under_the_same_prefix_and_root() {
        assert!(inside(r"C:\Work\App", r"c:/work/app/src/a.rs") && inside(r"C:\work\app", r"src\a.rs"));
        assert!(inside(r"\\srv\share\w", r"\\SRV\Share\w\x") && inside(r"C:\Ünï", r"c:\Ünï\x"));
        assert!(inside(r"\\?\C:\work", r"src\x") && inside(r"C:\work", r"console.rs") && inside(r"C:\work", r"com10"));
        for (cwd, path) in [
            (r"C:\work", r"C:x"),
            (r"C:\work", r"\work\x"),
            (r"C:\work", r"D:\work\x"),
            (r"C:\work", r"\\C:\work\x"),
            (r"C:\work", r"\\?\C:\work\x"),
            (r"C:\work", r"C:\work\..\x"),
            (r"C:\work", r"src\..\..\x"),
            (r"\\srv\share\w", r"\srv\share\w\x"),
            (r"\\srv\share\w", r"\\srv\other\w\x"),
            (r"C:\work", r"C:\work.\x"),
            (r"C:\work", r"C:\work \x"),
            (r"C:\work", r"C:\work\...\x"),
            (r"C:\work", r"src.\x"),
            // Folded in ASCII only: the Kelvin sign is not `k`.
            (r"C:\work", "C:\\wor\u{212a}\\x"),
            (r"C:\Ünï", r"c:\üNÏ\x"),
            (r"\\?\C:\work", r"src\..\x"),
            (r"C:\work", r"NUL.txt"),
            (r"C:\work", r"NUL .txt"),
            (r"C:\work", r"COM1 .log"),
            (r"C:\work", r"src\com1"),
            (r"C:\work", r"LPT¹.log"),
            (r"C:\work", r"CONOUT$"),
            (r"C:\work", r"aux:stream"),
        ] {
            assert!(!inside(cwd, path), "{path} in {cwd}");
        }
    }
}
