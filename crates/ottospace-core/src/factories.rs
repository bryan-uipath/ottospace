//! Factories: files that connect routines, agents, queues and gates into a graph of work
//! (`docs/ai/factories.md`). What a file says, what is wrong with it, and the section's list.
//! Nothing here starts anything.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

use std::collections::BTreeMap;

use crate::PaneId;
use crate::agents::Agent as Runs;
use crate::factory_city::Canvas;
use crate::runner::RunnerId;
use crate::skills::clean;

/// The most factory files read of a folder, and the most stations one has: a folder and a file are input.
pub const MAX_FACTORIES: usize = 50;
pub const MAX_STATIONS: usize = 30;
/// The most problems one file says.
const MAX_PROBLEMS: usize = 20;
/// Where a repository keeps its own, inside it.
pub const IN_REPO: &str = ".ottospace/factories";

/// One factory file, as read. With a problem it is broken: listed, never more.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Factory {
    /// Its full path.
    pub file: String,
    pub name: String,
    /// The repository its agents work in.
    pub repo: Option<String>,
    /// Its text's SHA-256, hex.
    pub hash: String,
    /// It is a file of that repository's own `IN_REPO`, not the user's.
    pub own: bool,
    pub limits: Limits,
    /// In the file's order.
    pub stations: Vec<Station>,
    pub problems: Vec<String>,
    /// Problems past `MAX_PROBLEMS`, counted alone.
    pub more: usize,
}

/// None: not limited by the file.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub runs_at_once: Option<u32>,
    pub runs_per_day: Option<u32>,
    pub open_items: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Station {
    pub id: String,
    pub kind: Kind,
    /// Where an item goes next: `to:`, or each answer of `on:`.
    pub to: Vec<(Option<Answer>, String)>,
    /// What to do here (`prompt:`), beside what its agent's or routine's own file says.
    pub prompt: Option<String>,
    /// The fields of what it must hand on (`output:`, a JSON Schema). Empty: none asked.
    pub output: Vec<String>,
    /// Its first and last line in the file, from 1. None: not written a line each.
    pub lines: Option<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A routine whose findings become items.
    Routine { name: String, external: bool },
    /// Items wait here, the most urgent first. `auto`: they leave without the user.
    Queue { auto: bool },
    /// An agent works on an item.
    Agent(Agent),
    /// The lander's, through `ready-to-land`.
    Gate { auto: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    /// The saved agent. None: `model` and the station's prompt are all of it.
    pub name: Option<String>,
    /// What runs it here (`model:`), in place of the saved agent's own.
    pub model: Option<Runs>,
    /// `access: read`: it changes nothing.
    pub read: bool,
    pub worktree: Worktree,
    /// The paired machine it runs on (`machine:`). None: this Mac.
    pub machine: Option<String>,
    /// It is started with no permission prompts.
    pub unasked: bool,
    pub timeout_ms: Option<u64>,
    pub attempts: Option<u32>,
    /// How often an item may come back through it; then it goes to the user.
    pub rounds: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Worktree {
    New,
    /// The one this station made.
    Of(String),
}

/// What a station does with work: its city draws one kind of building for each (`factory_city`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Work starts here.
    Produce,
    /// Work waits here.
    Queue,
    /// It works on it, e.g. a fix, or lands it.
    Act,
    /// It looks at it and changes nothing, or says approve or changes, e.g. a review.
    Inspect,
}

/// A reviewer's answers that have a way out. The third, `escalate`, always goes to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Approve,
    Changes,
}

impl Answer {
    pub fn name(self) -> &'static str {
        match self {
            Answer::Approve => "approve",
            Answer::Changes => "changes",
        }
    }
}

/// What a reviewer says of the commit it read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Approve,
    Changes,
    /// The user's to decide: it stays there.
    Escalate,
}

impl Decision {
    pub fn named(word: &str) -> Option<Decision> {
        match word {
            "approve" => Some(Decision::Approve),
            "changes" => Some(Decision::Changes),
            "escalate" => Some(Decision::Escalate),
            _ => None,
        }
    }
}

/// What a factory may name: the routines (each with its repository, none: global) and saved agents there are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub routines: Vec<(Option<String>, String)>,
    pub agents: Vec<(String, Option<RunnerId>)>,
    /// The machines paired with this Mac.
    pub machines: Vec<String>,
}

impl Station {
    /// It says approve, changes or escalate.
    pub fn decides(&self) -> bool {
        self.to.iter().any(|(answer, _)| answer.is_some())
    }

    /// Where its done work goes. None: through, or, `Escalate`, nowhere.
    pub fn next(&self, decision: Option<Decision>) -> Option<&String> {
        let answer = match decision {
            None => None,
            Some(Decision::Approve) => Some(Answer::Approve),
            Some(Decision::Changes) => Some(Answer::Changes),
            Some(Decision::Escalate) => return None,
        };
        self.to.iter().find(|(on, _)| *on == answer).map(|(_, to)| to)
    }

    pub fn role(&self) -> Role {
        match &self.kind {
            Kind::Routine { .. } => Role::Produce,
            Kind::Queue { .. } => Role::Queue,
            Kind::Agent(agent) if agent.read || self.decides() => Role::Inspect,
            Kind::Agent(_) | Kind::Gate { .. } => Role::Act,
        }
    }

    /// What it is, on one line: `agent fixer · new worktree · unasked`.
    pub fn said(&self) -> String {
        let release = |auto: bool| if auto { "releases by itself" } else { "you release" };
        match &self.kind {
            Kind::Routine { name, external } => {
                format!("routine {name}{}", if *external { " · external" } else { "" })
            }
            Kind::Queue { auto } => format!("queue · {}", release(*auto)),
            Kind::Gate { auto } => format!("ready-to-land · {}", release(*auto)),
            Kind::Agent(agent) => {
                let mut said: Vec<String> = agent.name.iter().map(|name| format!("agent {name}")).collect();
                said.extend(agent.model.as_ref().map(Runs::said));
                said.push(match &agent.worktree {
                    Worktree::New => "new worktree".into(),
                    Worktree::Of(station) => format!("{station}'s worktree"),
                });
                said.extend(agent.machine.as_ref().map(|machine| format!("on {machine}")));
                said.extend(agent.read.then(|| "reads only".into()));
                said.extend(agent.unasked.then(|| "unasked".into()));
                said.join(" · ")
            }
        }
    }

    /// Where an item goes, on one line: `approve → land, changes → fix`. None: it ends here.
    pub fn leads(&self) -> Option<String> {
        let way = |(answer, to): &(Option<Answer>, String)| match answer {
            Some(answer) => format!("{} → {to}", answer.name()),
            None => format!("→ {to}"),
        };
        (!self.to.is_empty()).then(|| self.to.iter().map(way).collect::<Vec<_>>().join(", "))
    }

    /// The machine its agent runs on. None: this Mac.
    pub fn machine(&self) -> Option<&str> {
        self.agent()?.machine.as_deref()
    }

    pub fn agent(&self) -> Option<&Agent> {
        match &self.kind {
            Kind::Agent(agent) => Some(agent),
            _ => None,
        }
    }
}

impl Factory {
    /// The ways work goes by itself: from a queue that releases, to each agent no queue is before: `fix → review`, and
    /// from a gate that does: `land → merged`.
    pub fn releases(&self) -> Vec<String> {
        // `starts`: only to an agent.
        let goes = |from: &Station| matches!(from.kind, Kind::Queue { auto: true } | Kind::Agent(_));
        let ways = self.stations.iter().flat_map(|from| from.to.iter().map(move |(_, to)| (from, to)));
        let ways = ways.filter(|(from, to)| goes(from) && self.station(to).is_some_and(|to| self.starts(to).is_ok()));
        let ways = ways.map(|(from, to)| format!("{} → {to}", from.id));
        let gates = self.stations.iter().filter(|station| matches!(station.kind, Kind::Gate { auto: true }));
        ways.chain(gates.map(|gate| format!("{} → merged", gate.id))).collect()
    }

    /// The queues that release by themselves.
    pub fn auto_queues(&self) -> impl Iterator<Item = &Station> {
        self.stations.iter().filter(|station| matches!(station.kind, Kind::Queue { auto: true }))
    }

    /// The agent that takes on what waits at `at`: the one after a queue, or itself. Else why none does, whatever the limits.
    pub fn way<'a>(&'a self, at: &'a Station) -> Result<&'a Station, String> {
        let to = match at.kind {
            Kind::Queue { .. } => {
                at.to.first().and_then(|(_, to)| self.station(to)).ok_or("its queue leads nowhere")?
            }
            _ => at,
        };
        self.starts(to).map(|()| to)
    }

    /// `Err`: why agent `to` never starts here.
    fn starts(&self, to: &Station) -> Result<(), String> {
        let Some(agent) = to.agent() else { return Err(format!("{} is no agent", to.id)) };
        if to.role() == Role::Inspect && !agent.read {
            return Err(format!("{}: only a reviewer with access: read starts", to.id));
        }
        if agent.read != matches!(agent.worktree, Worktree::Of(_)) {
            return Err(match agent.read {
                true => format!("{}: a reviewer needs another's worktree", to.id),
                false => format!("{}: only a reviewer works in another's worktree yet", to.id),
            });
        }
        match &agent.machine {
            Some(machine) => Err(format!("{} is on {machine}: only this Mac's start yet", to.id)),
            None => Ok(()),
        }
    }

    /// An agent that reads only works in `station`'s worktree, next or later: it reads the commit, so there must be one.
    pub fn reviewed(&self, station: &Station) -> bool {
        let reads = |agent: &Agent| agent.read && matches!(&agent.worktree, Worktree::Of(of) if *of == station.id);
        self.stations.iter().filter_map(Station::agent).any(reads)
    }

    /// The repository it is listed under: its own files' alone. None: the user's.
    pub fn group(&self) -> Option<&str> {
        self.repo.as_deref().filter(|_| self.own)
    }

    /// What is wrong with station `id`: a problem starts with its station, or each of a loop's.
    pub fn wrong_at<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a str> {
        let own = move |said: &'a String| said.split_once(": ").filter(|(of, _)| of.split(", ").any(|of| of == id));
        self.problems.iter().filter_map(own).map(|(_, said)| said)
    }

    pub fn station(&self, id: &str) -> Option<&Station> {
        self.stations.iter().find(|station| station.id == id)
    }

    /// The stations an item at `from` can get to, itself first. `past`: whether it goes on from a station.
    fn reached<'a>(&'a self, from: &'a Station, past: impl Fn(&Station) -> bool) -> Vec<&'a Station> {
        let mut seen = vec![from];
        let mut at = 0;
        while let Some(station) = seen.get(at).copied() {
            at += 1;
            if !past(station) {
                continue;
            }
            for next in station.to.iter().filter_map(|(_, to)| self.station(to)) {
                if !seen.iter().any(|n| n.id == next.id) {
                    seen.push(next);
                }
            }
        }
        seen
    }

    /// What is wrong with its graph and with what it names, in the file's order. The file's shape
    /// (keys, types) is its reader's to say.
    pub fn check(&self, known: &Known) -> Vec<String> {
        let mut wrong = Vec::new();
        if self.stations.is_empty() {
            wrong.push("stations: none".into());
        }
        if self.stations.len() > MAX_STATIONS {
            wrong.push(format!("stations: {}, at most {MAX_STATIONS}", self.stations.len()));
            return wrong;
        }
        for station in &self.stations {
            self.check_station(station, known, &mut wrong);
        }
        self.check_ways(&mut wrong);
        wrong
    }

    fn check_station(&self, station: &Station, known: &Known, wrong: &mut Vec<String>) {
        let id = &station.id;
        for (_, to) in &station.to {
            match self.station(to) {
                None => wrong.push(format!("{id}: no station {to:?}")),
                Some(Station { kind: Kind::Routine { .. }, .. }) => {
                    wrong.push(format!("{id}: {to} is a routine, items only leave it"))
                }
                Some(_) => {}
            }
        }
        match &station.kind {
            Kind::Routine { name, .. } => {
                // A repository's routine is for its factories alone. As paths: `/code/app/` is `/code/app`.
                let here = |repo: &String| self.repo.as_ref().is_some_and(|own| Path::new(own) == Path::new(repo));
                let there = |(repo, routine): &(Option<String>, String)| {
                    routine.to_lowercase() == name.to_lowercase() && repo.as_ref().is_none_or(here)
                };
                if !known.routines.iter().any(there) {
                    wrong.push(format!("{id}: no routine {name:?}"));
                }
            }
            Kind::Agent(agent) => {
                let own = agent.model.as_ref().and_then(|model| model.runner);
                let find = |name| known.agents.iter().find(|(known, _)| known.eq_ignore_ascii_case(name));
                let saved = agent.name.as_ref().map(|name| (name, find(name)));
                let runner = own.or(saved.and_then(|(_, found)| found?.1));
                match saved {
                    Some((name, None)) => wrong.push(format!("{id}: no saved agent {name:?}")),
                    Some((name, _)) if runner.is_none() => wrong.push(format!("{id}: agent {name} names no runner")),
                    _ => {}
                }
                // Codex's read-only sandbox is not one yet: the user's rules run past it.
                if agent.read && runner == Some(RunnerId::Codex) {
                    wrong.push(format!("{id}: access: read runs Claude Code only, this one is Codex"));
                }
                if agent.read && agent.unasked {
                    wrong.push(format!("{id}: access: read never asks, leave out unasked"));
                }
                // Never this Mac in its place.
                if let Some(machine) = &agent.machine
                    && !known.machines.iter().any(|known| known.eq_ignore_ascii_case(machine))
                {
                    wrong.push(format!("{id}: no machine {machine:?} is paired, see Machines"));
                }
                if let Worktree::Of(of) = &agent.worktree {
                    let on = |station: &Station| station.machine().map(str::to_lowercase);
                    match self.station(of).filter(|station| makes(station)) {
                        None => wrong.push(format!("{id}: worktree: {of:?} is no agent with worktree: new")),
                        Some(maker) if on(maker) != on(station) => {
                            let there = maker.machine().unwrap_or("this Mac");
                            wrong.push(format!("{id}: {of}'s worktree is on {there}: it must run there too"));
                        }
                        Some(_) => {}
                    }
                }
            }
            Kind::Queue { .. } | Kind::Gate { .. } => {}
        }
    }

    /// The whole graph's rules: every station reached, no endless loop, and nothing from outside to an
    /// agent that writes without the user.
    fn check_ways(&self, wrong: &mut Vec<String>) {
        // A queue is a start too: the user adds items to one by hand.
        let starts = self.stations.iter().filter(|n| matches!(n.kind, Kind::Routine { .. } | Kind::Queue { .. }));
        let reached: BTreeSet<&str> =
            starts.flat_map(|start| self.reached(start, |_| true)).map(|station| station.id.as_str()).collect();
        for station in self.stations.iter().filter(|station| !reached.contains(station.id.as_str())) {
            wrong.push(format!("{}: nothing leads to it", station.id));
        }
        self.check_worktrees(wrong);
        // A loop is ended by a station of it that counts its rounds.
        let counts = |station: &Station| station.agent().is_some_and(|agent| agent.rounds.is_some());
        let comes_back = |station: &&Station| {
            let mut next = station.to.iter().filter_map(|(_, to)| self.station(to));
            !counts(station) && next.any(|n| self.reached(n, |n| !counts(n)).iter().any(|n| n.id == station.id))
        };
        let looped: Vec<&str> = self.stations.iter().filter(comes_back).map(|station| station.id.as_str()).collect();
        if !looped.is_empty() {
            wrong.push(format!("{}: a loop with no rounds never ends", looped.join(", ")));
        }
        for source in self.stations.iter().filter(|n| matches!(n.kind, Kind::Routine { external: true, .. })) {
            // A queue that releases by itself keeps an outsider's words for the user (`factory_log::State::holds`).
            let queue = |station: &Station| matches!(station.kind, Kind::Queue { .. });
            let writes = |station: &Station| station.agent().is_some_and(|agent| !agent.read);
            // The first to write on each way: past it the fix is the same queue.
            let unasked = self.reached(source, |station| !queue(station) && !writes(station));
            for writes in unasked.iter().filter(|station| writes(station)) {
                let (from, to) = (&source.id, &writes.id);
                wrong.push(format!("{to}: items of {from} (external) need a queue before it"));
            }
        }
    }

    /// A worktree is made before it is worked in, on every way there: `todo → review → fix` with review
    /// in fix's is none. A queue another start leads to is a stop on the way, not a start of its own.
    fn check_worktrees(&self, wrong: &mut Vec<String>) {
        let start = |n: &&Station| matches!(n.kind, Kind::Routine { .. } | Kind::Queue { .. });
        let fed = |station: &Station| {
            let others = self.stations.iter().filter(start).filter(|other| other.id != station.id);
            others.into_iter().any(|other| self.reached(other, |_| true).iter().any(|n| n.id == station.id))
        };
        let starts: Vec<&Station> = self.stations.iter().filter(start).filter(|station| !fed(station)).collect();
        for station in &self.stations {
            let Some(Worktree::Of(of)) = station.agent().map(|agent| &agent.worktree) else { continue };
            let past = |start: &&Station| self.reached(start, |n| n.id != *of).iter().any(|n| n.id == station.id);
            // `of` that makes none is said already.
            if self.station(of).is_some_and(makes) && starts.iter().any(past) {
                wrong.push(format!("{}: an item can get to it before {of} makes its worktree", station.id));
            }
        }
    }
}

/// It is an agent with a worktree of its own.
fn makes(station: &Station) -> bool {
    station.agent().is_some_and(|agent| agent.worktree == Worktree::New)
}

/// The section's list.
#[derive(Debug, Default)]
pub struct Factories {
    /// The flag is on and there is a home.
    pub on: bool,
    /// The files were read since the flag went on.
    pub read: bool,
    /// Each repository's own, then the user's; by name.
    pub listed: Vec<Factory>,
    /// How each pane shows its factory's file, once the user moved or turned it.
    pub canvases: BTreeMap<PaneId, Canvas>,
    /// What each file's log replays to, or why it cannot be used. None: not read yet.
    pub logs: BTreeMap<String, Result<crate::factory_log::State, String>>,
    /// What each log that reads says, oldest first: what was so is less of it (`model::factory_past`).
    pub(crate) entries: BTreeMap<String, Vec<crate::factory_log::Entry>>,
    /// The packets' tasks filed this session, as filed.
    pub(crate) filed: Vec<crate::model::factory_run::Filed>,
    /// Since when each packet's agent has been at work with no wait for the user (`settle_factories`).
    pub(crate) at_work: BTreeMap<crate::tasks::TaskId, u64>,
    /// The last entry each file's log was asked for by itself, and when: one not written is not asked for at once again.
    pub(crate) asked: BTreeMap<String, (u64, u64)>,
    /// The last look at each packet's pull request, by file (`model::factory_land`).
    pub(crate) looks:
        BTreeMap<(String, u64), Result<crate::model::factory_land::Look, crate::model::factory_land::Unseen>>,
}

impl Factories {
    pub fn set(&mut self, on: bool, mut listed: Vec<Factory>) {
        // Its own name in its place, by file: a second one could not be told from the first. A file that says
        // no name (it may not have read) takes no other's.
        let mut seen = BTreeSet::new();
        for factory in &mut listed {
            factory.name = clean(&factory.name);
            if factory.name.is_empty() {
                let stem = Path::new(&factory.file).file_stem().unwrap_or_default();
                factory.name = clean(&stem.to_string_lossy());
            } else if !seen.insert((factory.group().map(str::to_string), factory.name.to_lowercase())) {
                factory.problems.insert(0, format!("name: {} is another file's too", factory.name));
            }
            factory.more = factory.problems.len().saturating_sub(MAX_PROBLEMS);
            factory.problems.truncate(MAX_PROBLEMS);
            factory.problems.iter_mut().for_each(|problem| *problem = clean(problem));
        }
        listed.sort_by_key(|f| {
            let group = f.group().map(crate::repos::by_name);
            (group.is_none(), group, f.name.to_lowercase(), f.file.clone())
        });
        // The first says the flag is on, before any file is read.
        (self.read, self.on, self.listed) = (on && self.on, on, listed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::ListRow;
    use crate::model::{Action, Model, Origin, Section};

    fn station(id: &str, kind: Kind, to: &[&str]) -> Station {
        Station {
            id: id.into(),
            kind,
            to: to.iter().map(|to| (None, to.to_string())).collect(),
            prompt: None,
            output: Vec::new(),
            lines: None,
        }
    }

    fn agent(name: &str) -> Agent {
        let worktree = Worktree::New;
        Agent {
            name: Some(name.into()),
            model: None,
            read: false,
            worktree,
            machine: None,
            unasked: true,
            timeout_ms: None,
            attempts: None,
            rounds: None,
        }
    }

    /// The first factory of the plan: a nightly run → backlog → fix ⇄ review → land.
    fn ottospace() -> Factory {
        let review = Agent {
            read: true,
            unasked: false,
            worktree: Worktree::Of("fix".into()),
            rounds: Some(2),
            ..agent("reviewer")
        };
        let answers = vec![(Some(Answer::Approve), "land".into()), (Some(Answer::Changes), "fix".into())];
        Factory {
            file: "/f/ottospace.yml".into(),
            name: "ottospace".into(),
            repo: Some("/code/app".into()),
            stations: vec![
                station("e2e", Kind::Routine { name: "nightly".into(), external: false }, &["backlog"]),
                station("backlog", Kind::Queue { auto: false }, &["fix"]),
                station("fix", Kind::Agent(agent("fixer")), &["review"]),
                Station { to: answers, ..station("review", Kind::Agent(review), &[]) },
                station("land", Kind::Gate { auto: false }, &[]),
            ],
            ..Factory::default()
        }
    }

    fn known() -> Known {
        Known {
            routines: vec![(None, "nightly".into()), (Some("/code/other".into()), "theirs".into())],
            agents: vec![
                ("fixer".into(), Some(RunnerId::Codex)),
                ("reviewer".into(), Some(RunnerId::Claude)),
                ("codex-reviewer".into(), Some(RunnerId::Codex)),
                ("lost".into(), None),
            ],
            machines: vec!["Atlas".into()],
        }
    }

    /// What `check` says of the plan's factory after `change`.
    fn wrong(change: impl FnOnce(&mut Factory)) -> Vec<String> {
        let mut factory = ottospace();
        change(&mut factory);
        factory.check(&known())
    }

    fn agent_of(factory: &mut Factory, at: usize) -> &mut Agent {
        match &mut factory.stations[at].kind {
            Kind::Agent(agent) => agent,
            _ => panic!("station {at} is no agent"),
        }
    }

    #[test]
    fn the_plans_factory_has_no_problem() {
        assert_eq!(wrong(|_| {}), [""; 0]);
    }

    #[test]
    fn a_station_has_one_role_an_agent_that_reads_or_answers_inspects() {
        let roles = |f: &Factory| f.stations.iter().map(Station::role).collect::<Vec<_>>();
        let mut factory = ottospace();
        assert_eq!(roles(&factory), [Role::Produce, Role::Queue, Role::Act, Role::Inspect, Role::Act]);
        agent_of(&mut factory, 3).read = false;
        assert_eq!(factory.stations[3].role(), Role::Inspect, "it answers");
        factory.stations[3].to.clear();
        assert_eq!(factory.stations[3].role(), Role::Act);
        agent_of(&mut factory, 3).read = true;
        assert_eq!(factory.stations[3].role(), Role::Inspect, "it reads only");
    }

    #[test]
    fn an_agent_may_run_on_a_paired_machine_where_its_worktree_is() {
        let on = |f: &mut Factory, at: usize, machine: &str| agent_of(f, at).machine = Some(machine.into());
        assert_eq!(wrong(|f| (on(f, 2, "atlas"), on(f, 3, "Atlas")).0), [""; 0], "any case");
        assert_eq!(wrong(|f| on(f, 2, "atlas")), ["review: fix's worktree is on atlas: it must run there too"]);
        assert_eq!(wrong(|f| on(f, 3, "atlas")), ["review: fix's worktree is on this Mac: it must run there too"]);
        let gone = wrong(|f| (on(f, 2, "gone"), on(f, 3, "gone")).0);
        assert_eq!(gone, ["fix", "review"].map(|id| format!("{id}: no machine \"gone\" is paired, see Machines")));
        let mut factory = ottospace();
        on(&mut factory, 2, "atlas");
        assert!(factory.stations[2].said().contains("on atlas"));
    }

    #[test]
    fn what_it_names_must_be_there() {
        assert_eq!(wrong(|f| f.stations[1].to[0].1 = "fxi".into())[0], r#"backlog: no station "fxi""#);
        let routine = |name: &str| Kind::Routine { name: name.into(), external: false };
        assert_eq!(wrong(|f| f.stations[0].kind = routine("gone")), [r#"e2e: no routine "gone""#]);
        assert_eq!(wrong(|f| f.stations[0].kind = routine("theirs")), [r#"e2e: no routine "theirs""#], "another's");
        let here = |f: &mut Factory| (f.stations[0].kind, f.repo) = (routine("Theirs"), Some("/code/other/".into()));
        assert_eq!(wrong(here), [""; 0], "its repository's, a slash at the end, any case");
        assert_eq!(wrong(|f| agent_of(f, 2).name = Some("gone".into())), [r#"fix: no saved agent "gone""#]);
        assert_eq!(wrong(|f| agent_of(f, 2).name = Some("lost".into())), ["fix: agent lost names no runner"]);
        assert_eq!(wrong(|f| f.stations.clear()), ["stations: none"]);
    }

    #[test]
    fn a_reader_is_claude_code_and_asks_nothing() {
        assert_eq!(
            wrong(|f| agent_of(f, 3).name = Some("codex-reviewer".into())),
            ["review: access: read runs Claude Code only, this one is Codex"]
        );
        // Its station's own model is what counts.
        let runs = |f: &mut Factory, name: Option<&str>, runner| {
            let agent = agent_of(f, 3);
            agent.name = name.map(str::to_string);
            agent.model = Some(Runs { runner: Some(runner), ..Runs::default() });
        };
        assert_eq!(wrong(|f| runs(f, Some("codex-reviewer"), RunnerId::Claude)), [""; 0]);
        assert_eq!(wrong(|f| runs(f, None, RunnerId::Claude)), [""; 0]);
        assert_eq!(wrong(|f| runs(f, None, RunnerId::Codex)).len(), 1);
        assert_eq!(wrong(|f| agent_of(f, 3).unasked = true), ["review: access: read never asks, leave out unasked"]);
    }

    #[test]
    fn a_worktree_is_one_an_agent_makes() {
        for of in ["backlog", "review", "gone"] {
            let said = format!("review: worktree: {of:?} is no agent with worktree: new");
            assert_eq!(wrong(|f| agent_of(f, 3).worktree = Worktree::Of(of.into())), [said]);
        }
    }

    #[test]
    fn a_worktree_is_made_before_it_is_worked_in() {
        let said = ["review: an item can get to it before fix makes its worktree"];
        let swapped = |f: &mut Factory| {
            f.stations[1].to[0].1 = "review".into();
            f.stations[3].to = vec![(None, "fix".into())];
            f.stations[2].to[0].1 = "land".into();
        };
        assert_eq!(wrong(swapped), said);
        let by_hand = |f: &mut Factory| f.stations.push(station("again", Kind::Queue { auto: false }, &["review"]));
        assert_eq!(wrong(by_hand), said, "a queue straight to it");
        let between = |f: &mut Factory| {
            f.stations[2].to[0].1 = "wait".into();
            f.stations.push(station("wait", Kind::Queue { auto: true }, &["review"]));
        };
        assert_eq!(wrong(between), [""; 0], "a queue on the way");
    }

    #[test]
    fn every_station_is_reached_and_none_leads_into_a_routine() {
        assert_eq!(wrong(|f| f.stations[3].to.remove(0).1.clear()), ["land: nothing leads to it"]);
        assert_eq!(
            wrong(|f| f.stations[2].to[0].1 = "e2e".into()),
            [
                "fix: e2e is a routine, items only leave it",
                "review: nothing leads to it",
                "land: nothing leads to it",
                "e2e, backlog, fix: a loop with no rounds never ends"
            ]
        );
        // With no routine the user fills the queue by hand.
        assert_eq!(wrong(|f| drop(f.stations.remove(0))), [""; 0]);
    }

    #[test]
    fn a_loop_counts_its_rounds() {
        assert_eq!(
            wrong(|f| agent_of(f, 3).rounds = None),
            ["fix, review: a loop with no rounds never ends"],
            "not the stations before it"
        );
        let problems = vec!["fix, review: a loop".into(), "fix: no agent".into(), "name: missing".into()];
        let f = Factory { problems, ..Factory::default() };
        assert_eq!(f.wrong_at("fix").collect::<Vec<_>>(), ["a loop", "no agent"]);
        assert_eq!(f.wrong_at("review").count(), 1);
        assert_eq!(wrong(|f| f.stations[1].to[0].1 = "backlog".into())[0], "fix: nothing leads to it");
        let own = wrong(|f| f.stations[1].to.push((None, "backlog".into())));
        assert_eq!(own, ["backlog: a loop with no rounds never ends"], "itself");
    }

    #[test]
    fn what_comes_from_outside_waits_for_the_user_before_it_can_write() {
        let external = Kind::Routine { name: "nightly".into(), external: true };
        assert_eq!(wrong(|f| f.stations[0].kind = external.clone()), [""; 0], "backlog asks");
        let said = ["fix: items of e2e (external) need a queue before it"];
        let auto = |f: &mut Factory| {
            f.stations[0].kind = external.clone();
            f.stations[1].kind = Kind::Queue { auto: true };
        };
        assert_eq!(wrong(auto), [""; 0], "it keeps them for the user");
        let past = |f: &mut Factory| {
            f.stations[0].kind = external.clone();
            f.stations[0].to[0].1 = "fix".into();
        };
        assert_eq!(wrong(past), said, "past the queue");
        let two = |f: &mut Factory| {
            past(f);
            f.stations[0].to.push((None, "other".into()));
            f.stations.push(station("other", Kind::Agent(agent("fixer")), &["land"]));
        };
        assert_eq!(wrong(two).len(), 2, "each way's");
    }

    #[test]
    fn a_station_says_what_it_is_and_where_it_leads() {
        let factory = ottospace();
        let said: Vec<_> = factory.stations.iter().map(|n| (n.said(), n.leads())).collect();
        let some = |text: &str| Some(text.to_string());
        assert_eq!(
            said,
            [
                ("routine nightly".into(), some("→ backlog")),
                ("queue · you release".into(), some("→ fix")),
                ("agent fixer · new worktree · unasked".into(), some("→ review")),
                ("agent reviewer · fix's worktree · reads only".into(), some("approve → land, changes → fix")),
                ("ready-to-land · you release".into(), None),
            ]
        );
    }

    #[test]
    fn repositories_are_in_the_order_of_their_names_as_routines_are() {
        let of = |repo: &str| Factory { repo: Some(repo.into()), own: true, name: "x".into(), ..Factory::default() };
        let mut factories = Factories::default();
        factories.set(true, vec![of("/a/Web"), of("/z/api"), Factory::default()]);
        let groups: Vec<_> = factories.listed.iter().map(Factory::group).collect();
        assert_eq!(groups, [Some("/z/api"), Some("/a/Web"), None]);
    }

    #[test]
    fn none_is_left_out_unsaid_and_a_file_with_no_name_takes_none() {
        let file = |file: String, name: &str, repo: Option<&str>| Factory {
            file,
            name: name.into(),
            repo: repo.map(str::to_string),
            own: repo.is_some(),
            ..Factory::default()
        };
        let mut listed: Vec<Factory> = (0..60).map(|n| file(format!("/f/{n}.yml"), &format!("f{n}"), None)).collect();
        listed.push(file("/f/app.yml".into(), "", None));
        listed.push(file("/f/main.yml".into(), "app", None));
        listed.push(file("/a/x.yml".into(), "x", Some("/a")));
        listed[0].problems = vec!["wrong".into(); MAX_PROBLEMS + 5];
        let mut factories = Factories::default();
        factories.set(true, listed);
        let listed = &factories.listed;
        assert_eq!((listed.len(), listed[0].name.as_str()), (63, "x"), "a repository's past the user's 50");
        let apps: Vec<_> = listed.iter().filter(|f| f.name == "app").map(|f| f.problems.len()).collect();
        assert_eq!(apps, [0, 0]);
        let first = listed.iter().find(|f| f.name == "f0").unwrap();
        assert_eq!((first.problems.len(), first.more), (MAX_PROBLEMS, 5));
    }

    #[test]
    fn the_section_lists_a_repositorys_first_and_a_row_opens_its_file() {
        let named = |name: &str, own: bool| Factory {
            file: format!("/{own}/{name}.yml"),
            name: name.into(),
            own,
            ..ottospace()
        };
        let mut m = Model::default();
        let open = Action::ToggleSection { section: Section::Factories };
        m.update(open.clone());
        assert!(!m.sections().contains(&Section::Factories) && m.sidebar().is_none(), "no home, no section");
        let twin = Factory { file: "/z/again.yml".into(), ..named("web\u{7}", false) };
        let listed = vec![named("app", true), named("web", false), named("Docs", false), twin];
        m.update(Action::SetFactories { on: true, listed }.sent_by(Origin::System));
        m.update(open);
        let rows: Vec<_> = m.factories.listed.iter().map(|f| (f.name.as_str(), f.problems.len())).collect();
        assert_eq!(rows, [("app", 0), ("Docs", 0), ("web", 0), ("web", 1)], "a repository's first");
        assert_eq!(m.factories.listed[3].problems, ["name: web is another file's too"]);
        let global = crate::list::ListGroup::Factories(None);
        let at = m.list_rows().iter().position(|row| *row == ListRow::Group(global.clone())).unwrap();
        assert_eq!(m.list_rows()[at + 1], ListRow::Factory("/false/Docs.yml".into()));
        m.update(Action::GroupFold { group: global.clone() });
        assert_eq!(m.list_rows().last(), Some(&ListRow::Group(global)), "last, its rows folded");

        m.update(Action::GroupFold { group: crate::list::ListGroup::Factories(None) });
        m.list = Some(at + 1);
        let effects = m.update(Action::ListChoose { axis: crate::layout::Axis::Right });
        assert!(m.panes.iter().any(|p| format!("{:?}", p.kind).contains("/false/Docs.yml")), "{effects:?}");

        m.update(Action::SetFactories { on: false, listed: Vec::new() }.sent_by(Origin::System));
        assert!(!m.sections().contains(&Section::Factories) && m.sidebar().is_none());
    }
}
