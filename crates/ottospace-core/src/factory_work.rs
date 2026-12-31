//! Work in a factory's city (`factory_city`): what rides its belts, what each station holds, who is at
//! work. A routine's own run lights its station, the rest is what its log says, and `Demo` plays made-up items.

use crate::factories::{Answer, Factory, Kind, Station};
use crate::factory_city::Plan;
use crate::factory_log::{PacketId, State};

/// What the city shows of its work at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Work {
    pub moving: Vec<Moving>,
    /// One a station; none: nothing is known of any.
    pub held: Vec<Held>,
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
    /// Sent back by a reviewer.
    Back,
    Landing,
}

/// What a station holds: a floor on its building for each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub working: usize,
    pub waiting: usize,
    /// What waits, waits for the user.
    pub yours: bool,
    /// It is at work: how far up its walls the light is, 0 to 1. 1: all of them, as a real run shows.
    pub running: Option<f32>,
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
        runs: impl Fn(&str) -> bool,
        at_work: impl Fn(PacketId) -> bool,
    ) -> Work {
        let held = |station: &Station| match &station.kind {
            Kind::Routine { name, .. } if runs(name) => Held { running: Some(1.), ..Held::default() },
            Kind::Queue { auto } => {
                let waiting = log.map_or(0, |log| log.queued(factory, &station.id).len());
                // Sent to a station that went from the file: the user stops it here.
                let lost = log.map_or(0, |log| log.sent(factory, &station.id).len());
                Held { waiting: waiting + lost, yours: !auto && waiting > 0 || lost > 0, ..Held::default() }
            }
            // Past a queue nothing goes on by itself yet: what waits, waits for the user.
            _ => {
                let Some(log) = log else { return Held::default() };
                let sent = log.sent(factory, &station.id).into_iter();
                let (working, asks): (Vec<_>, Vec<_>) = sent.partition(|(packet, _)| at_work(packet.id));
                let waiting = asks.len() + log.queued(factory, &station.id).len();
                let running = (!working.is_empty()).then_some(1.);
                Held { working: working.len(), waiting, yours: waiting > 0, running }
            }
        };
        Work { held: factory.stations.iter().map(held).collect(), ..Work::default() }
    }

    pub fn held(&self, station: usize) -> Held {
        self.held.get(station).copied().unwrap_or_default()
    }
}

/// Seconds a step.
const TICK: f32 = 1. / 30.;
/// Cells a second on a belt.
const SPEED: f32 = 1.1;
/// A routine runs, then hands on what it found, one after another; then again. At most so many (`batch`).
const FINDS: (f32, usize, f32) = (4., 4, 0.8);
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
        let long = |way: &[[f32; 2]]| way.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
        let routines = factory.stations.iter().filter(|station| matches!(station.kind, Kind::Routine { .. })).count();
        let mut demo = Demo {
            batch: FINDS.1,
            factory: factory.clone(),
            long: plan.belts.iter().map(|belt| long(&belt.way)).collect(),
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
            let up = |every: f32| Some(self.time() / every % 1.);
            match &self.factory.stations[i].kind {
                Kind::Routine { .. } => {
                    let running = self.round(i).filter(|at| *at < FINDS.0).and_then(|_| up(1.2));
                    Held { running, ..Held::default() }
                }
                Kind::Agent(_) => {
                    let working = here.min(self.room(i));
                    let running = (working > 0).then(|| up(1.2)).flatten();
                    Held { working, waiting: here - working, yours: false, running }
                }
                Kind::Queue { auto } | Kind::Gate { auto } => {
                    Held { waiting: here, yours: here > 0 && !auto, ..Held::default() }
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
        assert!(demo.work().held(0).running.is_some() && demo.work().moving.is_empty(), "it looks first");
        demo.to(fullest);
        let backlog = demo.work().held(2);
        assert!(backlog.waiting >= 6 && backlog.yours, "{backlog:?} at {fullest}");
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
        let work = Work::now(&factory(), None, |name| name == "n", |_| false);
        assert_eq!([0, 1, 2].map(|i| work.held(i).running), [Some(1.), Some(1.), None]);
        assert_eq!(Work::now(&factory(), None, |_| false, |_| false).held(0), Held::default());
    }
}
