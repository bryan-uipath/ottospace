//! Work in a factory's city (`factory_city`): what rides its belts, what each station holds, who is at
//! work. A routine's own run lights its station, the rest is what its log says, and `Demo` plays made-up items.

use crate::factories::{Answer, Decision, Factory, Kind, Station};
use crate::factory_city::{Belt, PAD, Plan};
use crate::factory_log::{Entry, Event, How, Packet, PacketId, State};

/// What the city shows of its work at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    pub moving: Vec<Moving>,
    /// One a station; none: nothing is known of any.
    pub held: Vec<Held>,
    /// The packets that wait for the user (`Held::yours`).
    pub asks: Vec<PacketId>,
    /// How far each belt has run, in plan units: its arrows move with it.
    pub run: Vec<f32>,
    pub landed: usize,
}

/// An item on a belt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moving {
    pub belt: usize,
    /// How far along it, in plan units.
    pub gone: f32,
    pub tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Onward,
    /// Sent back by a reviewer, or not done.
    Back,
    Landing,
}

/// What a station holds: a floor on its building for each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub working: usize,
    pub waiting: usize,
    /// Of what waits, what waits for the user.
    pub yours: usize,
    /// It is at work: lit.
    pub running: bool,
}

impl Held {
    pub fn count(&self) -> usize {
        self.working + self.waiting
    }
}

impl Work {
    /// What is so now: the stations whose routine runs, and the packets its log says are at each. `at_work`: a
    /// packet's agent is.
    pub fn now(
        factory: &Factory,
        log: Option<&State>,
        runs: impl Fn(&Station) -> bool,
        at_work: impl Fn(PacketId) -> bool,
        holds: impl Fn(&Station, &Packet) -> bool,
    ) -> Work {
        let mut asks = Vec::new();
        let held = |station: &Station| match &station.kind {
            Kind::Routine { .. } if runs(station) => Held { running: true, ..Held::default() },
            Kind::Queue { auto } => {
                let Some(log) = log else { return Held::default() };
                let queued = log.queued(factory, &station.id);
                // Sent to a station that went from the file: the user stops it here.
                let lost = log.sent(factory, &station.id).into_iter().map(|(packet, _)| packet);
                let holds = |packet: &&Packet| !auto || holds(station, packet);
                let (waiting, before) = (queued.len() + lost.len(), asks.len());
                asks.extend(queued.into_iter().filter(holds).chain(lost).map(|packet| packet.id));
                Held { waiting, yours: asks.len() - before, ..Held::default() }
            }
            _ => {
                let Some(log) = log else { return Held::default() };
                let sent = log.sent(factory, &station.id).into_iter();
                let (working, idle): (Vec<_>, Vec<_>) = sent.partition(|(packet, _)| at_work(packet.id));
                let queued = log.queued(factory, &station.id);
                let waiting = idle.len() + queued.len();
                let before = asks.len();
                let queued = queued.into_iter().filter(|packet| holds(station, packet));
                asks.extend(idle.into_iter().map(|(packet, _)| packet).chain(queued).map(|packet| packet.id));
                let yours = asks.len() - before;
                let running = !working.is_empty();
                Held { working: working.len(), waiting, yours, running }
            }
        };
        let held = factory.stations.iter().map(held).collect();
        let landed = log.map_or(0, |log| log.packets().filter(|packet| packet.merged.is_some()).count());
        Work { held, asks, landed, ..Work::default() }
    }

    pub fn held(&self, station: usize) -> Held {
        self.held.get(station).copied().unwrap_or_default()
    }
}

/// How long a belt is, in plan units.
fn long(belt: &Belt) -> f32 {
    belt.way.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum()
}

/// The packet `entry` takes from where it is.
fn moves(entry: &Entry) -> Option<PacketId> {
    match &entry.event {
        Event::Started { packet, .. }
        | Event::Ended { packet, .. }
        | Event::Rejected { packet }
        | Event::Merged { packet }
        | Event::Back { packet, to: Some(_), .. }
        | Event::Finished { packet } => Some(*packet),
        _ => None,
    }
}

/// Packets on their way from one station to the next, for what one entry of the log says: they are there already, so
/// where they go they are not counted until they arrive.
#[derive(Clone, Debug, PartialEq)]
pub struct Rides {
    /// The belts it takes, one after another.
    legs: Vec<Leg>,
    /// Plan units a second.
    speed: f32,
    /// None: out of the factory, into the code.
    to: Option<usize>,
    /// None: gone elsewhere since (`leave`).
    packets: Vec<Option<PacketId>>,
    /// Seconds between two.
    apart: f32,
    tone: Tone,
}

#[derive(Clone, Debug, PartialEq)]
struct Leg {
    belt: usize,
    /// From where to where along it, in plan units: between the two stations, which would hide them.
    way: [f32; 2],
    /// The way they came: the belt does not run with them.
    back: bool,
}

impl Leg {
    fn long(&self) -> f32 {
        self.way[1] - self.way[0]
    }
}

impl Rides {
    /// What moves as `entry` follows `log`. None: nothing does, or no belt goes there.
    pub fn of(factory: &Factory, log: &State, entry: &Entry) -> Option<Rides> {
        let plan = Plan::of(factory)?;
        let at = |id: &str| factory.stations.iter().position(|station| station.id == id);
        // Its queue, or the first if its own went from the file.
        let waits = |id: PacketId| {
            factory.stations.iter().position(|s| log.queued(factory, &s.id).iter().any(|packet| packet.id == id))
        };
        let runs = |id: PacketId| at(&log.packet(id)?.run.as_ref()?.station);
        let (from, to, tone) = match &entry.event {
            Event::Merged { packet } => return Rides::lands(&plan, at(&log.packet(*packet)?.station)?, *packet),
            Event::Back { packet, to: Some(to), .. } => {
                let packet = log.packet(*packet)?;
                return Rides::returns(factory, &plan, (at(&packet.station)?, at(to)?), packet);
            }
            Event::Found { from, to, packets, .. } if !packets.is_empty() => (at(from)?, at(to)?, Tone::Onward),
            Event::Started { packet, station, .. } => (waits(*packet)?, at(station)?, Tone::Onward),
            Event::Ended { packet, how: How::Done, to: Some(to), decision, .. } => {
                let back = *decision == Some(Decision::Changes);
                (runs(*packet)?, at(to)?, if back { Tone::Back } else { Tone::Onward })
            }
            Event::Ended { packet, how: How::Failed | How::Stopped, .. } => {
                (runs(*packet)?, at(&log.packet(*packet)?.station)?, Tone::Back)
            }
            _ => return None,
        };
        let packets: Vec<_> = match (&entry.event, moves(entry)) {
            (Event::Found { packets, .. }, _) => {
                (1..=packets.len() as PacketId).map(|n| Some(log.last_packet() + n)).collect()
            }
            (_, packet) => vec![packet],
        };
        // Not done, back the way it came; what a reviewer sends back has a belt of its own.
        let back = matches!(entry.event, Event::Ended { how: How::Failed | How::Stopped, .. });
        let ends = if back { (to, from) } else { (from, to) };
        let legs = vec![Rides::leg(&plan, ends.0, Some(ends.1), back)?];
        // Many come closer together: the last sets off within a few seconds.
        let apart = (BURST / packets.len() as f32).min(FINDS.2);
        Some(Rides { legs, speed: RIDE * plan.cell, to: Some(to), packets, apart, tone })
    }

    fn leg(plan: &Plan, from: usize, to: Option<usize>, back: bool) -> Option<Leg> {
        let belt = plan.belts.iter().position(|belt| (belt.from, belt.to) == (from, to))?;
        // Clear of the pads: a belt runs straight from the middle of each.
        let pad = PAD * plan.cell;
        Some(Leg { belt, way: [pad, long(&plan.belts[belt]) - pad], back })
    }

    fn one(plan: &Plan, legs: Vec<Leg>, to: Option<usize>, packet: PacketId, tone: Tone) -> Rides {
        Rides { legs, speed: RIDE * plan.cell, to, packets: vec![Some(packet)], apart: 0., tone }
    }

    /// From its gate into the code.
    fn lands(plan: &Plan, gate: usize, packet: PacketId) -> Option<Rides> {
        Some(Rides::one(plan, vec![Rides::leg(plan, gate, None, false)?], None, packet, Tone::Landing))
    }

    /// From its gate to its reviewer, the way it came, and on from there with what the reviewer sends back.
    fn returns(factory: &Factory, plan: &Plan, (gate, to): (usize, usize), packet: &Packet) -> Option<Rides> {
        let reviewer = &packet.review.as_ref()?.station;
        let reviewer = factory.stations.iter().position(|station| station.id == *reviewer)?;
        let mut legs = vec![Rides::leg(plan, reviewer, Some(gate), true)?];
        if to != reviewer {
            legs.push(Rides::leg(plan, reviewer, Some(to), false)?);
        }
        Some(Rides::one(plan, legs, Some(to), packet.id, Tone::Back))
    }

    /// How long until the last is there, in seconds.
    pub fn seconds(&self) -> f32 {
        self.apart * (self.packets.len() - 1) as f32 + self.long() / self.speed
    }

    fn long(&self) -> f32 {
        self.legs.iter().map(Leg::long).sum()
    }

    /// `entry` takes its packet elsewhere: it rides here no more. An agent that starts where it is on its way to, as
    /// one with no queue before it does at once, does not.
    pub fn leave(&mut self, factory: &Factory, entry: &Entry) {
        let here = |id: &String| self.to.and_then(|to| factory.stations.get(to)).is_some_and(|to| to.id == *id);
        if matches!(&entry.event, Event::Started { station, .. } if here(station)) {
            return;
        }
        let gone = moves(entry);
        self.packets.iter_mut().filter(|packet| gone.is_some() && **packet == gone).for_each(|packet| *packet = None);
    }

    /// `work` as it looks `seconds` in.
    pub fn on(&self, seconds: f32, work: &mut Work) {
        let gone = |n: usize| (seconds - self.apart * n as f32) * self.speed;
        let coming: Vec<(f32, PacketId)> = self
            .packets
            .iter()
            .enumerate()
            .filter_map(|(n, packet)| Some((gone(n), (*packet)?)))
            .filter(|(gone, _)| *gone < self.long())
            .collect();
        if let Some(held) = self.to.and_then(|to| work.held.get_mut(to)) {
            // An agent it is on its way to is not at work on it yet.
            let working = held.working.min(coming.len());
            held.working -= working;
            held.waiting = held.waiting.saturating_sub(coming.len() - working);
            let yours = coming.iter().filter(|(_, packet)| work.asks.contains(packet)).count();
            held.yours = held.yours.saturating_sub(yours);
            held.running &= working == 0 || held.working > 0;
        }
        // Not there yet: not counted.
        if self.to.is_none() {
            work.landed = work.landed.saturating_sub(coming.len());
        }
        let on = coming.into_iter().map(|(gone, _)| gone).filter(|gone| *gone >= 0.);
        work.moving.extend(on.filter_map(|gone| {
            let (leg, gone) = self.leg_at(gone)?;
            let gone = if leg.back { leg.way[1] - gone } else { leg.way[0] + gone };
            Some(Moving { belt: leg.belt, gone, tone: self.tone })
        }));
        self.roll(seconds, &mut work.run);
    }

    /// The leg `gone` from the start, and how far along it that is.
    fn leg_at(&self, mut gone: f32) -> Option<(&Leg, f32)> {
        self.legs.iter().find_map(|leg| {
            let here = (gone < leg.long()).then_some((leg, gone));
            gone -= leg.long();
            here
        })
    }

    /// Its belts run under them, onward only.
    pub fn roll(&self, seconds: f32, run: &mut Vec<f32>) {
        for leg in self.legs.iter().filter(|leg| !leg.back) {
            run.resize(run.len().max(leg.belt + 1), 0.);
            run[leg.belt] += seconds * self.speed;
        }
    }
}

/// Seconds a step.
const TICK: f32 = 1. / 30.;
/// Cells a second on a belt.
const SPEED: f32 = 1.1;
/// A routine runs, then hands on what it found, one after another; then again. At most so many (`batch`).
const FINDS: (f32, usize, f32) = (4., 4, 0.8);
/// Slower than the demo's: one packet's few steps are to be seen.
const RIDE: f32 = 0.35;
/// What one run found is all on its way within so many seconds.
const BURST: f32 = 6.;
/// The next routine starts so much later.
const LATER: f32 = 2.5;
const ROUND: f32 = 10.;
const ROUNDS: usize = 2;
/// How long an agent that writes, one that reads, and the user take.
const WRITES: f32 = 4.5;
const READS: f32 = 2.5;
const SAYS: f32 = 1.2;
/// No longer than this, whatever the graph.
const LONGEST: f32 = 100.;

#[derive(Clone, Copy, Debug)]
enum Place {
    Belt(usize, f32),
    /// And how long it has been worked on, or been first in line.
    Station(usize, f32),
}

#[derive(Clone, Copy, Debug)]
struct Item {
    at: Place,
    tone: Tone,
    /// Its number, from 0: every third is sent back once.
    n: usize,
    back: bool,
}

/// Made-up work going through a factory: found in batches, faster than it is fixed, so it piles up,
/// and then all of it landed. The same each time.
#[derive(Clone, Debug)]
pub struct Demo {
    factory: Factory,
    plan: Plan,
    /// Each belt's length, in plan units.
    long: Vec<f32>,
    ticks: usize,
    /// In the order they came to where they are.
    items: Vec<Item>,
    made: usize,
    /// How many items a routine finds a round.
    batch: usize,
    work: Work,
}

impl Demo {
    /// None: nothing to draw.
    pub fn of(factory: &Factory) -> Option<Demo> {
        let plan = Plan::of(factory)?;
        let routines = factory.stations.iter().filter(|station| matches!(station.kind, Kind::Routine { .. })).count();
        let mut demo = Demo {
            batch: FINDS.1,
            factory: factory.clone(),
            long: plan.belts.iter().map(|belt| long(belt)).collect(),
            work: Work { run: vec![0.; plan.belts.len()], ..Work::default() },
            plan,
            ticks: 0,
            items: Vec::new(),
            made: 0,
        };
        // No more than its slowest agent gets through in about a minute.
        let slowest = (0..factory.stations.len()).filter(|i| demo.writes(*i)).map(|i| demo.room(i)).min();
        if let Some(room) = slowest {
            demo.batch = (room * 8 / (routines * ROUNDS).max(1)).clamp(1, FINDS.1);
        }
        // No routine finds any: the user put some in a queue, one nothing leads to if there is one.
        let queues =
            factory.stations.iter().enumerate().filter(|(_, station)| matches!(station.kind, Kind::Queue { .. }));
        let led_to = |id: &str| factory.stations.iter().any(|station| station.to.iter().any(|(_, to)| to == id));
        let queue = queues.min_by_key(|(_, station)| led_to(&station.id)).map(|(i, _)| i);
        if let Some(queue) = queue.filter(|_| routines == 0) {
            (0..FINDS.1).for_each(|_| demo.make(Place::Station(queue, 0.)));
        }
        demo.look();
        Some(demo)
    }

    /// Whether it plays `factory` as it is now.
    pub fn plays(&self, factory: &Factory) -> bool {
        self.factory == *factory
    }

    pub fn work(&self) -> &Work {
        &self.work
    }

    /// In seconds from its start: how long it takes, to the last item landed, and the moment most waits, its still
    /// under Reduce Motion.
    pub fn ends(&self) -> (f32, f32) {
        let mut demo = self.clone();
        let mut most = (0, 0.);
        while !demo.over() {
            demo.step();
            let waiting = demo.work.held.iter().map(|held| held.waiting).sum();
            if waiting > most.0 {
                most = (waiting, demo.time());
            }
        }
        (demo.time() + 1., most.1)
    }

    /// On to `seconds` from its start; never back.
    pub fn to(&mut self, seconds: f32) {
        while self.time() + TICK <= seconds && !self.over() {
            self.step();
        }
    }

    fn time(&self) -> f32 {
        self.ticks as f32 * TICK
    }

    fn over(&self) -> bool {
        let routines =
            self.factory.stations.iter().filter(|station| matches!(station.kind, Kind::Routine { .. })).count();
        let found = routines == 0 || self.time() > ROUND * ROUNDS as f32 + LATER * (routines - 1) as f32;
        found && self.items.is_empty() || self.time() >= LONGEST
    }

    /// Whether station `i` is an agent that writes: it sends its work on, whatever it says.
    fn writes(&self, i: usize) -> bool {
        let station = &self.factory.stations[i];
        matches!(station.kind, Kind::Agent(_)) && station.to.iter().all(|(answer, _)| answer.is_none())
    }

    fn make(&mut self, at: Place) {
        self.items.push(Item { at, tone: Tone::Onward, n: self.made, back: false });
        self.made += 1;
    }

    fn belt(&self, from: usize, to: Option<usize>) -> Option<usize> {
        self.plan.belts.iter().position(|belt| (belt.from, belt.to) == (from, to))
    }

    fn station(&self, id: &str) -> Option<usize> {
        self.factory.stations.iter().position(|station| station.id == id)
    }

    /// How many items station `i` works on at once.
    fn room(&self, i: usize) -> usize {
        match &self.factory.stations[i].kind {
            Kind::Agent(agent) if !agent.read && agent.rounds.is_none() => {
                self.factory.limits.runs_at_once.map_or(1, |most| most.clamp(1, 3) as usize)
            }
            _ => 1,
        }
    }

    /// Where a routine is in its round, `None` once it finds no more: seconds in. Each starts a little later.
    fn round(&self, i: usize) -> Option<f32> {
        let before = |j: &usize| matches!(self.factory.stations[*j].kind, Kind::Routine { .. });
        let at = self.time() - (0..i).filter(before).count() as f32 * LATER;
        (at >= 0. && at < ROUND * ROUNDS as f32).then_some(at % ROUND)
    }

    fn step(&mut self) {
        self.ticks += 1;
        // What the routines found.
        for i in 0..self.factory.stations.len() {
            let Kind::Routine { .. } = self.factory.stations[i].kind else { continue };
            let (run, _, apart) = FINDS;
            let found = |at: f32| (((at - run) / apart + 1.).max(0.) as usize).min(self.batch);
            let Some(at) = self.round(i) else { continue };
            let more = found(at) - found((at - TICK).max(0.));
            let to = self.factory.stations[i].to.first().and_then(|(_, to)| self.station(to));
            if let Some(belt) = to.and_then(|to| self.belt(i, Some(to))) {
                (0..more).for_each(|_| self.make(Place::Belt(belt, 0.)));
            }
        }
        // The belts.
        let by = SPEED * self.plan.cell * TICK;
        let mut came = Vec::new();
        for item in std::mem::take(&mut self.items) {
            match item.at {
                Place::Belt(belt, gone) if gone + by < self.long[belt] => {
                    self.items.push(Item { at: Place::Belt(belt, gone + by), ..item })
                }
                Place::Belt(belt, _) => match self.plan.belts[belt].to {
                    Some(to) => came.push(Item { at: Place::Station(to, 0.), ..item }),
                    None => self.work.landed += 1,
                },
                Place::Station(..) => self.items.push(item),
            }
        }
        self.items.extend(came);
        for i in 0..self.factory.stations.len() {
            self.work_at(i);
        }
        self.look();
    }

    /// Station `i`'s first items worked on, and on their way once done.
    fn work_at(&mut self, i: usize) {
        let here = |item: &Item| matches!(item.at, Place::Station(at, _) if at == i);
        let first: Vec<usize> = (0..self.items.len()).filter(|n| here(&self.items[*n])).take(self.room(i)).collect();
        let mut gone = Vec::new();
        for n in first {
            let item = self.items[n];
            let Place::Station(_, spent) = item.at else { continue };
            let spent = spent + TICK;
            self.items[n].at = Place::Station(i, spent);
            let to = &self.factory.stations[i].to;
            let (needs, to) = match &self.factory.stations[i].kind {
                Kind::Gate { auto } => (if *auto { 0.3 } else { SAYS }, None),
                Kind::Queue { auto } => (if *auto { 0.3 } else { SAYS }, to.first()),
                Kind::Routine { .. } => (0., to.first()),
                Kind::Agent(_) => {
                    let sent_back = item.n % 3 == 1 && !item.back;
                    let answer = if sent_back { Answer::Changes } else { Answer::Approve };
                    let way = to.iter().find(|(said, _)| said.is_none_or(|said| said == answer));
                    (if self.writes(i) { WRITES } else { READS }, way)
                }
            };
            let answer = to.and_then(|(answer, _)| *answer);
            let next = to.and_then(|(_, to)| self.station(to));
            // A queue lets the next out once there is room for it.
            let queue = matches!(self.factory.stations[i].kind, Kind::Queue { .. });
            let full = queue && next.is_some_and(|next| self.bound(next) >= self.room(next));
            if spent < needs || full {
                continue;
            }
            let gate = matches!(self.factory.stations[i].kind, Kind::Gate { .. });
            let tone = match answer {
                Some(Answer::Changes) => Tone::Back,
                _ if gate => Tone::Landing,
                _ => Tone::Onward,
            };
            let belt = if gate { self.belt(i, None) } else { next.and_then(|next| self.belt(i, Some(next))) };
            gone.push((n, belt, tone));
        }
        for (n, belt, tone) in gone.into_iter().rev() {
            let item = self.items.remove(n);
            match belt {
                Some(belt) => {
                    let back = item.back || tone == Tone::Back;
                    self.items.push(Item { at: Place::Belt(belt, 0.), tone, back, ..item });
                }
                // No repository to go into, or a way to nowhere.
                None => self.work.landed += usize::from(tone == Tone::Landing),
            }
        }
    }

    /// How many items are at station `i` or on their way there.
    fn bound(&self, i: usize) -> usize {
        let there = |item: &&Item| match item.at {
            Place::Belt(belt, _) => self.plan.belts[belt].to == Some(i),
            Place::Station(at, _) => at == i,
        };
        self.items.iter().filter(there).count()
    }

    /// `work`, from where the items are.
    fn look(&mut self) {
        let on = |item: &Item| match item.at {
            Place::Belt(belt, gone) => Some(Moving { belt, gone, tone: item.tone }),
            Place::Station(..) => None,
        };
        self.work.moving = self.items.iter().filter_map(on).collect();
        for moving in &self.work.moving {
            self.work.run[moving.belt] = self.time() * SPEED * self.plan.cell;
        }
        let held = |i: usize| {
            let here = self.items.iter().filter(|item| matches!(item.at, Place::Station(at, _) if at == i)).count();
            match &self.factory.stations[i].kind {
                Kind::Routine { .. } => {
                    let running = self.round(i).is_some_and(|at| at < FINDS.0);
                    Held { running, ..Held::default() }
                }
                Kind::Agent(_) => {
                    let working = here.min(self.room(i));
                    let running = working > 0;
                    Held { working, waiting: here - working, yours: 0, running }
                }
                Kind::Queue { auto } | Kind::Gate { auto } => {
                    Held { waiting: here, yours: if *auto { 0 } else { here }, ..Held::default() }
                }
            }
        };
        self.work.held = (0..self.factory.stations.len()).map(held).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factories::{Agent, Limits, Station, Worktree};

    fn factory() -> Factory {
        let agent = |rounds| {
            Kind::Agent(Agent {
                name: Some("a".into()),
                model: None,
                read: false,
                worktree: Worktree::New,
                machine: None,
                unasked: false,
                timeout_ms: None,
                attempts: None,
                rounds,
            })
        };
        let station = |id: &str, kind, to: &[(Option<Answer>, &str)]| Station {
            id: id.into(),
            kind,
            to: to.iter().map(|(answer, to)| (*answer, to.to_string())).collect(),
            prompt: None,
            output: Vec::new(),
            lines: None,
        };
        let routine = || Kind::Routine { name: "n".into(), external: false };
        let answers = [(Some(Answer::Approve), "land"), (Some(Answer::Changes), "fix")];
        Factory {
            repo: Some("/code/app".into()),
            limits: Limits { runs_at_once: Some(2), ..Limits::default() },
            stations: vec![
                station("e2e", routine(), &[(None, "backlog")]),
                station("logs", routine(), &[(None, "backlog")]),
                station("backlog", Kind::Queue { auto: false }, &[(None, "fix")]),
                station("fix", agent(None), &[(None, "review")]),
                station("review", agent(Some(2)), &answers),
                station("land", Kind::Gate { auto: false }, &[]),
            ],
            ..Factory::default()
        }
    }

    #[test]
    fn a_demos_work_piles_up_in_the_backlog_then_all_of_it_lands() {
        let mut demo = Demo::of(&factory()).unwrap();
        let (seconds, fullest) = demo.ends();
        assert!((40. ..LONGEST).contains(&seconds), "{seconds}");
        demo.to(2.);
        assert!(demo.work().held(0).running && demo.work().moving.is_empty(), "it looks first");
        demo.to(fullest);
        let backlog = demo.work().held(2);
        assert!(backlog.waiting >= 6 && backlog.yours == backlog.waiting, "{backlog:?} at {fullest}");
        assert!(demo.work().held(3).working <= 2);
        let (mut back, mut most) = (false, 0);
        while demo.time() + 1. < seconds {
            demo.step();
            back |= demo.work().moving.iter().any(|moving| moving.tone == Tone::Back);
            most = most.max(demo.work().held(3).working);
        }
        assert!(back && most == 2, "some are sent back, two fixed at once");
        assert_eq!((demo.work().landed, demo.items.len()), (demo.made, 0), "none is lost");
        assert_eq!(demo.made, FINDS.1 * ROUNDS * 2);
    }

    #[test]
    fn a_demo_of_any_graph_ends() {
        let mut looped = factory();
        looped.stations[4].to = vec![(None, "fix".into())];
        assert!(Demo::of(&looped).unwrap().ends().0 <= LONGEST + 2., "round for ever");
        let mut torn = factory();
        torn.stations[3].to[0].1 = "gone".into();
        assert!(Demo::of(&torn).unwrap().ends().0 < LONGEST);
        let mut by_hand = factory();
        by_hand.repo = None;
        by_hand.stations.drain(..2);
        let mut demo = Demo::of(&by_hand).unwrap();
        demo.to(LONGEST);
        assert_eq!(demo.work().landed, FINDS.1, "what the user put in the queue");
        // Its entry, not a queue further on that the file names first.
        let mut on = by_hand.clone();
        let agent = on.stations[1].clone();
        let mut late = on.stations[0].clone();
        (late.id, on.stations[1].to) = ("late".into(), vec![(None, "late".into())]);
        late.to = agent.to;
        on.stations.insert(0, late);
        let demo = Demo::of(&on).unwrap();
        assert_eq!([0, 1].map(|i| demo.work().held(i).count()), [0, FINDS.1]);
        assert!(!demo.plays(&factory()) && Demo::of(&Factory::default()).is_none());
    }

    #[test]
    fn a_demo_finds_no_more_than_its_agents_get_through() {
        for (more, most) in [(0, None), (1, None), (2, None), (0, Some(2)), (2, Some(1)), (2, Some(3))] {
            let mut factory = factory();
            factory.limits.runs_at_once = most;
            for n in 0..more {
                let again = Station { id: format!("again{n}"), ..factory.stations[0].clone() };
                factory.stations.insert(0, again);
            }
            let mut demo = Demo::of(&factory).unwrap();
            let (seconds, fullest) = demo.ends();
            assert!(seconds < LONGEST, "{more} more, {most:?} at once: {seconds}");
            demo.to(fullest);
            assert!(demo.work().held(2 + more).waiting >= 2, "{more} more, {most:?} at once: it piles up");
            demo.to(seconds);
            assert_eq!((demo.work().landed, demo.items.len()), (demo.made, 0), "{more} more, {most:?} at once");
        }
    }

    #[test]
    fn a_routines_own_run_lights_its_station_alone() {
        let work =
            Work::now(&factory(), None, |station| matches!(station.kind, Kind::Routine { .. }), |_| false, |_, _| true);
        assert_eq!([0, 1, 2].map(|i| work.held(i).running), [true, true, false]);
        assert_eq!(Work::now(&factory(), None, |_| false, |_| false, |_, _| true).held(0), Held::default());
    }
}
