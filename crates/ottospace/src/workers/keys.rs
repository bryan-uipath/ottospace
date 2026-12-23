//! This Mac's static key as a main (`docs/ai/remote-workers/plan.md` §2, "Keys"), and the workers
//! it paired with. The key is a generic password in the login Keychain; a test run keeps it in a
//! file of its own `OTTOSPACE_HOME`. The pins are `<home>/workers/paired.json`, the owner's alone.

use std::path::{Path, PathBuf};

use ottospace_link::pairing::{Pin, PinState};
use ottospace_link::{Key, Keypair};
use serde::{Deserialize, Serialize};

const SERVICE: &str = "ottospace-main";
const ACCOUNT: &str = "static-key";
/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;

/// 32 bytes from the system's random source; none, no handshake.
pub(crate) fn random() -> Option<Key> {
    use std::io::Read;
    let mut key = [0u8; 32];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut key)).ok()?;
    Some(key)
}

/// The key, made and kept at first use. `Err`: why workers stay unreachable.
pub(crate) fn load(home: &Path) -> Result<Keypair, String> {
    let test = std::env::var_os("OTTOSPACE_E2E").is_some();
    let file = home.join("workers").join("test-key");
    let found = match test {
        true => std::fs::read(&file).ok(),
        false => match security_framework::passwords::get_generic_password(SERVICE, ACCOUNT) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.code() == NOT_FOUND => None,
            Err(e) => return Err(format!("the Keychain refused ({e})")),
        },
    };
    let private: Key = match found {
        Some(bytes) => bytes.try_into().map_err(|_| "the stored key is not 32 bytes".to_string())?,
        None => {
            let key = random().ok_or("no random bytes for a key")?;
            let kept = match test {
                true => {
                    crate::config::write_private(&home.join("workers"), "test-key", &key).map_err(|e| e.to_string())
                }
                false => security_framework::passwords::set_generic_password(SERVICE, ACCOUNT, &key)
                    .map_err(|e| format!("the Keychain refused ({e})")),
            };
            kept?;
            key
        }
    };
    Ok(Keypair::from_private(private))
}

/// A paired worker as kept: its tag, what it said at pairing, its pin. `revoked`: removed here,
/// its pin kept only to tell it so at its next connection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Paired {
    pub name: String,
    pub os: String,
    pub arch: String,
    pub pin: Pin,
    #[serde(default)]
    pub revoked: bool,
    /// The provider's machine it is, reached over SSH this Mac keeps up.
    #[serde(default, rename = "machine", skip_serializing_if = "Option::is_none")]
    pub host: Option<ottospace_core::hosts::HostId>,
}

/// The paired workers' file.
pub(crate) struct Book {
    dir: PathBuf,
    pub paired: Vec<Paired>,
}

impl Book {
    const FILE: &str = "paired.json";

    pub(crate) fn read(home: &Path) -> Self {
        let dir = home.join("workers");
        let text = crate::collect::read_plain(&dir.join(Self::FILE), 1 << 20).unwrap_or_default();
        let paired = serde_json::from_slice(&text).unwrap_or_default();
        Self { dir, paired }
    }

    pub(crate) fn save(&self) -> std::io::Result<()> {
        let text = serde_json::to_vec_pretty(&self.paired).map_err(std::io::Error::other)?;
        crate::config::write_private(&self.dir, Self::FILE, &text)
    }

    /// The pin of `key`, as the handshakes ask: none once lapsed or revoked never matters here,
    /// the link checks lapse; a revoked one still connects, to be told.
    pub(crate) fn pin(&self, key: &Key) -> Option<Pin> {
        self.paired.iter().find(|p| p.pin.peer == *key).map(|p| p.pin.clone())
    }

    pub(crate) fn find(&self, key: &Key) -> Option<&Paired> {
        self.paired.iter().find(|p| p.pin.peer == *key)
    }

    /// Its pin active: both sides wrote theirs.
    pub(crate) fn activate(&mut self, key: &Key) {
        for p in self.paired.iter_mut().filter(|p| p.pin.peer == *key) {
            p.pin.state = PinState::Active;
        }
    }

    pub(crate) fn remove(&mut self, key: &Key) {
        self.paired.retain(|p| p.pin.peer != *key);
    }
}
