//! The worker's folder: `<OTTOSPACE_HOME or ~/.ottospace>/worker` (Windows:
//! `%LOCALAPPDATA%\ottospace\worker`), 0700 (Windows: a protected DACL, this user and SYSTEM).
//! Its policy, paired mains, journal and control socket. A test names its own `OTTOSPACE_HOME`.

use std::fs;
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ottospace_link::pairing::Pin;
use ottospace_worker_core::policy::hex;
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
    /// Where else, in order: its address on another network (home, work).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) others: Vec<String>,
    pub(crate) pin: Pin,
}

/// The most addresses a main has: each is waited for in turn.
const MOST_ADDRS: usize = 8;

impl Main {
    pub(crate) fn addrs(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.addr).chain(&self.others)
    }

    /// Its addresses in one line.
    pub(crate) fn listed(&self) -> String {
        self.addrs().cloned().collect::<Vec<_>>().join(", ")
    }

    /// `addr` dialed too, after the rest.
    pub(crate) fn add_addr(&mut self, addr: &str) -> Result<(), String> {
        let port = addr.rsplit_once(':').filter(|(host, _)| !host.is_empty()).and_then(|(_, p)| p.parse::<u16>().ok());
        if port.is_none_or(|p| p == 0) || addr.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(format!("{addr:?}: an address is host:port"));
        }
        if self.addrs().any(|a| a == addr) {
            return Err(format!("{addr} is one of its addresses already"));
        }
        if self.addrs().count() >= MOST_ADDRS {
            return Err(format!("{MOST_ADDRS} addresses at most: remove one first"));
        }
        self.others.push(addr.into());
        Ok(())
    }

    /// `addr` dialed no more. Its last stays: with none it could never connect.
    pub(crate) fn drop_addr(&mut self, addr: &str) -> Result<(), String> {
        if !self.addrs().any(|a| a == addr) {
            return Err(format!("{addr} is not one of its addresses"));
        }
        if self.others.is_empty() {
            return Err("its only address: add another first, or remove the Mac".into());
        }
        match self.others.iter().position(|a| a == addr) {
            Some(at) => drop(self.others.remove(at)),
            None => self.addr = self.others.remove(0),
        }
        Ok(())
    }

    /// Paired again, as `was` before: its addresses kept, the one it was paired at first.
    pub(crate) fn keep_addrs(&mut self, was: &Main) {
        let kept = was.addrs().filter(|a| **a != self.addr).take(MOST_ADDRS - 1);
        self.others = kept.cloned().collect();
    }
}

impl Home {
    pub(crate) fn find() -> Result<Self, String> {
        let dir = crate::client::home_dir()?;
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        #[cfg(unix)]
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        crate::win::protect_dir(&dir)?;
        Ok(Self { dir })
    }

    #[cfg(test)]
    pub(crate) fn at(dir: PathBuf) -> Self {
        Self { dir }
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
        let file = private().create(true).truncate(false).write(true).open(self.path("lock"));
        let file = file.map_err(|e| e.to_string())?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(_) => Err("another worker process holds this home (a worker running or starting)".into()),
        }
    }

    /// `Err` if `mains.json` is there but unreadable: never taken for "no mains" and written over.
    pub(crate) fn mains(&self) -> Result<Vec<Main>, String> {
        read_json(&self.path("mains.json"))
    }

    /// One pairing's entry in `mains.json` replaced (or, `None`, removed), the rest as on disk: a
    /// pairing made meanwhile, even with the same main, is kept.
    pub(crate) fn update_main(&self, key: &[u8; 32], pairing: &[u8; 32], main: Option<Main>) -> Result<(), String> {
        self.edit_mains(|mains| {
            let before = mains.len();
            mains.retain(|m| m.pin.peer != *key || m.pin.pairing != *pairing);
            if mains.len() < before {
                mains.extend(main);
            }
            Ok(())
        })
    }

    /// The lock `name`, waited for: one change of a file at a time. Released when dropped.
    pub(crate) fn hold(&self, name: &str) -> Result<fs::File, String> {
        let file = private().create(true).truncate(false).write(true).open(self.path(name));
        let file = file.map_err(|e| e.to_string())?;
        file.lock().map_err(|e| format!("{name}: {e}"))?;
        Ok(file)
    }

    /// `mains.json` read, changed and written under its own lock (`mains.lock`): `pair` and a
    /// running worker never write over each other (a revocation undone by a pairing's stale copy).
    /// Not written if `edit` refuses.
    pub(crate) fn edit_mains<R>(&self, edit: impl FnOnce(&mut Vec<Main>) -> Result<R, String>) -> Result<R, String> {
        let _held = self.hold("mains.lock")?;
        let mut mains = self.mains()?;
        let out = edit(&mut mains)?;
        write_json(&self.path("mains.json"), &mains)?;
        Ok(out)
    }

    /// `main`'s pack on its way (`moves`).
    pub(crate) fn pack(&self, main: &ottospace_link::Key) -> PathBuf {
        self.dir.join(format!("move-{}.pack", hex(&main[..8])))
    }

    /// This home, canonical, for `Policy::check` (no folder holds it or is in it). Empty if it
    /// can't be resolved: then the policy grants nothing.
    pub(crate) fn data(&self) -> String {
        ottospace_moves::disk::real(&self.dir).unwrap_or_default()
    }

    /// Whether a folder (canonical) may be granted: neither in this home nor holding it.
    pub(crate) fn may_grant(&self, folder: &str) -> bool {
        // The user's sign-in, where it is a file in their runner's config folder (refresh token and all), which a
        // job's file tools could read.
        let configs: Vec<String> = crate::signin::user_dirs()
            .iter()
            .filter_map(|d| ottospace_moves::disk::real(d).or_else(|| d.to_str().map(str::to_string)))
            .collect();
        self.grantable(folder, &configs)
    }

    /// `may_grant`, the user's runner config folders given: none held, none holding it.
    fn grantable(&self, folder: &str, configs: &[String]) -> bool {
        use ottospace_core::paths::inside;
        let dir = ottospace_moves::disk::real(&self.dir).or_else(|| self.dir.to_str().map(str::to_string));
        let holds_home = dir.is_none_or(|d| inside(folder, &d));
        let config = configs.iter().any(|c| inside(folder, c) || inside(c, folder));
        !self.holds(folder) && !holds_home && !config
    }

    /// Whether `path` (canonical) is in this home: its keys, pins, journal, policy and runner
    /// config. No job reads or writes there, whatever folder it was given.
    pub(crate) fn holds(&self, path: &str) -> bool {
        let dir = ottospace_moves::disk::real(&self.dir).or_else(|| self.dir.to_str().map(str::to_string));
        dir.is_some_and(|d| ottospace_core::paths::inside(&d, path))
    }

    /// `Err` if `policy.json` is there but unreadable: never the default in its place, whose
    /// revision an old main's approval could match.
    pub(crate) fn policy(&self) -> Result<ottospace_worker_core::policy::Policy, String> {
        read_json(&self.path("policy.json"))
    }

    pub(crate) fn save_policy(&self, policy: &ottospace_worker_core::policy::Policy) -> Result<(), String> {
        write_json(&self.path("policy.json"), policy)
    }
}

/// The default if missing; `Err` if unreadable or not `T`.
pub(crate) fn read_json<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Written whole, 0600, then renamed over: never half a file.
pub(crate) fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    write_private(path, &json).map_err(|e| format!("{}: {e}", path.display()))
}

/// Options that make a file 0600 (Windows: the home's DACL, inherited).
pub(crate) fn private() -> fs::OpenOptions {
    #[cfg_attr(windows, expect(unused_mut, reason = "no mode on Windows"))]
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    options.mode(0o600);
    options
}

/// What `path` holds, if it is there.
pub(crate) fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut file = private().write(true).create(true).truncate(true).open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&tmp, path)
}

/// A main's key as a person compares it: its first 8 bytes in hex.
pub(crate) fn fingerprint(key: &[u8; 32]) -> String {
    hex(&key[..8])
}

/// A name a main may pair with: 1 to 64 characters, no `:` (a selector's) or control characters
/// (a line break would forge the pairing screen's lines), and not hex of a fingerprint's
/// or a key's length, so no name reads as another main's key.
pub(crate) fn name_ok(name: &str) -> bool {
    let hexy = matches!(name.len(), 16 | 64) && name.chars().all(|c| c.is_ascii_hexdigit());
    let plain = !name.contains(':') && !name.chars().any(char::is_control) && name.chars().count() <= 64;
    !name.trim().is_empty() && plain && !hexy
}

/// The paired main `which` names: `fp:<fingerprint>` (or `fp:<key in hex>`), else a name, when
/// exactly one main has it. Two of a name: refused, with their fingerprints.
pub(crate) fn find_main<'a>(mains: impl IntoIterator<Item = &'a Main>, which: &str) -> Result<[u8; 32], String> {
    let mains: Vec<&Main> = mains.into_iter().collect();
    if let Some(print) = which.strip_prefix("fp:") {
        let found: Vec<&&Main> =
            mains.iter().filter(|m| fingerprint(&m.pin.peer) == print || hex(&m.pin.peer) == print).collect();
        // Two keys of one fingerprint: neither, as either might be meant.
        return match found.as_slice() {
            [m] => Ok(m.pin.peer),
            [] => Err(format!("no main with the fingerprint {print}")),
            _ => Err(format!("{} mains have the fingerprint {print}: give the whole key", found.len())),
        };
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
    #[cfg(unix)]
    io::Read::read_exact(&mut fs::File::open("/dev/urandom").expect("/dev/urandom"), &mut bytes)
        .expect("/dev/urandom is readable");
    #[cfg(windows)]
    crate::win::random(&mut bytes);
    bytes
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
        Main { name: name.into(), addr: "h:1".into(), others: Vec::new(), pin }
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
        // Two keys of one fingerprint: only the whole key selects.
        let mut twin = [3; 32];
        twin[31] = 9;
        let both = [main("x", 3), Main { pin: Pin { peer: twin, ..main("y", 0).pin }, ..main("y", 0) }];
        assert!(find_main(&both, &format!("fp:{}", fingerprint(&twin))).is_err());
        assert_eq!(find_main(&both, &format!("fp:{}", hex(&twin))), Ok(twin));
        let two = find_main(&mains, "b").unwrap_err();
        assert!(two.contains("2 mains are named b") && two.contains(&fingerprint(&[2; 32])), "{two}");
        assert!(find_main(&mains, "c").is_err());
    }

    #[test]
    fn a_main_has_an_address_a_network() {
        let mut m = main("a", 1);
        for bad in ["", "h", ":1", "h:", "h:0", "h:70000", "h 2:1", "h:1\n"] {
            assert!(m.add_addr(bad).is_err(), "{bad:?}");
        }
        assert!(m.add_addr("h:1").unwrap_err().contains("already"));
        assert!(m.drop_addr("h:1").unwrap_err().contains("only address"));
        m.add_addr("w:1").unwrap();
        m.add_addr("[fe80::1]:7879").unwrap();
        // The first gone, the next is.
        m.drop_addr("h:1").unwrap();
        assert_eq!(m.listed(), "w:1, [fe80::1]:7879");
        assert!(m.drop_addr("h:1").is_err());
        // Paired again at another network's, or at one it has.
        let mut again = main("a", 1);
        again.keep_addrs(&m);
        assert_eq!(again.listed(), "h:1, w:1, [fe80::1]:7879");
        let mut same = Main { addr: "w:1".into(), ..main("a", 1) };
        same.keep_addrs(&again);
        assert_eq!(same.listed(), "w:1, h:1, [fe80::1]:7879");
        while m.addrs().count() < MOST_ADDRS {
            m.add_addr(&format!("n{}:1", m.others.len())).unwrap();
        }
        assert!(m.add_addr("more:1").unwrap_err().contains("at most"));
        // A file from before has one.
        let old = serde_json::to_value(main("a", 1)).unwrap();
        assert!(old.get("others").is_none(), "none: not written");
        assert_eq!(serde_json::from_value::<Main>(old).unwrap().addrs().count(), 1);
    }

    #[test]
    fn a_name_never_reads_as_a_key() {
        assert!(name_ok("bryans-mac"));
        let long = "m".repeat(65);
        for bad in
            ["", " ", "fp:x", "a:b", "x\nPaired with y", "x\rDigits: 1", &long, "0123456789abcdef", &hex(&[7; 32])]
        {
            assert!(!name_ok(bad), "{bad:?}");
        }
        assert!(name_ok("0123456789abcdeg"), "not hex");
    }

    #[test]
    fn a_corrupt_file_is_an_error_and_a_missing_one_the_default() {
        let scratch =
            crate::paths::Scratch(std::env::temp_dir().join(format!("ottospace-worker-json-{}", std::process::id())));
        fs::create_dir_all(&scratch.0).unwrap();
        let home = Home { dir: scratch.0.clone() };
        assert_eq!(home.policy().map(|p| p.rev), Ok(ottospace_worker_core::policy::Policy::default().rev));
        assert!(home.mains().unwrap().is_empty());
        fs::write(home.path("policy.json"), "{not json").unwrap();
        fs::write(home.path("mains.json"), "").unwrap();
        assert!(home.policy().is_err());
        assert!(home.mains().is_err());
        assert!(home.update_main(&[1; 32], &[0; 32], None).is_err(), "never written over");
        assert_eq!(fs::read_to_string(home.path("mains.json")).unwrap(), "");
    }

    #[test]
    fn a_folder_holding_or_in_the_home_is_not_granted() {
        let scratch =
            crate::paths::Scratch(std::env::temp_dir().join(format!("ottospace-worker-home-{}", std::process::id())));
        let root = &scratch.0;
        let dir = root.join("worker");
        fs::create_dir_all(&dir).unwrap();
        let home = Home { dir: dir.clone() };
        let r = ottospace_moves::disk::real(root).unwrap();
        let (holds_root, grant_root) = (home.holds(&r), home.may_grant(&r));
        let inner = format!("{r}/worker/runners/claude");
        let (holds_inner, grant_inner) = (home.holds(&inner), home.may_grant(&inner));
        let sibling = format!("{r}-work");
        let grant_sibling = home.may_grant(&sibling);
        assert!(!holds_root && !grant_root, "holds the home");
        assert!(holds_inner && !grant_inner, "in the home");
        assert!(grant_sibling);
        let claude = format!("{r}-user/.claude");
        assert!(!home.grantable(&format!("{r}-user"), std::slice::from_ref(&claude)), "holds the user's sign-in");
        assert!(!home.grantable(&format!("{claude}/projects"), std::slice::from_ref(&claude)), "in it");
        assert!(home.grantable(&sibling, &[claude]));
    }
}
