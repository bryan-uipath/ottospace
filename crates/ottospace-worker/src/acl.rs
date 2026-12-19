//! Whether a policy's read-only folders hold here (`Host::read_only`, plan §5). macOS: the worker's
//! own checks, as its shell is refused. Windows: only in dedicated mode, run as an account outside
//! Administrators, with each read-only folder's ACL denying this account every write (asked of the
//! system for this process's own token: `scripts/windows-setup.ps1` sets them from an admin
//! account). Read at each start and each policy change. Only the folder itself is asked: the
//! setup applies to all it holds.

use ottospace_worker_core::policy::Policy;

#[cfg(target_os = "macos")]
pub(crate) fn read_only(_: &Policy) -> bool {
    true
}

#[cfg(windows)]
pub(crate) fn read_only(policy: &Policy) -> bool {
    use ottospace_worker_core::policy::Mode;
    let mut read_only = policy.folders.iter().filter(|f| !f.write).peekable();
    // None to hold: nothing to refuse.
    if read_only.peek().is_none() {
        return true;
    }
    policy.mode == Mode::Dedicated && !crate::win::in_administrators() && read_only.all(|f| denies_write(&f.path))
}

/// Whether this process may make no change in `dir` or to it: write or add, delete, change its
/// attributes, DACL or owner (an owner may always rewrite its DACL). Unreadable: no.
#[cfg(windows)]
fn denies_write(dir: &str) -> bool {
    granted(dir).is_some_and(|g| g & WRITES == 0)
}

/// `FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_DELETE_CHILD | FILE_WRITE_ATTRIBUTES`,
/// `DELETE | WRITE_DAC | WRITE_OWNER`.
#[cfg(windows)]
const WRITES: u32 = 0x2 | 0x4 | 0x10 | 0x40 | 0x100 | 0x1_0000 | 0x4_0000 | 0x8_0000;

/// The access this process's token is granted to `path`, as the system decides it (`AccessCheck`,
/// `MAXIMUM_ALLOWED`).
#[cfg(windows)]
fn granted(path: &str) -> Option<u32> {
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn icacls(args: &[&str]) -> bool {
        std::process::Command::new("icacls").args(args).output().is_ok_and(|o| o.status.success())
    }

    /// A folder this account writes, then the same with its owner SYSTEM and this account denied
    /// writes (as `windows-setup.ps1` sets a read-only one): the system's answer follows. Needs an
    /// admin (the runner is) to give the folder away; skipped otherwise.
    #[test]
    fn a_denied_folder_reads_as_unwritable() {
        let dir = std::env::temp_dir().join(format!("ottospace-worker-acl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = crate::paths::real(&dir).unwrap();
        let me = format!("*{}", crate::win::user_sid().unwrap());
        let open = denies_write(&path);
        let given = icacls(&[&path, "/setowner", "*S-1-5-18"])
            && icacls(&[&path, "/deny", &format!("{me}:(OI)(CI)(W,DE,DC,WDAC,WO)")]);
        let denied = denies_write(&path);
        // Back to this account's, so it can be removed.
        icacls(&[&path, "/remove:d", &me]);
        icacls(&[&path, "/setowner", &me]);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!open, "this account's own folder is writable");
        if !given {
            eprintln!("not an admin: the denied half is not tested");
            return;
        }
        assert!(denied, "denied every write, owned by SYSTEM");
        assert!(!denies_write(r"C:\no\such\folder"), "unreadable: not denied");
    }
}
