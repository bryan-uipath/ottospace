//! The worker's folder: `<OTTOSPACE_HOME or ~/.ottospace>/worker`, 0700. Its policy, paired
//! mains, journal and control socket. A test names its own `OTTOSPACE_HOME`.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ottospace_link::pairing::Pin;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub(crate) struct Home {
    dir: PathBuf,
}

/// A paired main, as `mains.json` keeps it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Main {
    pub(crate) name: String,
    /// Where to dial: `host:port`.
    pub(crate) addr: String,
    pub(crate) pin: Pin,
}

impl Home {
    pub(crate) fn find() -> Result<Self, String> {
        let root = match std::env::var_os("OTTOSPACE_HOME") {
            Some(home) => PathBuf::from(home),
            None => PathBuf::from(std::env::var_os("HOME").ok_or("no HOME")?).join(".ottospace"),
        };
        let dir = root.join("worker");
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        Ok(Self { dir })
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// A test run (`OTTOSPACE_E2E` and its own `OTTOSPACE_HOME`): keys in files, never the Keychain.
    pub(crate) fn test_run() -> bool {
        std::env::var_os("OTTOSPACE_E2E").is_some() && std::env::var_os("OTTOSPACE_HOME").is_some()
    }

    pub(crate) fn mains(&self) -> Vec<Main> {
        read_json(&self.path("mains.json")).unwrap_or_default()
    }

    pub(crate) fn save_mains(&self, mains: &[Main]) -> Result<(), String> {
        write_json(&self.path("mains.json"), &mains)
    }

    pub(crate) fn policy(&self) -> ottospace_worker_core::policy::Policy {
        read_json(&self.path("policy.json")).unwrap_or_default()
    }

    pub(crate) fn save_policy(&self, policy: &ottospace_worker_core::policy::Policy) -> Result<(), String> {
        write_json(&self.path("policy.json"), policy)
    }
}

/// `None` if missing or unreadable.
pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Written whole, 0600, then renamed over: never half a file.
pub(crate) fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    write_private(path, &json).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&tmp, path)
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// `N` bytes from the system's generator.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).expect("/dev/urandom is readable");
    bytes
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A fresh UUID (v4), for a job's session.
pub(crate) fn uuid() -> String {
    let mut b: [u8; 16] = random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex(&b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}
