//! Machines a provider of the user's makes (`workers` flag; `docs/ai/remote-workers/plan.md` §9): listed by
//! a command their settings name (`workers.providers`), one of them set up as a worker over the SSH
//! command beside it, on the user's word. Pure: the shell runs both and says what came of it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::capture::plain;
use crate::runner::RunnerId;
use crate::settings::Provider;
use crate::workers::{Access, Os, State, Worker};

/// The most machines listed, and the longest name or status kept of one.
const MOST: usize = 64;
const LONGEST: usize = 64;
/// A desktop is typed and clicked in: no agent's.
pub const USERS_DESKTOP: &str = "only the user opens a machine's desktop";

/// Which machine: its provider's key in the settings, and the provider's id for it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HostId {
    pub provider: String,
    /// Checked (`is_id`): the one word of a listing ever in an argv.
    pub id: String,
}

/// A machine, as its provider lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    pub id: HostId,
    pub name: String,
    pub os: Os,
    /// Its status is the provider's `ready`: SSH reaches it.
    pub ready: bool,
    /// Its state in its provider's word, lower case: `running`, `terminated`.
    pub status: String,
}

/// What a confirm asks: the user's own act, once they say yes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Set it up as a worker.
    Connect(HostId),
    /// The provider named makes one.
    Create(String),
    /// The machine goes for good, and its worker here.
    Delete(HostId),
    /// What a runner there may do unasked from now on. Asked where it gives all, or takes back (`Worker::level_asks`).
    Access(HostId, RunnerId, Access),
    /// The user's editor opened on it: nothing to confirm, so never asked.
    Editor(HostId),
    /// The worker's pairing is forgotten; the machine stays. Asked while Machines shows, never later.
    Remove(crate::workers::WorkerId),
    /// A worktree a task got there goes, what is not committed in it with it: its folder's alias and name.
    Tree(crate::workers::WorkerId, String, String),
}

/// Setting one up, step by step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Checking,
    Installing,
    Pairing,
    Starting,
}

impl Stage {
    pub fn words(self) -> &'static str {
        match self {
            Stage::Checking => "Checking it over SSH…",
            Stage::Installing => "Installing the worker…",
            Stage::Pairing => "Pairing, and sharing its repositories…",
            Stage::Starting => "Starting the worker…",
        }
    }
}

/// The shell's word on the one being set up.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    At(Stage),
    /// Both pins written: its worker joins the list, or takes its old place.
    Joined {
        worker: Worker,
    },
    Failed {
        why: String,
    },
}

/// One provider's listing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    /// `None`: never listed; the user asks (`Action::HostsRead`).
    pub list: Option<Vec<Host>>,
    pub reading: bool,
    /// The one being read is of before a machine was made or deleted: read once more after it.
    pub again: bool,
    /// Why the last listing failed.
    pub why: Option<String>,
}

/// What the user signs in to on a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    /// A runner's own sign-in for that machine's worker.
    Runner(RunnerId),
    /// That machine's `gh`: its private repositories' clones, and what a task there does with it.
    GitHub,
}

impl Login {
    pub fn name(self) -> &'static str {
        match self {
            // The account, not its program: `Claude Code`.
            Login::Runner(RunnerId::Claude) => "Claude",
            Login::Runner(runner) => runner.spec().display,
            Login::GitHub => "GitHub",
        }
    }

    pub fn title(self) -> String {
        format!("Sign in to {}", self.name())
    }
}

/// What the user does with a machine's variables: what every task there gets in its environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VarsDo {
    /// Opens them: their names are read.
    List,
    /// `.env` text from the clipboard, or a file the user picks: set there. The shell's to read, in no state.
    Paste,
    Import,
    Remove(String),
}

/// A machine's variables, open under its row: names alone, never a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vars {
    pub host: HostId,
    /// The last ask: an older one's answer is not taken.
    pub ask: u64,
    /// `None`: not read yet.
    pub names: Option<Vec<String>>,
    pub busy: bool,
    /// The user picks a file.
    pub picks: bool,
    pub why: Option<String>,
}

/// A machine's `gh`, as it says without asking GitHub: a token revoked there still counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gh {
    In,
    Out,
    Absent,
}

/// Where GitHub takes a sign-in's code.
pub const DEVICE_PAGE: &str = "https://github.com/login/device";

/// A sign-in under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signing {
    pub pane: crate::model::PaneId,
    pub host: HostId,
    pub login: Login,
    /// GitHub's one-time code, once its terminal says it. In no state a client reads.
    pub code: Option<String>,
    /// It ended with no sign-in: its terminal shows why.
    pub failed: bool,
}

/// Why a client neither closes nor moves a sign-in's terminal.
pub const SIGN_IN_USERS: &str = "this pane is a sign-in: the user's alone";
/// What a sign-in's terminal says as one fails, a line of its own.
pub const NOT_SIGNED_IN: &str = "Not signed in. Press return to close.";
/// As a terminal on a machine ends with an error: its SSH down, or its last command's.
pub const SHELL_ENDED: &str = "The terminal there ended. Press return to close.";

/// The one-time code `gh auth login` says in `text`, by its whole line, the first: no other text gives one,
/// as the user approves what it names.
pub fn device_code(text: &str) -> Option<String> {
    // The second: a `gh` set to copy it itself.
    let said = |l: &str| {
        let copied = || l.strip_prefix("! One-time code (")?.strip_suffix(") copied to clipboard");
        l.strip_prefix("! First copy your one-time code: ").or_else(copied).map(String::from)
    };
    text.lines().find_map(|l| said(l.trim_end())).filter(|code| is_code(code))
}

pub(crate) fn is_code(code: &str) -> bool {
    let half = |h: &str| h.len() == 4 && h.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    code.split_once('-').is_some_and(|(a, b)| half(a) && half(b))
}

/// What is signed in on a machine: the last ask, and the last answers (`None`: none yet).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignedIn {
    pub ask: u64,
    /// By runner; one not installed there, or that its worker cannot say of, is not in it.
    pub runners: BTreeMap<RunnerId, bool>,
    pub github: Option<Gh>,
}

/// The providers' machines as the Machines pane shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hosts {
    /// By provider; one never listed has none.
    pub of: BTreeMap<String, Listing>,
    /// The confirm on show.
    pub asked: Option<Ask>,
    pub connecting: Option<(HostId, Stage)>,
    /// The providers whose `create` runs. This and `deleting` outlive a change of the settings: the
    /// command goes on.
    pub making: BTreeSet<String>,
    /// Why a provider's last making failed, until the next, or its list is asked for.
    pub unmade: BTreeMap<String, String>,
    pub deleting: Option<HostId>,
    /// How that deletion's command ended: the list read now says whether the machine is gone.
    pub ended: Option<Result<(), String>>,
    /// What is signed in on one set up, by its last ask: an older one's answer is not taken.
    pub signed: BTreeMap<HostId, SignedIn>,
    /// How many asks so far.
    pub sign_asks: u64,
    /// The terminal the user signs in through, and where.
    pub signing: Option<Signing>,
    /// The open terminals on machines: kept over no restart, as a shell here is not theirs.
    pub shells: Vec<(crate::model::PaneId, HostId)>,
    /// The one a repository is being cloned on.
    pub cloning: Option<HostId>,
    /// What the user asked for there: the first is being cloned, the rest wait. Empty with none.
    pub clones: Vec<crate::clone::Remote>,
    /// What the one being cloned said last.
    pub clone_said: CloneSaid,
    /// The machine last asked to clone, and each that failed there, a line each: until the next is asked
    /// for with none on its way, or that machine is changed.
    pub unclonable: Option<(HostId, String)>,
    /// The machine last cloned on and what landed there, by name: as long as `unclonable`.
    pub cloned: Option<(HostId, Vec<String>)>,
    /// The one whose access is being changed.
    pub granting: Option<HostId>,
    /// The one the user's editor is being opened on.
    pub opening: Option<HostId>,
    /// The variables on show, and how many asks of any so far.
    pub vars: Option<Vars>,
    pub var_asks: u64,
    /// The change on its way to each, by its ask: closed or not, no other starts there before its end, or an
    /// older value could land last.
    pub varying: BTreeMap<HostId, u64>,
    /// The one last tried, and what failed of it.
    pub failed: Option<(HostId, String)>,
}

/// A clone on a machine, as its worker tells it: each empty until said (an older worker says neither).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CloneSaid {
    /// What it ran: `gh repo clone octo/hello`.
    pub command: String,
    /// git's last line: `Receiving objects:  45% (9/20)`.
    pub line: String,
}

impl Hosts {
    /// Whether machine `id`'s row shows a question: Connect, Delete or its access.
    pub(crate) fn asks_of(&self, id: &HostId) -> bool {
        matches!(&self.asked, Some(Ask::Connect(of) | Ask::Delete(of) | Ask::Access(of, ..)) if of == id)
    }

    /// Every machine listed, provider by provider.
    pub fn all(&self) -> impl Iterator<Item = &Host> {
        self.of.values().flat_map(|l| l.list.iter().flatten())
    }

    pub fn find(&self, id: &HostId) -> Option<&Host> {
        self.all().find(|h| h.id == *id)
    }

    /// The settings read again: what a provider gone or changed had listed goes, and what its machines ask.
    pub fn retain(&mut self, was: &BTreeMap<String, Provider>, now: &BTreeMap<String, Provider>) {
        let same = |key: &String| now.contains_key(key) && was.get(key) == now.get(key);
        self.of.retain(|key, _| same(key));
        self.asked = self.asked.take().filter(|ask| match ask {
            Ask::Connect(id) | Ask::Delete(id) | Ask::Access(id, ..) | Ask::Editor(id) => same(&id.provider),
            Ask::Create(provider) => same(provider),
            // Its worker is the model's to look for (`remove_worker`).
            Ask::Remove(_) | Ask::Tree(..) => true,
        });
        self.failed = self.failed.take().filter(|(id, _)| same(&id.provider));
        // Set up by commands that reach another machine now: given up.
        let ssh = |of: &BTreeMap<String, Provider>, id: &HostId| of.get(&id.provider).map(|p| p.ssh.clone());
        self.connecting = self.connecting.take().filter(|(id, _)| ssh(was, id) == ssh(now, id));
        self.signed.retain(|id, _| ssh(was, id) == ssh(now, id));
        self.cloned = self.cloned.take().filter(|(id, _)| ssh(was, id) == ssh(now, id));
        self.vars = self.vars.take().filter(|v| ssh(was, &v.host) == ssh(now, &v.host));
        // The one on its way ends as it began; none waiting is sent to another machine.
        if self.cloning.as_ref().is_some_and(|id| ssh(was, id) != ssh(now, id)) {
            self.drop_waiting("its provider's settings changed");
        }
        // Its command ended, and no list is coming to say it is gone.
        if self.ended.is_some() && self.deleting.as_ref().is_some_and(|id| !self.of.contains_key(&id.provider)) {
            (self.deleting, self.ended) = (None, None);
        }
    }

    /// The clones waiting are not made: `why`, on the machine's row.
    pub(crate) fn drop_waiting(&mut self, why: &str) {
        let waiting: Vec<_> = self.clones.drain(1.min(self.clones.len())..).map(|r| r.name).collect();
        if let (Some(host), false) = (self.cloning.clone(), waiting.is_empty()) {
            self.not_cloned(host, &waiting.join(", "), why);
        }
    }

    pub(crate) fn not_cloned(&mut self, host: HostId, what: &str, why: &str) {
        let line = format!("{what} not cloned: {why}");
        match &mut self.unclonable {
            Some((at, said)) if *at == host => *said += &format!("\n{line}"),
            said => *said = Some((host, line)),
        }
    }

    /// `host` is changed: what failed of it before is said no more.
    pub(crate) fn begin(&mut self, host: &HostId) {
        self.failed = None;
        self.unclonable = self.unclonable.take().filter(|(at, _)| at != host);
        self.cloned = self.cloned.take().filter(|(at, _)| at != host);
    }
}

/// Why `host` cannot be set up now; `None`: it can. `worker`: the one it is already.
pub fn unfit(host: &Host, worker: Option<&Worker>, now: u64) -> Option<&'static str> {
    if host.os == Os::Mac {
        return Some("a Mac is paired by its code, under Workers");
    }
    if !host.ready {
        return Some("not running");
    }
    // Its worker is started again: a task there would end.
    worker.is_some_and(|w| w.state(now) == State::Busy).then_some("a task runs there")
}

/// An id that is one plain word, never an option.
fn is_id(id: &str) -> bool {
    (1..=LONGEST).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// What `provider`'s `list` printed: an array of objects, or an object with one under `items`. A
/// machine with no plain id, name, status or system is left out; every one of them, and it says why.
pub fn parse(key: &str, provider: &Provider, json: &str) -> Result<Vec<Host>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| "its list is not JSON".to_string())?;
    let items = provider.items.as_ref().map_or(&v, |items| &v[items.as_str()]);
    let items = items.as_array().ok_or_else(|| match &provider.items {
        Some(items) => format!("its list has no array {items:?} (`items`)"),
        None => "its list is no array: name the key it is under (`items`)".to_string(),
    })?;
    let fields = &provider.fields;
    let host = |a: &serde_json::Value| {
        let text = |key: &str| {
            let said = a[key].as_str().map(|t| plain(t, LONGEST)).filter(|t| !t.is_empty());
            said.ok_or_else(|| format!("its machines have no text {key:?} (`fields`)"))
        };
        let status = text(&fields.status)?.to_lowercase();
        let os = match text(&fields.os)?.to_lowercase().as_str() {
            "linux" => Os::Linux,
            "windows" => Os::Windows,
            "macos" => Os::Mac,
            os => return Err(format!("{os:?} is no system it can be: linux, windows or macos")),
        };
        let id = &a[fields.id.as_str()];
        let id = id.as_u64().map(|n| n.to_string()).or_else(|| id.as_str().map(String::from));
        let id = id
            .filter(|id| is_id(id))
            .ok_or_else(|| format!("its machines have no plain {:?} (`fields`)", fields.id))?;
        let ready = status == provider.ready.to_lowercase();
        Ok(Host { id: HostId { provider: key.into(), id }, name: text(&fields.name)?, os, ready, status })
    };
    let (read, wrong): (Vec<_>, Vec<_>) = items.iter().map(host).partition(Result::is_ok);
    match wrong.into_iter().find_map(Result::err) {
        Some(why) if read.is_empty() => Err(why),
        _ => Ok(read.into_iter().flatten().take(MOST).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(json: &str) -> Provider {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn the_machines_are_read_and_no_id_is_an_option() {
        let vms = provider(r#"{"list": ["vms"], "items": "vms", "ssh": []}"#);
        let json = r#"{"vms": [
            {"id": "ce22-1", "name": "atlas", "status": "Running", "os": "linux", "cores": 4},
            {"id": "ce22-2", "name": "old\u001b[1m", "status": "Terminated", "os": "Windows"},
            {"id": "-oProxyCommand=x", "name": "bad", "status": "Running", "os": "linux"},
            {"id": "a b", "name": "bad", "status": "Running", "os": "linux"},
            {"id": "ce22-3", "status": "Running", "os": "linux"}
        ]}"#;
        let hosts = parse("lab", &vms, json).unwrap();
        assert_eq!(hosts.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["atlas", "old[1m"]);
        assert_eq!(hosts[0].id, HostId { provider: "lab".into(), id: "ce22-1".into() });
        assert_eq!((hosts[0].ready, hosts[0].os, unfit(&hosts[0], None, 0)), (true, Os::Linux, None));
        let is = |os, ready| unfit(&Host { os, ready, ..hosts[1].clone() }, None, 0);
        assert_eq!((is(Os::Windows, true), is(Os::Windows, false)), (None, Some("not running")));
        assert!(is(Os::Mac, true).is_some_and(|why| why.contains("under Workers")));
        assert_eq!(unfit(&Host { ready: false, ..hosts[0].clone() }, None, 0), Some("not running"));
        assert!(parse("lab", &vms, "Sign in first").is_err());
        assert!(parse("lab", &vms, "{}").is_err_and(|why| why.contains("\"vms\"")));
    }

    #[test]
    fn a_provider_names_its_own_fields_and_ready_word() {
        let own = r#"{"list": ["x"], "ssh": [], "ready": "UP",
            "fields": {"id": "key", "name": "label", "status": "state", "os": "platform"}}"#;
        let json = r#"[{"key": "i-0a.b_c", "label": "birch", "state": "up", "platform": "linux"}]"#;
        let hosts = parse("own", &provider(own), json).unwrap();
        assert_eq!((hosts[0].id.id.as_str(), hosts[0].name.as_str(), hosts[0].ready), ("i-0a.b_c", "birch", true));
        // Read by the wrong names, they are not "none".
        let numbered = json.replace("\"i-0a.b_c\"", "12345");
        assert_eq!(parse("own", &provider(own), &numbered).unwrap()[0].id.id, "12345");
        let wrong = |json: &str| parse("own", &provider(own), json).unwrap_err();
        assert!(wrong(&json.replace("platform", "os")).contains("\"platform\""));
        assert!(wrong(&json.replace("linux", "ubuntu")).contains("\"ubuntu\""));
        assert_eq!(parse("own", &provider(own), "[]"), Ok(Vec::new()));
        assert!(parse("own", &provider(own), r#"{"items": []}"#).is_err_and(|why| why.contains("`items`")));
    }

    #[test]
    fn a_sign_ins_code_is_read_from_what_gh_says() {
        let said = "! First copy your one-time code: 1A2B-3C4D\nOpen this URL to continue in your web browser: x\n";
        assert_eq!(device_code(said).as_deref(), Some("1A2B-3C4D"));
        let later = format!("{said}! First copy your one-time code: 9Z9Z-9Z9Z");
        assert_eq!(device_code(&later).as_deref(), Some("1A2B-3C4D"), "the first");
        let line = "! First copy your one-time code: ";
        for none in ["", "1A2B-3C4", "1a2b-3c4d", "1A2B-3C4D x"].map(|code| format!("{line}{code}")) {
            assert_eq!(device_code(&none), None, "{none}");
        }
        assert_eq!(device_code(&format!("$ echo '{line}1A2B-3C4D")), None);
        assert_eq!(device_code("! One-time code (1A2B-3C4D) copied to clipboard \n").as_deref(), Some("1A2B-3C4D"));
    }

    #[test]
    fn a_provider_changed_or_gone_loses_its_listing() {
        let (a, b) = (provider(r#"{"list": ["a"], "ssh": []}"#), provider(r#"{"list": ["b"], "ssh": []}"#));
        let map = |all: &[(&str, &Provider)]| -> BTreeMap<String, Provider> {
            all.iter().map(|(k, p)| (k.to_string(), (*p).clone())).collect()
        };
        let mut hosts = Hosts::default();
        for key in ["kept", "changed", "gone"] {
            hosts.of.insert(key.into(), Listing::default());
        }
        hosts.asked = Some(Ask::Create("gone".into()));
        hosts.retain(&map(&[("kept", &a), ("changed", &a), ("gone", &a)]), &map(&[("kept", &a), ("changed", &b)]));
        assert!(hosts.of.keys().eq(["kept"]) && hosts.asked.is_none(), "{hosts:?}");
    }
}
