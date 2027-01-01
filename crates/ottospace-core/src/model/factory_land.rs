//! A factory's gate (`gate: ready-to-land`): work its reviewer approved is handed to whoever merges. The factory never
//! merges: once the user (`release: ask`) or the gate itself (`release: auto`) says so, and GitHub shows the reviewed
//! commit, its checks and the base branch green, its pull request is made ready and labelled. Anything else sends it
//! back, told why. Each step is in the log before it is done on GitHub, and each look at GitHub sets right what a quit
//! or a lost answer left.

use crate::factories::{Decision, Factory, Kind, Station};
use crate::factory_city::Step;
use crate::factory_log::{Entry, Event, MAX_TITLE, Packet, PacketId, State, Tag};
use crate::model::factory_run::Power;
use crate::prs::Checks;
use crate::{Effect, Model};

/// The label that says a pull request may be merged.
pub const LABEL: &str = "ready-to-land";

/// How often the pull requests at a gate are looked at.
pub const LOOK_MS: u64 = 60_000;

/// At most so many failed checks are named.
const MAX_NAMED: usize = 5;

/// A pull request the shell is to look at on GitHub: again at once when any of this changes, else every `LOOK_MS`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watched {
    pub file: String,
    pub packet: PacketId,
    /// `owner/name#7`, or `#7` in the repository's own.
    pub pr: String,
    pub repo: String,
    /// The worktree it was made in, if it is there.
    pub dir: Option<String>,
    pub landing: bool,
    pub tag: Tag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    Open,
    Merged,
    Closed,
}

/// A pull request as GitHub has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub stands: Stands,
    /// The user opened it.
    pub mine: bool,
    pub draft: bool,
    pub labelled: bool,
    pub head: String,
    /// The commit of its worktree here.
    pub here: Option<String>,
    /// None: GitHub does not know yet.
    pub conflicts: Option<bool>,
    pub checks: Checks,
    pub failed: Vec<String>,
    /// A check of the base branch's last commit failed.
    pub base_red: bool,
    pub base: String,
    /// `base` is the repository's default branch.
    pub base_default: bool,
    /// Its last comment by the user or one who may write to the repository: nobody else's is told to an agent.
    pub comment: Option<String>,
}

/// Why a pull request could not be looked at, or not labelled. `stays`: another look will not do; the user's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unseen {
    pub why: String,
    pub stays: bool,
}

impl Look {
    /// It may be labelled: as the core decides, and the shell again right before. Of commit `head` alone. A base whose
    /// checks still run is not red.
    pub fn clear(&self, head: &str) -> bool {
        let green = matches!(self.checks, Checks::Passing | Checks::None);
        let same = self.stands == Stands::Open && self.mine && self.head == head;
        same && green && self.conflicts == Some(false) && !self.base_red
    }
}

/// What a look asks for.
#[derive(Debug, PartialEq)]
enum Next {
    Log(Event),
    /// Ready and labelled, or a draft with no label.
    Tag(bool),
}

/// A line of a packet's card at its gate. `Some(true)`: as it should be; `Some(false)`: not; None: it waits.
pub type Said = (Option<bool>, String);

fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

fn gate(station: &Station) -> Option<bool> {
    match station.kind {
        Kind::Gate { auto } => Some(auto),
        _ => None,
    }
}

/// Where `packet`'s reviewer sends changes.
fn fixes<'a>(factory: &'a Factory, packet: &Packet) -> Option<&'a String> {
    factory.station(&packet.review.as_ref()?.station)?.next(Some(Decision::Changes))
}

/// `packet` off its gate, back to be worked on, told `why`. Nowhere to go: it stays, the user's.
fn back_to_fix(factory: &Factory, packet: &Packet, why: String, user: bool) -> Event {
    Event::Back { packet: packet.id, to: fixes(factory, packet).cloned(), why, user }
}

/// What `look` asks for, of `packet` at `at`, its gate (None: it is elsewhere). `on`: the factory is.
fn next(factory: &Factory, at: Option<&Station>, packet: &Packet, look: &Look, on: bool) -> Option<Next> {
    let id = packet.id;
    let log = |event| Some(Next::Log(event));
    let stay = |why: &str| log(Event::Back { packet: id, to: None, why: why.into(), user: false });
    let here = at.and_then(gate).filter(|_| packet.open());
    let tagged = packet.tag != Tag::Off;
    if look.stands == Stands::Merged {
        return match packet.open() && (here.is_some() || packet.landing || tagged) {
            true => log(Event::Merged { packet: id }),
            false => tagged.then_some(Next::Log(Event::Tag { packet: id, tag: Tag::Off })),
        };
    }
    let open = look.stands == Stands::Open;
    if packet.landing && here.is_none() {
        return stay("Its gate left the file");
    }
    if packet.landing && !open {
        return stay("Its pull request was closed");
    }
    // No longer to be merged: its label goes, and it is a draft again, before anything else. Closed, the label alone: it
    // may be opened again.
    if !packet.landing && tagged {
        return match look.labelled || open && !look.draft {
            true => Some(Next::Tag(false)),
            false => log(Event::Tag { packet: id, tag: Tag::Off }),
        };
    }
    let auto = here?;
    if packet.held.is_some() || !on && !packet.landing {
        return None;
    }
    if !open {
        return stay("Its pull request was closed");
    }
    let review = packet.review.as_ref().filter(|review| review.decision == Decision::Approve)?;
    let commit = review.commit.as_ref()?;
    let fix = |why: String| log(back_to_fix(factory, packet, why, false));
    if !look.mine {
        return stay("Its pull request is not yours");
    }
    if look.head != *commit {
        // What is there is here too: read again. Else one of the two lacks work.
        if look.here.as_ref() == Some(&look.head) && factory.station(&review.station).is_some() {
            let why = format!("It changed since its review: now at {}", short(&look.head));
            return log(Event::Back { packet: id, to: Some(review.station.clone()), why, user: false });
        }
        let (there, was) = (short(&look.head), short(commit));
        return fix(format!(
            "Its pull request is at {there}, the reviewed work at {was}: bring the two together, losing neither, and push"
        ));
    }
    if look.conflicts == Some(true) {
        return fix(format!("It conflicts with {}: merge that in, and push", look.base));
    }
    if look.checks == Checks::Failing {
        let named: Vec<&str> = look.failed.iter().take(MAX_NAMED).map(String::as_str).collect();
        let more = look.failed.len().saturating_sub(MAX_NAMED);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        let named = if named.is_empty() { String::new() } else { format!(": {}{more}", named.join(", ")) };
        return fix(format!("Checks failed{named}"));
    }
    if !packet.landing {
        return match auto {
            true if !look.base_default => stay(&format!("It goes into {}: land it yourself", look.base)),
            true => log(Event::Land { packet: id, auto: true }),
            false => None,
        };
    }
    match packet.tag {
        Tag::On if look.labelled => None,
        Tag::On => {
            let said = look.comment.as_ref().map(|said| format!(": {said}")).unwrap_or_default();
            fix(format!("Whoever merges took its {LABEL} label away{said}"))
        }
        Tag::Asked if look.labelled && !look.draft => log(Event::Tag { packet: id, tag: Tag::On }),
        _ if !look.clear(commit) => None,
        Tag::Asked => Some(Next::Tag(true)),
        Tag::Off => log(Event::Tag { packet: id, tag: Tag::Asked }),
    }
}

impl Model {
    /// The pull requests to look at: at a gate, or with a label of ours still to come off.
    pub fn lands(&self) -> Vec<Watched> {
        let of = |factory: &Factory| -> Vec<Watched> {
            let (Some(log), Some(repo)) = (self.factory_log(factory), factory.repo.as_ref()) else { return Vec::new() };
            let at_gate = |packet: &&Packet| {
                packet.open() && packet.held.is_none() && self.packet_gate(factory, packet).is_some()
            };
            let watched = log.packets().filter(|packet| packet.tag != Tag::Off || at_gate(packet));
            let watched = watched.filter_map(|packet| {
                Some(Watched {
                    file: factory.file.clone(),
                    packet: packet.id,
                    pr: packet.pr.clone()?,
                    repo: repo.clone(),
                    dir: self.packet_made_in(factory, packet).cloned(),
                    landing: packet.landing,
                    tag: packet.tag,
                })
            });
            watched.collect()
        };
        self.factories.listed.iter().filter(|factory| !factory.own).flat_map(of).collect()
    }

    /// The gate `packet` waits at.
    fn packet_gate<'a>(&self, factory: &'a Factory, packet: &Packet) -> Option<&'a Station> {
        factory.station(&packet.station).filter(|at| gate(at).is_some() && packet.run.is_none())
    }

    /// What GitHub says of `packet`'s pull request, or why it is not known. The shell's word.
    pub(crate) fn factory_looked(
        &mut self,
        file: &str,
        id: PacketId,
        look: Result<Look, Unseen>,
        effects: &mut Vec<Effect>,
    ) {
        // Asked before the factory, or the packet, was done with it.
        let Some(watched) = self.lands().into_iter().find(|one| one.file == file && one.packet == id) else { return };
        let next = self.factories.listed.iter().find(|factory| factory.file == file).and_then(|factory| {
            let log = self.factory_log(factory)?;
            let packet = log.packet(id)?;
            let next = match &look {
                Ok(look) => {
                    let on = self.factory_power(factory) == Power::On;
                    next(factory, self.packet_gate(factory, packet), packet, look, on)?
                }
                Err(unseen) => {
                    let gate = unseen.stays && self.packet_gate(factory, packet).is_some();
                    let why = unseen.why.clone();
                    (gate && packet.held.is_none()).then_some(Next::Log(Event::Back {
                        packet: id,
                        to: None,
                        why,
                        user: false,
                    }))?
                }
            };
            match (next, &look) {
                (Next::Log(event), _) => {
                    log.next(event, self.now).map(|entry| Effect::FactoryLog { file: file.into(), entry })
                }
                (Next::Tag(on), Ok(look)) => Some(Effect::FactoryTag { watched, head: look.head.clone(), on }),
                _ => None,
            }
        });
        self.factories.looks.insert((file.into(), id), look);
        effects.extend(next);
    }

    /// Why `packet`, at gate `at`, waits for the user. None: it does not.
    pub(super) fn gate_holds(&self, factory: &Factory, at: &Station, packet: &Packet) -> Option<String> {
        if packet.landing {
            return None;
        }
        if let Some(why) = packet.held.as_ref() {
            return Some(why.clone());
        }
        let reviewed = packet.review.as_ref().filter(|review| review.decision == Decision::Approve);
        let why = match gate(at)? {
            _ if reviewed.is_none_or(|review| review.commit.is_none()) => "No review of its commit: you merge it",
            _ if packet.pr.is_none() => "It has no pull request",
            _ if let Some(why) = self.factory_off(factory) => why,
            true => return None,
            false => "Lands when you say so",
        };
        Some(why.into())
    }

    /// Whether the user may say that `packet` is to be merged.
    pub fn packet_lands(&self, factory: &Factory, packet: &Packet) -> bool {
        let reviewed = packet.review.as_ref().filter(|review| review.decision == Decision::Approve);
        let ready = reviewed.is_some_and(|review| review.commit.is_some()) && packet.pr.is_some();
        let on = self.factory_unable(factory).is_none() && self.factory_power(factory) == Power::On;
        ready && on && packet.open() && !packet.landing && self.packet_gate(factory, packet).is_some()
    }

    /// What the user's `step` at a gate says, if it may be done now.
    pub(super) fn gate_event(&self, factory: &Factory, log: &State, step: &Step) -> Option<Event> {
        match *step {
            Step::Land(id) => {
                let packet = log.packet(id).filter(|packet| self.packet_lands(factory, packet))?;
                Some(Event::Land { packet: packet.id, auto: false })
            }
            Step::Unland(id) => {
                let why = "You took it back".into();
                log.packet(id)?.landing.then_some(Event::Back { packet: id, to: None, why, user: true })
            }
            _ => None,
        }
    }

    /// Whether `packet` may be sent back with the user's note: its reviewer has somewhere to send it.
    pub fn packet_returns(&self, factory: &Factory, packet: &Packet) -> bool {
        packet.open() && self.packet_gate(factory, packet).is_some() && fixes(factory, packet).is_some()
    }

    /// The entry the user's note on packet `id` makes: back to be worked on again.
    pub(crate) fn sent_back_by_user(&self, factory: &Factory, id: PacketId, note: &str) -> Option<Entry> {
        let log = self.factory_log(factory)?;
        let packet = log.packet(id).filter(|packet| self.packet_returns(factory, packet))?;
        let note: String = crate::chat_page::note_words(note).chars().take(MAX_TITLE).collect();
        (!note.is_empty()).then(|| log.next(back_to_fix(factory, packet, note, true), self.now))?
    }

    /// What is so of `packet` at its gate, a line each, the first of them what it waits for.
    pub fn packet_landing(&self, factory: &Factory, packet: &Packet) -> Vec<Said> {
        let commit = packet.review.as_ref().and_then(|review| review.commit.as_deref());
        let Some(commit) = commit.filter(|_| packet.pr.is_some() && packet.held.is_none()) else { return Vec::new() };
        let look = match self.factories.looks.get(&(factory.file.clone(), packet.id)) {
            None => return vec![(None, "Looking at its pull request".into())],
            Some(Err(unseen)) => return vec![(None, format!("GitHub can't be read: {}", unseen.why))],
            Some(Ok(look)) => look,
        };
        let same = look.head == commit;
        let mut lines =
            vec![(Some(same), format!("Reviewed at {}{}", short(commit), if same { "" } else { ", changed since" }))];
        lines.push(match look.checks {
            Checks::Passing => (Some(true), "Checks are green".into()),
            Checks::None => (Some(true), "It has no checks".into()),
            Checks::Failing => (Some(false), "Checks failed".into()),
            Checks::Running | Checks::NotRead => (None, "Checks are running".into()),
        });
        if packet.tag == Tag::On {
            lines.push((None, "Waits for whoever merges".into()));
        } else if look.base_red {
            lines.push((None, format!("{} is red: it goes on once that is fixed", look.base)));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factories::Kind;
    use crate::factory_work::{Rides, Tone};
    use crate::model::factory_run::tests::{City, FILE, decided, given, reviewed};
    use crate::model::{Action, Origin};

    /// Packet 1 approved at commit `c1`, at its gate.
    fn approved(auto: bool) -> City {
        let mut factory = reviewed();
        factory.stations[3].kind = Kind::Gate { auto };
        let mut city = City::on_of(factory);
        city.commit = Some("c1".into());
        let effects = city.step(Step::Start(1));
        city.made(&effects);
        let fix = city.agent();
        city.answer(fix, given(true, &[]));
        city.tick(2_000);
        approve(&mut city);
        city
    }

    fn approve(city: &mut City) {
        let review = city.agent();
        let yes = crate::model::factory_run::Given { head: city.commit.clone(), ..decided(Decision::Approve, &[]) };
        city.answer(review, yes);
        assert_eq!(city.state().packet(1).unwrap().station, "land");
    }

    fn green() -> Look {
        Look {
            stands: Stands::Open,
            mine: true,
            draft: true,
            labelled: false,
            head: "c1".into(),
            here: Some("c1".into()),
            conflicts: Some(false),
            checks: Checks::Passing,
            failed: Vec::new(),
            base_red: false,
            base: "main".into(),
            base_default: true,
            comment: None,
        }
    }

    /// Ready and labelled.
    fn labelled() -> Look {
        Look { draft: false, labelled: true, ..green() }
    }

    fn looked(city: &mut City, look: Look) -> Vec<Effect> {
        let look = Action::FactoryLooked { file: FILE.into(), packet: 1, look: Ok(look) };
        city.send(look.sent_by(Origin::System))
    }

    /// What is asked of GitHub: put the label, or take it off.
    fn tags(effects: &[Effect]) -> Vec<bool> {
        let tag = |effect: &Effect| match effect {
            Effect::FactoryTag { on, .. } => Some(*on),
            _ => None,
        };
        effects.iter().filter_map(tag).collect()
    }

    /// Where packet 1 is, and why it waits for the user there.
    fn at(city: &City) -> (String, Option<String>) {
        let factory = &city.m.factories.listed[0];
        let packet = city.state().packet(1).unwrap();
        let station = factory.station(&packet.station).unwrap();
        (packet.station.clone(), city.m.packet_holds(factory, station, packet))
    }

    /// Said yes to, and its label on.
    fn in_line() -> City {
        let mut city = approved(false);
        city.step(Step::Land(1));
        looked(&mut city, green());
        looked(&mut city, labelled());
        assert_eq!(city.state().packet(1).unwrap().tag, Tag::On);
        city
    }

    #[test]
    fn an_approved_fix_is_labelled_once_the_user_says_so() {
        let mut city = approved(false);
        assert_eq!(tags(&looked(&mut city, green())), [false; 0], "it asks first");
        assert_eq!((at(&city).1.as_deref(), city.work(3).yours), (Some("Lands when you say so"), 1));
        for origin in [Origin::Socket, Origin::System] {
            let pane = city.m.focused.unwrap();
            city.send(Action::FactoryStep { pane, step: Step::Land(1) }.sent_by(origin));
            assert!(!city.state().packet(1).unwrap().landing, "{origin:?}");
        }
        city.step(Step::Land(1));
        assert_eq!((at(&city).1, city.work(3).yours), (None, 0));
        assert_eq!(tags(&looked(&mut city, green())), [false; 0], "the log says so first");
        assert_eq!(tags(&looked(&mut city, green())), [true]);
        assert_eq!(tags(&looked(&mut city, green())), [true], "not there yet: again");
        looked(&mut city, labelled());
        assert_eq!(tags(&looked(&mut city, labelled())), [false; 0], "in line");
        looked(&mut city, Look { stands: Stands::Merged, ..labelled() });
        let packet = city.state().packet(1).unwrap();
        assert!(packet.finished && packet.merged.is_some() && city.m.lands().is_empty());
        assert_eq!(city.m.factory_work(&city.m.factories.listed[0]).landed, 1);
    }

    #[test]
    fn a_gate_that_releases_asks_nobody() {
        let mut city = approved(true);
        assert!(
            city.m.factories.listed[0].releases().contains(&"land → merged".to_string()),
            "said as it is turned on"
        );
        assert_eq!((at(&city).1, city.work(3).yours), (None, 0));
        let effects: Vec<Effect> = (0..3).flat_map(|_| looked(&mut city, green())).collect();
        assert_eq!(tags(&effects), [true]);
    }

    #[test]
    fn it_waits_while_github_is_not_sure_and_while_the_base_is_red() {
        let mut city = approved(false);
        city.step(Step::Land(1));
        for look in [
            Look { base_red: true, ..green() },
            Look { checks: Checks::Running, ..green() },
            Look { checks: Checks::NotRead, ..green() },
            Look { conflicts: None, ..green() },
        ] {
            assert_eq!(looked(&mut city, look.clone()), [], "{look:?}");
            assert_eq!(at(&city), ("land".into(), None), "nobody is asked");
        }
        looked(&mut city, green());
        assert_eq!(tags(&looked(&mut city, green())), [true]);
    }

    #[test]
    fn what_cannot_be_merged_is_fixed_again_told_why() {
        for (look, why) in [
            (Look { checks: Checks::Failing, failed: vec!["the_menu".into()], ..green() }, "Checks failed: the_menu"),
            (Look { conflicts: Some(true), ..green() }, "It conflicts with main"),
            (Look { head: "c0".into(), ..green() }, "Its pull request is at c0, the reviewed work at c1"),
            (green(), "took its ready-to-land label away: No\n| red"),
        ] {
            let mut city = in_line();
            let effects = looked(&mut city, Look { labelled: why.starts_with("took"), draft: false, ..look.clone() });
            if why.starts_with("took") {
                assert_eq!(tags(&effects), [false; 0], "labelled: in line");
                looked(&mut city, Look { draft: false, comment: Some("No\nred".into()), ..green() });
            }
            assert_eq!(at(&city).0, "fix", "{why}");
            assert!(at(&city).1.unwrap().contains("label is coming off"), "no push while it may be merged");
            assert_eq!(city.tick(3_000), []);
            // A draft again, its label off: then it goes on.
            assert_eq!(tags(&looked(&mut city, labelled())), [false]);
            looked(&mut city, green());
            city.tick(4_000);
            assert_eq!(city.running(), [1]);
            let fix = city.agent();
            let told = city.told(fix).to_string();
            assert!(told.contains(why) && told.contains("could not be merged from station \"land\""), "{told}");
            city.answer(fix, crate::model::factory_run::Given { head: Some("c1".into()), ..given(true, &[]) });
            city.tick(5_000);
            approve(&mut city);
        }
    }

    #[test]
    fn a_later_push_is_reviewed_again() {
        let mut city = in_line();
        looked(&mut city, Look { head: "c2".into(), here: Some("c2".into()), ..labelled() });
        assert_eq!(at(&city).0, "review");
        assert!(city.state().packet(1).unwrap().review.is_none(), "the yes was to another commit");
        looked(&mut city, Look { head: "c2".into(), ..green() });
        city.commit = Some("c2".into());
        city.tick(3_000);
        approve(&mut city);
        let commit = city.state().packet(1).unwrap().review.as_ref().unwrap().commit.clone();
        assert_eq!(commit.as_deref(), Some("c2"));
    }

    #[test]
    fn the_user_takes_it_back_and_sends_it_back_with_a_note() {
        let mut city = in_line();
        city.step(Step::Unland(1));
        assert_eq!(at(&city), ("land".into(), Some("You took it back".into())));
        assert_eq!(tags(&looked(&mut city, labelled())), [false]);
        looked(&mut city, green());
        assert!(city.m.lands().is_empty(), "nothing of ours is left there");

        city.step(Step::Pick(Some("land".into())));
        city.step(Step::Return(1));
        assert_eq!(city.m.open_field().map(|(name, _)| name), Some("packet"));
        let edit = crate::edit::Edit::Insert("say why".into());
        city.send(Action::FieldEdit { edit }.sent_by(Origin::User));
        city.send(Action::InlineSubmit.sent_by(Origin::User));
        assert_eq!((at(&city).0.as_str(), city.m.inline_input.is_none()), ("fix", true));
        city.tick(3_000);
        let fix = city.agent();
        assert!(city.told(fix).contains("the user sent it back") && city.told(fix).contains("| say why"));
    }

    #[test]
    fn what_is_not_the_users_or_has_no_review_is_theirs_to_merge() {
        let mut city = approved(true);
        looked(&mut city, Look { mine: false, ..green() });
        assert_eq!(at(&city).1.as_deref(), Some("Its pull request is not yours"));
        let mut city = approved(true);
        looked(&mut city, Look { stands: Stands::Closed, ..green() });
        assert_eq!(at(&city).1.as_deref(), Some("Its pull request was closed"));
        // Merged by hand.
        let mut city = approved(false);
        looked(&mut city, Look { stands: Stands::Merged, ..green() });
        assert!(city.state().packet(1).unwrap().finished);
    }

    #[test]
    fn off_it_puts_no_label_and_rejected_it_takes_its_own_off() {
        let mut city = approved(true);
        city.step(Step::Power(false));
        assert_eq!(looked(&mut city, green()), []);
        let mut city = in_line();
        city.step(Step::Reject { packet: 1 });
        assert_eq!(tags(&looked(&mut city, labelled())), [false]);
        looked(&mut city, green());
        assert!(city.m.lands().is_empty());
    }

    #[test]
    fn it_rides_into_the_code_or_back_by_its_reviewer() {
        let city = in_line();
        let factory = city.m.factories.listed[0].clone();
        let ride = |event| {
            let entry = city.state().next(event, 1).unwrap();
            Rides::of(&factory, city.state(), &entry).unwrap()
        };
        let moving = |ride: &Rides, seconds: f32| {
            let mut work = city.m.factory_work(&factory);
            ride.on(seconds, &mut work);
            work.moving.first().map(|moving| (moving.belt, moving.tone))
        };
        let lands = ride(Event::Merged { packet: 1 });
        assert_eq!(moving(&lands, 0.1).unwrap().1, Tone::Landing);
        assert_eq!(moving(&lands, lands.seconds() + 0.1), None);
        let back = ride(Event::Back { packet: 1, to: Some("fix".into()), why: "x".into(), user: false });
        let (first, then) = (moving(&back, 0.1).unwrap(), moving(&back, back.seconds() - 0.1).unwrap());
        assert!(first.0 != then.0 && first.1 == Tone::Back, "two belts: {first:?} {then:?}");
    }

    #[test]
    fn closed_its_label_comes_off_all_the_same_and_merged_it_is_over_wherever_it_was() {
        let mut city = in_line();
        let closed = Look { stands: Stands::Closed, ..labelled() };
        looked(&mut city, closed.clone());
        assert_eq!(at(&city).1.as_deref(), Some("Its pull request was closed"));
        assert_eq!(tags(&looked(&mut city, closed.clone())), [false], "it may be opened again");
        looked(&mut city, Look { labelled: false, ..closed });
        assert_eq!(at(&city), ("land".into(), Some("Its pull request was closed".into())));

        // Sent back, and merged before its label was off.
        let mut city = in_line();
        looked(&mut city, Look { checks: Checks::Failing, ..labelled() });
        assert_eq!(at(&city).0, "fix");
        looked(&mut city, Look { stands: Stands::Merged, ..labelled() });
        assert!(city.state().packet(1).unwrap().merged.is_some());
        assert_eq!(city.tick(3_000), [], "nothing more is done on it");
    }

    #[test]
    fn a_gate_that_left_the_file_lands_nothing() {
        let mut city = in_line();
        let mut factory = city.m.factories.listed[0].clone();
        factory.stations.truncate(3);
        city.send(Action::SetFactories { on: true, listed: vec![factory] }.sent_by(Origin::System));
        looked(&mut city, labelled());
        assert!(!city.state().packet(1).unwrap().landing);
        assert_eq!(tags(&looked(&mut city, labelled())), [false]);
    }

    #[test]
    fn what_another_look_will_not_change_is_the_users() {
        let unseen = |stays| {
            let look = Err(Unseen { why: "x".into(), stays });
            Action::FactoryLooked { file: FILE.into(), packet: 1, look }.sent_by(Origin::System)
        };
        let mut city = approved(true);
        assert_eq!(city.send(unseen(false)), []);
        assert_eq!(at(&city).1, None, "looked at again");
        city.send(unseen(true));
        assert_eq!(at(&city).1.as_deref(), Some("x"));
        // By itself into the default branch alone.
        let mut city = approved(true);
        let other = Look { base: "next".into(), base_default: false, ..green() };
        looked(&mut city, other.clone());
        assert_eq!(at(&city).1.as_deref(), Some("It goes into next: land it yourself"));
        city.step(Step::Land(1));
        looked(&mut city, other.clone());
        assert_eq!(tags(&looked(&mut city, other)), [true]);
    }
}
