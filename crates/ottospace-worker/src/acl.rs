//! Whether a policy's read-only folders hold here (`Host::read_only`, plan §5). macOS: the worker's
//! own checks, as its shell is refused. Windows: only in dedicated mode, run as an ordinary account
//! (`ordinary`), with every entry of each read-only folder denying this account every write, as the
//! system answers for this process's own token (`scripts/windows-setup.ps1` sets them from an admin
//! account). Read at each start and each policy change; what fails says why in the worker's log.

use ottospace_worker_core::policy::Policy;

#[cfg(target_os = "macos")]
pub(crate) fn read_only(_: &Policy) -> bool {
    true
}

#[cfg(windows)]
pub(crate) fn read_only(policy: &Policy) -> bool {
    use ottospace_worker_core::policy::Mode;
    let folders: Vec<&str> = policy.folders.iter().filter(|f| !f.write).map(|f| f.path.as_str()).collect();
    // None to hold: nothing to refuse.
    if folders.is_empty() {
        return true;
    }
    let held =
        (policy.mode == Mode::Dedicated).then_some(()).ok_or("not in dedicated mode".to_string()).and_then(|()| {
            let (groups, privileges, level) = crate::win::token_facts()?;
            ordinary(&groups, &privileges, &level)?;
            folders.iter().try_for_each(|f| unwritable(f))
        });
    if let Err(why) = &held {
        eprintln!("read-only folders refused: {why}");
    }
    held.is_ok()
}

/// The builtin groups an ordinary account may be in: `Users`, `Remote Desktop Users`,
/// `Performance Monitor Users`. Any other (`Administrators`, `Power Users`, `Account Operators`,
/// `Server Operators`, `Backup Operators`, …) can reach past an ACL.
#[cfg_attr(not(windows), allow(dead_code, reason = "Windows' check, tested everywhere"))]
const BUILTIN_OK: [&str; 3] = ["S-1-5-32-545", "S-1-5-32-555", "S-1-5-32-558"];

/// The privileges an ordinary account holds, enabled or not. Any other (`SeBackup`, `SeRestore`,
/// `SeTakeOwnership`, `SeDebug`, `SeImpersonate`, `SeManageVolume`, `SeLoadDriver`, …) can reach past
/// an ACL.
#[cfg_attr(not(windows), allow(dead_code, reason = "Windows' check, tested everywhere"))]
const PRIVILEGES_OK: [&str; 5] = [
    "SeChangeNotifyPrivilege",
    "SeIncreaseWorkingSetPrivilege",
    "SeShutdownPrivilege",
    "SeTimeZonePrivilege",
    "SeUndockPrivilege",
];

/// Whether a token of these groups, privileges and integrity level is an ordinary user's: no
/// builtin group but those allowed, no privilege but those allowed, at most medium integrity
/// (`S-1-16-8192`). An allowlist: what it does not know is refused.
#[cfg_attr(not(windows), allow(dead_code, reason = "Windows' check, tested everywhere"))]
fn ordinary(groups: &[String], privileges: &[String], level: &str) -> Result<(), String> {
    if let Some(g) = groups.iter().find(|g| g.starts_with("S-1-5-32-") && !BUILTIN_OK.contains(&g.as_str())) {
        return Err(format!("this account is in the builtin group {g}: not an ordinary user"));
    }
    if let Some(p) = privileges.iter().find(|p| !PRIVILEGES_OK.contains(&p.as_str())) {
        return Err(format!("this account holds {p}: not an ordinary user"));
    }
    match level.strip_prefix("S-1-16-").and_then(|n| n.parse::<u32>().ok()) {
        Some(n) if n <= 8192 => Ok(()),
        _ => Err(format!("this process runs at integrity {level}: above medium")),
    }
}

/// The most entries of one folder asked: past it, unverified (refused).
#[cfg(windows)]
const MAX_ENTRIES: usize = 200_000;

/// Whether this process may make no change to `folder` or anything in it: write or add, delete,
/// change attributes, DACL or owner (an owner may always rewrite its DACL), nor delete it through
/// its parent. Every entry is asked,
/// files too, as one may have its own ACEs or a protected DACL. A link or junction in it (which the
/// setup refuses), an unreadable entry, or more than `MAX_ENTRIES`: unverified.
#[cfg(windows)]
fn unwritable(folder: &str) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    /// `FILE_ATTRIBUTE_REPARSE_POINT`.
    const REPARSE: u32 = 0x400;
    // Delete-child on its parent would let this account rename the folder away and make its own.
    let top = std::path::Path::new(folder);
    let parent = top.parent().ok_or(format!("{folder} has no parent"))?;
    if granted(parent).is_none_or(|g| g & 0x40 != 0) {
        return Err(format!("{} lets this account delete what it holds, {folder} too", parent.display()));
    }
    let mut stack = vec![top.to_path_buf()];
    let mut seen = 0usize;
    while let Some(dir) = stack.pop() {
        if !denies_write(&dir) {
            return Err(format!("{} lets this account write", dir.display()));
        }
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            seen += 1;
            if seen > MAX_ENTRIES {
                return Err(format!("{folder} holds more than {MAX_ENTRIES} entries: not checked"));
            }
            let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if meta.file_attributes() & REPARSE != 0 {
                return Err(format!("{} is a link or junction", path.display()));
            }
            if meta.is_dir() {
                stack.push(path);
            } else if !denies_write(&path) {
                return Err(format!("{} lets this account write", path.display()));
            }
        }
    }
    Ok(())
}

/// Whether this process is denied every change to `path`. Unreadable: no.
#[cfg(windows)]
fn denies_write(path: &std::path::Path) -> bool {
    granted(path).is_some_and(|g| g & WRITES == 0)
}

/// `FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_DELETE_CHILD | FILE_WRITE_ATTRIBUTES`,
/// `DELETE | WRITE_DAC | WRITE_OWNER`.
#[cfg(windows)]
const WRITES: u32 = 0x2 | 0x4 | 0x10 | 0x40 | 0x100 | 0x1_0000 | 0x4_0000 | 0x8_0000;

/// The access this process's token is granted to `path`, as the system decides it (`AccessCheck`,
/// `MAXIMUM_ALLOWED`).
#[cfg(windows)]
fn granted(path: &std::path::Path) -> Option<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        AccessCheck, DACL_SECURITY_INFORMATION, DuplicateToken, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION,
        GetFileSecurityW, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET, SecurityImpersonation, TOKEN_DUPLICATE,
        TOKEN_QUERY,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;

    let name = crate::win::wide(path);
    let info = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut size = 0u32;
    // SAFETY: the first call asks the size; the second fills a u64-aligned buffer of it.
    let mut sd = unsafe {
        GetFileSecurityW(name.as_ptr(), info, std::ptr::null_mut(), 0, &mut size);
        vec![0u64; (size as usize).div_ceil(8)]
    };
    if size == 0 || unsafe { GetFileSecurityW(name.as_ptr(), info, sd.as_mut_ptr().cast(), size, &mut size) } == 0 {
        return None;
    }
    let (mut token, mut imp): (HANDLE, HANDLE) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: our own token, duplicated for `AccessCheck` (which asks an impersonation token);
    // both closed below.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let dup = DuplicateToken(token, SecurityImpersonation, &mut imp);
        CloseHandle(token);
        if dup == 0 {
            return None;
        }
    }
    let mapping = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_ALL_ACCESS,
    };
    // Room for any privileges it names.
    let mut privileges = [0u64; 32];
    let mut privileges_len = std::mem::size_of_val(&privileges) as u32;
    let (mut granted, mut status) = (0u32, 0);
    // SAFETY: the descriptor, token, mapping and buffers live for the call.
    let ok = unsafe {
        let ok = AccessCheck(
            sd.as_mut_ptr().cast(),
            imp,
            MAXIMUM_ALLOWED,
            &mapping,
            privileges.as_mut_ptr().cast::<PRIVILEGE_SET>(),
            &mut privileges_len,
            &mut granted,
            &mut status,
        );
        CloseHandle(imp);
        ok
    };
    (ok != 0 && status != 0).then_some(granted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(list: &[&str]) -> Vec<String> {
        list.iter().map(|x| x.to_string()).collect()
    }

    /// An ordinary user's token passes; one more builtin group or privilege, or high integrity,
    /// does not.
    #[test]
    fn only_an_ordinary_users_token_is_dedicated() {
        let groups = s(&["S-1-1-0", "S-1-5-32-545", "S-1-5-4", "S-1-5-11", "S-1-5-113", "S-1-5-5-0-123"]);
        let privileges = s(&["SeChangeNotifyPrivilege", "SeShutdownPrivilege"]);
        assert_eq!(ordinary(&groups, &privileges, "S-1-16-8192"), Ok(()));
        for group in ["S-1-5-32-544", "S-1-5-32-547", "S-1-5-32-548", "S-1-5-32-549", "S-1-5-32-551", "S-1-5-32-999"] {
            let more = [groups.clone(), s(&[group])].concat();
            assert!(ordinary(&more, &privileges, "S-1-16-8192").is_err(), "{group}");
        }
        for privilege in [
            "SeBackupPrivilege",
            "SeRestorePrivilege",
            "SeTakeOwnershipPrivilege",
            "SeDebugPrivilege",
            "SeImpersonatePrivilege",
            "SeManageVolumePrivilege",
            "SeLoadDriverPrivilege",
            "SeSomethingNewPrivilege",
        ] {
            let more = [privileges.clone(), s(&[privilege])].concat();
            assert!(ordinary(&groups, &more, "S-1-16-8192").is_err(), "{privilege}");
        }
        for level in ["S-1-16-12288", "S-1-16-16384", "x"] {
            assert!(ordinary(&groups, &privileges, level).is_err(), "{level}");
        }
    }

    /// The runner's own token (an admin, elevated) is no dedicated account's.
    #[cfg(windows)]
    #[test]
    fn this_admin_token_is_not_ordinary() {
        let (groups, privileges, level) = crate::win::token_facts().unwrap();
        assert!(ordinary(&groups, &privileges, &level).is_err(), "{groups:?} {privileges:?} {level}");
    }

    #[cfg(windows)]
    fn icacls(args: &[&str]) -> bool {
        std::process::Command::new("icacls").args(args).output().is_ok_and(|o| o.status.success())
    }

    /// A folder this account writes; then owned by SYSTEM, this account denied writes: unwritable;
    /// then a child with a protected DACL that lets it write: writable again, found by the walk.
    /// Needs an admin (the runner is) to give the folder away; skipped otherwise.
    #[cfg(windows)]
    #[test]
    fn a_denied_folder_reads_as_unwritable_unless_a_child_is_open() {
        let base = std::env::temp_dir().join(format!("ottospace-worker-acl-{}", std::process::id()));
        let dir = base.join("ro");
        let child = dir.join("sub").join("open.txt");
        std::fs::create_dir_all(child.parent().unwrap()).unwrap();
        std::fs::write(&child, "x").unwrap();
        let path = crate::paths::real(&dir).unwrap();
        let c = crate::paths::real(&child).unwrap();
        let me = format!("*{}", crate::win::user_sid().unwrap());
        let b = crate::paths::real(&base).unwrap();
        let open = unwritable(&path);
        let given = icacls(&[&path, "/setowner", "*S-1-5-18", "/T", "/C"])
            && icacls(&[&path, "/deny", &format!("{me}:(OI)(CI)(W,DE,DC,WDAC,WO)")]);
        let parent_open = unwritable(&path);
        // Its parent: no deleting what it holds.
        let closed = icacls(&[&b, "/deny", &format!("{me}:(DC)")]);
        let denied = unwritable(&path);
        // The child's own: inheritance off, this account allowed all.
        let opened = icacls(&[&c, "/inheritance:r", "/grant:r", &format!("{me}:F")]);
        let reopened = unwritable(&path);
        // Back to this account's, so it can be removed.
        icacls(&[&path, "/remove:d", &me, "/T", "/C"]);
        icacls(&[&path, "/setowner", &me, "/T", "/C"]);
        icacls(&[&path, "/reset", "/T", "/C"]);
        icacls(&[&b, "/remove:d", &me]);
        let _ = std::fs::remove_dir_all(&base);
        assert!(open.is_err(), "this account's own folder is writable");
        if !given {
            eprintln!("not an admin: the denied half is not tested");
            return;
        }
        assert!(parent_open.is_err_and(|why| why.contains("delete what it holds")), "its parent may delete it");
        assert!(closed);
        assert_eq!(denied, Ok(()), "denied every write, owned by SYSTEM");
        assert!(opened);
        assert!(reopened.is_err_and(|why| why.contains("open.txt")), "a child of its own ACL");
        assert!(unwritable(r"C:\no\such\folder").is_err(), "unreadable: not denied");
    }
}
