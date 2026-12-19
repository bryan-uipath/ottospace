//! Whether a policy's read-only folders hold here (`Host::read_only`, plan §5). macOS: the worker's
//! own checks, as its shell is refused. Windows: only in dedicated mode, run as an ordinary account
//! (`ordinary`), with every entry of each read-only folder denying this account every write, as the
//! system answers for this process's own token (`scripts/windows-setup.ps1` sets them from an admin
//! account). Read when the worker starts and at each policy change; what fails says why in its log.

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
            ordinary(&crate::win::user_sid()?, &groups, &privileges, &level)?;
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

/// The other groups every logon of a local account may hold: Everyone, LOCAL, CONSOLE LOGON,
/// BATCH, INTERACTIVE, Authenticated Users, REMOTE INTERACTIVE, This Organization, Local account.
#[cfg_attr(not(windows), allow(dead_code, reason = "Windows' check, tested everywhere"))]
const LOGON_OK: [&str; 9] =
    ["S-1-1-0", "S-1-2-0", "S-1-2-1", "S-1-5-3", "S-1-5-4", "S-1-5-11", "S-1-5-14", "S-1-5-15", "S-1-5-113"];

/// Whether a token of this user, groups, privileges and integrity level is an ordinary local
/// user's: the user a local account (`Local account`, `S-1-5-113`, among its groups), in no group
/// but the builtin and logon ones allowed, this machine's own (its SID's domain), its logon
/// session's, its sign-in package's or its integrity label; no privilege but those allowed; at
/// most medium integrity (`S-1-16-8192`). An allowlist: what it does not know (a domain's group,
/// `Administrators`, a service's SID) is refused.
#[cfg_attr(not(windows), allow(dead_code, reason = "Windows' check, tested everywhere"))]
fn ordinary(user: &str, groups: &[String], privileges: &[String], level: &str) -> Result<(), String> {
    let machine =
        user.rsplit_once('-').map(|(domain, _)| format!("{domain}-")).filter(|_| user.starts_with("S-1-5-21-"));
    let Some(machine) = machine else { return Err(format!("this account ({user}) is no local account")) };
    if !groups.iter().any(|g| g == "S-1-5-113") {
        return Err(format!("this account ({user}) is no local account"));
    }
    let known = |g: &str| {
        BUILTIN_OK.contains(&g)
            || LOGON_OK.contains(&g)
            || g.starts_with(&machine)
            || ["S-1-5-5-", "S-1-5-64-", "S-1-16-"].iter().any(|p| g.starts_with(p))
    };
    if let Some(g) = groups.iter().find(|g| !known(g)) {
        return Err(format!("this account is in the group {g}: not an ordinary local user"));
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

/// `FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_DELETE_CHILD | FILE_WRITE_ATTRIBUTES`,
/// `DELETE | WRITE_DAC | WRITE_OWNER`.
#[cfg(windows)]
const WRITES: u32 = 0x2 | 0x4 | 0x10 | DELETE_CHILD | 0x100 | REMOVE;
/// `DELETE | WRITE_DAC | WRITE_OWNER`: what removes or replaces a folder itself.
#[cfg(windows)]
const REMOVE: u32 = 0x1_0000 | 0x4_0000 | 0x8_0000;
/// `FILE_DELETE_CHILD`: what removes any entry of a folder.
#[cfg(windows)]
const DELETE_CHILD: u32 = 0x40;
/// `FILE_ATTRIBUTE_REPARSE_POINT`.
#[cfg(windows)]
const REPARSE: u32 = 0x400;

/// Whether this process may make no change to `folder` or anything in it (write or add, delete,
/// change attributes, DACL or owner: an owner may always rewrite its DACL), nor remove or replace
/// it from above (`held_up`). Every entry is asked, files too, as one may have its own ACEs or a
/// protected DACL. A link or junction (which the setup refuses), an unreadable entry, or more than
/// `MAX_ENTRIES`: unverified.
#[cfg(windows)]
fn unwritable(folder: &str) -> Result<(), String> {
    unwritable_as(folder, &Token::own()?, &crate::win::user_sid()?)
}

/// `unwritable`, for `token`, whose user is `me`.
#[cfg(windows)]
fn unwritable_as(folder: &str, token: &Token, me: &str) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    let real = crate::paths::folder(folder).ok_or(format!("{folder}: not a local folder that exists"))?;
    if !real.eq_ignore_ascii_case(folder) {
        return Err(format!("{folder} is not its real path ({real}): a link on the way"));
    }
    let top = std::path::Path::new(&real);
    held_up(top, token, me)?;
    let mut stack = vec![top.to_path_buf()];
    let mut seen = 0usize;
    while let Some(dir) = stack.pop() {
        if !denies_write(&dir, token, me) {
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
            } else if !denies_write(&path, token, me) {
                return Err(format!("{} lets this account write", path.display()));
            }
        }
    }
    Ok(())
}

/// Whether nothing from `folder` up to its volume's root lets this account remove or replace it:
/// none is a link, owned by it, unreadable, or grants it `REMOVE`; none above grants it
/// `DELETE_CHILD`. Else it could rename `C:\work` away and make its own `C:\work\docs`.
#[cfg(windows)]
fn held_up(folder: &std::path::Path, token: &Token, me: &str) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    for (i, dir) in folder.ancestors().enumerate() {
        let shown = dir.display();
        let meta = std::fs::symlink_metadata(dir).map_err(|e| format!("{shown}: {e}"))?;
        if meta.file_attributes() & REPARSE != 0 {
            return Err(format!("{shown} is a link or junction"));
        }
        let (owner, granted) = security(dir, token).ok_or(format!("{shown}: its ACL is unreadable"))?;
        if owner == me {
            return Err(format!("this account owns {shown}"));
        }
        let no = if i == 0 { REMOVE } else { REMOVE | DELETE_CHILD };
        if granted & no != 0 {
            return Err(format!("{shown} lets this account remove or rewrite it, or what it holds"));
        }
    }
    Ok(())
}

/// Whether `token` is denied every change to `path`, not its owner. Unreadable: no.
#[cfg(windows)]
fn denies_write(path: &std::path::Path, token: &Token, me: &str) -> bool {
    security(path, token).is_some_and(|(owner, granted)| owner != me && granted & WRITES == 0)
}

/// An impersonation token `AccessCheck` asks as, closed on drop.
#[cfg(windows)]
struct Token(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Token {
    /// This process's own.
    fn own() -> Result<Self, String> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token = std::ptr::null_mut();
        // SAFETY: our own token, closed once duplicated.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut token) == 0 {
                return Err(format!("this process's token: {}", std::io::Error::last_os_error()));
            }
            let out = Self::impersonating(token);
            CloseHandle(token);
            out
        }
    }

    /// # Safety
    /// `token` is a token handle open for `TOKEN_DUPLICATE`.
    unsafe fn impersonating(token: windows_sys::Win32::Foundation::HANDLE) -> Result<Self, String> {
        use windows_sys::Win32::Security::{DuplicateToken, SecurityImpersonation};
        let mut imp = std::ptr::null_mut();
        // SAFETY: as the caller says.
        if unsafe { DuplicateToken(token, SecurityImpersonation, &mut imp) } == 0 {
            return Err(format!("a token: {}", std::io::Error::last_os_error()));
        }
        Ok(Self(imp))
    }
}

#[cfg(windows)]
impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: ours, closed once.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// `path`'s owner, and the access `token` is granted to it, as the system decides it
/// (`AccessCheck`, `MAXIMUM_ALLOWED`).
#[cfg(windows)]
fn security(path: &std::path::Path, token: &Token) -> Option<(String, u32)> {
    use windows_sys::Win32::Security::{
        AccessCheck, DACL_SECURITY_INFORMATION, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION, GetFileSecurityW,
        GetSecurityDescriptorOwner, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    };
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
    let (mut owner, mut defaulted) = (std::ptr::null_mut(), 0);
    // SAFETY: the descriptor lives for the call; the owner points into it, read before it is dropped.
    let owner = unsafe {
        if GetSecurityDescriptorOwner(sd.as_mut_ptr().cast(), &mut owner, &mut defaulted) == 0 || owner.is_null() {
            return None;
        }
        crate::win::sid_text(owner).ok()?
    };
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
        AccessCheck(
            sd.as_mut_ptr().cast(),
            token.0,
            MAXIMUM_ALLOWED,
            &mapping,
            privileges.as_mut_ptr().cast::<PRIVILEGE_SET>(),
            &mut privileges_len,
            &mut granted,
            &mut status,
        )
    };
    (ok != 0 && status != 0).then_some((owner, granted))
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
        const ME: &str = "S-1-5-21-1-2-3-1001";
        let groups =
            s(&["S-1-1-0", "S-1-5-32-545", "S-1-5-4", "S-1-5-11", "S-1-5-113", "S-1-5-5-0-123", "S-1-5-21-1-2-3-513"]);
        let privileges = s(&["SeChangeNotifyPrivilege", "SeShutdownPrivilege"]);
        assert_eq!(ordinary(ME, &groups, &privileges, "S-1-16-8192"), Ok(()));
        for group in [
            "S-1-5-32-544",
            "S-1-5-32-547",
            "S-1-5-32-548",
            "S-1-5-32-549",
            "S-1-5-32-551",
            "S-1-5-32-999",
            "S-1-5-114",
            "S-1-5-21-9-9-9-513",
            "S-1-5-80-1-2-3-4-5",
            "S-1-5-6",
        ] {
            let more = [groups.clone(), s(&[group])].concat();
            assert!(ordinary(ME, &more, &privileges, "S-1-16-8192").is_err(), "{group}");
        }
        let domain = groups.iter().filter(|g| *g != "S-1-5-113").cloned().collect::<Vec<_>>();
        assert!(ordinary(ME, &domain, &privileges, "S-1-16-8192").is_err(), "no Local account: a domain's user");
        assert!(ordinary("S-1-5-18", &groups, &privileges, "S-1-16-8192").is_err(), "SYSTEM");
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
            assert!(ordinary(ME, &groups, &more, "S-1-16-8192").is_err(), "{privilege}");
        }
        for level in ["S-1-16-12288", "S-1-16-16384", "x"] {
            assert!(ordinary(ME, &groups, &privileges, level).is_err(), "{level}");
        }
    }

    /// The runner's own token (an admin, elevated) is no dedicated account's.
    #[cfg(windows)]
    #[test]
    fn this_admin_token_is_not_ordinary() {
        let (groups, privileges, level) = crate::win::token_facts().unwrap();
        // Run as an ordinary account (a dedicated one's own run of the tests): nothing to assert.
        if !groups.iter().any(|g| g == "S-1-5-32-544") {
            eprintln!("not an admin: not tested");
            return;
        }
        let me = crate::win::user_sid().unwrap();
        assert!(ordinary(&me, &groups, &privileges, &level).is_err(), "{groups:?} {privileges:?} {level}");
    }

    #[cfg(windows)]
    fn icacls(args: &[&str]) -> bool {
        std::process::Command::new("icacls").args(args).output().is_ok_and(|o| o.status.success())
    }

    /// This admin's token with Administrators deny-only and no privileges but bypass-traverse: a
    /// standard user's, to ask as.
    #[cfg(windows)]
    fn restricted() -> Token {
        use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
        use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
        use windows_sys::Win32::Security::{
            CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, SID_AND_ATTRIBUTES, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
            TOKEN_QUERY,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        // SAFETY: our own token, restricted and duplicated; every handle and the SID freed.
        unsafe {
            let mut admins = std::ptr::null_mut();
            assert_ne!(ConvertStringSidToSidW(crate::win::wide("S-1-5-32-544").as_ptr(), &mut admins), 0);
            let mut token = std::ptr::null_mut();
            let access = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY;
            assert_ne!(OpenProcessToken(GetCurrentProcess(), access, &mut token), 0);
            let disable = SID_AND_ATTRIBUTES { Sid: admins, Attributes: 0 };
            let mut user = std::ptr::null_mut();
            let ok = CreateRestrictedToken(
                token,
                DISABLE_MAX_PRIVILEGE,
                1,
                &disable,
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                &mut user,
            );
            CloseHandle(token);
            LocalFree(admins);
            assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
            let out = Token::impersonating(user).unwrap();
            CloseHandle(user);
            out
        }
    }

    /// A read-only folder `C:\<root>\anc\ro` (`root` closed: Administrators, SYSTEM, Users read;
    /// `ro` owned by SYSTEM, this user denied writes), asked as a standard user: held. Each way to
    /// write in it, or to remove or replace it from above, is refused. Needs an admin (the runner
    /// is) to set the ACLs; skipped otherwise.
    #[cfg(windows)]
    #[test]
    fn a_read_only_folder_is_held_only_if_nothing_lets_it_be_written_or_replaced() {
        let root = format!(r"C:\ottospace-worker-acl-{}", std::process::id());
        let (anc, ro) = (format!(r"{root}\anc"), format!(r"{root}\anc\ro"));
        let open = format!(r"{ro}\sub\open.txt");
        let me = crate::win::user_sid().unwrap();
        let star = format!("*{me}");
        // The root closed first, so what it holds inherits that as it is made.
        std::fs::create_dir(&root).unwrap();
        let closed = icacls(&[
            &root,
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-32-544:(OI)(CI)F",
            "*S-1-5-18:(OI)(CI)F",
            "*S-1-5-32-545:(OI)(CI)RX",
        ]);
        std::fs::create_dir_all(format!(r"{ro}\sub")).unwrap();
        std::fs::write(&open, "x").unwrap();
        let given = closed
            && icacls(&[&root, "/setowner", "*S-1-5-32-544", "/T", "/C"])
            && icacls(&[&ro, "/setowner", "*S-1-5-18", "/T", "/C"])
            // Each write right by name: icacls' `W` also holds SYNCHRONIZE and READ_CONTROL, whose
            // deny would keep this admin from opening the folder at all.
            && icacls(&[&ro, "/deny", &format!("{star}:(OI)(CI)(WD,AD,WEA,WA,DE,DC,WDAC,WO)")]);
        let user = restricted();
        let ask = |folder: &str| unwritable_as(folder, &user, &me);
        let mut results = vec![("held", ask(&ro))];
        // Each: a change, the answer, the change undone.
        let mut case = |name: &'static str, change: &[&[&str]], undo: &[&[&str]], folder: &str| {
            let made = change.iter().all(|c| icacls(c));
            results.push((name, if made { ask(folder) } else { Ok(()) }));
            undo.iter().for_each(|c| _ = icacls(c));
        };
        case("an ancestor it owns", &[&[&anc, "/setowner", &star]], &[&[&anc, "/setowner", "*S-1-5-32-544"]], &ro);
        let wdac = format!("{star}:(WDAC)");
        case("an ancestor it may rewrite", &[&[&anc, "/grant", &wdac]], &[&[&anc, "/remove:g", &star]], &ro);
        let dc = format!("{star}:(DC)");
        case("a grandparent deleting children", &[&[&root, "/grant", &dc]], &[&[&root, "/remove:g", &star]], &ro);
        let rc = format!("{star}:(RC)");
        case(
            "an unreadable ancestor",
            &[&[&anc, "/setowner", "*S-1-5-18"], &[&anc, "/deny", &rc]],
            &[&[&anc, "/remove:d", &star], &[&anc, "/setowner", "*S-1-5-32-544"]],
            &ro,
        );
        let full = format!("{star}:F");
        // Owned by Administrators first: this user is denied WRITE_DAC there, but an owner may.
        case(
            "a child open to it",
            &[&[&open, "/setowner", "*S-1-5-32-544"], &[&open, "/inheritance:r", "/grant:r", &full]],
            &[&[&open, "/reset"], &[&open, "/setowner", "*S-1-5-18"]],
            &ro,
        );
        // A junction on the way.
        let link = format!(r"{root}\j");
        let linked = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J", &link, &anc])
            .output()
            .is_ok_and(|o| o.status.success());
        results.push(("a junction on the way", if linked { ask(&format!(r"{link}\ro")) } else { Ok(()) }));
        let unlinked = std::fs::remove_dir(&link);
        drop(user);
        let _ = std::process::Command::new("takeown").args(["/F", &root, "/R", "/D", "Y", "/A"]).output();
        for args in [&[&root, "/setowner", "*S-1-5-32-544", "/T", "/C"][..], &[&root, "/reset", "/T", "/C"]] {
            let out = std::process::Command::new("icacls").args(args).output().unwrap();
            eprintln!(
                "icacls {args:?}: {}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let removed = std::fs::remove_dir_all(&root);
        eprintln!("results: {results:?}; unlinked: {unlinked:?}; removed: {removed:?}");
        assert!(!std::path::Path::new(&root).exists(), "removed: {removed:?}");
        if !given {
            eprintln!("not an admin: not tested");
            return;
        }
        assert!(linked);
        let (_, held) = &results[0];
        assert_eq!(held, &Ok(()), "held");
        for (name, answer) in &results[1..] {
            assert!(answer.is_err(), "{name}: refused");
        }
        assert!(unwritable(r"C:\no\such\folder").is_err(), "unreadable: not held");
    }
}
