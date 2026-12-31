//! The worker's policy (`plan.md` §5): a ceiling only its local user changes. Grants start at
//! none. `Policy::decide` answers each request: a job's start, a runner's permission request, a
//! change of the policy. What nothing on this machine enforces is refused or asked on the main.

use std::collections::BTreeMap;
use std::path::Path;

use ottospace_core::paths::inside;
use ottospace_core::workers::{Access, HOME_ALIAS};
use serde::{Deserialize, Serialize};

use crate::Origin;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
/// A disconnected job runs this long, by default (plan: 8 h waits for a dedicated account, Later).
pub const OFFLINE_LIMIT: u64 = HOUR;
/// The longest `offline_limit` the editor takes.
pub const MAX_OFFLINE_LIMIT: u64 = 24 * HOUR;

/// `Policy::lines`' line for `main_approves_shell`: the pairing screen shows it as a box.
pub const SHELL_BY_MAIN: &str = "Let the Mac approve shell commands. They run as you, with your account's access.";
/// Its line with the box unchecked: each command asked here (not built: refused).
pub const SHELL_HERE: &str = "shell: each command asked here";

/// A runner's line with `Access::Full`, after its name: the whole grant.
pub const FULL: &str = "FULL ACCESS: does anything this account can, unasked";
/// With `Access::Auto`: no folder holds what it runs.
pub const AUTO: &str = "AUTO: runs what it judges safe unasked, in any folder of this account";
/// Codex's: its sandbox holds what it writes.
pub const AUTO_HELD: &str =
    "AUTO: reads any file and writes in its task's folder, agents' instructions there too, unasked, with no network";
/// With `raises`.
pub const RAISES: &str = "TASKS: a Mac set up over your SSH may give a task more than its agent has here";
/// The one runner a worker had before levels: a policy saved with `full` alone gave it to that one.
const FIRST: &str = "claude";

/// As `Policy::raises` names a main by its key.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The one permission mode a job may name: `bypassPermissions`.
pub const BYPASS: &str = "bypass";

/// Apps never on the allowlist: password managers and system settings, by bundle id prefix (Windows: file name).
const NEVER_APPS: &[&str] = &[
    "com.apple.systempreferences",
    "com.apple.settings",
    "com.apple.keychainaccess",
    "com.apple.passwords",
    "com.1password.",
    "com.agilebits.",
    "com.bitwarden.",
    "com.lastpass.",
    "com.dashlane.",
    "org.keepassxc.",
    // Windows: by file name.
    "1password.exe",
    "bitwarden.exe",
    "lastpass.exe",
    "dashlane.exe",
    "keepass.exe",
    "keepassxc.exe",
    "credentialuibroker.exe",
    "systemsettings.exe",
    "regedit.exe",
    "mmc.exe",
];

/// A folder the worker grants, by its alias: the main names the alias, never the path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub alias: String,
    /// Canonical (links resolved): the worker resolves it when the user sets it.
    pub path: String,
    #[serde(default)]
    pub write: bool,
    /// Honour a job's `bypassPermissions`: only inside a sandbox.
    #[serde(default)]
    pub bypass: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shell {
    Off,
    /// Each command asked: on the main if `main_approves_shell`, else on the worker.
    #[default]
    Ask,
    /// Unasked: only inside a sandbox.
    Allowed,
}

impl Shell {
    /// As the editor shows it: what it does today, not only what it says.
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Ask => "ask",
            Self::Allowed => "allowed (needs a sandbox: refused for now)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub folders: Vec<Folder>,
    /// This user's home folder, as `HOME_ALIAS`: there while Claude has `Access::Full`, and all a worker before
    /// levels reads of them, as Claude's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full: Option<Folder>,
    /// The same, while another runner has it and Claude has not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<Folder>,
    /// What each runner, by its name, does unasked; one not in it asks. `Full`: what the user can, any file,
    /// command or address. For a machine kept for agents, and only this machine's user's to give.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub access: BTreeMap<String, Access>,
    /// The mains (`hex`) whose user may give a job more than that as they start it: one that is this user
    /// already (it set this machine up over their SSH), or that this machine's user says. `false`: said not to, and
    /// a set-up again keeps it so. Less always may.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub raises: BTreeMap<String, bool>,
    pub shell: Shell,
    /// The worker's user lets the main approve each command (`Shell::Ask`). Unsandboxed, one runs
    /// as the user, with the account's reach: so only a local grant (pairing's *Allow*, the window).
    /// Missing from a saved policy (one from before it): off, never granted by an upgrade.
    #[serde(default)]
    pub main_approves_shell: bool,
    /// Bundle ids the agent may drive.
    pub apps: Vec<String>,
    /// For the agent's children.
    pub network: bool,
    /// Milliseconds a job runs with no `Renew` before it is interrupted, then killed.
    pub offline_limit: u64,
    /// Bumped by each change: a job and an answer name the one they were chosen under.
    pub rev: u64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            full: None,
            home: None,
            access: BTreeMap::new(),
            raises: BTreeMap::new(),
            shell: Shell::Ask,
            // Shown checked on the pairing screen: *Allow* there is the grant.
            main_approves_shell: true,
            apps: Vec::new(),
            network: true,
            offline_limit: OFFLINE_LIMIT,
            rev: 0,
        }
    }
}

/// What the worker's machine can do now: passed in, as this crate reads no system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Host {
    /// An OS sandbox confines the agent (Seatbelt on macOS: not built before slice 8). Without
    /// one, what only it would enforce is refused or asked locally.
    pub sandbox: bool,
    /// The screen is locked: app control pauses.
    pub locked: bool,
    /// Someone can answer on the worker (its window is up): else a local question is denied.
    pub local_ui: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    /// A job's start, in the folder `alias`, under the main's `policy_rev`. `mode`: the runner's
    /// permission mode: none (its runner's level), a level (`job_level`), or `BYPASS`. Any other is refused: a mode that edits
    /// unasked would pass a read-only folder.
    /// `data`: the worker's own folder (canonical), which no granted folder may hold or be in.
    Start { runner: &'a str, alias: &'a str, mode: Option<&'a str>, policy_rev: u64, data: &'a str },
    /// A running job's runner asks the user (its permission request), in its folder `alias`,
    /// which was `bound` (a path) when the job was accepted.
    Tool { runner: &'a str, alias: &'a str, bound: &'a str, tool: Tool<'a> },
    /// The policy replaced by this one; `data` as for `Start`.
    Change { new: &'a Policy, data: &'a str },
}

/// What a permission request reaches, by its station.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool<'a> {
    /// A file the runner asks to read or write. `path`: canonical, as the worker resolved it
    /// (its deepest existing ancestor's links, then the rest).
    Files {
        path: &'a str,
        write: bool,
    },
    Shell,
    Network,
    /// The app of this bundle id (Windows: its program's file name).
    App(&'a str),
    /// The same, only read: its windows' titles and controls.
    See(&'a str),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// The worker's user answers (headless: denied).
    AskLocal,
    /// The main's user answers: the drawer's card.
    AskMain,
    Deny(Why),
}

impl Decision {
    /// The stricter of two, for a request that is several (a command's shell and its paths):
    /// `Deny` over `AskLocal` over `AskMain` over `Allow`. Two denials: the first's reason.
    pub fn worst(self, other: Decision) -> Decision {
        let rank = |d: Decision| match d {
            Decision::Allow => 0,
            Decision::AskMain => 1,
            Decision::AskLocal => 2,
            Decision::Deny(_) => 3,
        };
        if rank(other) > rank(self) { other } else { self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Only the worker's user changes its policy.
    FromMain,
    /// No folder of that alias.
    Alias,
    /// A file outside the job's folder: never the main's to allow.
    OutsideFolder,
    /// The policy changed since the main chose.
    Stale,
    Bypass,
    /// A permission mode other than none, a level it may have, or `BYPASS`.
    Mode,
    ReadOnly,
    ShellOff,
    App,
    Network,
    /// App control pauses while the screen is locked.
    Locked,
    /// A local question with nobody to answer it.
    NobodyHere,
    /// A read-only folder while a shell, which no sandbox confines, could write it.
    ReadOnlyShell,
    /// A restriction this machine cannot enforce is refused, never shown as on.
    Unenforced,
    Invalid(&'static str),
}

impl Why {
    /// What the worker says.
    pub fn text(self) -> &'static str {
        match self {
            Self::FromMain => "only this machine's user changes its policy",
            Self::Alias => "no folder of that name is granted",
            Self::OutsideFolder => "the file is outside the job's folder",
            Self::Stale => "the policy changed: choose again",
            Self::Bypass => "bypassing permissions needs a folder that allows it, inside a sandbox",
            Self::Mode => "that permission mode is not allowed",
            Self::ReadOnly => "the folder is read-only",
            Self::ShellOff => "the shell is off",
            Self::App => "that app is not allowed",
            Self::Network => "the network is off",
            Self::Locked => "app control pauses while the screen is locked",
            Self::NobodyHere => "nobody is at this machine to answer",
            Self::ReadOnlyShell => "a read-only folder needs the shell off: nothing here confines a command",
            Self::Unenforced => "nothing on this machine enforces that yet",
            Self::Invalid(why) => why,
        }
    }
}

impl Policy {
    /// The folder granted as `alias`, whatever its case: as the main matches it (`>App` is `app`).
    pub fn folder(&self, alias: &str) -> Option<&Folder> {
        self.folders.iter().chain(self.whole()).find(|f| f.alias.eq_ignore_ascii_case(alias))
    }

    /// What `runner` may do unasked.
    pub fn level(&self, runner: &str) -> Access {
        let saved_before = self.access.is_empty() && self.full.is_some() && runner == FIRST;
        if saved_before { Access::Full } else { self.access.get(runner).copied().unwrap_or_default() }
    }

    /// Whether `by`'s user may give a job more than its runner's level. With the shell off, as `check` has it: none.
    pub fn raised(&self, by: Origin) -> bool {
        self.shell != Shell::Off && matches!(by, Origin::Main(main) if self.raises.get(&hex(&main)) == Some(&true))
    }

    /// What a job of `runner` may do unasked, started with `mode`: a level of its own, else its runner's.
    /// `None`: not a level, or more than this machine lets a job have.
    pub fn job_level(&self, runner: &str, mode: Option<&str>, by: Origin) -> Option<Access> {
        let had = self.level(runner);
        let Some(mode) = mode else { return Some(had) };
        Access::named(mode).filter(|a| *a <= had || self.raised(by))
    }

    /// This, as a job of `runner` started with `mode` has it: what it may no longer have, it asks for.
    pub fn of_job(&self, runner: &str, mode: Option<&str>, by: Origin) -> Self {
        let own = mode.filter(|mode| Access::named(mode).is_some());
        let level = self.job_level(runner, own, by).unwrap_or_default();
        let mut of = self.clone();
        of.access.insert(FIRST.into(), self.level(FIRST));
        of.access.insert(runner.into(), level);
        of
    }

    /// Whether a runner has all of it.
    pub fn gives_all(&self) -> bool {
        self.level(FIRST) == Access::Full || self.access.values().any(|a| *a == Access::Full)
    }

    /// `runner` at `level`, the rest as they were. `home`: this user's own, given while one has all.
    pub fn set_level(&mut self, runner: &str, level: Access, home: Folder) {
        let first = self.level(FIRST);
        self.access.insert(FIRST.into(), first);
        self.access.insert(runner.into(), level);
        self.access.retain(|_, a| *a != Access::Ask);
        self.full = None;
        self.give_home(home);
    }

    /// `home` where the levels have it.
    pub fn give_home(&mut self, home: Folder) {
        let (first, any) = (self.level(FIRST) == Access::Full, self.gives_all());
        self.full = first.then(|| home.clone());
        self.home = (any && !first).then_some(home);
    }

    /// The home folder, while a runner has all of it.
    pub fn whole(&self) -> Option<&Folder> {
        self.full.as_ref().or(self.home.as_ref())
    }

    /// Every runner asks again, and no job has more.
    pub fn ask_first(&mut self) {
        (self.full, self.home, self.access) = (None, None, BTreeMap::new());
        self.raises.values_mut().for_each(|on| *on = false);
    }

    pub fn decide(&self, request: &Request, origin: Origin, host: Host) -> Decision {
        let decision = match *request {
            Request::Change { .. } if origin != Origin::Local => Decision::Deny(Why::FromMain),
            Request::Change { new, data } => match new.check(host, data) {
                Ok(()) => Decision::Allow,
                Err(why) => Decision::Deny(why),
            },
            Request::Start { policy_rev, .. } if policy_rev != self.rev => Decision::Deny(Why::Stale),
            // The home folder is a runner's that has all of it.
            Request::Start { runner, alias, mode, .. }
                if alias == HOME_ALIAS && self.job_level(runner, mode, origin) != Some(Access::Full) =>
            {
                Decision::Deny(Why::Alias)
            }
            Request::Start { runner, alias, mode, data, .. } => match (self.folder(alias), self.check(host, data)) {
                (None, _) => Decision::Deny(Why::Alias),
                // What it restricts can no longer be enforced here (the sandbox went).
                (_, Err(why)) => Decision::Deny(why),
                (Some(_), Ok(())) if self.job_level(runner, mode, origin).is_some() => Decision::Allow,
                (Some(f), Ok(())) if mode == Some(BYPASS) && f.bypass && host.sandbox => Decision::Allow,
                (Some(_), Ok(())) if mode == Some(BYPASS) => Decision::Deny(Why::Bypass),
                (Some(_), Ok(())) => Decision::Deny(Why::Mode),
            },
            Request::Tool { runner, alias, bound, tool } => match self.folder(alias) {
                None => Decision::Deny(Why::Alias),
                // The alias now names another folder than the job's.
                Some(folder) if folder.path != bound => Decision::Deny(Why::Stale),
                Some(folder) => self.tool(self.level(runner) == Access::Full, folder, tool, host),
            },
        };
        match decision {
            Decision::AskLocal if !host.local_ui => Decision::Deny(Why::NobodyHere),
            decision => decision,
        }
    }

    fn tool(&self, full: bool, folder: &Folder, tool: Tool, host: Host) -> Decision {
        match tool {
            Tool::Files { path, .. } if full && Path::new(path).is_absolute() => Decision::Allow,
            Tool::Shell | Tool::Network if full => Decision::Allow,
            // Sandbox or not: approving on the main never reaches past the folder.
            Tool::Files { path, .. } if !Path::new(path).is_absolute() || !inside(&folder.path, path) => {
                Decision::Deny(Why::OutsideFolder)
            }
            Tool::Files { write: false, .. } => Decision::Allow,
            Tool::Files { .. } if folder.write => Decision::AskMain,
            Tool::Files { .. } => Decision::Deny(Why::ReadOnly),
            Tool::Shell => match self.shell {
                Shell::Off => Decision::Deny(Why::ShellOff),
                // The main's user decides each command, as the worker's user let it.
                Shell::Ask if self.main_approves_shell => Decision::AskMain,
                Shell::Ask => Decision::AskLocal,
                // Unasked and unconfined would reach past every folder.
                Shell::Allowed if !host.sandbox => Decision::Deny(Why::Unenforced),
                Shell::Allowed => Decision::AskMain,
            },
            Tool::Network if self.network => Decision::AskMain,
            Tool::Network => Decision::Deny(Why::Network),
            Tool::See(id) if !self.sees(id) => Decision::Deny(Why::App),
            Tool::See(_) if host.locked => Decision::Deny(Why::Locked),
            // The user allowed the app here: a read changes nothing, so it is not asked each time.
            Tool::See(_) => Decision::Allow,
            Tool::App(id) if !self.apps.iter().any(|a| a == id) => Decision::Deny(Why::App),
            Tool::App(_) if host.locked => Decision::Deny(Why::Locked),
            Tool::App(_) | Tool::Other => Decision::AskMain,
        }
    }

    /// Whether `app` is on the allowlist, in any case: a file name on Windows has none.
    pub fn sees(&self, app: &str) -> bool {
        !never(app) && self.apps.iter().any(|a| a.eq_ignore_ascii_case(app))
    }

    /// The local user's change: decided, then the revision bumped. Returns the new revision.
    /// `data`: the worker's own folder (canonical).
    pub fn change(&mut self, new: Policy, origin: Origin, host: Host, data: &str) -> Result<u64, Why> {
        match self.decide(&Request::Change { new: &new, data }, origin, host) {
            Decision::Allow => {
                let rev = self.rev + 1;
                *self = Policy { rev, ..new };
                Ok(rev)
            }
            Decision::Deny(why) => Err(why),
            Decision::AskLocal | Decision::AskMain => Err(Why::Invalid("a change is never asked")),
        }
    }

    /// Whether this is `was` with folders added and nothing else changed.
    pub fn only_adds(&self, was: &Policy) -> bool {
        let rest = Policy { folders: was.folders.clone(), rev: was.rev, ..self.clone() };
        rest == *was && was.folders.iter().all(|f| self.folders.contains(f))
    }

    /// Whether this policy may be in force on `host`, the worker's own files in `data`.
    fn check(&self, host: Host, data: &str) -> Result<(), Why> {
        // Unknown, the worker's folder can't be kept out: nothing is granted.
        if !self.folders.is_empty() && !is_plain_absolute(data) {
            return Err(Why::Invalid("the worker's own folder is unknown"));
        }
        for (i, f) in self.folders.iter().enumerate() {
            if !is_alias(&f.alias) {
                return Err(Why::Invalid("an alias is letters, digits, '.', '_' or '-'"));
            }
            if self.folders[..i].iter().any(|g| g.alias.eq_ignore_ascii_case(&f.alias)) {
                return Err(Why::Invalid("two folders have the same alias"));
            }
            if !is_plain_absolute(&f.path) {
                return Err(Why::Invalid("a folder is a plain absolute path"));
            }
            // Its journal, keys, policy and runner config: a job there could rewrite its own rules.
            if inside(data, &f.path) || inside(&f.path, data) {
                return Err(Why::Invalid("a folder holds the worker's own files or is in them"));
            }
            if f.bypass && !host.sandbox {
                return Err(Why::Unenforced);
            }
            // Unconfined, a command could write it: only the file tools' checks would hold.
            if !f.write && self.shell != Shell::Off && !host.sandbox {
                return Err(Why::ReadOnlyShell);
            }
        }
        // It holds the worker's own files, as an unasked command reaches them wherever it starts.
        if self.full.iter().chain(&self.home).any(|f| f.alias != HOME_ALIAS || !is_plain_absolute(&f.path)) {
            return Err(Why::Invalid("full access is to the home folder alone"));
        }
        let first = self.level(FIRST) == Access::Full;
        if self.full.is_some() != first || self.home.is_some() != (self.gives_all() && !first) {
            return Err(Why::Invalid("the home folder is given with full access alone"));
        }
        // One of the two is not meant: the stricter stands. Nor is a read-only folder held from either.
        if self.shell == Shell::Off && (self.whole().is_some() || self.access.values().any(|a| *a != Access::Ask)) {
            return Err(Why::Invalid("the shell is off: full access and auto need it on"));
        }
        if self.shell == Shell::Allowed && !host.sandbox {
            return Err(Why::Unenforced);
        }
        if self.apps.iter().any(|a| never(a)) {
            return Err(Why::Invalid("password managers and system settings are never allowed"));
        }
        if !self.network && !host.sandbox {
            return Err(Why::Unenforced);
        }
        if !(1_000..=MAX_OFFLINE_LIMIT).contains(&self.offline_limit) {
            return Err(Why::Invalid("the offline limit is a second to a day"));
        }
        Ok(())
    }

    /// What runs unasked, a line each: what `ask_first` takes back.
    pub fn given(&self) -> Vec<String> {
        let runners = ottospace_core::runner::RunnerId::ALL.map(|r| r.name());
        let given = runners.iter().filter_map(|r| match self.level(r) {
            Access::Ask => None,
            Access::Auto if *r == "codex" => Some(format!("{r}: {AUTO_HELD}")),
            Access::Auto => Some(format!("{r}: {AUTO}")),
            Access::Full => Some(format!("{r}: {FULL}")),
        });
        given.chain(self.raises.values().any(|on| *on).then(|| RAISES.to_string())).collect()
    }

    /// What it allows, a line each: the pairing screen shows them.
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .folders
            .iter()
            .map(|f| {
                let access = if f.write { "read and write" } else { "read only" };
                format!("folder {}: {} ({access}{})", f.alias, f.path, if f.bypass { ", bypass" } else { "" })
            })
            .collect();
        if lines.is_empty() {
            lines.push("no folders".into());
        }
        lines.splice(0..0, self.given());
        lines.push(
            match self.shell {
                Shell::Off => "shell: off",
                Shell::Ask if self.main_approves_shell => SHELL_BY_MAIN,
                Shell::Ask => SHELL_HERE,
                Shell::Allowed => "shell: allowed",
            }
            .into(),
        );
        lines.push(if self.apps.is_empty() { "apps: none".into() } else { format!("apps: {}", self.apps.join(", ")) });
        lines.push(format!("network: {}", if self.network { "on" } else { "off" }));
        // Rounded up: never shown as less than it allows (119.9 s is 2 min).
        lines.push(match self.offline_limit {
            ms if ms < MINUTE => format!("offline limit: {} s", ms.div_ceil(1_000)),
            ms => format!("offline limit: {} min", ms.div_ceil(MINUTE)),
        });
        lines
    }
}

/// A line of `lines` a pairing's summary may fold behind its disclosure: one that grants little
/// (`apps: none`, a read-only folder). A grant to run commands, to write, or a line not known stays.
pub fn folds(line: &str) -> bool {
    matches!(line, "no folders" | "shell: off" | SHELL_HERE | "apps: none")
        || ["network: ", "offline limit: "].iter().any(|p| line.starts_with(p))
        || (line.starts_with("folder ") && line.ends_with("(read only)"))
}

/// An alias a policy takes.
pub fn is_alias(alias: &str) -> bool {
    (1..=64).contains(&alias.len())
        && !alias.starts_with(['.', '-'])
        && alias.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// An alias for a folder: its name as the policy takes one (`is_alias`), unique. `.config` →
/// `config`, `my app` → `my-app`, a second `app` → `app-2`.
pub fn alias_for(path: &Path, taken: &[Folder]) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let base: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).collect();
    let base: String = base.trim_start_matches(['.', '-']).chars().take(56).collect();
    let base = if is_alias(&base) { base } else { "folder".to_string() };
    let free = |a: &str| !taken.iter().any(|f| f.alias.eq_ignore_ascii_case(a));
    (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|a| free(a)).unwrap_or(base)
}

/// Absolute, with no `..` (nor, on Windows, a name Win32 rewrites), no control character (a NUL,
/// or a line break that would forge a line of the pairing screen).
fn is_plain_absolute(path: &str) -> bool {
    Path::new(path).is_absolute() && !path.chars().any(char::is_control) && inside(path, path)
}

fn never(app: &str) -> bool {
    let app = app.to_ascii_lowercase();
    NEVER_APPS.iter().any(|n| app == n.trim_end_matches('.') || app.starts_with(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folders_alias_is_one_the_policy_takes() {
        let taken = [Folder { alias: "app".into(), path: "/a".into(), write: false, bypass: false }];
        let long = "x".repeat(80);
        for (name, want) in [
            (".config", "config"),
            ("-tmp", "tmp"),
            ("my app", "my-app"),
            ("app", "app-2"),
            ("App", "App-2"),
            ("...", "folder"),
        ] {
            assert_eq!(alias_for(Path::new(&format!("/h/{name}")), &taken), want);
        }
        assert!(is_alias(&alias_for(Path::new(&format!("/h/{long}")), &taken)));
    }

    #[test]
    fn a_pairings_summary_keeps_each_grant_to_run_or_write() {
        let p = Policy {
            folders: vec![Folder { alias: "app".into(), path: "/w".into(), write: true, bypass: false }],
            ..Policy::default()
        };
        let kept: Vec<String> = p.lines().into_iter().filter(|l| !folds(l)).collect();
        assert_eq!(kept, ["folder app: /w (read and write)", SHELL_BY_MAIN]);
        assert!(!folds("shell: allowed") && !folds("apps: Safari") && !folds("a line from a newer worker"));
        assert!(folds("folder docs: /d (read only)") && folds("network: on") && folds("offline limit: 2 min"));
    }
    use crate::rng::{Rng, seeds};

    #[test]
    fn the_worst_of_two_decisions_wins() {
        use Decision::*;
        let all = [Allow, AskMain, AskLocal, Deny(Why::ReadOnly), Deny(Why::OutsideFolder)];
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                let want = if j > i && !(i == 3 && j == 4) { *b } else { *a };
                assert_eq!(a.worst(*b), want, "{a:?} {b:?}");
            }
        }
        assert_eq!(Allow.worst(AskLocal), AskLocal, "never Allow over a local question");
    }

    const MAIN: Origin = Origin::Main([7; 32]);
    const HERE: Host = Host { sandbox: false, locked: false, local_ui: true };
    /// The worker's own folder.
    #[cfg(not(windows))]
    const DATA: &str = "/u/.ottospace/worker";
    #[cfg(windows)]
    const DATA: &str = r"C:\u\.ottospace\worker";

    /// `/code/<rest>`, or `C:\code\<rest>` on Windows.
    fn at(rest: &str) -> String {
        if cfg!(windows) { format!(r"C:\code\{}", rest.replace('/', r"\")) } else { format!("/code/{rest}") }
    }

    fn folder(alias: &str, write: bool) -> Folder {
        Folder { alias: alias.into(), path: at(alias), write, bypass: false }
    }

    /// A read-only folder, so the shell off.
    fn policy() -> Policy {
        Policy { folders: vec![folder("app", true), folder("docs", false)], shell: Shell::Off, ..Policy::default() }
    }

    /// Both folders read and write, the shell asked.
    fn shell_on() -> Policy {
        Policy { folders: vec![folder("app", true), folder("docs", true)], ..Policy::default() }
    }

    #[test]
    fn an_allowed_app_is_read_unasked_and_never_while_locked() {
        let p = Policy { apps: vec!["UiPath.Studio.exe".into(), "1Password.exe".into()], ..policy() };
        let bound = p.folders[0].path.clone();
        let says = |app, host| {
            let tool = Tool::See(app);
            p.decide(&Request::Tool { runner: "claude", alias: "app", bound: &bound, tool }, MAIN, host)
        };
        assert_eq!(says("uipath.studio.exe", HERE), Decision::Allow);
        assert_eq!(says("notepad.exe", HERE), Decision::Deny(Why::App));
        assert_eq!(says("1password.exe", HERE), Decision::Deny(Why::App), "never, though listed");
        assert_eq!(says("uipath.studio.exe", Host { locked: true, ..HERE }), Decision::Deny(Why::Locked));
    }

    #[test]
    fn grants_start_at_none() {
        let p = Policy::default();
        assert_eq!((p.folders.len(), p.apps.len(), p.shell), (0, 0, Shell::Ask));
        assert_eq!(p.offline_limit, OFFLINE_LIMIT);
        let start = Request::Start { runner: "claude", alias: "app", mode: None, policy_rev: 0, data: DATA };
        assert_eq!(p.decide(&start, MAIN, HERE), Decision::Deny(Why::Alias));
    }

    #[test]
    fn every_change_from_a_main_is_refused() {
        let mut p = policy();
        let wider = shell_on();
        assert_eq!(p.change(wider.clone(), MAIN, HERE, DATA), Err(Why::FromMain));
        assert_eq!(p.rev, 0);
        assert_eq!(p.change(wider, Origin::Local, HERE, DATA), Ok(1));
        assert_eq!(p.shell, Shell::Ask);
    }

    #[test]
    fn a_change_bumps_the_revision_whatever_it_names() {
        let mut p = policy();
        assert_eq!(p.change(Policy { rev: 40, ..policy() }, Origin::Local, HERE, DATA), Ok(1));
        assert_eq!(p.change(policy(), Origin::Local, HERE, DATA), Ok(2));
    }

    #[test]
    fn a_start_names_a_granted_alias_and_the_current_revision() {
        let p = Policy { rev: 3, ..policy() };
        let start = |alias, policy_rev| Request::Start { runner: "claude", alias, mode: None, policy_rev, data: DATA };
        assert_eq!(p.decide(&start("app", 3), MAIN, HERE), Decision::Allow);
        assert_eq!(p.decide(&start("App", 3), MAIN, HERE), Decision::Allow, "as the main matches it");
        assert_eq!(p.decide(&start("app", 2), MAIN, HERE), Decision::Deny(Why::Stale));
        assert_eq!(p.decide(&start("/code/app", 3), MAIN, HERE), Decision::Deny(Why::Alias));
        assert_eq!(p.decide(&start("gone", 2), MAIN, HERE), Decision::Deny(Why::Stale), "the revision first");
        let edits =
            Request::Start { runner: "claude", alias: "app", mode: Some("acceptEdits"), policy_rev: 3, data: DATA };
        assert_eq!(p.decide(&edits, MAIN, HERE), Decision::Deny(Why::Mode));
    }

    #[test]
    fn bypass_needs_the_folders_leave_and_a_sandbox() {
        let mut p = policy();
        p.folders[0].bypass = true;
        let start = Request::Start { runner: "claude", alias: "app", mode: Some(BYPASS), policy_rev: 0, data: DATA };
        assert_eq!(p.decide(&start, MAIN, HERE), Decision::Deny(Why::Unenforced), "no sandbox");
        let sandboxed = Host { sandbox: true, ..HERE };
        assert_eq!(p.decide(&start, MAIN, sandboxed), Decision::Allow);
        let docs = Request::Start { runner: "claude", alias: "docs", mode: Some(BYPASS), policy_rev: 0, data: DATA };
        assert_eq!(p.decide(&docs, MAIN, sandboxed), Decision::Deny(Why::Bypass));
    }

    #[test]
    fn unenforced_restrictions_are_refused_not_shown_as_on() {
        let mut p = policy();
        let no_net = Policy { network: false, ..policy() };
        assert_eq!(p.change(no_net.clone(), Origin::Local, HERE, DATA), Err(Why::Unenforced));
        assert_eq!(p.change(no_net, Origin::Local, Host { sandbox: true, ..HERE }, DATA), Ok(1));
    }

    /// The agent runs as the user: each command is the main's to allow, headless or not; unasked
    /// needs a sandbox.
    #[test]
    fn the_shell_is_asked_on_the_main() {
        let p = shell_on();
        let app = at("app");
        let shell = Request::Tool { runner: "claude", alias: "app", bound: &app, tool: Tool::Shell };
        assert_eq!(p.decide(&shell, MAIN, HERE), Decision::AskMain);
        assert_eq!(p.decide(&shell, MAIN, Host { local_ui: false, ..HERE }), Decision::AskMain);
        let allowed = Policy { shell: Shell::Allowed, ..shell_on() };
        assert_eq!(allowed.decide(&shell, MAIN, HERE), Decision::Deny(Why::Unenforced));
        assert_eq!(allowed.decide(&shell, MAIN, Host { sandbox: true, ..HERE }), Decision::AskMain);
        let mut q = shell_on();
        assert_eq!(q.change(allowed, Origin::Local, HERE, DATA), Err(Why::Unenforced), "not shown as on");
        let off = Policy { shell: Shell::Off, ..shell_on() };
        assert_eq!(off.decide(&shell, MAIN, HERE), Decision::Deny(Why::ShellOff));
    }

    /// Off, the main is never asked: the worker's user is (headless: denied). Only that user
    /// turns it on.
    #[test]
    fn only_the_workers_user_lets_the_main_approve_commands() {
        let mut p = Policy { main_approves_shell: false, ..shell_on() };
        let app = at("app");
        let shell = Request::Tool { runner: "claude", alias: "app", bound: &app, tool: Tool::Shell };
        assert_eq!(p.decide(&shell, MAIN, HERE), Decision::AskLocal);
        let headless = Host { local_ui: false, ..HERE };
        assert_eq!(p.decide(&shell, MAIN, headless), Decision::Deny(Why::NobodyHere));
        assert_eq!(p.change(shell_on(), MAIN, HERE, DATA), Err(Why::FromMain));
        assert!(!p.main_approves_shell);
        assert_eq!(p.change(shell_on(), Origin::Local, HERE, DATA), Ok(1));
        assert_eq!(p.decide(&shell, MAIN, headless), Decision::AskMain);
    }

    /// Full access: any file, command or address unasked, a question still the user's; never a main's to give.
    #[test]
    fn full_access_asks_nothing_and_is_this_machines_users_alone() {
        let home = Folder { alias: HOME_ALIAS.into(), path: at("home"), write: true, bypass: false };
        let mut p = Policy { full: Some(home.clone()), ..shell_on() };
        let main = Origin::Main([1; 32]);
        let data = at("home/worker");
        assert_eq!(shell_on().change(p.clone(), main, Host::default(), &data), Err(Why::FromMain));
        assert!(shell_on().change(p.clone(), Origin::Local, Host::default(), &data).is_ok(), "over the worker's files");
        let bound = p.folders[0].path.clone();
        let alias = p.folders[0].alias.clone();
        let says = |p: &Policy, alias: &str, bound: &str, tool| {
            p.decide(&Request::Tool { runner: "claude", alias, bound, tool }, main, Host::default())
        };
        let outside = at("etc/hosts");
        for tool in [Tool::Shell, Tool::Network, Tool::Files { path: &outside, write: true }] {
            assert_eq!(says(&p, &alias, &bound, tool), Decision::Allow, "{tool:?}");
            assert_eq!(says(&p, HOME_ALIAS, &home.path, tool), Decision::Allow, "{tool:?}");
        }
        assert_eq!(says(&p, &alias, &bound, Tool::Other), Decision::AskMain);
        assert_eq!(says(&p, &alias, &bound, Tool::App("com.example.app")), Decision::Deny(Why::App));
        assert_eq!(p.lines()[0], format!("claude: {FULL}"));
        assert!(!folds(&p.lines()[0]));
        let start = |p: &Policy| {
            let request =
                Request::Start { runner: "claude", alias: HOME_ALIAS, mode: None, policy_rev: p.rev, data: &data };
            p.decide(&request, main, Host::default())
        };
        assert_eq!(start(&p), Decision::Allow);
        let whole = home.clone();
        p.full = Some(Folder { alias: "home".into(), ..home });
        assert!(shell_on().change(p.clone(), Origin::Local, Host::default(), &data).is_err());
        p.full = None;
        assert_eq!(start(&p), Decision::Deny(Why::Alias));
        let off = Policy { full: Some(whole), shell: Shell::Off, folders: vec![], ..shell_on() };
        assert!(shell_on().change(off, Origin::Local, Host::default(), &data).is_err());
    }

    /// A job's own level: less than its runner's always, more only where this machine lets one.
    #[test]
    fn a_job_may_have_less_and_more_only_where_let() {
        let home = Folder { alias: HOME_ALIAS.into(), path: at("home"), write: true, bypass: false };
        let mut p = shell_on();
        p.set_level("claude", Access::Auto, home);
        let main = Origin::Main([1; 32]);
        let level = |p: &Policy, mode| p.job_level("claude", mode, main);
        assert_eq!((level(&p, None), level(&p, Some("ask"))), (Some(Access::Auto), Some(Access::Ask)));
        assert_eq!((level(&p, Some("full")), level(&p, Some("acceptEdits"))), (None, None));
        let shell = |p: &Policy, mode| {
            let of = p.of_job("claude", mode, main);
            let request = Request::Tool { runner: "claude", alias: "app", bound: &at("app"), tool: Tool::Shell };
            of.decide(&request, main, Host::default())
        };
        assert_eq!(shell(&p, Some("full")), Decision::AskMain, "not let: it asks");
        p.raises.insert(hex(&[1; 32]), true);
        assert_eq!(p.job_level("claude", Some("full"), Origin::Main([2; 32])), None, "that main's alone");
        assert_eq!((level(&p, Some("full")), shell(&p, Some("full"))), (Some(Access::Full), Decision::Allow));
        assert_eq!(shell(&p, None), Decision::AskMain, "its own alone");
        assert_eq!(p.of_job("codex", Some("full"), main).level("claude"), Access::Auto);
        p.shell = Shell::Off;
        assert_eq!((level(&p, Some("full")), level(&p, Some("ask"))), (None, Some(Access::Ask)));
    }

    /// Each runner has its own level: one's full access gives another nothing, its home folder neither.
    #[test]
    fn a_runners_level_is_its_own() {
        let home = || Folder { alias: HOME_ALIAS.into(), path: at("home"), write: true, bypass: false };
        let (main, data) = (Origin::Main([1; 32]), at("home/worker"));
        // Saved before levels: full access, to the one runner there was.
        let mut p = Policy { full: Some(home()), ..shell_on() };
        assert_eq!((p.level("claude"), p.level("codex")), (Access::Full, Access::Ask));
        p.set_level("codex", Access::Auto, home());
        assert_eq!((p.level("claude"), p.level("codex")), (Access::Full, Access::Auto));
        let shell = |p: &Policy, runner| {
            let request = Request::Tool { runner, alias: "app", bound: &at("app"), tool: Tool::Shell };
            p.decide(&request, main, Host::default())
        };
        // What auto still asks is the main's to answer.
        assert_eq!((shell(&p, "claude"), shell(&p, "codex")), (Decision::Allow, Decision::AskMain));
        let start = |p: &Policy, runner| {
            let request = Request::Start { runner, alias: HOME_ALIAS, mode: None, policy_rev: p.rev, data: &data };
            p.decide(&request, main, Host::default())
        };
        assert_eq!((start(&p, "claude"), start(&p, "codex")), (Decision::Allow, Decision::Deny(Why::Alias)));
        assert_eq!(p.lines()[..2], [format!("claude: {FULL}"), format!("codex: {AUTO_HELD}")]);
        // The last to have all of it takes the home folder with it.
        p.set_level("claude", Access::Ask, home());
        assert_eq!((p.level("claude"), p.level("codex"), &p.full), (Access::Ask, Access::Auto, &None));
        // Another's is no older worker's to read as Claude's.
        p.set_level("codex", Access::Full, home());
        assert_eq!((&p.full, p.folder(HOME_ALIAS)), (&None, Some(&home())));
        assert!(shell_on().change(p.clone(), Origin::Local, Host::default(), &data).is_ok());
        p.set_level("codex", Access::Auto, home());
        assert_eq!(p.whole(), None);
        // Auto writes unasked: never beside a folder only the shell's being off keeps read-only.
        let mut off = policy();
        off.set_level("claude", Access::Auto, home());
        assert!(matches!(policy().change(off, Origin::Local, Host::default(), DATA), Err(Why::Invalid(_))));
        p.ask_first();
        assert_eq!((p.level("codex"), p.gives_all()), (Access::Ask, false));
    }

    /// A command could write a read-only folder: one needs the shell off, or a sandbox.
    #[test]
    fn a_read_only_folder_needs_the_shell_off() {
        let mut p = policy();
        let asked = Policy { shell: Shell::Ask, ..policy() };
        assert_eq!(p.change(asked.clone(), Origin::Local, HERE, DATA), Err(Why::ReadOnlyShell));
        assert_eq!(p.change(asked.clone(), Origin::Local, Host { sandbox: true, ..HERE }, DATA), Ok(1));
        // Saved before this rule: a start is refused.
        let start = Request::Start { runner: "claude", alias: "app", mode: None, policy_rev: 0, data: DATA };
        assert_eq!(Policy { rev: 0, ..asked }.decide(&start, MAIN, HERE), Decision::Deny(Why::ReadOnlyShell));
        assert_eq!(policy().decide(&start, MAIN, HERE), Decision::Allow);
    }

    #[test]
    fn files_follow_the_folder_and_apps_the_list_and_the_lock() {
        let p = Policy { apps: vec!["com.apple.TextEdit".into()], ..policy() };
        let (app, docs) = (at("app"), at("docs"));
        let tool = |alias, tool| Request::Tool {
            runner: "claude",
            alias,
            bound: if alias == "docs" { &docs } else { &app },
            tool,
        };
        let (a, d) = (at("app/src/a.rs"), at("docs/a.md"));
        let files = |path, write| Tool::Files { path, write };
        assert_eq!(p.decide(&tool("app", files(&a, true)), MAIN, HERE), Decision::AskMain);
        assert_eq!(p.decide(&tool("app", files(&a, false)), MAIN, HERE), Decision::Allow);
        assert_eq!(p.decide(&tool("docs", files(&d, true)), MAIN, HERE), Decision::Deny(Why::ReadOnly));
        assert_eq!(p.decide(&tool("docs", files(&d, false)), MAIN, HERE), Decision::Allow);
        assert_eq!(p.decide(&tool("gone", Tool::Other), MAIN, HERE), Decision::Deny(Why::Alias));
        let edit = tool("app", Tool::App("com.apple.TextEdit"));
        assert_eq!(p.decide(&edit, MAIN, HERE), Decision::AskMain);
        assert_eq!(p.decide(&edit, MAIN, Host { locked: true, ..HERE }), Decision::Deny(Why::Locked));
        assert_eq!(p.decide(&tool("app", Tool::App("com.x")), MAIN, HERE), Decision::Deny(Why::App));
    }

    /// A file outside the job's folder is denied, never the main's to allow: sandbox or not.
    #[test]
    fn a_file_outside_the_folder_is_denied_whoever_would_approve_it() {
        let p = policy();
        let own = at("app");
        let sandboxed = Host { sandbox: true, ..HERE };
        for outside in
            [at("etc/passwd"), at("app/../docs/x"), at("app/src/../../x"), at("app2/x"), at("ap"), "x".into()]
        {
            for write in [false, true] {
                let req = Request::Tool {
                    runner: "claude",
                    alias: "app",
                    bound: &own,
                    tool: Tool::Files { path: &outside, write },
                };
                for host in [HERE, sandboxed] {
                    assert_eq!(p.decide(&req, MAIN, host), Decision::Deny(Why::OutsideFolder), "{outside}");
                }
            }
        }
        let req = Request::Tool {
            runner: "claude",
            alias: "app",
            bound: &own,
            tool: Tool::Files { path: &own, write: true },
        };
        assert_eq!(p.decide(&req, MAIN, HERE), Decision::AskMain, "the folder itself");
    }

    /// A job keeps the folder it was bound to: an alias moved to another folder is stale for it.
    #[test]
    fn a_moved_alias_is_stale_for_a_running_job() {
        let mut p = policy();
        let (old, new) = (at("docs"), at("current"));
        let mut moved = policy();
        moved.folders[1] = Folder { alias: "docs".into(), path: new.clone(), write: true, bypass: false };
        p.change(moved, Origin::Local, HERE, DATA).unwrap();
        let file = at("docs/a.md");
        let req = Request::Tool {
            runner: "claude",
            alias: "docs",
            bound: &old,
            tool: Tool::Files { path: &file, write: true },
        };
        assert_eq!(p.decide(&req, MAIN, HERE), Decision::Deny(Why::Stale));
    }

    #[test]
    fn a_start_refuses_what_the_host_can_no_longer_enforce() {
        let mut p = policy();
        let sandboxed = Host { sandbox: true, ..HERE };
        p.change(Policy { network: false, ..policy() }, Origin::Local, sandboxed, DATA).unwrap();
        let start = Request::Start { runner: "claude", alias: "app", mode: None, policy_rev: 1, data: DATA };
        assert_eq!(p.decide(&start, MAIN, sandboxed), Decision::Allow);
        assert_eq!(p.decide(&start, MAIN, HERE), Decision::Deny(Why::Unenforced));
    }

    /// A folder holding the worker's files, or in them, is refused when saved and at a start.
    #[test]
    fn no_folder_holds_the_workers_own_files() {
        let mut p = policy();
        let with = |path: &str| {
            let mut new = policy();
            new.folders[1].path = path.into();
            new
        };
        let parent = &DATA[..DATA.len() - "worker".len() - 1];
        let keys = format!("{DATA}{}keys", std::path::MAIN_SEPARATOR);
        for path in [DATA, parent, &keys] {
            assert!(matches!(p.change(with(path), Origin::Local, HERE, DATA), Err(Why::Invalid(_))), "{path}");
        }
        // Part by part: `worker-files` beside it is not in it.
        p.change(with(&format!("{DATA}-files")), Origin::Local, HERE, DATA).unwrap();
        assert!(matches!(p.change(policy(), Origin::Local, HERE, ""), Err(Why::Invalid(_))), "home unknown");
        // At a start too: a folder that came to hold it (or a policy saved before this rule).
        let start = Request::Start { runner: "claude", alias: "app", mode: None, policy_rev: p.rev, data: DATA };
        assert_eq!(p.decide(&start, MAIN, HERE), Decision::Allow);
        let inner = format!("{}{}x", p.folders[0].path, std::path::MAIN_SEPARATOR);
        let moved = Request::Start { runner: "claude", alias: "app", mode: None, policy_rev: p.rev, data: &inner };
        assert!(matches!(p.decide(&moved, MAIN, HERE), Decision::Deny(Why::Invalid(_))));
    }

    #[test]
    fn the_editor_refuses_what_is_never_allowed_or_malformed() {
        let mut p = policy();
        let bad = |f: fn(&mut Policy)| {
            let mut new = policy();
            f(&mut new);
            new
        };
        let cases: [fn(&mut Policy); 9] = [
            |p| p.apps.push("com.1password.1password".into()),
            |p| p.apps.push("com.apple.systempreferences".into()),
            |p| p.folders[1].alias = "app".into(),
            |p| p.folders[1].alias = "APP".into(),
            |p| p.folders[1].alias = "../x".into(),
            |p| p.folders[1].path = at("../etc"),
            |p| p.folders[1].path = "code".into(),
            |p| p.folders[1].path = at("x\nshell: allowed"),
            |p| p.offline_limit = 0,
        ];
        for case in cases {
            assert!(matches!(p.change(bad(case), Origin::Local, HERE, DATA), Err(Why::Invalid(_))));
        }
        assert_eq!(p.rev, 0);
    }

    #[test]
    fn its_lines_say_what_it_allows() {
        let lines = policy().lines();
        assert_eq!(lines[0], format!("folder app: {} (read and write)", at("app")));
        assert_eq!(lines[2], "shell: off");
        let ask = "Let the Mac approve shell commands. They run as you, with your account's access.";
        assert_eq!(Policy::default().lines()[..2], ["no folders", ask]);
        let saved: Policy = serde_json::from_str(r#"{"shell":"ask"}"#).unwrap();
        assert!(!saved.main_approves_shell, "a policy saved before it does not grant it");
        let here = Policy { main_approves_shell: false, ..Policy::default() };
        assert_eq!(here.lines()[1], "shell: each command asked here");
        let limit = |offline_limit| Policy { offline_limit, ..Policy::default() }.lines().pop();
        assert_eq!(limit(119_999).as_deref(), Some("offline limit: 2 min"), "never less than allowed");
        assert_eq!(limit(1_500).as_deref(), Some("offline limit: 2 s"));
    }

    /// Random policies, requests and origins: a main never changes the policy, nobody is asked
    /// locally when nobody is there, and without a sandbox nothing that needs one passes.
    #[test]
    fn random_requests_keep_the_ceiling() {
        for seed in seeds(200) {
            let mut r = Rng::new(seed);
            let mut p = policy();
            for step in 0..200 {
                let host = Host { sandbox: r.coin(), locked: r.coin(), local_ui: r.coin() };
                let origin = if r.coin() { Origin::Local } else { Origin::Main([r.below(3) as u8; 32]) };
                let alias = ["app", "docs", "gone"][r.below(3) as usize];
                let before = p.clone();
                let decision = match r.below(3) {
                    0 => {
                        let mut new = before.clone();
                        new.shell = [Shell::Off, Shell::Ask, Shell::Allowed][r.below(3) as usize];
                        new.main_approves_shell = r.coin();
                        new.network = r.coin();
                        let home = Folder { alias: HOME_ALIAS.into(), path: at(""), write: true, bypass: false };
                        let level = Access::ALL[r.below(3) as usize];
                        new.set_level(["claude", "codex"][r.below(2) as usize], level, home);
                        new.folders.iter_mut().for_each(|f| f.bypass = r.coin());
                        let res = p.change(new, origin, host, DATA);
                        assert!(origin == Origin::Local || res == Err(Why::FromMain), "seed {seed} step {step}");
                        assert_eq!(p.rev, before.rev + u64::from(res.is_ok()), "seed {seed} step {step}");
                        assert!(res.is_ok() || p == before, "seed {seed} step {step}");
                        let given = ["claude", "codex"].iter().any(|r| p.level(r) != Access::Ask);
                        assert!(!given || p.shell != Shell::Off, "seed {seed} step {step}");
                        assert_eq!(p.whole().is_some(), p.gives_all(), "seed {seed} step {step}");
                        let ro = p.folders.iter().any(|f| !f.write);
                        assert!(
                            res.is_err() || host.sandbox || !ro || p.shell == Shell::Off,
                            "seed {seed} step {step}"
                        );
                        continue;
                    }
                    1 => {
                        let mode = [None, Some(BYPASS), Some("acceptEdits")][r.below(3) as usize];
                        let start = Request::Start {
                            runner: "claude",
                            alias,
                            mode,
                            policy_rev: p.rev - r.below(2).min(p.rev),
                            data: DATA,
                        };
                        let d = p.decide(&start, origin, host);
                        assert!(mode.is_none() || host.sandbox || d != Decision::Allow, "seed {seed} step {step}");
                        d
                    }
                    _ => {
                        let path = at(["app/a", "docs/a", "app2/a", "app/../x"][r.below(4) as usize]);
                        let files = Tool::Files { path: &path, write: r.coin() };
                        let tool =
                            [files, Tool::Shell, Tool::Network, Tool::App("a"), Tool::Other][r.below(5) as usize];
                        let bound = at(["app", "docs"][r.below(2) as usize]);
                        let d = p.decide(&Request::Tool { runner: "claude", alias, bound: &bound, tool }, origin, host);
                        assert!(p.folder(alias).is_some_and(|f| f.path == bound) || matches!(d, Decision::Deny(_)));
                        // Full access asks for no file, command or address.
                        if p.level("claude") == Access::Full && !matches!(tool, Tool::App(_) | Tool::Other) {
                            assert!(d == Decision::Allow || p.folder(alias).is_none_or(|f| f.path != bound));
                            continue;
                        }
                        let main_asked = p.shell == Shell::Ask && p.main_approves_shell;
                        if tool == Tool::Shell && !main_asked && !host.sandbox {
                            assert_ne!(d, Decision::AskMain, "seed {seed} step {step}");
                        }
                        if let Tool::Files { path, write } = tool {
                            let ok = p.folder(alias).is_some_and(|f| inside(&f.path, path));
                            assert!(ok || matches!(d, Decision::Deny(_)), "outside, seed {seed} step {step}");
                            assert!(write || d != Decision::AskMain, "seed {seed} step {step}");
                        } else {
                            assert_ne!(d, Decision::Allow, "a tool is never allowed unasked: seed {seed} step {step}");
                        }
                        d
                    }
                };
                assert!(host.local_ui || decision != Decision::AskLocal, "seed {seed} step {step}");
                assert_eq!(p, before);
            }
        }
    }

    #[test]
    fn folders_added_are_told_from_any_other_change() {
        let folder =
            |alias: &str| Folder { alias: alias.into(), path: format!("/w/{alias}"), write: true, bypass: false };
        let was = Policy { folders: vec![folder("app")], rev: 3, ..Policy::default() };
        let more = Policy { folders: vec![folder("app"), folder("new")], rev: 4, ..was.clone() };
        assert!(more.only_adds(&was) && !was.only_adds(&more));
        assert!(!Policy { shell: Shell::Off, ..more.clone() }.only_adds(&was));
        let less = Folder { write: false, ..folder("app") };
        assert!(!Policy { folders: vec![less, folder("new")], ..more }.only_adds(&was));
    }
}
