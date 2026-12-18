//! The worker's static key (plan §2, "Keys"): the Keychain, `WhenUnlockedThisDeviceOnly`, in the
//! data protection keychain. A test run keeps it in a file of its own `OTTOSPACE_HOME`. No secure
//! store: the worker stays offline and says why (no 0600 file in production).

use ottospace_link::{Key, Keypair};

use crate::home::{self, Home};

const SERVICE: &str = "ottospace-worker";
const ACCOUNT: &str = "static-key";

pub(crate) enum Store {
    Keychain,
    /// A test run's.
    File(std::path::PathBuf),
}

impl Store {
    pub(crate) fn of(home: &Home) -> Self {
        if Home::test_run() { Self::File(home.path("test-key")) } else { Self::Keychain }
    }

    /// The key; made and kept if `make` and there is none. `Err`: why the worker is offline.
    pub(crate) fn load(&self, make: bool) -> Result<Keypair, String> {
        let found = match self {
            Self::File(path) => std::fs::read(path).ok(),
            Self::Keychain => keychain::get()?,
        };
        let private: Key = match found {
            Some(bytes) => bytes.try_into().map_err(|_| "the stored key is not 32 bytes".to_string())?,
            None if make => {
                let key = home::random();
                match self {
                    Self::File(path) => home::write_private(path, &key).map_err(|e| e.to_string())?,
                    Self::Keychain => keychain::set(&key)?,
                }
                key
            }
            None => return Err("no key: pair first (`ottospace-worker pair`)".into()),
        };
        Ok(Keypair::from_private(private))
    }
}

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
