//! A factory's log (`docs/ai/factories.md`, "Log"): each thing that happened to its work packets, in order. What is so
//! now is the log replayed whole (`State::replay`), and what was so then is less of it: there is no second store.
//! Pure: the shell writes an entry, and only once it is on disk is it `apply`ed.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::edit::Field;
use crate::factories::{Decision, Factory, Kind, Station};
use crate::factory_city::Step;
use crate::inline_input::InlineInput;
use crate::later::Starts;
use crate::{Effect, Model, PaneId};

/// A packet's number in its factory, from 1.
pub type PacketId = u64;

/// How much of a title is kept, in characters.
pub const MAX_TITLE: usize = 200;

/// How much of a finding's key and of what it says is kept, in characters, and how many a run hands over.
pub const MAX_KEY: usize = 200;
pub const MAX_ABOUT: usize = 4000;
pub const MAX_FOUND: usize = 50;

/// So many tries in a row that were not done: nothing goes by itself until the user sends one, or turns it on again.
pub const MOST_FAILS: u32 = 3;

pub const USERS_ALONE: &str = "only the user changes a factory's work";

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Its number, from 1, with no gap: a line lost or written twice is seen.
    pub n: u64,
    /// When, Unix time in ms.
    pub at: u64,
    #[serde(flatten)]
    pub event: Event,
}

/// One thing a routine's run found to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub title: String,
    /// The same at each run for the same thing, e.g. a failing test's name.
    pub key: String,
    /// What whoever works on it needs: evidence, `file:line`, links.
    pub about: String,
}

/// What a routine's last run handed over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub at: u64,
    pub new: usize,
    /// Left out: there already, or refused by the user.
    pub known: usize,
    /// Left out: more than `open_items`.
    pub over: usize,
    /// It could not do its work: `said` is why.
    pub failed: bool,
    pub said: String,
    /// The entry that says so.
    pub n: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Event {
    /// The user put it in a queue.
    Added {
        packet: PacketId,
        station: String,
        title: String,
    },
    /// A run of routine station `from` put `packets` in queue `to`, numbered on from the last.
    Found {
        from: String,
        to: String,
        /// They may hold outsiders' words (`trust: external`).
        external: bool,
        packets: Vec<Finding>,
        known: usize,
        over: usize,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        failed: bool,
        said: String,
    },
    /// Before the others of its queue, or in its turn again.
    Urgent {
        packet: PacketId,
        on: bool,
    },
    /// The user will not have it done.
    Rejected {
        packet: PacketId,
    },
    /// The user lets its agents work, as its file and they are now (`factory_run`).
    On(Prints),
    Off,
    /// It was sent to agent `station`: try number `attempt`, from 1. `who` runs it, told `asked`.
    Started {
        packet: PacketId,
        station: String,
        attempt: u32,
        who: String,
        asked: String,
        /// Its queue released it (`release: auto`), not the user.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        auto: bool,
        /// The commit its worktree was at: what a reviewer reads. The shell's, as it writes the entry.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        commit: Option<String>,
    },
    /// That try is over. `Done`: on to `to`, or through if there is none; else back to its queue.
    Ended {
        packet: PacketId,
        how: How,
        /// In its agent's words, or why it was stopped.
        said: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr: Option<String>,
        /// What the station's `output:` asks for, each as JSON.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        output: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
        /// A reviewer's, of the commit it was started at. `Escalate`: it stays there, the user's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decision: Option<Decision>,
        /// What it found wrong.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        findings: Vec<String>,
    },
    /// The user is done with it.
    Finished {
        packet: PacketId,
    },
    /// At its gate: to be merged, as its reviewer read it. `auto`: the gate says so, not the user.
    Land {
        packet: PacketId,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        auto: bool,
    },
    /// Its pull request's label, which says it may be merged.
    Tag {
        packet: PacketId,
        tag: Tag,
    },
    /// From its gate: to `to`, told `why`. None: it stays there, the user's.
    Back {
        packet: PacketId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
        why: String,
        /// In the user's words.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        user: bool,
    },
    Merged {
        packet: PacketId,
    },
}

/// A pull request's label as we had a hand in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tag {
    /// Not ours, or off again.
    #[default]
    Off,
    /// About to be put: it may be there.
    Asked,
    /// Seen there.
    On,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// Its agent says so, as of the next.
    Done,
    Failed,
    /// By the user, its time or its factory: in our words, not its agent's.
    Stopped,
}

/// A factory's file, by its hash, and each agent station's agent as it would start, when the user turned it on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prints {
    pub file: String,
    pub agents: BTreeMap<String, Starts>,
    /// The ways that go by themselves (`Factory::releases`), as the question said.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto: Vec<String>,
}

/// A packet's try under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub station: String,
    pub since: u64,
    pub commit: Option<String>,
}

/// One thing to do, at one station.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub id: PacketId,
    pub title: String,
    pub station: String,
    pub urgent: bool,
    pub rejected: bool,
    pub finished: bool,
    pub run: Option<Run>,
    /// How many times an agent was sent it.
    pub attempts: u32,
    /// The same by agent station.
    pub runs: BTreeMap<String, Runs>,
    /// How the last try ended, and in which words.
    pub last: Option<(How, String)>,
    pub pr: Option<String>,
    /// The last reviewer's word, until it is worked on again.
    pub review: Option<Review>,
    /// The routine station that found it, and what it said of it. None: the user typed it.
    pub found: Option<Origin>,
    /// At its gate: to be merged.
    pub landing: bool,
    /// At its gate, the user's: why.
    pub held: Option<String>,
    pub tag: Tag,
    /// When it was merged.
    pub merged: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub station: String,
    pub decision: Decision,
    pub findings: Vec<String>,
    /// What it read: a yes is to this commit alone.
    pub commit: Option<String>,
    /// Who sent it back from its gate, after the reviewer's yes: the gate's station. None: the reviewer.
    pub gate: Option<String>,
    /// In the user's words.
    pub user: bool,
}

/// A packet's tries at one agent station.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Runs {
    /// Since one was last done there.
    pub tries: u32,
    pub done: u32,
}

/// Where a packet came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// When it was found.
    pub at: u64,
    pub from: String,
    pub external: bool,
    pub key: String,
    pub about: String,
}

/// Keys and titles compared: case and spacing say nothing.
fn alike(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

impl Packet {
    fn new(id: PacketId, station: &str, title: &str, found: Option<Origin>) -> Packet {
        Packet {
            id,
            title: title.into(),
            station: station.into(),
            urgent: false,
            rejected: false,
            finished: false,
            run: None,
            attempts: 0,
            runs: BTreeMap::new(),
            last: None,
            pr: None,
            review: None,
            found,
            landing: false,
            held: None,
            tag: Tag::Off,
            merged: None,
        }
    }

    pub fn open(&self) -> bool {
        !self.rejected && !self.finished
    }
}

/// What a log replays to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    packets: BTreeMap<PacketId, Packet>,
    /// As it was when turned on. None: off.
    pub on: Option<Prints>,
    /// When each try started.
    pub starts: Vec<u64>,
    /// The last tries in a row not done, since it was turned on or the user sent one.
    pub fails: u32,
    /// What each routine station's last run handed over.
    pub found: BTreeMap<String, Found>,
    /// The last entry's number.
    last: u64,
}

impl State {
    /// `Err`: which entry does not follow. Such a log is shown as broken, never written over.
    pub fn replay<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Result<State, String> {
        let mut state = State::default();
        entries.into_iter().try_for_each(|entry| state.apply(entry))?;
        Ok(state)
    }

    /// The entry that says `event`, to be written, then `apply`ed. None: it would change nothing.
    pub fn next(&self, event: Event, at: u64) -> Option<Entry> {
        let entry = Entry { n: self.last + 1, at, event };
        let mut after = self.clone();
        after.apply(&entry).ok()?;
        after.last = self.last;
        (after != *self).then_some(entry)
    }

    /// A new packet, last in queue `station`. None: a blank title.
    pub fn add(&self, station: &str, title: &str, at: u64) -> Option<Entry> {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let packet = self.packets.len() as PacketId + 1;
        (!title.is_empty()).then(|| self.next(Event::Added { packet, station: station.into(), title }, at))?
    }

    /// Which of `found` are new here, how many are there already or the user refused, and how many are past `most` open.
    /// One done before and found again is new.
    pub fn sift(&self, found: Vec<Finding>, most: Option<u32>) -> (Vec<Finding>, usize, usize) {
        let stays = |packet: &&Packet| packet.rejected || !packet.finished;
        let there = self.packets.values().filter(stays);
        let mut keys = BTreeSet::new();
        let mut titles = BTreeSet::new();
        for packet in there {
            keys.extend(packet.found.as_ref().map(|found| alike(&found.key)));
            titles.insert(alike(&packet.title));
        }
        let all = found.len();
        let mut new: Vec<Finding> = found
            .into_iter()
            .filter(|one| {
                let (key, title) = (alike(&one.key), alike(&one.title));
                // One left out takes neither its key nor its title from the next.
                let new = !keys.contains(&key) && !titles.contains(&title);
                new && keys.insert(key) && titles.insert(title)
            })
            .collect();
        let known = all - new.len();
        let open = self.packets.values().filter(|packet| packet.open()).count();
        let room = most.map_or(usize::MAX, |most| (most as usize).saturating_sub(open));
        let over = new.len().saturating_sub(room);
        new.truncate(room);
        (new, known, over)
    }

    pub fn apply(&mut self, entry: &Entry) -> Result<(), String> {
        if entry.n != self.last + 1 {
            return Err(format!("entry {} after {}", entry.n, self.last));
        }
        let lost = |packet: &PacketId| format!("entry {}: no packet {packet}", entry.n);
        match &entry.event {
            Event::Added { packet, station, title } => {
                // Numbered with no gap either: none goes from `packets`.
                if *packet != self.packets.len() as PacketId + 1 {
                    return Err(format!("entry {}: packet {packet} is out of turn", entry.n));
                }
                self.packets.insert(*packet, Packet::new(*packet, station, title, None));
            }
            Event::Found { from, to, external, packets, known, over, failed, said } => {
                for one in packets {
                    let (key, about) = (one.key.clone(), one.about.clone());
                    let origin = Origin { at: entry.at, from: from.clone(), external: *external, key, about };
                    let id = self.packets.len() as PacketId + 1;
                    self.packets.insert(id, Packet::new(id, to, &one.title, Some(origin)));
                }
                let (new, known, over, failed) = (packets.len(), *known, *over, *failed);
                let found = Found { at: entry.at, new, known, over, failed, said: said.clone(), n: entry.n };
                self.found.insert(from.clone(), found);
            }
            Event::Urgent { packet, on } => self.packets.get_mut(packet).ok_or_else(|| lost(packet))?.urgent = *on,
            Event::Rejected { packet } => {
                let it = self.packets.get_mut(packet).ok_or_else(|| lost(packet))?;
                (it.rejected, it.landing) = (true, false);
            }
            Event::On(prints) => (self.on, self.fails) = (Some(prints.clone()), 0),
            Event::Off => self.on = None,
            Event::Started { packet, station, attempt, auto, commit, .. } => {
                let it = self.packets.get_mut(packet).ok_or_else(|| lost(packet))?;
                if it.run.is_some() || !it.open() || *attempt != it.attempts + 1 {
                    return Err(format!("entry {}: packet {packet} cannot start", entry.n));
                }
                (it.run, it.attempts) =
                    (Some(Run { station: station.clone(), since: entry.at, commit: commit.clone() }), *attempt);
                it.runs.entry(station.clone()).or_default().tries += 1;
                self.starts.push(entry.at);
                if !auto {
                    self.fails = 0;
                }
            }
            Event::Ended { packet, how, said, pr, to, decision, findings, .. } => {
                let it = self.packets.get_mut(packet).ok_or_else(|| lost(packet))?;
                let Some(run) = it.run.take() else {
                    return Err(format!("entry {}: packet {packet} was not at work", entry.n));
                };
                it.last = Some((*how, said.clone()));
                it.pr = pr.clone().or(it.pr.take());
                // Enough in a row stay so until the user acts, whatever ends well after.
                match how {
                    How::Done if self.fails < MOST_FAILS => self.fails = 0,
                    How::Done => {}
                    _ => self.fails += 1,
                }
                if *how == How::Done {
                    let runs = it.runs.entry(run.station.clone()).or_default();
                    *runs = Runs { tries: 0, done: runs.done + 1 };
                    it.review = decision.map(|decision| {
                        let (station, findings) = (run.station.clone(), findings.clone());
                        Review { station, decision, findings, commit: run.commit, gate: None, user: false }
                    });
                    (it.landing, it.held) = (false, None);
                    match to {
                        Some(to) => it.station = to.clone(),
                        // At the reviewer, the queue it came from or not.
                        None if *decision == Some(Decision::Escalate) => it.station = run.station,
                        None => it.finished = true,
                    }
                }
            }
            Event::Finished { packet } => {
                let it = self.packets.get_mut(packet).ok_or_else(|| lost(packet))?;
                (it.finished, it.landing) = (true, false);
            }
            Event::Land { packet, .. } => {
                let it = self.packets.get_mut(packet).ok_or_else(|| lost(packet))?;
                if it.run.is_some() || !it.open() {
                    return Err(format!("entry {}: packet {packet} cannot land", entry.n));
                }
                (it.landing, it.held) = (true, None);
            }
            Event::Tag { packet, tag } => self.packets.get_mut(packet).ok_or_else(|| lost(packet))?.tag = *tag,
            Event::Back { packet, to, why, user } => {
                let it = self.packets.get_mut(packet).ok_or_else(|| lost(packet))?;
                if it.run.is_some() {
                    return Err(format!("entry {}: packet {packet} is at work", entry.n));
                }
                it.landing = false;
                match to {
                    None => it.held = Some(why.clone()),
                    Some(to) => {
                        it.held = None;
                        let gate = std::mem::replace(&mut it.station, to.clone());
                        // To its reviewer: read again, nothing said of it yet. Else worked on again, told why.
                        it.review = it.review.take().filter(|review| review.station != *to).map(|review| Review {
                            decision: Decision::Changes,
                            findings: vec![why.clone()],
                            gate: Some(gate),
                            user: *user,
                            ..review
                        });
                    }
                }
            }
            Event::Merged { packet } => {
                let it = self.packets.get_mut(packet).ok_or_else(|| lost(packet))?;
                (it.finished, it.landing, it.tag, it.merged) = (true, false, Tag::Off, Some(entry.at));
            }
        }
        self.last = entry.n;
        Ok(())
    }

    /// The last entry's number.
    pub fn last_entry(&self) -> u64 {
        self.last
    }

    /// The last packet's number: the next has the one after.
    pub(crate) fn last_packet(&self) -> PacketId {
        self.packets.len() as PacketId
    }

    pub fn packets(&self) -> impl Iterator<Item = &Packet> {
        self.packets.values()
    }

    pub fn packet(&self, id: PacketId) -> Option<&Packet> {
        self.packets.get(&id)
    }

    /// The packets an agent was sent and has not ended, the oldest first.
    pub fn running(&self) -> impl Iterator<Item = (&Packet, &Run)> {
        self.packets.values().filter(|packet| packet.open()).filter_map(|packet| Some((packet, packet.run.as_ref()?)))
    }

    /// The packets that wait at `station` of `factory`: its own, and in the first queue those whose station
    /// went from the file, so none is out of sight. The next to go first: urgent ones, then the oldest.
    pub fn queued(&self, factory: &Factory, station: &str) -> Vec<&Packet> {
        let open = self.packets.values().filter(|packet| packet.open() && packet.run.is_none());
        let mut here: Vec<&Packet> = open.filter(|packet| shows(factory, station, &packet.station)).collect();
        here.sort_by_key(|packet| (!packet.urgent, packet.id));
        here
    }

    /// Why `packet` waits for the user at `at`, a queue of `factory` that releases by itself or an agent it came to. None:
    /// it goes in its turn.
    pub fn holds(&self, factory: &Factory, at: &Station, packet: &Packet) -> Option<String> {
        // Shown here alone, so that it is in sight (`queued`): it may have been past this queue.
        if packet.station != at.id {
            return Some("Its station left the file: you send it".into());
        }
        let to = match factory.way(at) {
            Ok(to) => to,
            Err(why) => return Some(format!("Can't go: {why}")),
        };
        let runs = packet.runs.get(&to.id).copied().unwrap_or_default();
        // Unsaid: one try, never the same again by itself.
        let most = to.agent().and_then(|agent| agent.attempts).unwrap_or(1);
        let rounds = to.agent().and_then(|agent| agent.rounds);
        // Sent once by the user, their yes holds for its next tries.
        let outside = packet.attempts == 0 && packet.found.as_ref().is_some_and(|found| found.external);
        let escalated = packet.review.as_ref().is_some_and(|review| review.decision == Decision::Escalate);
        let why = match packet.last {
            // A push while it may still be merged would go in unread.
            _ if packet.tag != Tag::Off => Some("Its label is coming off its pull request"),
            _ if escalated => Some("Its reviewer asks you to decide"),
            _ if outside => Some("It read what others wrote: you send it"),
            Some((How::Stopped, _)) => Some("It was stopped: you send it again"),
            Some((How::Failed, _)) if runs.tries >= most => Some("Out of attempts: you send it again"),
            _ if rounds.is_some_and(|most| runs.done >= most) => Some("Out of rounds: you send it again"),
            _ if self.fails >= MOST_FAILS => Some("Three tries in a row failed: send one to go on"),
            _ => None,
        };
        why.map(String::from)
    }

    /// The packets the agent of `station` was sent, as `queued` places them.
    pub fn sent(&self, factory: &Factory, station: &str) -> Vec<(&Packet, &Run)> {
        self.running().filter(|(_, run)| shows(factory, station, &run.station)).collect()
    }
}

/// `station` shows what is at `of`: it is that station, or the first queue and `of` went from the file.
fn shows(factory: &Factory, station: &str, of: &str) -> bool {
    let first = || factory.stations.iter().find(|s| matches!(s.kind, Kind::Queue { .. }));
    station == of || factory.station(of).is_none() && first().is_some_and(|s| s.id == station)
}

impl Model {
    /// `factory`'s log. None: not read yet, or broken.
    pub fn factory_log(&self, factory: &Factory) -> Option<&State> {
        self.factories.logs.get(&factory.file)?.as_ref().ok()
    }

    /// `step`, if it is of a packet: true. Only the user's is done, and only once it is on disk (`factory_logged`).
    pub(crate) fn factory_packet(&mut self, pane: PaneId, step: &Step, effects: &mut Vec<Effect>) -> bool {
        if !step.of_work() {
            return false;
        }
        let Some(factory) = self.factory_shown(pane).filter(|_| self.by_user) else { return true };
        // What is past takes no more orders: only its conversations open, and the factory can be turned off.
        let past = self.factory_canvas(pane).then.is_some();
        if past && !matches!(step, Step::Open(_) | Step::Try { .. } | Step::Power(false)) {
            return true;
        }
        let Some(log) = self.factory_log(factory) else { return true };
        let (file, at) = (factory.file.clone(), self.now);
        let event = match step {
            Step::Urgent { packet, on } => Some(Event::Urgent { packet: *packet, on: *on }),
            // Its queue sent it as the user said no: stopped, and theirs again.
            Step::Reject { packet } if log.packet(*packet).is_some_and(|packet| packet.run.is_some()) => {
                self.factory_run_event(factory, log, &Step::Stop(*packet))
            }
            Step::Reject { packet } => Some(Event::Rejected { packet: *packet }),
            Step::Power(true) => {
                self.factory_ask_on(pane);
                None
            }
            Step::Open(packet) => {
                self.packet_open(self.packet_task(&file, *packet), effects);
                None
            }
            Step::Try { packet, attempt } => {
                self.packet_open(self.packet_try(&file, *packet, *attempt), effects);
                None
            }
            // Its why is typed (`packet_submit`).
            Step::Return(packet) => {
                let at = log.packet(*packet).filter(|packet| self.packet_returns(factory, packet));
                if let Some(station) = at.map(|at| at.station.clone()) {
                    self.focus(pane, effects);
                    self.packet_write(pane, station, Some(*packet));
                }
                None
            }
            Step::Write(station) => {
                let queue = |s: &&Station| s.id == *station && matches!(s.kind, Kind::Queue { .. });
                if factory.stations.iter().any(|s| queue(&s)) {
                    self.focus(pane, effects);
                    self.packet_write(pane, station.clone(), None);
                }
                None
            }
            step => self.factory_run_event(factory, log, step),
        };
        // `Write` and `Open` say nothing, so the log is as it was.
        let entry = event.and_then(|event| self.factories.logs.get(&file)?.as_ref().ok()?.next(event, at));
        effects.extend(entry.map(|entry| Effect::FactoryLog { file, entry }));
        true
    }

    fn packet_write(&mut self, pane: PaneId, station: String, back: Option<PacketId>) {
        self.inline_input = Some(InlineInput::Packet { pane, station, back, text: Field::new("", MAX_TITLE) });
    }

    /// ↵ on a packet: to be written; its words stay until it is (`factory_logged`). An empty one ends it.
    pub(crate) fn packet_submit(&mut self, effects: &mut Vec<Effect>) {
        let Some(InlineInput::Packet { pane, station, back, text }) = &self.inline_input else { return };
        // The file does not read at the moment: the words wait.
        let Some(factory) = self.factory_shown(*pane) else { return };
        let entry = match back {
            Some(packet) => self.sent_back_by_user(factory, *packet, text.text()),
            None => self.factory_log(factory).and_then(|log| log.add(station, text.text(), self.now)),
        };
        match entry {
            Some(entry) => effects.push(Effect::FactoryLog { file: factory.file.clone(), entry }),
            None => self.inline_input = None,
        }
    }

    pub(crate) fn factory_logged(&mut self, file: &str, entry: &Entry, effects: &mut Vec<Effect>) {
        let Some(log) = self.factories.logs.get_mut(file) else { return };
        if let Ok(state) = log
            && let Err(why) = state.apply(entry)
        {
            *log = Err(why);
            self.factory_entries_read(file, None);
            return;
        }
        self.factories.entries.entry(file.into()).or_default().push(entry.clone());
        self.packet_started(file, entry, effects);
        // The one typed is kept: the field waits for the next.
        if let Event::Added { station: to, .. } = &entry.event
            && let Some(InlineInput::Packet { pane, station, back: None, .. }) = &self.inline_input
            && station == to
            && self.factory_shown(*pane).is_some_and(|factory| factory.file == file)
        {
            self.packet_write(*pane, to.clone(), None);
        }
    }

    /// Whether a packet for `station` may be typed in `pane`: its queue's card is open. So it is too while the
    /// file, being edited, does not read: the user's next keys must not go into it.
    /// `back`: a note to send that packet back with, while it may be.
    pub(crate) fn packet_typed_in(&self, pane: PaneId, station: &str, back: Option<PacketId>) -> bool {
        let Some(canvas) = self.factories.canvases.get(&pane) else { return false };
        let Some(factory) = self.factories.listed.iter().find(|factory| factory.file == canvas.file) else {
            return false;
        };
        let shows = |path: &str| path == canvas.file && !canvas.text;
        let here = matches!(self.pane(pane).map(|pane| &pane.kind), Some(crate::Kind::File { path }) if shows(path));
        let torn = factory.stations.is_empty();
        let queue = factory.stations.iter().any(|s| s.id == station && matches!(s.kind, Kind::Queue { .. }));
        let returns = |id| {
            let packet = self.factory_log(factory).and_then(|log| log.packet(id));
            packet.is_some_and(|packet| packet.station == station && self.packet_returns(factory, packet))
        };
        let open = torn || back.map_or(queue, returns) && self.factory_shown(pane).is_some();
        here && open
            && canvas.then.is_none()
            && canvas.picked.as_deref() == Some(station)
            && self.factory_log(factory).is_some()
    }

    /// A packet being typed goes with its card.
    pub(crate) fn settle_packet(&mut self) {
        if let Some(InlineInput::Packet { pane, station, back, .. }) = &self.inline_input
            && !self.packet_typed_in(*pane, station, *back)
        {
            self.inline_input = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Origin};

    fn log() -> Vec<Entry> {
        let (mut state, mut log) = (State::default(), Vec::new());
        let mut say = |make: &dyn Fn(&State) -> Option<Entry>| {
            let entry = make(&state).expect("changes something");
            state.apply(&entry).unwrap();
            log.push(entry);
        };
        say(&|s| s.add("backlog", "a", 10));
        say(&|s| s.add("backlog", "  b \n c ", 20));
        say(&|s| s.add("later", "d", 30));
        say(&|s| s.next(Event::Urgent { packet: 2, on: true }, 40));
        say(&|s| s.next(Event::Rejected { packet: 1 }, 50));
        log
    }

    fn factory(queues: &[&str]) -> Factory {
        let queue = |id: &&str| Station {
            id: id.to_string(),
            kind: Kind::Queue { auto: false },
            to: Vec::new(),
            prompt: None,
            output: Vec::new(),
            lines: None,
        };
        Factory {
            file: "/w/factories/app.yml".into(),
            stations: queues.iter().map(queue).collect(),
            ..Default::default()
        }
    }

    fn titles(state: &State, station: &str) -> Vec<String> {
        let packets = state.queued(&factory(&["backlog", "later"]), station);
        packets.iter().map(|packet| packet.title.clone()).collect()
    }

    #[test]
    fn a_packet_whose_station_went_is_in_the_first_queue() {
        let state = State::replay(&log()).unwrap();
        let shown = |factory: &Factory, station| state.queued(factory, station).len();
        assert_eq!(
            [shown(&factory(&["backlog", "new"]), "backlog"), shown(&factory(&["backlog", "new"]), "new")],
            [2, 0]
        );
        assert_eq!([shown(&factory(&["new", "later"]), "new"), shown(&factory(&["new", "later"]), "later")], [1, 1]);
    }

    /// The city of `factory` on show, its log read, the card of its first queue open.
    fn city() -> (Model, PaneId) {
        let (mut m, factory) = (Model::default(), factory(&["backlog"]));
        let path = factory.file.clone();
        m.update(Action::OpenFile {
            path: path.clone(),
            axis: crate::Axis::Right,
            beside: None,
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        });
        let pane = m.focused.unwrap();
        m.update(Action::SetFactories { on: true, listed: vec![factory] }.sent_by(Origin::System));
        m.update(Action::SetFactoryLog { file: path, log: Ok(Vec::new()) }.sent_by(Origin::System));
        m.update(Action::FactoryStep { pane, step: Step::Pick(Some("backlog".into())) });
        (m, pane)
    }

    fn waiting(m: &Model) -> usize {
        let factory = &m.factories.listed[0];
        m.factory_work(factory).held(0).count()
    }

    fn asked(effects: &[Effect]) -> Option<Action> {
        effects.iter().find_map(|effect| match effect {
            Effect::FactoryLog { file, entry } => {
                Some(Action::FactoryLogged { file: file.clone(), entry: entry.clone() })
            }
            _ => None,
        })
    }

    #[test]
    fn a_packet_is_there_only_once_it_is_on_disk() {
        let (mut m, pane) = city();
        m.update(Action::FactoryStep { pane, step: Step::Write("backlog".into()) });
        assert_eq!(m.field().map(|(of, _)| of), Some("packet"));
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("Made up".into()) });
        let state = || serde_json::to_string(&m).unwrap();
        assert!(m.field_hidden() && !state().contains("Made up"), "a title is never in the state");
        let logged = asked(&m.update(Action::InlineSubmit)).expect("to be written");
        assert_eq!(waiting(&m), 0, "not yet on disk");
        assert!(m.field().is_some_and(|(_, text)| text.text() == "Made up"), "not lost if the write fails");
        m.update(logged.sent_by(Origin::System));
        assert!(m.field().is_some_and(|(_, text)| text.text().is_empty()), "the next is typed at once");
        let factory = m.factories.listed[0].clone();
        assert!(waiting(&m) == 1 && m.factory_work(&factory).held(0).yours == 1);
        assert!(!serde_json::to_string(&m).unwrap().contains("Made up"));
        assert_eq!(asked(&m.update(Action::InlineSubmit)), None, "an empty one ends it");
        assert!(m.inline_input.is_none());

        let reject = Action::FactoryStep { pane, step: Step::Reject { packet: 1 } };
        assert_eq!(asked(&m.update(reject.clone().sent_by(Origin::Socket))), None, "the user's alone");
        let gone = asked(&m.update(reject)).unwrap();
        m.update(gone.sent_by(Origin::System));
        assert_eq!(waiting(&m), 0);
    }

    #[test]
    fn a_packet_typed_is_kept_while_the_view_moves_or_the_file_does_not_read() {
        let (mut m, pane) = city();
        m.update(Action::FactoryStep { pane, step: Step::Write("backlog".into()) });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("a".into()) });
        m.update(Action::FactoryStep { pane, step: Step::Orbit { yaw: 5., pitch: 0. } });
        let typed = |m: &Model| m.field().map(|(_, text)| text.text().to_string());
        let read = |m: &mut Model, factory| {
            m.update(Action::SetFactories { on: true, listed: vec![factory] }.sent_by(Origin::System));
        };
        read(&mut m, factory(&[]));
        assert_eq!(typed(&m).as_deref(), Some("a"), "its keys never go into the file");
        assert_eq!(asked(&m.update(Action::InlineSubmit)), None);
        read(&mut m, factory(&["backlog"]));
        assert_eq!(typed(&m).as_deref(), Some("a"));
        read(&mut m, factory(&["todo"]));
        assert!(m.inline_input.is_none(), "its queue went, and its card");
    }

    #[test]
    fn zen_stays_while_a_packet_is_typed() {
        let (mut m, pane) = city();
        m.update(Action::Zen);
        assert!(m.zen.is_some());
        m.update(Action::FactoryStep { pane, step: Step::Write("backlog".into()) });
        assert!(m.zen.is_some() && m.inline_input.is_some());
    }

    #[test]
    fn a_packet_typed_goes_with_its_card_and_a_broken_log_takes_none() {
        let (mut m, pane) = city();
        m.update(Action::FactoryStep { pane, step: Step::Write("backlog".into()) });
        m.update(Action::FactoryStep { pane, step: Step::Pick(None) });
        assert!(m.inline_input.is_none());
        let file = m.factories.listed[0].file.clone();
        m.update(Action::SetFactoryLog { file, log: Err("line 3".into()) }.sent_by(Origin::System));
        m.update(Action::FactoryStep { pane, step: Step::Pick(Some("backlog".into())) });
        m.update(Action::FactoryStep { pane, step: Step::Write("backlog".into()) });
        assert!(m.inline_input.is_none(), "it could not be kept");
    }

    #[test]
    fn less_of_a_log_is_what_was_so_then() {
        let log = log();
        let then = |n: usize| titles(&State::replay(&log[..n]).unwrap(), "backlog");
        assert_eq!(then(0), [""; 0]);
        assert_eq!(then(3), ["a", "b c"], "the oldest first");
        assert_eq!(then(4), ["b c", "a"], "the urgent one first");
        assert_eq!(then(5), ["b c"]);
        assert_eq!(titles(&State::replay(&log).unwrap(), "later"), ["d"]);
    }

    #[test]
    fn a_log_reads_back_as_it_was_written() {
        let lines: Vec<String> = log().iter().map(|entry| serde_json::to_string(entry).unwrap()).collect();
        assert_eq!(lines[0], r#"{"n":1,"at":10,"t":"added","packet":1,"station":"backlog","title":"a"}"#);
        let read: Vec<Entry> = lines.iter().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(read, log());
        let newer = r#"{"n":6,"at":60,"t":"from_a_newer_version","packet":1}"#;
        assert!(serde_json::from_str::<Entry>(newer).is_err(), "never skipped: what it said would be lost");
    }

    #[test]
    fn what_changes_nothing_is_not_written() {
        let state = State::replay(&log()).unwrap();
        assert_eq!(state.add("backlog", " \n ", 60), None);
        for event in [
            Event::Urgent { packet: 2, on: true },
            Event::Rejected { packet: 1 },
            Event::Rejected { packet: 9 },
            Event::Added { packet: 2, station: "backlog".into(), title: "again".into() },
        ] {
            assert_eq!(state.next(event, 60), None);
        }
    }

    #[test]
    fn a_log_with_a_line_lost_or_doubled_is_no_log() {
        let log = log();
        let (lost, twice) = ([&log[..1], &log[2..]].concat(), [&log[..2], &log[1..]].concat());
        assert_eq!(State::replay(&lost).unwrap_err(), "entry 3 after 1");
        assert_eq!(State::replay(&twice).unwrap_err(), "entry 2 after 2");
    }
}
