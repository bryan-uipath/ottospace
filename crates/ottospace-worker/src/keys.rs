//! The worker's static key (plan §2, "Keys"): the Keychain, `WhenUnlockedThisDeviceOnly`, in the
//! data protection keychain; on Windows DPAPI, user scope (`key.dpapi` in the home holds only the
//! sealed blob); on Linux `systemd-creds --user` (`key.cred`, sealed the same way). A test run keeps it in a file of its own `OTTOSPACE_HOME`. No secure store: the
//! worker stays offline and says why (no 0600 file in production). The variables tasks here get are kept the same way.

use ottospace_link::{Key, Keypair};

use crate::home::{self, Home};

/// Where one secret is kept: the static key, or the variables tasks here get (`variables.rs`).
pub(crate) enum Store {
    /// The Keychain item of this account, and whether it is read while the screen is locked too.
    #[cfg(target_os = "macos")]
    Keychain(&'static str, bool),
    /// DPAPI's sealed blob, at this path.
    #[cfg(windows)]
    Dpapi(std::path::PathBuf),
    /// `systemd-creds`' sealed credential of this name, at this path.
    #[cfg(target_os = "linux")]
    Creds(std::path::PathBuf, &'static str),
    /// A test run's.
    File(std::path::PathBuf),
}

impl Store {
    pub(crate) fn of(home: &Home) -> Self {
        if Home::test_run() {
            return Self::File(home.path("test-key"));
        }
        #[cfg(target_os = "macos")]
        let store = Self::Keychain("static-key", false);
        #[cfg(windows)]
        let store = Self::Dpapi(home.path("key.dpapi"));
        #[cfg(target_os = "linux")]
        let store = Self::Creds(home.path("key.cred"), "ottospace-worker");
        store
    }

    pub(crate) fn variables(home: &Home) -> Self {
        if Home::test_run() {
            return Self::File(home.path("test-variables"));
        }
        // Read at each start, a locked screen's too.
        #[cfg(target_os = "macos")]
        let store = Self::Keychain("variables", true);
        #[cfg(windows)]
        let store = Self::Dpapi(home.path("variables.dpapi"));
        #[cfg(target_os = "linux")]
        let store = Self::Creds(home.path("variables.cred"), "ottospace-worker-variables");
        store
    }

    pub(crate) fn get(&self) -> Result<Option<Vec<u8>>, String> {
        match self {
            Self::File(path) => home::read(path),
            #[cfg(target_os = "macos")]
            Self::Keychain(account, _) => keychain::get(account),
            #[cfg(windows)]
            Self::Dpapi(path) => dpapi::get(path),
            #[cfg(target_os = "linux")]
            Self::Creds(path, name) => creds::get(path, name),
        }
    }

    pub(crate) fn set(&self, secret: &[u8]) -> Result<(), String> {
        match self {
            Self::File(path) => home::write_private(path, secret).map_err(|e| e.to_string()),
            #[cfg(target_os = "macos")]
            Self::Keychain(account, locked) => keychain::set(account, *locked, secret),
            #[cfg(windows)]
            Self::Dpapi(path) => dpapi::set(path, secret),
            #[cfg(target_os = "linux")]
            Self::Creds(path, name) => creds::set(path, name, secret),
        }
    }

    /// The key; made and kept if `make` and there is none. `Err`: why the worker is offline.
    pub(crate) fn load(&self, make: bool) -> Result<Keypair, String> {
        let offline = |why: String| format!("{why}; the worker stays offline");
        let private: Key = match self.get().map_err(offline)? {
            Some(bytes) => bytes.try_into().map_err(|_| "the stored key is not 32 bytes".to_string())?,
            None if make => {
                let key = home::random();
                self.set(&key).map_err(offline)?;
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

    const SERVICE: &str = "ottospace-worker";
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    fn options(account: &str) -> PasswordOptions {
        let mut options = PasswordOptions::new_generic_password(SERVICE, account);
        options.use_protected_keychain();
        options
    }

    fn offline(e: security_framework::base::Error) -> String {
        format!("no secure store: the Keychain refused ({}, code {})", e, e.code())
    }

    pub(super) fn get(account: &str) -> Result<Option<Vec<u8>>, String> {
        match passwords::generic_password(options(account)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(offline(e)),
        }
    }

    pub(super) fn set(account: &str, locked: bool, key: &[u8]) -> Result<(), String> {
        // One there goes first: made again, never changed in place.
        match passwords::delete_generic_password_options(options(account)) {
            Err(e) if e.code() != NOT_FOUND => return Err(offline(e)),
            _ => {}
        }
        let mut options = options(account);
        let when = match locked {
            true => ProtectionMode::AccessibleAfterFirstUnlockThisDeviceOnly,
            false => ProtectionMode::AccessibleWhenUnlockedThisDeviceOnly,
        };
        let access = SecAccessControl::create_with_protection(Some(when), 0).map_err(offline)?;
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
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::home;

    const WITHIN: Duration = Duration::from_secs(10);

    /// `verb` over `input`, by pipes: the key is never in an argument or a plain file.
    fn call(verb: &str, name: &str, input: &[u8]) -> Result<Vec<u8>, String> {
        let offline = |why: String| format!("no secure store: systemd-creds {verb} (systemd 256 or later): {why}");
        let mut child = Command::new("systemd-creds")
            .args(["--user", &format!("--name={name}"), verb, "-", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| offline(e.to_string()))?;
        // Closed once written. A failed write: its exit says why.
        let _ = child.stdin.take().map(|mut stdin| stdin.write_all(input));
        let (pid, (tx, rx)) = (child.id() as i32, mpsc::channel());
        std::thread::spawn(move || tx.send(child.wait_with_output()));
        // A start waits for it: one stuck must not hold the worker.
        let Ok(out) = rx.recv_timeout(WITHIN) else {
            // SAFETY: a signal to our own child, not yet reaped: its thread still waits for it.
            unsafe { libc::kill(pid, libc::SIGKILL) };
            return Err(offline(format!("no answer in {} s", WITHIN.as_secs())));
        };
        let out = out.map_err(|e| offline(e.to_string()))?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(offline(String::from_utf8_lossy(&out.stderr).trim().into()))
        }
    }

    pub(super) fn get(path: &Path, name: &str) -> Result<Option<Vec<u8>>, String> {
        home::read(path)?.map(|sealed| call("decrypt", name, &sealed)).transpose()
    }

    pub(super) fn set(path: &Path, name: &str, key: &[u8]) -> Result<(), String> {
        home::write_private(path, &call("encrypt", name, key)?).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// DPAPI, user scope (the machine's where only that can be: `set`): the blob opens only for this Windows account (on this machine, or where its
/// roaming profile goes), never prompting. It hides nothing from another process of this account.
#[cfg(windows)]
mod dpapi {
    use std::path::Path;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    use crate::home;

    /// Mixed in, so a blob another program sealed for this account never opens as the key.
    const ENTROPY: &[u8] = b"ottospace-worker static key v1";

    fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
    }

    fn offline(what: &str) -> String {
        format!("no secure store: DPAPI refused to {what} ({})", std::io::Error::last_os_error())
    }

    /// `seal` true: protect; false: unprotect, whatever its scope. The output copied, then freed.
    fn call(bytes: &[u8], seal: bool, scope: u32) -> Option<Vec<u8>> {
        let (input, entropy) = (blob(bytes), blob(ENTROPY));
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let (none, flags) = (std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN | scope);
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
        home::read(path)?.map(|sealed| call(&sealed, false, 0).ok_or_else(|| offline("open it"))).transpose()
    }

    pub(super) fn set(path: &Path, key: &[u8]) -> Result<(), String> {
        // Over SSH with a key, Windows has no password to open the user's scope with: the machine's then,
        // the home's DACL (this user and SYSTEM) alone keeping it from the machine's other users.
        let machine = || crate::win::over_network().then(|| call(key, true, CRYPTPROTECT_LOCAL_MACHINE)).flatten();
        let sealed = call(key, true, 0).or_else(machine).ok_or_else(|| offline("seal it"))?;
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
