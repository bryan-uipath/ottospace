//! Machines a provider of the user's makes (`workers` flag; `docs/ai/remote-workers/plan.md` §9): listed by
//! a command their settings name (`workers.providers`), one of them set up as a worker over the SSH
//! command beside it, on the user's word. Pure: the shell runs both and says what came of it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::capture::plain;
use crate::settings::Provider;
use crate::workers::{Os, State, Worker};

/// The most machines listed, and the longest name or status kept of one.
const MOST: usize = 64;
const LONGEST: usize = 64;

/// Which machine: its provider's key in the settings, and the provider's id for it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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
    /// Agents there may do anything its account can, unasked; `false`: they ask again.
    Access(HostId, bool),
    /// The worker's pairing is forgotten; the machine stays. Asked while Machines shows, never later.
    Remove(crate::workers::WorkerId),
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
    Claude,
    /// That machine's `gh`: its private repositories' clones, and what a task there does with it.
    GitHub,
}

impl Login {
    pub fn title(self) -> &'static str {
        match self {
            Login::Claude => "Sign in to Claude",
            Login::GitHub => "Sign in to GitHub",
        }
    }
}

/// A machine's `gh`, as it says without asking GitHub: a token revoked there still counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gh {
    In,
    Out,
    Absent,
}

/// What is signed in on a machine: the last ask, and the last answers (`None`: none yet).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SignedIn {
    pub ask: u64,
    pub claude: Option<bool>,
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
    pub signing: Option<(crate::model::PaneId, HostId)>,
    /// The one a repository is being cloned on.
    pub cloning: Option<HostId>,
    /// What the user asked for there: the first is being cloned, the rest wait. Empty with none.
    pub clones: Vec<crate::clone::Remote>,
    /// The machine last asked to clone, and each that failed there, a line each: until the next is asked
    /// for with none on its way, or that machine is changed.
    pub unclonable: Option<(HostId, String)>,
    /// The one whose access is being changed.
    pub granting: Option<HostId>,
    /// The one last tried, and what failed of it.
    pub failed: Option<(HostId, String)>,
}

impl Hosts {
    /// Whether machine `id`'s row shows a question: Connect, Delete or its access.
    pub(crate) fn asks_of(&self, id: &HostId) -> bool {
        matches!(&self.asked, Some(Ask::Connect(of) | Ask::Delete(of) | Ask::Access(of, _)) if of == id)
    }

    /// Every machine listed, provider by provider: a row's number is its place here.
    pub fn all(&self) -> impl Iterator<Item = &Host> {
        self.of.values().flat_map(|l| l.list.iter().flatten())
    }

    pub fn find(&self, id: &HostId) -> Option<&Host> {
        self.all().find(|h| h.id == *id)
    }

    /// The settings read again: what a provider gone or changed had listed goes.
    /// `set_up`: the workers' machines, known though not listed.
    pub fn retain(&mut self, was: &BTreeMap<String, Provider>, now: &BTreeMap<String, Provider>, set_up: &[HostId]) {
        self.of.retain(|key, _| now.contains_key(key) && was.get(key) == now.get(key));
        let same = |id: &&HostId| now.contains_key(&id.provider) && was.get(&id.provider) == now.get(&id.provider);
        let set_up: Vec<HostId> = set_up.iter().filter(same).cloned().collect();
        self.prune(&set_up);
        self.failed = self.failed.take().filter(|(id, _)| self.find(id).is_some() || set_up.contains(id));
        // Set up by commands that reach another machine now: given up.
        let ssh = |of: &BTreeMap<String, Provider>, id: &HostId| of.get(&id.provider).map(|p| p.ssh.clone());
        self.connecting = self.connecting.take().filter(|(id, _)| ssh(was, id) == ssh(now, id));
        self.signed.retain(|id, _| ssh(was, id) == ssh(now, id));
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
    }

    /// A confirm of what is listed no more goes, but for a machine `set_up`.
    pub fn prune(&mut self, set_up: &[HostId]) {
        self.asked = self.asked.take().filter(|ask| match ask {
            Ask::Connect(id) | Ask::Delete(id) | Ask::Access(id, _) => self.find(id).is_some() || set_up.contains(id),
            Ask::Create(provider) => self.of.contains_key(provider),
            // Its worker is the model's to look for (`remove_worker`).
            Ask::Remove(_) => true,
        });
    }
}

/// Why `host` cannot be set up now; `None`: it can. `worker`: the one it is already.
pub fn unfit(host: &Host, worker: Option<&Worker>, now: u64) -> Option<&'static str> {
    if host.os != Os::Linux {
        return Some("Linux machines only for now");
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
        assert_eq!(unfit(&hosts[1], None, 0), Some("Linux machines only for now"));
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
        hosts.retain(&map(&[("kept", &a), ("changed", &a), ("gone", &a)]), &map(&[("kept", &a), ("changed", &b)]), &[]);
        assert!(hosts.of.keys().eq(["kept"]) && hosts.asked.is_none(), "{hosts:?}");
    }
}
