//! The worker's static key (plan §2, "Keys"): the Keychain, `WhenUnlockedThisDeviceOnly`, in the
//! data protection keychain; on Windows DPAPI, user scope (`key.dpapi` in the home holds only the
//! sealed blob); on Linux `systemd-creds --user` (`key.cred`, sealed the same way). A test run keeps it in a file of its own `OTTOSPACE_HOME`. No secure store: the
//! worker stays offline and says why (no 0600 file in production).

use ottospace_link::{Key, Keypair};

use crate::home::{self, Home};

#[cfg(target_os = "macos")]
const SERVICE: &str = "ottospace-worker";
#[cfg(target_os = "macos")]
const ACCOUNT: &str = "static-key";

pub(crate) enum Store {
    #[cfg(target_os = "macos")]
    Keychain,
    /// DPAPI's sealed blob, at this path.
    #[cfg(windows)]
    Dpapi(std::path::PathBuf),
    /// `systemd-creds`' sealed credential, at this path.
    #[cfg(target_os = "linux")]
    Creds(std::path::PathBuf),
    /// A test run's.
    File(std::path::PathBuf),
}

impl Store {
    pub(crate) fn of(home: &Home) -> Self {
        if Home::test_run() {
            return Self::File(home.path("test-key"));
        }
        #[cfg(target_os = "macos")]
        let store = Self::Keychain;
        #[cfg(windows)]
        let store = Self::Dpapi(home.path("key.dpapi"));
        #[cfg(target_os = "linux")]
        let store = Self::Creds(home.path("key.cred"));
        store
    }

    /// The key; made and kept if `make` and there is none. `Err`: why the worker is offline.
    pub(crate) fn load(&self, make: bool) -> Result<Keypair, String> {
        let found = match self {
            Self::File(path) => std::fs::read(path).ok(),
            #[cfg(target_os = "macos")]
            Self::Keychain => keychain::get()?,
            #[cfg(windows)]
            Self::Dpapi(path) => dpapi::get(path)?,
            #[cfg(target_os = "linux")]
            Self::Creds(path) => creds::get(path)?,
        };
        let private: Key = match found {
            Some(bytes) => bytes.try_into().map_err(|_| "the stored key is not 32 bytes".to_string())?,
            None if make => {
                let key = home::random();
                match self {
                    Self::File(path) => home::write_private(path, &key).map_err(|e| e.to_string())?,
                    #[cfg(target_os = "macos")]
                    Self::Keychain => keychain::set(&key)?,
                    #[cfg(windows)]
                    Self::Dpapi(path) => dpapi::set(path, &key)?,
                    #[cfg(target_os = "linux")]
                    Self::Creds(path) => creds::set(path, &key)?,
                }
                key
            }
            None => return Err("no key: pair first (`ottospace-worker pair`)".into()),
        };
        Ok(Keypair::from_private(private))
    }
}

#[cfg(target_os = "macos")]
mod keychain {
    use security_framework::access_control::{ProtectionMode, SecAccessControl};
    use security_framework::passwords::{self, PasswordOptions};

    use super::{ACCOUNT, SERVICE};

    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    fn options() -> PasswordOptions {
        let mut options = PasswordOptions::new_generic_password(SERVICE, ACCOUNT);
        options.use_protected_keychain();
        options
    }

    fn offline(e: security_framework::base::Error) -> String {
        format!("no secure store: the Keychain refused ({}, code {}); the worker stays offline", e, e.code())
    }

    pub(super) fn get() -> Result<Option<Vec<u8>>, String> {
        match passwords::generic_password(options()) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(offline(e)),
        }
    }

    pub(super) fn set(key: &[u8]) -> Result<(), String> {
        let mut options = options();
        let access =
            SecAccessControl::create_with_protection(Some(ProtectionMode::AccessibleWhenUnlockedThisDeviceOnly), 0)
                .map_err(offline)?;
        options.set_access_control(access);
        passwords::set_generic_password_options(key, options).map_err(offline)
    }
}

/// `systemd-creds --user` (systemd 256 or later): the credential opens only for this account on this
/// machine (its host key or TPM). It hides nothing from another process of this account.
#[cfg(target_os = "linux")]
mod creds {
    use std::io::Write;
    use std::path::Path;
    use std::process::{Command, Stdio};

    use crate::home;

    /// `verb` over `input`, by pipes: the key is never in an argument or a plain file.
    fn call(verb: &str, input: &[u8]) -> Result<Vec<u8>, String> {
        let offline = |why: String| {
            format!("no secure store: systemd-creds {verb} (systemd 256 or later): {why}; the worker stays offline")
        };
        let mut child = Command::new("systemd-creds")
            .args(["--user", "--name=ottospace-worker", verb, "-", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| offline(e.to_string()))?;
        // Closed once written. A failed write: its exit says why.
        let _ = child.stdin.take().map(|mut stdin| stdin.write_all(input));
        let out = child.wait_with_output().map_err(|e| offline(e.to_string()))?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(offline(String::from_utf8_lossy(&out.stderr).trim().into()))
        }
    }

    pub(super) fn get(path: &Path) -> Result<Option<Vec<u8>>, String> {
        match std::fs::read(path) {
            Ok(sealed) => call("decrypt", &sealed).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub(super) fn set(path: &Path, key: &[u8]) -> Result<(), String> {
        home::write_private(path, &call("encrypt", key)?).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// DPAPI, user scope: the blob opens only for this Windows account (on this machine, or where its
/// roaming profile goes), never prompting. It hides nothing from another process of this account.
#[cfg(windows)]
mod dpapi {
    use std::path::Path;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    use crate::home;

    /// Mixed in, so a blob another program sealed for this account never opens as the key.
    const ENTROPY: &[u8] = b"ottospace-worker static key v1";

    fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
    }

    fn offline(what: &str) -> String {
        format!(
            "no secure store: DPAPI refused to {what} ({}); the worker stays offline",
            std::io::Error::last_os_error()
        )
    }

    /// `seal` true: protect; false: unprotect. The output copied, then freed.
    fn call(bytes: &[u8], seal: bool) -> Option<Vec<u8>> {
        let (input, entropy) = (blob(bytes), blob(ENTROPY));
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let (none, flags) = (std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN);
        // SAFETY: the blobs point at live slices; the output is allocated by DPAPI, freed below.
        let ok = unsafe {
            if seal {
                CryptProtectData(&input, std::ptr::null(), &entropy, none, std::ptr::null(), flags, &mut out)
            } else {
                let descr = std::ptr::null_mut();
                CryptUnprotectData(&input, descr, &entropy, none, std::ptr::null(), flags, &mut out)
            }
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: DPAPI's buffer of `cbData` bytes, freed once.
        let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
        unsafe { LocalFree(out.pbData.cast()) };
        Some(bytes)
    }

    pub(super) fn get(path: &Path) -> Result<Option<Vec<u8>>, String> {
        let sealed = match std::fs::read(path) {
            Ok(sealed) => sealed,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        call(&sealed, false).map(Some).ok_or_else(|| offline("open the key"))
    }

    pub(super) fn set(path: &Path, key: &[u8]) -> Result<(), String> {
        let sealed = call(key, true).ok_or_else(|| offline("seal the key"))?;
        home::write_private(path, &sealed).map_err(|e| format!("{}: {e}", path.display()))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Sealed and opened under this account; the file is not the key; a changed blob is refused.
        #[test]
        fn the_key_is_sealed_for_this_account() {
            let dir = std::env::temp_dir().join(format!("ottospace-worker-dpapi-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("key.dpapi");
            let key = [7u8; 32];
            let set = set(&path, &key);
            let sealed = std::fs::read(&path).unwrap_or_default();
            let got = get(&path);
            let mut bad = sealed.clone();
            if let Some(last) = bad.last_mut() {
                *last ^= 1;
            }
            std::fs::write(&path, &bad).unwrap();
            let tampered = get(&path);
            let none = get(&dir.join("none"));
            let _ = std::fs::remove_dir_all(&dir);
            set.unwrap();
            assert!(!sealed.windows(32).any(|w| w == key), "the file holds no plain key");
            assert_eq!(got.unwrap(), Some(key.to_vec()));
            assert!(tampered.unwrap_err().starts_with("no secure store"));
            assert_eq!(none.unwrap(), None);
        }
    }
}
