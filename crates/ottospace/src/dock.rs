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
        let autohide =
            || Self::write("autohide", prefs.autohide.map(|on| ["-bool", if on { "true" } else { "false" }]));
        let delay = || Self::write("autohide-delay", delay.as_deref().map(|d| ["-float", d]));
        // The delay the first set and the last put back: as long as it is ours, so is the rest (`ours`).
        if prefs == HIDDEN {
            delay().and_then(|()| autohide())?
        } else {
            autohide().and_then(|()| delay())?
        }
        Self::run("/usr/bin/killall", &["Dock"])
    }
}

/// The user's own settings, and which run hid the Dock: its pid and start time, since Dock
/// settings outlive a reboot and a pid may be reused.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
struct Record {
    pid: u32,
    #[serde(default)]
    started: u64,
    saved: Prefs,
}

/// A run: its pid and start time.
type Run = (u32, u64);

fn me() -> Run {
    let pid = std::process::id();
    (pid, i32::try_from(pid).ok().and_then(ottospace_mac::process::started).unwrap_or(0))
}

/// True while `run` is still running: the same pid with the same start time.
fn alive((pid, started): Run) -> bool {
    i32::try_from(pid).ok().and_then(ottospace_mac::process::started) == Some(started)
}

/// At start. `on`: the setting. Off, a crashed run's leftover is put back. What went wrong, for
/// the status bar.
pub(crate) fn start(on: bool) -> Option<String> {
    let home = running::home()?;
    let said = if on { "the Dock is not hidden" } else { "the Dock's settings were not put back" };
    start_with(&Defaults, home, on, me(), alive).err().map(|why| format!("{said}: {why}"))
}

/// On a clean quit: puts back the user's settings, if this run hid the Dock.
pub(crate) fn quit() {
    if let Some(home) = running::home()
        && let Err(why) = quit_with(&Defaults, home, me())
    {
        eprintln!("the Dock's settings were not put back: {why}");
    }
}

/// The Dock is as ottospace set it, or it cannot be told. Not: the user changed it since, so what was saved is old.
fn ours(dock: &impl DockPrefs) -> bool {
    dock.get().map_or(true, |now| now.delay == HIDDEN.delay)
}

fn forget(home: &Path) -> Result<(), String> {
    config::removed(fs::remove_file(home.join(RECORD))).map_err(|e| e.to_string())
}

fn recorded(home: &Path) -> Result<Option<Record>, String> {
    let bytes = match fs::read(home.join(RECORD)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{RECORD} could not be read: {e}")),
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|_| format!("{RECORD} is not one Taloplex wrote, left as it is"))
}

fn write(home: &Path, record: &Record) -> Result<(), String> {
    let json = serde_json::to_vec(record).map_err(|e| e.to_string())?;
    config::write_private(home, RECORD, &json).map_err(|e| e.to_string())
}

fn start_with(
    dock: &impl DockPrefs,
    home: &Path,
    on: bool,
    me: Run,
    alive: impl Fn(Run) -> bool,
) -> Result<(), String> {
    let record = recorded(home)?;
    // Another ottospace that runs holds it: left to that one.
    if record.as_ref().is_some_and(|r| (r.pid, r.started) != me && alive((r.pid, r.started))) {
        return Ok(());
    }
    let left = record.map(|r| r.saved);
    if !on {
        return match left {
            Some(saved) if ours(dock) => restore(dock, home, saved),
            Some(_) => forget(home),
            None => Ok(()),
        };
    }
    // A crashed run's record holds the user's values: what is set now is ottospace's.
    // Already hidden with no record (another ottospace's, its record elsewhere): macOS's defaults
    // are saved instead, so a quit never puts back a hidden Dock.
    let saved = match left.filter(|_| ours(dock)) {
        Some(saved) => saved,
        None => Some(dock.get()?).filter(|now| *now != HIDDEN).unwrap_or_default(),
    };
    // Recorded first: a crash before the set leaves a record, never values nobody can put back.
    write(home, &Record { pid: me.0, started: me.1, saved })?;
    // A set may fail part-way (a key written, then `killall`): put back, the record kept unless that works.
    dock.set(HIDDEN).inspect_err(|_| drop(restore(dock, home, saved)))
}

fn quit_with(dock: &impl DockPrefs, home: &Path, me: Run) -> Result<(), String> {
    match recorded(home)? {
        Some(record) if (record.pid, record.started) != me => Ok(()),
        // Shown since (Toggle Dock), and maybe set another way.
        Some(_) if !ours(dock) => forget(home),
        Some(record) => restore(dock, home, record.saved),
        _ => Ok(()),
    }
}

/// Puts `saved` back, then forgets the record.
fn restore(dock: &impl DockPrefs, home: &Path, saved: Prefs) -> Result<(), String> {
    dock.set(saved)?;
    forget(home)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::cell::Cell;

    /// The Dock's settings in memory. `1`: every set fails, changing nothing. `2`: the next sets
    /// that many write, then fail (`killall` after the writes).
    struct Dock(Cell<Prefs>, bool, Cell<u32>);

    impl DockPrefs for Dock {
        fn get(&self) -> Result<Prefs, String> {
            Ok(self.0.get())
        }
        fn set(&self, prefs: Prefs) -> Result<(), String> {
            if self.1 {
                return Err("defaults failed".into());
            }
            self.0.set(prefs);
            match self.2.get() {
                0 => Ok(()),
                n => {
                    self.2.set(n - 1);
                    Err("killall failed".into())
                }
            }
        }
    }

    fn dock(prefs: Prefs) -> Dock {
        Dock(Cell::new(prefs), false, Cell::new(0))
    }

    fn home(name: &str) -> Scratch {
        Scratch::dir(&format!("ottospace-test-dock-{name}-{}", std::process::id()))
    }

    const USERS: Prefs = Prefs { autohide: Some(false), delay: None };
    const DEAD: fn(Run) -> bool = |_| false;
    const ALIVE: fn(Run) -> bool = |_| true;

    #[test]
    fn start_hides_and_quit_puts_back_the_users_settings() {
        let home = home("quit");
        let dock = dock(USERS);
        assert_eq!(start_with(&dock, home.as_ref(), true, (1, 0), DEAD), Ok(()));
        assert_eq!(dock.0.get(), HIDDEN);
        // Another pid's quit changes nothing.
        assert_eq!(quit_with(&dock, home.as_ref(), (2, 0)), Ok(()));
        assert_eq!(dock.0.get(), HIDDEN);
        assert_eq!(quit_with(&dock, home.as_ref(), (1, 0)), Ok(()));
        assert_eq!((dock.0.get(), recorded(home.as_ref())), (USERS, Ok(None)));
    }

    /// `config.builtins.ts`'s Toggle Dock, with stand-ins for `defaults` and `killall`: never this Mac's Dock.
    /// Nothing where there is no bun.
    #[test]
    fn toggle_dock_never_loses_the_users_settings() {
        let Ok(bun) = crate::config_ts::bun() else { return eprintln!("skipped: no bun") };
        let home = home("toggle");
        let bin = home.join("bin");
        fs::create_dir(&bin).unwrap();
        // `defaults read|write|delete com.apple.dock <key> [<kind> <value>]`, each key a file; one named in `fail` fails.
        let defaults = r#"#!/bin/sh
cd "${0%/*}"
[ "$1 $3" = "$(cat fail 2>/dev/null)" ] && { echo no >&2; exit 1; }
case "$1 $5" in
  read*) cat "$3" 2>/dev/null || { echo "it does not exist" >&2; exit 1; } ;;
  delete*) rm "$3" ;;
  *true) echo 1 >"$3" ;;
  *false) echo 0 >"$3" ;;
  *) echo "$5" >"$3" ;;
esac
"#;
        for (name, script) in [("defaults", defaults), ("killall", "#!/bin/sh\n")] {
            fs::write(bin.join(name), script).unwrap();
            fs::set_permissions(bin.join(name), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        let text = format!(
            "process.env.PATH = '{}:/bin:/usr/bin';\nprocess.env.OTTOSPACE_HOME = '{}';\n{}",
            bin.display(),
            home.display(),
            // Without Projects: its file is beside the text as it is alone.
            crate::config_ts::BUILT_INS.replace("await import(\"./projects.builtins.ts\");", "")
        );
        let put = |key: &str, value: Option<&str>| match value {
            Some(value) => fs::write(bin.join(key), value).unwrap(),
            None => drop(fs::remove_file(bin.join(key))),
        };
        let set = |autohide, delay| {
            put("autohide", autohide);
            put("autohide-delay", delay);
        };
        let now = || {
            let key = |key: &str| fs::read_to_string(bin.join(key)).ok().map(|value| value.trim().to_string());
            (key("autohide"), key("autohide-delay"))
        };
        let toggle = || {
            let answers = crate::config_ts::Answers::kept_in(bin.join("data"));
            let said = crate::config_ts::run(&bun, &text, Some(("Toggle Dock", answers)), Some(&false.into()));
            (said.is_ok(), now())
        };
        let is = |autohide: Option<&str>, delay: Option<&str>| (autohide.map(String::from), delay.map(String::from));
        let hidden = (true, is(Some("1"), Some("1000")));
        let saved = || recorded(home.as_ref()).unwrap().map(|record| record.saved);
        for (autohide, delay) in [(None, None), (Some("0"), None), (Some("1"), None), (Some("0"), Some("0.5"))] {
            set(autohide, delay);
            assert_eq!((toggle(), toggle()), (hidden.clone(), (true, is(autohide, delay))));
            assert_eq!(saved(), None);
            // One that fails at any step, then again until it is through.
            for fail in ["read autohide-delay", "write autohide", "write autohide-delay", "delete autohide-delay"] {
                put("fail", Some(fail));
                let first = toggle();
                if fail.starts_with("read") {
                    assert_eq!(first, (false, is(autohide, delay)), "nothing is changed");
                }
                toggle();
                put("fail", None);
                if toggle() == hidden {
                    toggle();
                }
                assert_eq!((now(), saved()), (is(autohide, delay), None), "{fail}");
            }
            // Auto-hide turned off by hand (⌥⌘D) while it is hidden: the delay is still ours.
            toggle();
            put("autohide", Some("0"));
            assert_eq!((toggle(), toggle()), (hidden.clone(), (true, is(autohide, delay))));
        }
        // A setting it does not know is left as it is.
        set(Some("YES"), None);
        assert_eq!((toggle(), saved()), ((false, is(Some("YES"), None)), None));
        // Left hidden: the next start puts them back; not over what the user set since.
        let theirs = Prefs { autohide: Some(false), delay: Some(0.5) };
        for (found, left) in [(HIDDEN, theirs), (USERS, USERS)] {
            set(Some("0"), Some("0.5"));
            toggle();
            let dock = dock(found);
            assert_eq!(start_with(&dock, home.as_ref(), false, me(), alive), Ok(()));
            assert_eq!((dock.0.get(), saved()), (left, None));
        }
        // `hide_dock` hid it, the user showed it and set it another way: hidden again, its quit puts that back.
        let dock = dock(theirs);
        start_with(&dock, home.as_ref(), true, me(), alive).unwrap();
        set(Some("1"), Some("1000"));
        assert_eq!(toggle(), (true, is(Some("0"), Some("0.5"))));
        set(Some("1"), None);
        assert_eq!(toggle(), hidden);
        assert_eq!(quit_with(&dock, home.as_ref(), me()), Ok(()));
        assert_eq!((dock.0.get(), saved()), (Prefs { autohide: Some(true), delay: None }, None));
    }

    #[test]
    fn a_quit_leaves_a_dock_the_user_showed_and_set_since() {
        let home = home("shown");
        let dock = dock(USERS);
        start_with(&dock, home.as_ref(), true, (1, 0), DEAD).expect("hidden");
        let since = Prefs { autohide: Some(true), delay: Some(0.2) };
        dock.0.set(since);
        assert_eq!(quit_with(&dock, home.as_ref(), (1, 0)), Ok(()));
        assert_eq!((dock.0.get(), recorded(home.as_ref())), (since, Ok(None)));
    }

    #[test]
    fn after_a_crash_the_next_start_keeps_the_users_settings_not_its_own() {
        let home = home("crash");
        let dock = dock(USERS);
        start_with(&dock, home.as_ref(), true, (1, 0), DEAD).expect("hidden");
        // Run 1 crashed: run 2 must not record HIDDEN as the user's.
        assert_eq!(start_with(&dock, home.as_ref(), true, (2, 0), DEAD), Ok(()));
        assert_eq!(quit_with(&dock, home.as_ref(), (2, 0)), Ok(()));
        assert_eq!(dock.0.get(), USERS);
    }

    #[test]
    fn the_setting_off_puts_back_a_crashed_runs_leftover() {
        let home = home("off");
        let dock = dock(USERS);
        start_with(&dock, home.as_ref(), true, (1, 0), DEAD).expect("hidden");
        assert_eq!(start_with(&dock, home.as_ref(), false, (2, 0), DEAD), Ok(()));
        assert_eq!((dock.0.get(), recorded(home.as_ref())), (USERS, Ok(None)));
        // Off with no record: nothing touched.
        let untouched = Dock(Cell::new(HIDDEN), true, Cell::new(0));
        assert_eq!(start_with(&untouched, home.as_ref(), false, (3, 0), DEAD), Ok(()));
    }

    #[test]
    fn a_second_ottospace_leaves_the_first_ones_dock() {
        let home = home("second");
        let dock = dock(USERS);
        start_with(&dock, home.as_ref(), true, (1, 0), DEAD).expect("hidden");
        for on in [false, true] {
            assert_eq!(start_with(&dock, home.as_ref(), on, (2, 0), ALIVE), Ok(()));
            assert_eq!(quit_with(&dock, home.as_ref(), (2, 0)), Ok(()));
            assert_eq!(dock.0.get(), HIDDEN);
        }
        assert_eq!(recorded(home.as_ref()).map(|r| r.map(|r| r.pid)), Ok(Some(1)));
    }

    #[test]
    fn a_failed_set_keeps_the_users_values_recorded() {
        let home = home("fail");
        let dock = Dock(Cell::new(USERS), true, Cell::new(0));
        assert!(start_with(&dock, home.as_ref(), true, (1, 0), DEAD).is_err());
        // Nothing changed, but the put-back failed too: the record stays, holding the user's values.
        assert_eq!(dock.0.get(), USERS);
        assert_eq!(recorded(home.as_ref()).map(|r| r.map(|r| r.saved)), Ok(Some(USERS)));
    }

    #[test]
    fn a_damaged_record_changes_nothing() {
        let home = home("damaged");
        fs::write(home.as_ref().join(RECORD), b"not json").expect("write");
        let dock = dock(USERS);
        assert!(start_with(&dock, home.as_ref(), true, (1, 0), DEAD).is_err());
        assert_eq!(dock.0.get(), USERS);
    }

    #[test]
    fn a_set_failing_after_its_writes_puts_back_or_keeps_the_record() {
        let home = home("partial");
        let dock = dock(USERS);
        dock.2.set(1);
        assert!(start_with(&dock, home.as_ref(), true, (1, 0), DEAD).is_err());
        assert_eq!((dock.0.get(), recorded(home.as_ref())), (USERS, Ok(None)));
        // The put-back fails too: the record stays for the quit or the next start.
        dock.2.set(2);
        assert!(start_with(&dock, home.as_ref(), true, (1, 0), DEAD).is_err());
        assert_eq!(recorded(home.as_ref()).map(|r| r.map(|r| r.saved)), Ok(Some(USERS)));
    }

    #[test]
    fn a_pid_reused_after_a_reboot_is_not_the_run_that_hid_it() {
        let home = home("reused");
        let dock = dock(USERS);
        start_with(&dock, home.as_ref(), true, (1, 10), DEAD).expect("hidden");
        // pid 1 runs again, started later: not the run that hid the Dock.
        let reused = |run: Run| run == (1, 99);
        assert_eq!(start_with(&dock, home.as_ref(), false, (2, 0), reused), Ok(()));
        assert_eq!((dock.0.get(), recorded(home.as_ref())), (USERS, Ok(None)));
    }

    #[test]
    fn hidden_with_no_record_saves_macos_defaults_not_hidden() {
        let home = home("hidden");
        let dock = dock(HIDDEN);
        start_with(&dock, home.as_ref(), true, (1, 0), DEAD).expect("hidden");
        assert_eq!(quit_with(&dock, home.as_ref(), (1, 0)), Ok(()));
        assert_eq!(dock.0.get(), Prefs::default());
    }

    #[test]
    fn an_unreadable_record_changes_nothing() {
        let home = home("unreadable");
        fs::create_dir(home.as_ref().join(RECORD)).expect("dir");
        let dock = dock(HIDDEN);
        assert!(start_with(&dock, home.as_ref(), true, (1, 0), DEAD).is_err());
        assert!(start_with(&dock, home.as_ref(), false, (1, 0), DEAD).is_err());
        assert_eq!(dock.0.get(), HIDDEN);
    }
}
