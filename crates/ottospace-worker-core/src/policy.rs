//! The worker's policy (`plan.md` §5): a ceiling only its local user changes. Grants start at
//! none. `Policy::decide` answers each request: a job's start, a runner's permission request, a
//! change of the policy. What nothing on this machine enforces is refused or asked locally.

use serde::{Deserialize, Serialize};

use crate::Origin;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
/// A disconnected job runs this long, by default (attended; plan: 8 h is a dedicated one's).
pub const OFFLINE_LIMIT: u64 = HOUR;
/// The longest `offline_limit` the editor takes.
pub const MAX_OFFLINE_LIMIT: u64 = 24 * HOUR;

/// Apps never on the allowlist: password managers and system settings, by bundle id prefix.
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
];

/// A folder the worker grants, by its alias: the main names the alias, never the path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub alias: String,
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
    /// Each command asked on the worker.
    #[default]
    Ask,
    Allowed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Someone is at the worker: local questions are asked.
    #[default]
    Attended,
    /// Nobody is: shell jobs go on while it is locked.
    Dedicated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub folders: Vec<Folder>,
    pub shell: Shell,
    /// Bundle ids the agent may drive.
    pub apps: Vec<String>,
    /// For the agent's children.
    pub network: bool,
    pub mode: Mode,
    /// Milliseconds a job runs with no `Renew` before it is interrupted, then killed.
    pub offline_limit: u64,
    /// Bumped by each change: a job and an answer name the one they were chosen under.
    pub rev: u64,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            shell: Shell::Ask,
            apps: Vec::new(),
            network: true,
            mode: Mode::Attended,
            offline_limit: OFFLINE_LIMIT,
            rev: 0,
        }
    }
}

/// What the worker's machine can do now: passed in, as this crate reads no system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Host {
    /// An OS sandbox confines the agent (Seatbelt on macOS: not built before slice 7). Without
    /// one, what only it would enforce is refused or asked locally.
    pub sandbox: bool,
    /// The screen is locked: app control pauses.
    pub locked: bool,
    /// Someone can answer on the worker (its window is up): else a local question is denied.
    pub local_ui: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    /// A job's start, in the folder `alias`, under the main's `policy_rev`. `bypass`: the job
    /// asks for `bypassPermissions`.
    Start { alias: &'a str, bypass: bool, policy_rev: u64 },
    /// A running job's runner asks the user (its permission request), in its folder `alias`.
    Tool { alias: &'a str, tool: Tool<'a> },
    /// The policy replaced by this one.
    Change(&'a Policy),
}

/// What a permission request reaches, by its station.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool<'a> {
    /// An edit, or a read the runner asks about: outside its folder, or a write.
    Files,
    Shell,
    Network,
    /// The app of this bundle id.
    App(&'a str),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Only the worker's user changes its policy.
    FromMain,
    /// No folder of that alias.
    Alias,
    /// The policy changed since the main chose.
    Stale,
    Bypass,
    ReadOnly,
    ShellOff,
    App,
    Network,
    /// App control pauses while the screen is locked.
    Locked,
    /// A local question with nobody to answer it.
    NobodyHere,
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
            Self::Stale => "the policy changed: choose again",
            Self::Bypass => "bypassing permissions needs a folder that allows it, inside a sandbox",
            Self::ReadOnly => "the folder is read-only",
            Self::ShellOff => "the shell is off",
            Self::App => "that app is not allowed",
            Self::Network => "the network is off",
            Self::Locked => "app control pauses while the screen is locked",
            Self::NobodyHere => "nobody is at this machine to answer",
            Self::Unenforced => "nothing on this machine enforces that yet",
            Self::Invalid(why) => why,
        }
    }
}

impl Policy {
    pub fn folder(&self, alias: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.alias == alias)
    }

    pub fn decide(&self, request: &Request, origin: Origin, host: Host) -> Decision {
        let decision = match *request {
            Request::Change(_) if origin != Origin::Local => Decision::Deny(Why::FromMain),
            Request::Change(new) => match new.check(host) {
                Ok(()) => Decision::Allow,
                Err(why) => Decision::Deny(why),
            },
            Request::Start { alias, bypass, policy_rev } => match self.folder(alias) {
                None => Decision::Deny(Why::Alias),
                Some(_) if policy_rev != self.rev => Decision::Deny(Why::Stale),
                Some(f) if bypass && !(f.bypass && host.sandbox) => Decision::Deny(Why::Bypass),
                Some(_) => Decision::Allow,
            },
            Request::Tool { alias, tool } => match self.folder(alias) {
                None => Decision::Deny(Why::Alias),
                Some(folder) => self.tool(folder, tool, host),
            },
        };
        match decision {
            Decision::AskLocal if !host.local_ui => Decision::Deny(Why::NobodyHere),
            decision => decision,
        }
    }

    fn tool(&self, folder: &Folder, tool: Tool, host: Host) -> Decision {
        match tool {
            Tool::Files if folder.write => Decision::AskMain,
            Tool::Files => Decision::Deny(Why::ReadOnly),
            Tool::Shell => match self.shell {
                Shell::Off => Decision::Deny(Why::ShellOff),
                Shell::Ask => Decision::AskLocal,
                // Unconfined, a command reaches past every folder: its user decides.
                Shell::Allowed if !host.sandbox => Decision::AskLocal,
                Shell::Allowed => Decision::AskMain,
            },
            Tool::Network if self.network => Decision::AskMain,
            Tool::Network => Decision::Deny(Why::Network),
            Tool::App(id) if !self.apps.iter().any(|a| a == id) => Decision::Deny(Why::App),
            Tool::App(_) if host.locked => Decision::Deny(Why::Locked),
            Tool::App(_) | Tool::Other => Decision::AskMain,
        }
    }

    /// The local user's change: decided, then the revision bumped. Returns the new revision.
    pub fn change(&mut self, new: Policy, origin: Origin, host: Host) -> Result<u64, Why> {
        match self.decide(&Request::Change(&new), origin, host) {
            Decision::Allow => {
                let rev = self.rev + 1;
                *self = Policy { rev, ..new };
                Ok(rev)
            }
            Decision::Deny(why) => Err(why),
            Decision::AskLocal | Decision::AskMain => Err(Why::Invalid("a change is never asked")),
        }
    }

    /// Whether this policy may be in force on `host`.
    fn check(&self, host: Host) -> Result<(), Why> {
        for (i, f) in self.folders.iter().enumerate() {
            if !is_alias(&f.alias) {
                return Err(Why::Invalid("an alias is letters, digits, '.', '_' or '-'"));
            }
            if self.folders[..i].iter().any(|g| g.alias == f.alias) {
                return Err(Why::Invalid("two folders have the same alias"));
            }
            if !is_plain_absolute(&f.path) {
                return Err(Why::Invalid("a folder is a plain absolute path"));
            }
            if f.bypass && !host.sandbox {
                return Err(Why::Unenforced);
            }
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
        lines.push(
            match self.shell {
                Shell::Off => "shell: off",
                Shell::Ask => "shell: each command asked here",
                Shell::Allowed => "shell: allowed",
            }
            .into(),
        );
        lines.push(if self.apps.is_empty() { "apps: none".into() } else { format!("apps: {}", self.apps.join(", ")) });
        lines.push(format!("network: {}", if self.network { "on" } else { "off" }));
        lines.push(match self.mode {
            Mode::Attended => "attended".into(),
            Mode::Dedicated => "dedicated".into(),
        });
        lines.push(format!("offline limit: {} min", self.offline_limit / MINUTE));
        lines
    }
}

fn is_alias(alias: &str) -> bool {
    (1..=64).contains(&alias.len())
        && !alias.starts_with(['.', '-'])
        && alias.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `/a/b`: absolute, no `.` or `..`, no NUL. A Windows path joins in slice 4b.
fn is_plain_absolute(path: &str) -> bool {
    path.starts_with('/') && !path.contains('\0') && path.split('/').skip(1).all(|c| c != "." && c != "..")
}

fn never(app: &str) -> bool {
    let app = app.to_ascii_lowercase();
    NEVER_APPS.iter().any(|n| app == n.trim_end_matches('.') || app.starts_with(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::{Rng, seeds};

    const MAIN: Origin = Origin::Main([7; 32]);
    const HERE: Host = Host { sandbox: false, locked: false, local_ui: true };

    fn folder(alias: &str, write: bool) -> Folder {
        Folder { alias: alias.into(), path: format!("/code/{alias}"), write, bypass: false }
    }

    fn policy() -> Policy {
        Policy { folders: vec![folder("app", true), folder("docs", false)], ..Policy::default() }
    }

    #[test]
    fn grants_start_at_none() {
        let p = Policy::default();
        assert_eq!((p.folders.len(), p.apps.len(), p.shell, p.mode), (0, 0, Shell::Ask, Mode::Attended));
        assert_eq!(p.offline_limit, OFFLINE_LIMIT);
        let start = Request::Start { alias: "app", bypass: false, policy_rev: 0 };
        assert_eq!(p.decide(&start, MAIN, HERE), Decision::Deny(Why::Alias));
    }

    #[test]
    fn every_change_from_a_main_is_refused() {
        let mut p = policy();
        let wider = Policy { shell: Shell::Allowed, ..p.clone() };
        assert_eq!(p.change(wider.clone(), MAIN, HERE), Err(Why::FromMain));
        assert_eq!(p.rev, 0);
        assert_eq!(p.change(wider, Origin::Local, HERE), Ok(1));
        assert_eq!(p.shell, Shell::Allowed);
    }

    #[test]
    fn a_change_bumps_the_revision_whatever_it_names() {
        let mut p = policy();
        assert_eq!(p.change(Policy { rev: 40, ..policy() }, Origin::Local, HERE), Ok(1));
        assert_eq!(p.change(policy(), Origin::Local, HERE), Ok(2));
    }

    #[test]
    fn a_start_names_a_granted_alias_and_the_current_revision() {
        let p = Policy { rev: 3, ..policy() };
        let start = |alias, policy_rev| Request::Start { alias, bypass: false, policy_rev };
        assert_eq!(p.decide(&start("app", 3), MAIN, HERE), Decision::Allow);
        assert_eq!(p.decide(&start("app", 2), MAIN, HERE), Decision::Deny(Why::Stale));
        assert_eq!(p.decide(&start("/code/app", 3), MAIN, HERE), Decision::Deny(Why::Alias));
    }

    #[test]
    fn bypass_needs_the_folders_leave_and_a_sandbox() {
        let mut p = policy();
        p.folders[0].bypass = true;
        let start = Request::Start { alias: "app", bypass: true, policy_rev: 0 };
        assert_eq!(p.decide(&start, MAIN, HERE), Decision::Deny(Why::Bypass));
        let sandboxed = Host { sandbox: true, ..HERE };
        assert_eq!(p.decide(&start, MAIN, sandboxed), Decision::Allow);
        let docs = Request::Start { alias: "docs", bypass: true, policy_rev: 0 };
        assert_eq!(p.decide(&docs, MAIN, sandboxed), Decision::Deny(Why::Bypass));
    }

    #[test]
    fn unenforced_restrictions_are_refused_not_shown_as_on() {
        let mut p = policy();
        let no_net = Policy { network: false, ..policy() };
        assert_eq!(p.change(no_net.clone(), Origin::Local, HERE), Err(Why::Unenforced));
        assert_eq!(p.change(no_net, Origin::Local, Host { sandbox: true, ..HERE }), Ok(1));
    }

    #[test]
    fn an_unconfined_shell_is_asked_here_and_headless_denied() {
        let p = Policy { shell: Shell::Allowed, ..policy() };
        let shell = Request::Tool { alias: "app", tool: Tool::Shell };
        assert_eq!(p.decide(&shell, MAIN, HERE), Decision::AskLocal);
        assert_eq!(p.decide(&shell, MAIN, Host { sandbox: true, ..HERE }), Decision::AskMain);
        let headless = Host { local_ui: false, ..HERE };
        assert_eq!(p.decide(&shell, MAIN, headless), Decision::Deny(Why::NobodyHere));
        let off = Policy { shell: Shell::Off, ..policy() };
        assert_eq!(off.decide(&shell, MAIN, HERE), Decision::Deny(Why::ShellOff));
    }

    #[test]
    fn files_follow_the_folder_and_apps_the_list_and_the_lock() {
        let p = Policy { apps: vec!["com.apple.TextEdit".into()], ..policy() };
        let tool = |alias, tool| Request::Tool { alias, tool };
        assert_eq!(p.decide(&tool("app", Tool::Files), MAIN, HERE), Decision::AskMain);
        assert_eq!(p.decide(&tool("docs", Tool::Files), MAIN, HERE), Decision::Deny(Why::ReadOnly));
        assert_eq!(p.decide(&tool("gone", Tool::Other), MAIN, HERE), Decision::Deny(Why::Alias));
        let edit = tool("app", Tool::App("com.apple.TextEdit"));
        assert_eq!(p.decide(&edit, MAIN, HERE), Decision::AskMain);
        assert_eq!(p.decide(&edit, MAIN, Host { locked: true, ..HERE }), Decision::Deny(Why::Locked));
        assert_eq!(p.decide(&tool("app", Tool::App("com.x")), MAIN, HERE), Decision::Deny(Why::App));
    }

    #[test]
    fn the_editor_refuses_what_is_never_allowed_or_malformed() {
        let mut p = policy();
        let bad = |f: fn(&mut Policy)| {
            let mut new = policy();
            f(&mut new);
            new
        };
        let cases: [fn(&mut Policy); 7] = [
            |p| p.apps.push("com.1password.1password".into()),
            |p| p.apps.push("com.apple.systempreferences".into()),
            |p| p.folders[1].alias = "app".into(),
            |p| p.folders[1].alias = "../x".into(),
            |p| p.folders[1].path = "/code/../etc".into(),
            |p| p.folders[1].path = "code".into(),
            |p| p.offline_limit = 0,
        ];
        for case in cases {
            assert!(matches!(p.change(bad(case), Origin::Local, HERE), Err(Why::Invalid(_))));
        }
        assert_eq!(p.rev, 0);
    }

    #[test]
    fn its_lines_say_what_it_allows() {
        let lines = policy().lines();
        assert_eq!(lines[0], "folder app: /code/app (read and write)");
        assert_eq!(lines[2], "shell: each command asked here");
        assert_eq!(Policy::default().lines()[0], "no folders");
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
                        new.network = r.coin();
                        new.folders.iter_mut().for_each(|f| f.bypass = r.coin());
                        let res = p.change(new, origin, host);
                        assert!(origin == Origin::Local || res == Err(Why::FromMain), "seed {seed} step {step}");
                        assert_eq!(p.rev, before.rev + u64::from(res.is_ok()), "seed {seed} step {step}");
                        assert!(res.is_ok() || p == before, "seed {seed} step {step}");
                        continue;
                    }
                    1 => {
                        let start =
                            Request::Start { alias, bypass: r.coin(), policy_rev: p.rev - r.below(2).min(p.rev) };
                        let d = p.decide(&start, origin, host);
                        if let Request::Start { bypass: true, .. } = start {
                            assert!(host.sandbox || d != Decision::Allow, "seed {seed} step {step}");
                        }
                        d
                    }
                    _ => {
                        let tool =
                            [Tool::Files, Tool::Shell, Tool::Network, Tool::App("a"), Tool::Other][r.below(5) as usize];
                        let d = p.decide(&Request::Tool { alias, tool }, origin, host);
                        if tool == Tool::Shell && !host.sandbox {
                            assert_ne!(d, Decision::AskMain, "seed {seed} step {step}");
                        }
                        assert_ne!(d, Decision::Allow, "a tool is never allowed unasked: seed {seed} step {step}");
                        d
                    }
                };
                assert!(host.local_ui || decision != Decision::AskLocal, "seed {seed} step {step}");
                assert_eq!(p, before);
            }
        }
    }
}
