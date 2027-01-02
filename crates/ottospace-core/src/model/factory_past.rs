//! A factory's past (`docs/ai/factories.md`, "Replay"): its city as of any entry of its log, played on from there, and
//! how one packet came about. It changes nothing: what is so stays so behind it.

use std::sync::Arc;

use super::*;
use crate::factories::{Decision, Factory};
use crate::factory_city::{Canvas, Step};
use crate::factory_log::{Entry, Event, How, PacketId, State, Tag};
use crate::factory_work::Rides;

/// One entry in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Its number in the log: a try's, where it ended.
    pub n: u64,
    /// Where it began.
    pub from: u64,
    pub at: u64,
    pub said: String,
    /// What was found, asked or answered. Not ours: a clone's or an outsider's words may be in it.
    pub more: String,
    /// The try whose conversation it is of.
    pub attempt: Option<u32>,
}

impl Event {
    /// The packet it is of. None: of several, or of none.
    pub fn packet(&self) -> Option<PacketId> {
        match self {
            Event::Found { .. } | Event::On(_) | Event::Off => None,
            Event::Added { packet, .. }
            | Event::Urgent { packet, .. }
            | Event::Rejected { packet }
            | Event::Started { packet, .. }
            | Event::Ended { packet, .. }
            | Event::Finished { packet }
            | Event::Land { packet, .. }
            | Event::Tag { packet, .. }
            | Event::Back { packet, .. }
            | Event::Merged { packet } => Some(*packet),
        }
    }

    /// How many packets it adds.
    fn adds(&self) -> PacketId {
        match self {
            Event::Added { .. } => 1,
            Event::Found { packets, .. } => packets.len() as PacketId,
            _ => 0,
        }
    }

    /// Worth a moment of its own as it plays: the city looks another.
    fn shows(&self) -> bool {
        let nothing = matches!(self, Event::Found { packets, .. } if packets.is_empty());
        !nothing && !matches!(self, Event::On(_) | Event::Off | Event::Tag { .. } | Event::Urgent { .. })
    }
}

/// Where entry `n` is in its log: they are numbered from 1, with no gap.
fn place(n: u64) -> Option<usize> {
    usize::try_from(n).ok()?.checked_sub(1)
}

/// The entries of packet `id`, from what it came of on, each with its place in the log.
fn trail(entries: &[Entry], id: PacketId) -> Vec<usize> {
    let mut packets = 0;
    let mut mine = |entry: &Entry| {
        let before = packets;
        packets += entry.event.adds();
        entry.event.packet() == Some(id) || (before + 1..=packets).contains(&id)
    };
    entries.iter().enumerate().filter_map(|(i, entry)| mine(entry).then_some(i)).collect()
}

/// Entry `i` in words, as of packet `id` if one is given.
fn line(entries: &[Entry], i: usize, id: Option<PacketId>) -> Option<Line> {
    let Entry { n, at, event } = entries.get(i)?;
    // The try it ends, or is of.
    let run = || {
        entries[..=i].iter().rev().find_map(|entry| match &entry.event {
            Event::Started { packet, station, attempt, .. } if event.packet() == Some(*packet) => {
                Some((station, *attempt))
            }
            _ => None,
        })
    };
    let (mut more, mut attempt) = (String::new(), None);
    let said = match event {
        Event::Added { station, .. } => format!("You put it in {station}"),
        Event::Found { from, packets, said, .. } => {
            let before: PacketId = entries[..i].iter().map(|entry| entry.event.adds()).sum();
            let one = id.and_then(|id| packets.get(id.checked_sub(before + 1)? as usize));
            more = [one.map_or("", |one| &one.about), said]
                .into_iter()
                .filter(|said| !said.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            match (one, packets.len()) {
                (Some(_), _) => format!("{from} found it"),
                (_, 0) => format!("{from} found nothing new"),
                (_, many) => format!("{from} found {many}"),
            }
        }
        Event::Urgent { on: true, .. } => "You put it first".into(),
        Event::Urgent { .. } => "You put it back in its turn".into(),
        Event::Rejected { .. } => "You refused it".into(),
        Event::On(_) => "You turned the factory on".into(),
        Event::Off => "You turned the factory off".into(),
        Event::Started { station, asked, attempt: n, .. } => {
            (more, attempt) = (asked.clone(), Some(*n));
            format!("{station} starts")
        }
        Event::Ended { how, said, decision, findings, .. } => {
            let (station, n) = run()?;
            attempt = Some(n);
            more = std::iter::once(said.clone())
                .chain(findings.iter().map(|one| format!("- {one}")))
                .collect::<Vec<_>>()
                .join("\n");
            match (how, decision) {
                (How::Done, Some(Decision::Approve)) => format!("{station} approves"),
                (How::Done, Some(Decision::Changes)) => format!("{station} sends it back"),
                (How::Done, Some(Decision::Escalate)) => format!("{station} leaves it to you"),
                (How::Done, None) => format!("{station} is done"),
                (How::Failed, _) => format!("{station} could not do it"),
                (How::Stopped, _) => format!("{station} was stopped"),
            }
        }
        Event::Finished { .. } => "You took it out".into(),
        Event::Land { auto: true, .. } => "To be merged, by itself".into(),
        Event::Land { .. } => "You said: land".into(),
        Event::Tag { tag: Tag::Asked, .. } => "Its label is asked for".into(),
        Event::Tag { tag: Tag::On, .. } => "Labelled: whoever merges may".into(),
        Event::Tag { tag: Tag::Off, .. } => "Its label is off".into(),
        Event::Back { to, why, user, .. } => {
            more = why.clone();
            match (to, user) {
                (Some(to), true) => format!("You sent it back to {to}"),
                (Some(to), false) => format!("Back to {to}"),
                (None, _) => "It waits for you".into(),
            }
        }
        Event::Merged { .. } => "Merged".into(),
    };
    Some(Line { n: *n, from: *n, at: *at, said, more, attempt })
}

impl Canvas {
    /// The entry it is shown as of. None: as it is now.
    pub fn at(&self) -> Option<u64> {
        self.then.as_ref().map(|then| then.last_entry())
    }
}

impl Model {
    /// All that was written of `factory`, oldest first.
    pub fn factory_entries(&self, factory: &Factory) -> &[Entry] {
        self.factories.entries.get(&factory.file).map_or(&[], Vec::as_slice)
    }

    /// `factory`'s work as `pane` shows it: as it was then, or is.
    pub fn factory_seen(&self, pane: PaneId, factory: &Factory) -> Option<&State> {
        let then = self.factories.canvases.get(&pane).filter(|canvas| canvas.file == factory.file);
        then.and_then(|canvas| canvas.then.as_deref()).or_else(|| self.factory_log(factory))
    }

    /// How packet `id` came about, and what became of it, in order, as `pane` shows it: a line a try, and that under way
    /// at the moment on show says no more than was known.
    pub fn factory_trail(&self, pane: PaneId, factory: &Factory, id: PacketId) -> Vec<Line> {
        let entries = self.factory_entries(factory);
        let at = self.factory_canvas(pane).at();
        let mut lines: Vec<Line> = Vec::new();
        for i in trail(entries, id) {
            let Some(line) = line(entries, i, Some(id)) else { continue };
            match (&entries[i].event, lines.last_mut()) {
                // Its label is how it is merged, not what became of it.
                (Event::Tag { .. }, _) => {}
                (Event::Ended { .. }, Some(last)) if last.attempt == line.attempt => {
                    last.n = line.n;
                    if at.is_none_or(|at| !(last.from..line.n).contains(&at)) {
                        let asked = std::mem::take(&mut last.more);
                        last.said = line.said;
                        last.more = [line.more, format!("It was asked:\n{asked}")].join("\n\n");
                    }
                }
                _ => lines.push(line),
            }
        }
        lines
    }

    /// What `pane` shows as just done: in words, and whose title if it is one packet's.
    pub fn factory_moment(&self, pane: PaneId, factory: &Factory) -> Option<(Line, Option<String>)> {
        let canvas = self.factory_canvas(pane);
        let then = canvas.then.as_ref()?;
        let entries = self.factory_entries(factory);
        let i = place(then.last_entry())?;
        let title = entries[i].event.packet().and_then(|id| Some(then.packet(id)?.title.clone()));
        Some((line(entries, i, None)?, title))
    }

    /// What moves as the entry `pane` shows comes to be.
    pub fn factory_moves(&self, pane: PaneId, factory: &Factory) -> Option<Rides> {
        let at = self.factory_canvas(pane).at()?;
        let entries = self.factory_entries(factory);
        let i = place(at)?;
        Rides::of(factory, &State::replay(&entries[..i]).ok()?, &entries[i])
    }

    /// `step`, if it is of the past `pane` shows: true.
    pub(super) fn factory_replay(&mut self, pane: PaneId, step: &Step) -> bool {
        let Some(factory) = self.factory_shown(pane) else { return false };
        if !matches!(step, Step::Moment(_) | Step::Play(_) | Step::Next(_)) {
            return false;
        }
        let canvas = self.factory_canvas(pane);
        let entries = self.factory_entries(factory);
        let last = entries.last().map_or(0, |entry| entry.n);
        // Where it stops as it plays: at each that shows, or those of the packet whose trail is open.
        let stops: Vec<u64> = {
            let all: Vec<usize> = canvas.trail.map_or_else(|| (0..entries.len()).collect(), |id| trail(entries, id));
            all.into_iter().filter(|i| entries[*i].event.shows()).map(|i| entries[i].n).collect()
        };
        let after = |at: u64| stops.iter().copied().find(|n| *n > at);
        // None: as it is now. Else as of that entry, and whether it plays on.
        let (to, plays) = match step {
            Step::Moment(to) => (to.map(|n| n.max(1)).filter(|n| *n < last), false),
            Step::Play(false) => (canvas.at().filter(|at| *at < last), false),
            Step::Play(true) => {
                // From now: the packet's start, or the last that was found.
                let found = |n: &&u64| {
                    let entry = place(**n).and_then(|i| entries.get(i));
                    entry.is_some_and(|entry| matches!(entry.event, Event::Found { .. }))
                };
                let found = stops.iter().rev().find(found).filter(|_| canvas.trail.is_none());
                let to = match canvas.at() {
                    Some(at) => after(at),
                    None => found.or(stops.first()).copied(),
                };
                (to.or(canvas.at()), to.is_some())
            }
            // The one it played is over: a click since goes first.
            Step::Next(at) if canvas.plays && canvas.at() == Some(*at) => match after(*at) {
                Some(next) => (Some(next), true),
                None => (Some(*at).filter(|at| canvas.trail.is_some() && *at < last), false),
            },
            _ => return true,
        };
        let then = to.and_then(|to| Some(Arc::new(State::replay(entries.get(..to as usize)?).ok()?)));
        let plays = plays && then.is_some();
        if let Some(canvas) = self.factory_canvas_mut(pane) {
            (canvas.then, canvas.plays, canvas.demo) = (then, plays, false);
        }
        true
    }

    /// `file`'s log was read: what its panes show of its past is of another.
    pub(crate) fn factory_entries_read(&mut self, file: &str, entries: Option<Vec<Entry>>) {
        for canvas in self.factories.canvases.values_mut().filter(|canvas| canvas.file == file) {
            (canvas.then, canvas.plays, canvas.trail) = (None, false, None);
        }
        match entries {
            Some(entries) => self.factories.entries.insert(file.into(), entries),
            None => self.factories.entries.remove(file),
        };
    }

    /// The conversation of try `attempt` at packet `id`, if its task is still there.
    pub fn packet_try(&self, file: &str, id: PacketId, attempt: u32) -> Option<TaskId> {
        let of = |task: &&Task| {
            task.packet.as_ref().is_some_and(|of| of.factory == file && of.packet == id && of.attempt == attempt)
        };
        self.tasks.list.iter().find(of).map(|task| task.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::factory_run::tests::{City, FILE, decided, given, reviewed};
    use crate::model::{Action, Origin};

    /// Packet 1 fixed, sent back once, fixed again and approved.
    fn lived() -> City {
        let mut city = City::on_of(reviewed());
        city.commit = Some("c1".into());
        let effects = city.step(Step::Start(1));
        city.made(&effects);
        let rounds = [(2_000, Decision::Changes, &["the menu is cut"][..]), (4_000, Decision::Approve, &[])];
        for (now, decision, found) in rounds {
            let fix = city.agent();
            city.answer(fix, given(true, &[]));
            city.tick(now);
            let review = city.agent();
            let said = crate::model::factory_run::Given { head: city.commit.clone(), ..decided(decision, found) };
            city.answer(review, said);
            city.tick(now + 1_000);
        }
        assert_eq!(city.state().packet(1).unwrap().station, "land");
        city
    }

    fn canvas(city: &City) -> Canvas {
        city.m.factory_canvas(city.pane)
    }

    fn trail_of(city: &City) -> Vec<Line> {
        city.m.factory_trail(city.pane, &city.m.factories.listed[0], 1)
    }

    #[test]
    fn a_trail_says_how_a_packet_came_about_in_order() {
        let city = lived();
        let lines = trail_of(&city);
        let said: Vec<&str> = lines.iter().map(|line| line.said.as_str()).collect();
        let (first, rest) = said.split_first().unwrap();
        assert!(first.starts_with("You put it in"), "{first}");
        assert_eq!(rest, ["fix is done", "review sends it back", "fix is done", "review approves"]);
        let more = &lines[2].more;
        assert!(more.contains("- the menu is cut") && more.contains("It was asked:"), "{more}");
        // Each try has a conversation of its own.
        assert_eq!(lines.iter().filter_map(|line| line.attempt).collect::<Vec<_>>(), [1, 2, 3, 4]);
        let task = |attempt| city.m.packet_try(FILE, 1, attempt);
        assert!(task(1).is_some() && task(1) != task(2) && task(9).is_none());
    }

    #[test]
    fn one_found_with_others_has_a_trail_of_its_own() {
        let found = |title: &str| crate::factory_log::Finding {
            title: title.into(),
            key: title.into(),
            about: format!("about {title}"),
        };
        let event = Event::Found {
            from: "e2e".into(),
            to: "todo".into(),
            external: false,
            packets: vec![found("a"), found("b")],
            known: 0,
            over: 0,
            failed: false,
            said: "Two fail".into(),
        };
        let added = State::default().add("todo", "mine", 1).unwrap();
        let entries = [added, Entry { n: 2, at: 2, event }];
        assert_eq!((trail(&entries, 1), trail(&entries, 3)), (vec![0], vec![1]));
        let line = |id| line(&entries, 1, id).unwrap();
        assert_eq!((line(Some(3)).said, line(Some(3)).more), ("e2e found it".into(), "about b\n\nTwo fail".into()));
        assert_eq!(line(None).said, "e2e found 2");
    }

    #[test]
    fn a_moment_is_as_it_was_and_changes_nothing() {
        let mut city = lived();
        let (now, factory) = (city.state().clone(), city.m.factories.listed[0].clone());
        let started = trail_of(&city)[1].from;
        city.step(Step::Moment(Some(started)));
        let then = city.m.factory_seen(city.pane, &factory).unwrap().packet(1).unwrap().clone();
        assert_eq!(then.run.unwrap().station, "fix");
        assert_eq!(*city.state(), now);
        // No order is taken there, but to turn it off.
        for step in [Step::Finish(1), Step::Reject { packet: 1 }, Step::Write("todo".into()), Step::Power(true)] {
            assert_eq!(city.step(step.clone()), [], "{step:?}");
        }
        assert!(city.m.inline_input.is_none());
        // Its last is now.
        city.step(Step::Moment(Some(now.last_entry())));
        assert_eq!(canvas(&city).at(), None);
        city.step(Step::Moment(Some(0)));
        assert_eq!(canvas(&city).at(), Some(1));
        city.step(Step::Moment(None));
        assert_eq!(canvas(&city).at(), None);
    }

    #[test]
    fn it_plays_on_to_now_and_a_trail_to_its_end() {
        let mut city = lived();
        // All of it, the packet still in its queue too; then one's own.
        for (trail, stops) in [(None, 10), (Some(1), 9)] {
            city.step(Step::Trail(trail));
            city.step(Step::Play(true));
            let mut seen = Vec::new();
            while let Some(at) = canvas(&city).at().filter(|_| canvas(&city).plays) {
                seen.push(at);
                assert!(seen.len() < 50);
                let next = Action::FactoryStep { pane: city.pane, step: Step::Next(at) };
                // Said twice, it goes on once.
                city.send(next.clone().sent_by(Origin::System));
                city.send(next.sent_by(Origin::System));
            }
            assert_eq!(seen.len(), stops, "{trail:?}: {seen:?}");
            assert!(seen.is_sorted() && canvas(&city).at().is_none(), "{trail:?}");
        }
        // Held, it stays; what ends after that moves nothing.
        city.step(Step::Play(true));
        let at = canvas(&city).at();
        city.step(Step::Play(false));
        city.send(Action::FactoryStep { pane: city.pane, step: Step::Next(at.unwrap()) }.sent_by(Origin::System));
        assert_eq!((canvas(&city).at(), canvas(&city).plays), (at, false));
        city.step(Step::Play(true));
        assert!(canvas(&city).at() > at);
    }

    #[test]
    fn what_moved_then_moves_again() {
        let mut city = lived();
        let factory = city.m.factories.listed[0].clone();
        let back = |entry: &&Entry| matches!(entry.event, Event::Ended { decision: Some(Decision::Changes), .. });
        let back = city.m.factory_entries(&factory).iter().find(back).unwrap().n;
        city.step(Step::Moment(Some(back)));
        assert!(city.m.factory_moves(city.pane, &factory).is_some(), "sent back, by its belt");
        let (line, title) = city.m.factory_moment(city.pane, &factory).unwrap();
        assert_eq!(line.said, "review sends it back");
        assert!(title.is_some());
    }

    #[test]
    fn a_try_under_way_then_does_not_say_how_it_ends() {
        let mut city = lived();
        let review = trail_of(&city)[2].clone();
        assert!(review.from < review.n);
        city.step(Step::Moment(Some(review.from)));
        let then = &trail_of(&city)[2];
        assert_eq!(then.said, "review starts");
        assert!(!then.more.contains("the menu is cut"), "{}", then.more);
        city.step(Step::Moment(Some(review.n)));
        assert_eq!(trail_of(&city)[2], review);
    }

    #[test]
    fn a_log_read_again_ends_its_past() {
        let mut city = lived();
        city.step(Step::Trail(Some(1)));
        city.step(Step::Moment(Some(2)));
        let entries = city.m.factory_entries(&city.m.factories.listed[0]).to_vec();
        city.send(Action::SetFactoryLog { file: FILE.into(), log: Ok(entries) }.sent_by(Origin::System));
        assert_eq!((canvas(&city).at(), canvas(&city).trail), (None, None));
        city.step(Step::Trail(Some(99)));
        assert_eq!(canvas(&city).trail, None, "no such packet");
    }

    #[test]
    fn esc_closes_its_card_then_leaves_its_past() {
        let mut city = lived();
        city.step(Step::Trail(Some(1)));
        city.step(Step::Moment(Some(2)));
        let esc = |city: &mut City| city.send(Action::ViewerKey { key: "escape".into() }.sent_by(Origin::User));
        esc(&mut city);
        assert!(!canvas(&city).card() && canvas(&city).at() == Some(2));
        esc(&mut city);
        assert_eq!(canvas(&city).at(), None);
        assert!(!city.m.city_takes("escape"));
    }
}
