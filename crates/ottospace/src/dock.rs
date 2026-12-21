//! The Dock hidden while ottospace runs (`hide_dock`), carried out: macOS's Dock settings read and
//! set through `DockPrefs` (`/usr/bin/defaults`, then `/usr/bin/killall Dock`, fixed argv, no
//! shell), the user's own values kept in `<home>/dock.json` first, so a run after a crash puts them
//! back. Never in a test run.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::{config, running};

const RECORD: &str = "dock.json";

/// The Dock's two settings; `None`: the key is unset (macOS's default), put back by deleting it.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct Prefs {
    autohide: Option<bool>,
    delay: Option<f64>,
}

/// Hidden: auto-hide on, shown only after the pointer rests at the edge 1000 s.
const HIDDEN: Prefs = Prefs { autohide: Some(true), delay: Some(1000.) };

/// The Dock's settings. Tests put their own in its place.
pub(crate) trait DockPrefs {
    fn get(&self) -> Result<Prefs, String>;
    /// Writes both, then restarts the Dock so it reads them.
    fn set(&self, prefs: Prefs) -> Result<(), String>;
}

struct Defaults;

const DOMAIN: &str = "com.apple.dock";

impl Defaults {
    /// `defaults read com.apple.dock <key>`; `None`: the key does not exist.
    fn read(key: &str) -> Result<Option<String>, String> {
        let out = Command::new("/usr/bin/defaults")
            .args(["read", DOMAIN, key])
            .output()
            .map_err(|e| format!("defaults: {e}"))?;
        if out.status.success() {
            return Ok(Some(String::from_utf8_lossy(&out.stdout).trim().to_string()));
        }
        match String::from_utf8_lossy(&out.stderr).contains("does not exist") {
            true => Ok(None),
            false => Err(format!("defaults read failed ({})", out.status)),
        }
    }

    fn run(program: &str, args: &[&str]) -> Result<(), String> {
        let status = Command::new(program).args(args).output().map_err(|e| format!("{program}: {e}"))?.status;
        status.success().then_some(()).ok_or_else(|| format!("{program} failed ({status})"))
    }

    /// Writes `value` (e.g. `["-bool", "true"]`) to `key`, or deletes it.
    fn write(key: &str, value: Option<[&str; 2]>) -> Result<(), String> {
        match value {
            Some([kind, value]) => Self::run("/usr/bin/defaults", &["write", DOMAIN, key, kind, value]),
            // A key already gone is fine.
            None => Self::read(key)?.map_or(Ok(()), |_| Self::run("/usr/bin/defaults", &["delete", DOMAIN, key])),
        }
    }
}

impl DockPrefs for Defaults {
    fn get(&self) -> Result<Prefs, String> {
        let unreadable = |key| format!("the Dock's {key} could not be read");
        let autohide = match Self::read("autohide")?.as_deref() {
            None => None,
            Some("1" | "true") => Some(true),
            Some("0" | "false") => Some(false),
            Some(_) => return Err(unreadable("autohide")),
        };
        let delay = match Self::read("autohide-delay")? {
            None => None,
            Some(text) => Some(text.parse().map_err(|_| unreadable("autohide-delay"))?),
        };
        Ok(Prefs { autohide, delay })
    }

    fn set(&self, prefs: Prefs) -> Result<(), String> {
        let delay = prefs.delay.map(|d| d.to_string());
        Self::write("autohide", prefs.autohide.map(|on| ["-bool", if on { "true" } else { "false" }]))?;
        Self::write("autohide-delay", delay.as_deref().map(|d| ["-float", d]))?;
        Self::run("/usr/bin/killall", &["Dock"])
    }
}

/// The user's own settings, and which run hid the Dock.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
struct Record {
    pid: u32,
    saved: Prefs,
}

/// At start. `on`: the setting. Off, a crashed run's leftover is put back. What went wrong, for
/// the status bar.
pub(crate) fn start(on: bool) -> Option<String> {
    let home = running::home()?;
    start_with(&Defaults, home, on, std::process::id(), running::alive)
        .err()
        .map(|why| format!("the Dock is not hidden: {why}"))
}

/// On a clean quit: puts back the user's settings, if this run hid the Dock.
pub(crate) fn quit() {
    if let Some(home) = running::home() {
        let _ = quit_with(&Defaults, home, std::process::id());
    }
}

fn recorded(home: &Path) -> Result<Option<Record>, String> {
    let Ok(bytes) = fs::read(home.join(RECORD)) else { return Ok(None) };
    serde_json::from_slice(&bytes).map(Some).map_err(|_| format!("{RECORD} is not one ottospace wrote, left as it is"))
}

fn write(home: &Path, record: &Record) -> Result<(), String> {
    let json = serde_json::to_vec(record).map_err(|e| e.to_string())?;
    config::write_private(home, RECORD, &json).map_err(|e| e.to_string())
}

fn start_with(
    dock: &impl DockPrefs,
    home: &Path,
    on: bool,
    me: u32,
    alive: impl Fn(u32) -> bool,
) -> Result<(), String> {
    let record = recorded(home)?;
    // Another ottospace that runs holds it: left to that one.
    if record.as_ref().is_some_and(|r| r.pid != me && alive(r.pid)) {
        return Ok(());
    }
    let left = record.map(|r| r.saved);
    if !on {
        return left.map_or(Ok(()), |saved| restore(dock, home, saved));
    }
    // A crashed run's record holds the user's values: what is set now is ottospace's.
    let saved = match left {
        Some(saved) => saved,
        None => dock.get()?,
    };
    // Recorded first: a crash before the set leaves a record, never values nobody can put back.
    write(home, &Record { pid: me, saved })?;
    dock.set(HIDDEN).inspect_err(|_| {
        // Nothing changed: no record, unless a crashed run's still needs putting back.
        let _ = match left {
            Some(saved) => write(home, &Record { pid: me, saved }),
            None => fs::remove_file(home.join(RECORD)).map_err(|e| e.to_string()),
        };
    })
}

fn quit_with(dock: &impl DockPrefs, home: &Path, me: u32) -> Result<(), String> {
    match recorded(home)? {
        Some(record) if record.pid == me => restore(dock, home, record.saved),
        _ => Ok(()),
    }
}

/// Puts `saved` back, then forgets the record.
fn restore(dock: &impl DockPrefs, home: &Path, saved: Prefs) -> Result<(), String> {
    dock.set(saved)?;
    config::removed(fs::remove_file(home.join(RECORD))).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::cell::Cell;

    /// The Dock's settings in memory. `fail`: every set fails.
    struct Dock(Cell<Prefs>, bool);

    impl DockPrefs for Dock {
        fn get(&self) -> Result<Prefs, String> {
            Ok(self.0.get())
        }
        fn set(&self, prefs: Prefs) -> Result<(), String> {
            if self.1 {
                return Err("defaults failed".into());
            }
            self.0.set(prefs);
            Ok(())
        }
    }

    fn home(name: &str) -> Scratch {
        Scratch::dir(&format!("ottospace-test-dock-{name}-{}", std::process::id()))
    }

    const USERS: Prefs = Prefs { autohide: Some(false), delay: None };
    const DEAD: fn(u32) -> bool = |_| false;
    const ALIVE: fn(u32) -> bool = |_| true;

    #[test]
    fn start_hides_and_quit_puts_back_the_users_settings() {
        let home = home("quit");
        let dock = Dock(Cell::new(USERS), false);
        assert_eq!(start_with(&dock, home.as_ref(), true, 1, DEAD), Ok(()));
        assert_eq!(dock.0.get(), HIDDEN);
        // Another pid's quit changes nothing.
        assert_eq!(quit_with(&dock, home.as_ref(), 2), Ok(()));
        assert_eq!(dock.0.get(), HIDDEN);
        assert_eq!(quit_with(&dock, home.as_ref(), 1), Ok(()));
        assert_eq!((dock.0.get(), recorded(home.as_ref())), (USERS, Ok(None)));
    }

    #[test]
    fn after_a_crash_the_next_start_keeps_the_users_settings_not_its_own() {
        let home = home("crash");
        let dock = Dock(Cell::new(USERS), false);
        start_with(&dock, home.as_ref(), true, 1, DEAD).expect("hidden");
        // Run 1 crashed: run 2 must not record HIDDEN as the user's.
        assert_eq!(start_with(&dock, home.as_ref(), true, 2, DEAD), Ok(()));
        assert_eq!(quit_with(&dock, home.as_ref(), 2), Ok(()));
        assert_eq!(dock.0.get(), USERS);
    }

    #[test]
    fn the_setting_off_puts_back_a_crashed_runs_leftover() {
        let home = home("off");
        let dock = Dock(Cell::new(USERS), false);
        start_with(&dock, home.as_ref(), true, 1, DEAD).expect("hidden");
        assert_eq!(start_with(&dock, home.as_ref(), false, 2, DEAD), Ok(()));
        assert_eq!((dock.0.get(), recorded(home.as_ref())), (USERS, Ok(None)));
        // Off with no record: nothing touched.
        let untouched = Dock(Cell::new(HIDDEN), true);
        assert_eq!(start_with(&untouched, home.as_ref(), false, 3, DEAD), Ok(()));
    }

    #[test]
    fn a_second_ottospace_leaves_the_first_ones_dock() {
        let home = home("second");
        let dock = Dock(Cell::new(USERS), false);
        start_with(&dock, home.as_ref(), true, 1, DEAD).expect("hidden");
        for on in [false, true] {
            assert_eq!(start_with(&dock, home.as_ref(), on, 2, ALIVE), Ok(()));
            assert_eq!(quit_with(&dock, home.as_ref(), 2), Ok(()));
            assert_eq!(dock.0.get(), HIDDEN);
        }
        assert_eq!(recorded(home.as_ref()).map(|r| r.map(|r| r.pid)), Ok(Some(1)));
    }

    #[test]
    fn a_failed_set_leaves_no_record_of_its_own() {
        let home = home("fail");
        let dock = Dock(Cell::new(USERS), true);
        assert!(start_with(&dock, home.as_ref(), true, 1, DEAD).is_err());
        assert_eq!((dock.0.get(), recorded(home.as_ref())), (USERS, Ok(None)));
    }

    #[test]
    fn a_damaged_record_changes_nothing() {
        let home = home("damaged");
        fs::write(home.as_ref().join(RECORD), b"not json").expect("write");
        let dock = Dock(Cell::new(USERS), false);
        assert!(start_with(&dock, home.as_ref(), true, 1, DEAD).is_err());
        assert_eq!(dock.0.get(), USERS);
    }
}
