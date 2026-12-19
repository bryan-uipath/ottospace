//! Windows calls the worker shares: this account's SID, security descriptors from SDDL, the home's
//! DACL (its 0700), the system's generator. Each fails closed: an error, never a weaker default.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LUID, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SE_FILE_OBJECT, SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation, LookupPrivilegeNameW,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_GROUPS, TOKEN_MANDATORY_LABEL,
    TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenGroups, TokenIntegrityLevel, TokenPrivileges, TokenUser,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// `text` as a NUL-terminated UTF-16 string.
pub(crate) fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// This process's user, as an SDDL SID (`S-1-5-21-…`).
pub(crate) fn user_sid() -> Result<String, String> {
    let buf = token_info(TokenUser)?;
    // SAFETY: a `TOKEN_USER` at the buffer's start, its SID inside the buffer.
    unsafe { sid_text((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
}

/// This process's token as the dedicated account's check reads it (`acl::ordinary`): every group
/// SID (enabled, deny-only or not: an admin's under UAC still elevates), every privilege's name
/// (enabled or not), and its integrity level's SID.
pub(crate) fn token_facts() -> Result<(Vec<String>, Vec<String>, String), String> {
    let groups = token_info(TokenGroups)?;
    let privileges = token_info(TokenPrivileges)?;
    let label = token_info(TokenIntegrityLevel)?;
    // SAFETY: each buffer starts with the struct of its class; the arrays and SIDs lie inside it.
    unsafe {
        let g = &*groups.as_ptr().cast::<TOKEN_GROUPS>();
        let g = std::slice::from_raw_parts(g.Groups.as_ptr(), g.GroupCount as usize);
        let groups = g.iter().map(|g| sid_text(g.Sid)).collect::<Result<Vec<_>, _>>()?;
        let p = &*privileges.as_ptr().cast::<TOKEN_PRIVILEGES>();
        let p = std::slice::from_raw_parts(p.Privileges.as_ptr(), p.PrivilegeCount as usize);
        let privileges = p.iter().map(|p| privilege_name(&p.Luid)).collect::<Result<Vec<_>, _>>()?;
        let level = sid_text((*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid)?;
        Ok((groups, privileges, level))
    }
}

fn privilege_name(luid: &LUID) -> Result<String, String> {
    let mut name = [0u16; 128];
    let mut len = name.len() as u32;
    // SAFETY: the buffer and its length in characters.
    if unsafe { LookupPrivilegeNameW(std::ptr::null(), luid, name.as_mut_ptr(), &mut len) } == 0 {
        return Err(format!("a privilege's name: {}", std::io::Error::last_os_error()));
    }
    Ok(String::from_utf16_lossy(&name[..len as usize]))
}

/// One class of this process's token, in a buffer aligned for the struct it starts with.
fn token_info(class: i32) -> Result<Vec<u64>, String> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: our own process's token, closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(format!("the process token: {}", std::io::Error::last_os_error()));
    }
    let mut size = 0u32;
    // SAFETY: the first call asks the size; the second fills a buffer of it.
    unsafe {
        GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut size);
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let got = GetTokenInformation(token, class, buf.as_mut_ptr().cast(), size, &mut size);
        CloseHandle(token);
        if got == 0 {
            return Err(format!("the process token: {}", std::io::Error::last_os_error()));
        }
        Ok(buf)
    }
}

/// A SID as SDDL text.
///
/// # Safety
/// `sid` points at a valid SID.
pub(crate) unsafe fn sid_text(sid: PSID) -> Result<String, String> {
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: as the caller says; the text is ours to free.
    unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(format!("a SID: {}", std::io::Error::last_os_error()));
        }
        let len = (0..).take_while(|i| *text.add(*i) != 0).count();
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(out)
    }
}

/// A security descriptor made from SDDL, freed on drop.
pub(crate) struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    pub(crate) fn of(sddl: &str) -> Result<Self, String> {
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: a NUL-terminated string in; a descriptor out, ours to free.
        let made = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(sddl).as_ptr(), 1, &mut sd, std::ptr::null_mut())
        };
        if made == 0 {
            return Err(format!("security descriptor {sddl}: {}", std::io::Error::last_os_error()));
        }
        Ok(Self(sd))
    }

    pub(crate) fn raw(&self) -> PSECURITY_DESCRIPTOR {
        self.0
    }

    fn dacl(&self) -> Result<*mut ACL, String> {
        let (mut present, mut defaulted, mut dacl) = (0, 0, std::ptr::null_mut());
        // SAFETY: our descriptor; the DACL points into it, valid while it lives.
        let ok = unsafe { GetSecurityDescriptorDacl(self.0, &mut present, &mut dacl, &mut defaulted) };
        if ok == 0 || present == 0 || dacl.is_null() {
            return Err("no DACL".into());
        }
        Ok(dacl)
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion, freed once.
        unsafe { LocalFree(self.0) };
    }
}

/// Only this user and SYSTEM reach `dir` and what it holds, inherited by all of it; nothing
/// inherited from above: the home's 0700.
pub(crate) fn protect_dir(dir: &Path) -> Result<(), String> {
    let sd = Descriptor::of(&format!("D:P(A;OICI;FA;;;{})(A;OICI;FA;;;SY)", user_sid()?))?;
    let dacl = sd.dacl()?;
    let info = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
    let null = std::ptr::null_mut();
    // SAFETY: a NUL-terminated path; the DACL lives in `sd` for the call.
    let err =
        unsafe { SetNamedSecurityInfoW(wide(dir).as_ptr(), SE_FILE_OBJECT, info, null, null, dacl, std::ptr::null()) };
    if err != 0 {
        return Err(format!("{}: its DACL: {}", dir.display(), std::io::Error::from_raw_os_error(err as i32)));
    }
    Ok(())
}

/// `buf` filled from the system's preferred generator.
pub(crate) fn random(buf: &mut [u8]) {
    let len = u32::try_from(buf.len()).expect("a short buffer");
    // SAFETY: the buffer and its length.
    let status =
        unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), len, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert_eq!(status, 0, "the system's generator failed");
}
