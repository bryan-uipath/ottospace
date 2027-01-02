//! Paths as compared, and a disk's free space, on each system.

use std::fs::File;
use std::path::Path;

/// Opened to read, waiting for no pipe's other end; `follow`: what a link leads to.
#[cfg(unix)]
pub fn open(at: &Path, follow: bool) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let link = if follow { 0 } else { libc::O_NOFOLLOW };
    std::fs::OpenOptions::new().read(true).custom_flags(link | libc::O_NONBLOCK).open(at)
}

#[cfg(windows)]
pub fn open(at: &Path, _follow: bool) -> std::io::Result<File> {
    File::open(at)
}

/// `path` with its links resolved, as text: it exists. Windows' `\\?\C:\x` is `C:\x`.
pub fn real(path: &Path) -> Option<String> {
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

/// Free and total bytes of the volume `path` is on; `(0, 0)`: not read.
#[cfg(target_os = "macos")]
pub fn disk(path: &Path) -> (u64, u64) {
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else { return (0, 0) };
    // SAFETY: a zeroed struct `statfs` fills. Its counts are 64-bit; `statvfs`'s wrap at 16 TiB.
    unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        if libc::statfs(path.as_ptr(), &mut s) != 0 {
            return (0, 0);
        }
        let block = u64::from(s.f_bsize);
        (s.f_bavail.saturating_mul(block), s.f_blocks.saturating_mul(block))
    }
}

/// Free and total bytes of the volume `path` is on; `(0, 0)`: not read.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn disk(path: &Path) -> (u64, u64) {
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else { return (0, 0) };
    // SAFETY: a zeroed struct `statvfs` fills.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut s) != 0 {
            return (0, 0);
        }
        let block = s.f_frsize as u64;
        (s.f_bavail as u64 * block, s.f_blocks as u64 * block)
    }
}

/// Free (to this user) and total bytes of the volume `path` is on; `(0, 0)`: not read.
#[cfg(windows)]
pub fn disk(path: &Path) -> (u64, u64) {
    let (mut free, mut total) = (0u64, 0u64);
    let path = std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect::<Vec<u16>>();
    // SAFETY: a NUL-terminated path and two u64s it fills.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut free,
            &mut total,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 { (0, 0) } else { (free, total) }
}
