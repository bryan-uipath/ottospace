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

    /// The home's lock, held while one process changes its journal, pins or policy: the running
    /// worker, or an offline `forget` or `policy`. Released when dropped (or the process ends).
    pub(crate) fn lock(&self) -> Result<fs::File, String> {
        use std::os::fd::AsRawFd;
        let file = fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(self.path("lock"));
        let file = file.map_err(|e| e.to_string())?;
        // SAFETY: a plain call on our own fd.
        match unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } {
            0 => Ok(file),
            _ => Err("another worker process holds this home (a worker running or starting)".into()),
        }
    }

    pub(crate) fn mains(&self) -> Vec<Main> {
        read_json(&self.path("mains.json")).unwrap_or_default()
    }

    /// One main's entry in `mains.json` replaced (or, `None`, removed), the rest as on disk: a
    /// pairing made meanwhile is kept.
    pub(crate) fn update_main(&self, key: &[u8; 32], main: Option<Main>) -> Result<(), String> {
        let mut mains: Vec<Main> = self.mains().into_iter().filter(|m| m.pin.peer != *key).collect();
        mains.extend(main);
        self.save_mains(&mains)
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

/// A main's key as a person compares it: its first 8 bytes in hex.
pub(crate) fn fingerprint(key: &[u8; 32]) -> String {
    hex(&key[..8])
}

/// A name a main may pair with: not empty, no `:` (a selector's), and not hex of a fingerprint's
/// or a key's length, so no name reads as another main's key.
pub(crate) fn name_ok(name: &str) -> bool {
    let hexy = matches!(name.len(), 16 | 64) && name.chars().all(|c| c.is_ascii_hexdigit());
    !name.trim().is_empty() && !name.contains(':') && !hexy
}

/// The paired main `which` names: `fp:<fingerprint>` (or `fp:<key in hex>`), else a name, when
/// exactly one main has it. Two of a name: refused, with their fingerprints.
pub(crate) fn find_main<'a>(mains: impl IntoIterator<Item = &'a Main>, which: &str) -> Result<[u8; 32], String> {
    let mains: Vec<&Main> = mains.into_iter().collect();
    if let Some(print) = which.strip_prefix("fp:") {
        let by_key = |m: &&&Main| fingerprint(&m.pin.peer) == print || hex(&m.pin.peer) == print;
        return mains
            .iter()
            .find(by_key)
            .map(|m| m.pin.peer)
            .ok_or_else(|| format!("no main with the fingerprint {print}"));
    }
    let named: Vec<&&Main> = mains.iter().filter(|m| m.name == which).collect();
    match named.as_slice() {
        [] => Err(format!("no main named {which} (a fingerprint: fp:<it>)")),
        [m] => Ok(m.pin.peer),
        _ => {
            let prints: Vec<String> = named.iter().map(|m| fingerprint(&m.pin.peer)).collect();
            Err(format!("{} mains are named {which}: give its fingerprint (fp:{})", named.len(), prints.join(", fp:")))
        }
    }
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

#[cfg(test)]
mod tests {
    use ottospace_link::pairing::PinState;

    use super::*;

    fn main(name: &str, key: u8) -> Main {
        let pin = Pin { peer: [key; 32], pairing: [0; 32], state: PinState::Active, written: 0 };
        Main { name: name.into(), addr: "h:1".into(), pin }
    }

    #[test]
    fn a_main_is_found_by_fingerprint_or_a_name_only_it_has() {
        // A name that is another's fingerprint is a name: only `fp:` selects by key.
        let mains = [main("a", 1), main("b", 2), main("b", 3), main(&fingerprint(&[1; 32]), 4)];
        assert_eq!(find_main(&mains, "a"), Ok([1; 32]));
        assert_eq!(find_main(&mains, &format!("fp:{}", fingerprint(&[3; 32]))), Ok([3; 32]));
        assert_eq!(find_main(&mains, &format!("fp:{}", hex(&[2; 32]))), Ok([2; 32]));
        assert_eq!(find_main(&mains, &fingerprint(&[1; 32])), Ok([4; 32]), "by name");
        assert!(find_main(&mains, "fp:a").is_err());
        let two = find_main(&mains, "b").unwrap_err();
        assert!(two.contains("2 mains are named b") && two.contains(&fingerprint(&[2; 32])), "{two}");
        assert!(find_main(&mains, "c").is_err());
    }

    #[test]
    fn a_name_never_reads_as_a_key() {
        assert!(name_ok("bryans-mac"));
        for bad in ["", " ", "fp:x", "a:b", "0123456789abcdef", &hex(&[7; 32])] {
            assert!(!name_ok(bad), "{bad:?}");
        }
        assert!(name_ok("0123456789abcdeg"), "not hex");
    }
}
