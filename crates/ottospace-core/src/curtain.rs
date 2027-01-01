//! The Curtain (`docs/ai/curtain/proposals.md`): ottospace's window covered while
//! the person is away, the Mac kept awake and unlocked. Only the person draws it; Touch ID or the
//! password lifts it, as the system answers. Not a lock: Force Quit still gets past it. Pure: the
//! shell passes the time and the system's answer.

use serde::Serialize;

use crate::awake::{Hold, Power};
use crate::ax::Frame;
use crate::model::{Effect, Model};

pub mod board;
pub mod face;
pub mod turn;

/// What a client's draw or key answers.
pub const USERS_ALONE: &str = "only you draw the Curtain or open its prompt";
/// What anyone's made-up answer answers: only the system's lifts it.
pub const SYSTEMS_ALONE: &str = "only the system's answer lifts the Curtain";
/// What anyone's made-up "another app came forward" answers.
pub const FRONT_SHELLS: &str = "only Taloplex sees another app come to the front";
/// What anyone's made-up jobs answer.
pub const HOSTED_SHELLS: &str = "only Taloplex reads what this Mac's worker runs";
/// How long the prompt shows after a key or click (each one more keeps it).
pub const PROMPT_MS: u64 = 5_000;
/// The covers' window level while nothing asks: over every app, the Dock (20) and the menu bar
/// (24, its status items 25); the Force Quit panel still shows (`NSScreenSaverWindowLevel`).
pub const COVER_LEVEL: i64 = 1_000;
/// While macOS asks and its sheet is not found: just under modal panels (`NSModalPanelWindowLevel`
/// 8), so a sheet of any level shows; the Dock and menu bar show too.
pub const UNDER_MODALS: i64 = 7;
/// How long the covers wait, over the sheet, for it to be found before they drop under modals.
pub const SHEET_WAIT_MS: u64 = 1_000;
/// On battery below this charge (percent) the Curtain holds the Mac awake no more: it may sleep
/// and lock, so a Curtain left up never runs the battery flat.
pub const BATTERY_FLOOR: u8 = 20;
/// What it draws moves to another place each this often, so nothing burns in.
pub const DRIFT_MS: u64 = 60_000;
/// How far it moves from the middle, at most: points across and down.
pub const DRIFT_PT: (f32, f32) = (40., 24.);

/// Which repository's city it shows is looked at again this often.
pub(crate) const PICK_MS: u64 = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Curtain {
    /// When it was drawn.
    pub since: u64,
    /// The prompt shows until then: a key or click opened it.
    pub prompt_until: Option<u64>,
    /// The system was asked for a prompt the user opened: its answer lifts the Curtain, or not.
    pub asking: bool,
    /// The first one drawn: it says once that it is not a lock. Not in the state: the shell's
    /// test-only `curtain_drawn` says it.
    #[serde(skip)]
    pub note: bool,
    /// The shell's random number at its draw: when its face peeks (`face`). Not in the state.
    #[serde(skip)]
    pub seed: u64,
    /// When its face's first peek from now is (`face::FIRST_PEEK_MS` after it is drawn,
    /// `face::QUIET_MS` after its prompt closes); one each 45 to 90 s after.
    #[serde(skip)]
    pub peeks_from: u64,
    /// When its prompt last closed: its face fades out from then (`face::OUT_MS`).
    #[serde(skip)]
    pub closed: Option<u64>,
    /// The user's pointer, last moved: its face looks at it (`face::Look`).
    #[serde(skip)]
    pub look: Option<face::Look>,
    /// It shows a city (`Model::curtain_dir`): no face over it.
    #[serde(skip)]
    pub city: bool,
    /// When whose city it shows was last looked at.
    #[serde(skip)]
    pub picked: u64,
    /// Its city's turn.
    #[serde(skip)]
    pub turn: turn::Turn,
    /// Since when it has shown a city, turn after turn: its board's start (`board`).
    #[serde(skip)]
    pub listed: u64,
}

/// The city it shows: whose, and its agents, counted as they are drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown<'a> {
    /// Its repository's folder.
    pub dir: &'a str,
    pub count: Count,
}

/// Agents counted, and the tasks in line: each task the status bar counts is in one of these (`doing::Doing`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub working: usize,
    pub background: usize,
    pub queued: usize,
    pub needs_you: usize,
}

impl Count {
    /// Those with an agent: not the ones in line.
    pub fn agents(&self) -> usize {
        self.working + self.background + self.needs_you
    }
}

impl Shown<'_> {
    /// `2 working · 1 in background · 3 queued`, and `1 needs you`; none for a count of 0.
    pub fn parts(&self) -> (Option<String>, Option<String>) {
        let Count { working, background, queued, needs_you } = self.count;
        let needs = if needs_you == 1 { "needs" } else { "need" };
        let said = |n: usize, words: &str| (n > 0).then(|| format!("{n} {words}"));
        let calm = [said(working, "working"), said(background, "in background"), said(queued, "queued")];
        let calm: Vec<String> = calm.into_iter().flatten().collect();
        ((!calm.is_empty()).then(|| calm.join(" · ")), said(needs_you, &format!("{needs} you")))
    }
}

/// One of the Curtain's windows: a display's whole frame, and whether it shows the counts and
/// the prompt (the main window's display: the person is in front of it).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Cover {
    pub frame: Frame,
    pub prompt: bool,
}

impl Curtain {
    /// Whether its prompt shows at `now`.
    pub fn prompt(&self, now: u64) -> bool {
        self.prompt_until.is_some_and(|until| now < until)
    }
}

/// A job this Mac's worker runs for another Mac, its agent in a turn or asking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hosted {
    /// The folder it works in.
    pub dir: String,
    /// It waits for an answer, on the other Mac.
    pub asks: bool,
}

impl Model {
    /// Drawn now, its prompt closed; already up, it stays as it is. The first one ever carries
    /// the note that it is not a lock, remembered in the settings.
    pub(crate) fn curtain_draw(&mut self, now: u64, seed: u64, effects: &mut Vec<Effect>) {
        if self.curtain.is_none() {
            let note = !self.curtain_noted;
            let since = now.max(self.now);
            let peeks_from = since.saturating_add(face::FIRST_PEEK_MS);
            self.side_rail_covered();
            // The last one's, kept while it faded: read again.
            self.hosted.clear();
            self.curtain = Some(Curtain {
                since,
                prompt_until: None,
                asking: false,
                note,
                seed,
                peeks_from,
                closed: None,
                look: None,
                city: false,
                picked: since,
                turn: turn::Turn::default(),
                listed: since,
            });
            self.curtain_pick(since);
            if note {
                self.curtain_noted = true;
                effects.push(Effect::SaveCurtainNoted);
            }
        }
    }

    /// The user's key or click: the prompt shows `PROMPT_MS` more, and the system is asked once.
    pub(crate) fn curtain_stir(&mut self, now: u64, effects: &mut Vec<Effect>) {
        let now = now.max(self.now);
        if let Some(curtain) = &mut self.curtain {
            curtain.prompt_until = Some(now.saturating_add(PROMPT_MS));
            if !curtain.asking {
                curtain.asking = true;
                effects.push(Effect::CurtainAsk { since: curtain.since });
            }
        }
    }

    /// The user's pointer moved, `dx`, `dy` points from the face: its eyes come in calm and look
    /// at it for `face::LOOK_MS` more; no peek until a quiet while after. Never the prompt.
    pub(crate) fn curtain_point(&mut self, now: u64, dx: i32, dy: i32) {
        let now = now.max(self.now);
        if let Some(curtain) = &mut self.curtain {
            curtain.look = Some(face::Look::moved(curtain, now, dx, dy));
            let quiet = now.saturating_add(face::LOOK_MS + face::OUT_MS + face::QUIET_MS);
            curtain.peeks_from = curtain.peeks_from.max(quiet);
        }
    }

    /// The system's answer, to an ask the user's prompt made of this Curtain: yes lifts it at
    /// once, no keeps it (the next key asks again) and brings ottospace back in front of the
    /// sheet's app. An answer no prompt asked for, or one for a Curtain drawn before, does nothing.
    pub(crate) fn curtain_answer(&mut self, since: u64, ok: bool, effects: &mut Vec<Effect>) {
        if let Some(curtain) = self.curtain.as_mut().filter(|c| c.asking && c.since == since) {
            curtain.asking = false;
            if ok {
                // Down at once; its wink, or its city, fades over the workspace (`face::lift`).
                let city = self.curtain_dir().map(String::from);
                effects.extend(self.curtain.take().map(|curtain| Effect::CurtainLift { curtain, city }));
                self.curtain_city = None;
            } else {
                effects.push(Effect::CurtainFront);
            }
        }
    }

    /// Another app came forward, or another Space shows: ottospace is brought back, so keys reach
    /// no hidden app. Not while macOS asks: its sheet's app is in front then.
    pub(crate) fn curtain_front_lost(&self, effects: &mut Vec<Effect>) {
        if self.curtain.is_some_and(|c| !c.asking) {
            effects.push(Effect::CurtainFront);
        }
    }

    /// Whether the shell keeps ⌘Tab, the Dock and the menu bar away while ottospace is in front
    /// (its presentation options), and its main window on every Space: while the Curtain is up.
    pub fn curtain_guarded(&self) -> bool {
        self.curtain.is_some()
    }

    /// The prompt's time over: it closes (an ask still out may still lift it); its face fades out
    /// from then, and peeks again only after a quiet while.
    pub(crate) fn curtain_tick(&mut self, now: u64) {
        if let Some(curtain) = self.curtain.as_mut().filter(|c| !c.prompt(now))
            && let Some(until) = curtain.prompt_until.take()
        {
            curtain.closed = Some(until);
            curtain.peeks_from = until.saturating_add(face::OUT_MS + face::QUIET_MS);
        }
        if self.curtain_pick_due().is_some_and(|at| now >= at) {
            self.curtain_pick(now);
        }
    }

    /// Whose city it shows, looked at again `now`: first the repository with the most agents that need the
    /// person, else at work; then each with one, in Repos' order, a turn each. One alone stays. None with
    /// no agent in any: the plain Curtain.
    fn curtain_pick(&mut self, now: u64) {
        let counts = self.curtain_tally().repos.into_iter().enumerate();
        let active: Vec<(usize, Count)> = counts.filter(|(_, count)| count.agents() > 0).collect();
        let on = self.curtain_dir().and_then(|dir| self.repos.iter().position(|repo| repo.path == dir));
        let Some(curtain) = &mut self.curtain else { return };
        curtain.picked = now;
        let next = match on {
            Some(on) => {
                let here = active.iter().any(|(at, _)| *at == on);
                if !curtain.turn_over(now, here, active.len() > 1) {
                    return;
                }
                active.iter().find(|(at, _)| *at > on).or(active.first())
            }
            // The first listed of equals.
            None => active.iter().rev().max_by_key(|(_, n)| (n.needs_you, n.working, n.background)),
        };
        if !curtain.city {
            curtain.listed = now;
        }
        curtain.city = next.is_some();
        curtain.turn = turn::Turn { since: now, ends: (active.len() > 1).then(|| now.saturating_add(turn::TURN_MS)) };
        self.curtain_city = next.map(|(at, _)| self.repos[*at].path.clone());
    }

    /// When whose city it shows is looked at again: each `PICK_MS`, and as its turn ends.
    fn curtain_pick_due(&self) -> Option<u64> {
        let curtain = self.curtain?;
        Some(curtain.turn.ends.unwrap_or(u64::MAX).min(curtain.picked.saturating_add(PICK_MS)))
    }

    /// The folder of the repository whose city it shows, while it is up and Repos lists it.
    pub fn curtain_dir(&self) -> Option<&str> {
        let dir = self.curtain_city.as_deref().filter(|_| self.curtain.is_some_and(|c| c.city))?;
        self.repos.iter().any(|repo| repo.path == dir).then_some(dir)
    }

    /// Whether its city turns slowly: only on the power adapter, each step a picture drawn anew. Never
    /// under Reduce Motion (`still`).
    pub fn curtain_spins(&self, still: bool) -> bool {
        !still && self.curtain_dir().is_some() && self.awake.power == Power::Adapter
    }

    /// The city it shows, named and counted.
    pub fn curtain_shown(&self) -> Option<Shown<'_>> {
        self.curtain_dir().map(|dir| self.curtain_counted(dir))
    }

    /// The city of the repository at `dir`, counted: a lifted Curtain's too, while it fades.
    pub fn curtain_counted<'a>(&'a self, dir: &'a str) -> Shown<'a> {
        let at = self.repos.iter().position(|repo| repo.path == dir);
        Shown { dir, count: at.map(|at| self.curtain_tally().repos[at]).unwrap_or_default() }
    }

    /// `6 elsewhere`: agents the status bar counts that are not of the city shown, whose counts are its own alone.
    pub fn curtain_elsewhere(&self, shown: &Shown) -> Option<String> {
        let tally = self.curtain_tally();
        let all: usize = tally.repos.iter().chain([&tally.elsewhere]).map(Count::agents).sum();
        let others = all.saturating_sub(shown.count.agents());
        (others > 0).then(|| format!("{others} elsewhere"))
    }

    /// When a `Tick` is due: to close the prompt, or to look again whose city it shows.
    pub(crate) fn curtain_ends(&self) -> Option<u64> {
        let curtain = self.curtain?;
        // A city whose repository is no longer listed too: its face comes back.
        let picks = self.curtain_pick_due().filter(|_| curtain.city || !self.repos.is_empty());
        curtain.prompt_until.into_iter().chain(picks).min()
    }

    /// While it is up, a window over each display, in screen order; the counts and prompt on the
    /// main window's display, else the first. None while it is down, or no display is known.
    pub fn curtain_covers(&self) -> Vec<Cover> {
        if self.curtain.is_none() {
            return Vec::new();
        }
        let prompt = self.main_display().unwrap_or(0);
        self.displays().iter().enumerate().map(|(at, d)| Cover { frame: d.frame, prompt: at == prompt }).collect()
    }

    /// While it is up the display stays on and unlocked, whatever Stay awake's pick; on battery
    /// below `BATTERY_FLOOR`, not.
    pub(crate) fn curtain_hold(&self) -> Hold {
        let up = self.curtain.is_some();
        if up && !self.curtain_below_floor() { Hold::Unlocked } else { Hold::None }
    }

    /// Up on battery below `BATTERY_FLOOR`: its own hold let go.
    pub(crate) fn curtain_below_floor(&self) -> bool {
        let low = self.awake.battery.is_some_and(|charge| charge < BATTERY_FLOOR);
        self.curtain.is_some() && self.awake.power == Power::Battery && low
    }

    /// Below the floor and nothing else keeps the screen unlocked (Stay awake's On may): it says
    /// `⌃⌘Q locks it`.
    pub fn curtain_low_battery(&self) -> bool {
        self.curtain_below_floor() && self.awake.held != Hold::Unlocked
    }
}

/// The covers' window level. While macOS asks (`asking`), its sheet's app is in front, so the Dock
/// and menu bar are covered only by the covers: they go just under the sheet (`sheet`, its app's
/// lowest window now), never above screen-saver level nor below modals; not found within
/// `SHEET_WAIT_MS` (`waited`), under modals, so the sheet shows whatever its level.
pub fn cover_level(asking: bool, sheet: Option<i64>, waited: u64) -> i64 {
    match (asking, sheet) {
        (false, _) => COVER_LEVEL,
        (true, Some(level)) => (level - 1).clamp(UNDER_MODALS, COVER_LEVEL),
        (true, None) if waited < SHEET_WAIT_MS => COVER_LEVEL,
        (true, None) => UNDER_MODALS,
    }
}

/// Where what it draws sits at `now`, from the middle, in points: in the middle at first, then
/// each `DRIFT_MS` another place within `DRIFT_PT`, a jump (no frames between). `still` (Reduce
/// Motion): in the middle.
pub fn drift(since: u64, now: u64, still: bool) -> (f32, f32) {
    let step = now.saturating_sub(since) / DRIFT_MS;
    if still || step == 0 {
        return (0., 0.);
    }
    // Steps of 9 places across and 7 down, walked by primes: no two steps in a row alike.
    let across = (step * 5 % 9) as f32 - 4.;
    let down = (step * 3 % 7) as f32 - 3.;
    (across / 4. * DRIFT_PT.0, down / 3. * DRIFT_PT.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::awake::Mode;
    use crate::model::{Action, Origin};

    fn up(m: &mut Model) {
        m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        assert!(m.curtain.is_some(), "drawn");
    }

    fn holds(effects: &[Effect]) -> Vec<Hold> {
        effects.iter().filter_map(|e| if let Effect::KeepAwake { hold } = e { Some(*hold) } else { None }).collect()
    }

    #[test]
    fn only_the_user_draws_it_and_opens_its_prompt() {
        let mut m = Model::default();
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&Action::CurtainDraw { now: 0, seed: 7 }, origin), Some(USERS_ALONE));
            m.update(Action::CurtainDraw { now: 0, seed: 7 }.sent_by(origin));
            assert_eq!(m.curtain, None, "{origin:?} draws none");
        }
        up(&mut m);
        let asked = m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::Socket));
        assert!(!asked.contains(&Effect::CurtainAsk { since: 1_000 }), "a client's key opens no prompt");
        assert_eq!(m.curtain.and_then(|c| c.prompt_until), None);
    }

    /// What this Mac's worker runs for another Mac: counted and its city shown, its worktree's too, while it
    /// is up; no one but the shell says it.
    #[test]
    fn it_shows_what_this_macs_worker_runs() {
        let mut m = Model::default();
        let repo = |path: &str| crate::repos::Repo {
            name: "app".into(),
            path: path.into(),
            branch: None,
            worktrees: Vec::new(),
        };
        m.update(Action::SetRepos { repos: vec![repo("/code/app"), repo("/code/web")] }.sent_by(Origin::System));
        up(&mut m);
        assert!(m.curtain_shown().is_none(), "no agent: its face");
        let job = |dir: &str, asks: bool| Hosted { dir: dir.into(), asks };
        let jobs = vec![job("/code/web/.ottospace/worktrees/fix", false), job("/code/web", true), job("/else", false)];
        let set = Action::SetHosted { jobs };
        assert_eq!(m.refusal(&set, Origin::Socket), Some(HOSTED_SHELLS));
        m.update(set.clone().sent_by(Origin::User));
        assert!(m.hosted.is_empty(), "not the user's to say");
        m.update(set.sent_by(Origin::System));
        assert_eq!(
            m.curtain_agents().text(false),
            "● 2 working · ● 1 needs you",
            "under its face, in no repository too"
        );
        assert_eq!(m.agents().text(false), "No agents", "not the status bar's");
        m.update(Action::Tick { now: 1_000 + PICK_MS }.sent_by(Origin::System));
        let count = Count { working: 1, waiting: 0, needs_you: 1 };
        assert_eq!(m.curtain_shown(), Some(Shown { dir: "/code/web", count }));
        let rows: Vec<_> = m.curtain_board("/code/web").into_iter().map(|row| (row.dir, row.count)).collect();
        let none = Count { working: 1, ..Count::default() };
        assert_eq!(rows, [(Some("/code/web".to_string()), count), (None, none)]);
        m.update(Action::CurtainStir { now: 3_000 }.sent_by(Origin::User));
        m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert_eq!(m.curtain_counted("/code/web").count, count, "as it fades");
        up(&mut m);
        assert!(m.hosted.is_empty(), "read again at the next");
    }

    #[test]
    fn a_key_opens_the_prompt_and_asks_the_system_once() {
        let mut m = Model::default();
        up(&mut m);
        let first = m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        assert!(first.contains(&Effect::CurtainAsk { since: 1_000 }), "{first:?}");
        let curtain = m.curtain.expect("up");
        assert!(curtain.prompt(2_000) && curtain.asking);
        let again = m.update(Action::CurtainStir { now: 4_000 }.sent_by(Origin::User));
        assert!(!again.contains(&Effect::CurtainAsk { since: 1_000 }), "asked already: not twice");
        assert_eq!(m.curtain.and_then(|c| c.prompt_until), Some(4_000 + PROMPT_MS), "kept open");
    }

    #[test]
    fn only_the_systems_answer_to_an_ask_lifts_it() {
        let mut m = Model::default();
        up(&mut m);
        // No prompt asked: an answer does nothing.
        m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert!(m.curtain.is_some(), "no ask out");
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        assert_eq!(m.refusal(&Action::CurtainAnswer { since: 1_000, ok: true }, Origin::Socket), Some(SYSTEMS_ALONE));
        for origin in [Origin::User, Origin::Socket] {
            m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(origin));
            assert!(m.curtain.is_some(), "{origin:?} lifts nothing");
        }
        m.update(Action::CurtainAnswer { since: 1_000, ok: false }.sent_by(Origin::System));
        let curtain = m.curtain.expect("a no keeps it up");
        assert!(!curtain.asking, "the next key asks again");
        let asked = m.update(Action::CurtainStir { now: 3_000 }.sent_by(Origin::User));
        assert!(asked.contains(&Effect::CurtainAsk { since: 1_000 }));
        m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert_eq!(m.curtain, None, "lifted at once");
    }

    #[test]
    fn clients_go_on_under_it_and_drawing_it_again_changes_nothing() {
        let mut m = Model::default();
        up(&mut m);
        let tabs = m.tabs.len();
        m.update(Action::NewTab.sent_by(Origin::Socket));
        assert_eq!(m.tabs.len(), tabs + 1, "an agent's request goes on");
        let since = m.curtain.map(|c| c.since);
        m.update(Action::CurtainDraw { now: 9_000, seed: 7 }.sent_by(Origin::User));
        assert_eq!(m.curtain.map(|c| c.since), since);
    }

    #[test]
    fn an_answer_to_a_curtain_drawn_before_lifts_none() {
        let mut m = Model::default();
        up(&mut m);
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        // Lifted, drawn again and asked again: the first ask's yes comes twice, the second late.
        m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert_eq!(m.curtain, None);
        m.update(Action::CurtainDraw { now: 3_000, seed: 7 }.sent_by(Origin::User));
        m.update(Action::CurtainStir { now: 3_500 }.sent_by(Origin::User));
        m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert!(m.curtain.is_some_and(|c| c.asking), "the old ask's yes lifts none");
        m.update(Action::CurtainAnswer { since: 3_000, ok: true }.sent_by(Origin::System));
        assert_eq!(m.curtain, None);
    }

    #[test]
    fn the_prompt_closes_on_its_tick_and_a_late_answer_still_lifts() {
        let mut m = Model::default();
        up(&mut m);
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        assert_eq!(m.next_due(), Some(2_000 + PROMPT_MS));
        m.update(Action::Tick { now: 2_000 + PROMPT_MS }.sent_by(Origin::System));
        let curtain = m.curtain.expect("up");
        assert_eq!(curtain.prompt_until, None, "closed");
        assert_eq!(m.curtain_ends(), None);
        m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert_eq!(m.curtain, None, "the person answered the system's sheet after the prompt closed");
    }

    #[test]
    fn while_up_the_screen_is_held_unlocked_whatever_stay_awake_says() {
        let mut m = Model::default();
        m.update(Action::Awake { mode: Mode::Off }.sent_by(Origin::User));
        m.update(Action::AwakeUnlocked { on: false }.sent_by(Origin::User));
        let drawn = m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        assert_eq!(holds(&drawn), [Hold::Unlocked], "☕ off and unlocked off: still held");
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        let lifted = m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert_eq!(holds(&lifted), [Hold::None], "lifted: released");
    }

    #[test]
    fn stay_awakes_hold_wins_when_it_is_the_stronger() {
        let mut m = Model::default();
        m.update(Action::AwakeUnlocked { on: true }.sent_by(Origin::User));
        m.update(Action::Awake { mode: Mode::On { until: 60_000, hours: 1 } }.sent_by(Origin::User));
        assert_eq!(m.awake.held, Hold::Unlocked);
        up(&mut m);
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        let lifted = m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert_eq!((holds(&lifted), m.awake.held), (vec![], Hold::Unlocked), "Stay awake's On still holds");
        assert!(Hold::None < Hold::System && Hold::System < Hold::Unlocked);
    }

    #[test]
    fn a_window_over_each_display_follows_them_the_prompt_on_the_main_ones() {
        use crate::model::displays::Display;
        let display = |uid: &str, x: f64| Display {
            uid: uid.into(),
            frame: Frame::new(x, 0., 1728., 1117.),
            scale: 2.,
            visible: None,
        };
        let set = |m: &mut Model, displays: Vec<Display>, main: &str| {
            m.update(Action::SetDisplays { displays, main: Some(main.into()) }.sent_by(Origin::System));
        };
        let prompts = |m: &Model| m.curtain_covers().iter().map(|c| c.prompt).collect::<Vec<_>>();
        let mut m = Model::default();
        set(&mut m, vec![display("a", 0.)], "a");
        assert!(m.curtain_covers().is_empty(), "down: none");
        up(&mut m);
        assert_eq!(m.curtain_covers(), [Cover { frame: Frame::new(0., 0., 1728., 1117.), prompt: true }]);
        // One plugged in to the left, the main window still on "a": its prompt stays there.
        set(&mut m, vec![display("a", 0.), display("b", -1728.)], "a");
        assert_eq!(prompts(&m), [false, true], "screen order: b, then a");
        assert_eq!(m.curtain_covers()[0].frame.x, -1728.);
        // Unplugged again, and the main window's display not known: the first holds it.
        set(&mut m, vec![display("b", -1728.)], "gone");
        assert_eq!(prompts(&m), [true]);
    }

    #[test]
    fn another_app_in_front_brings_ottospace_back_but_not_while_macos_asks() {
        let fronts = |e: &[Effect]| e.iter().filter(|e| **e == Effect::CurtainFront).count();
        let mut m = Model::default();
        let lost = |m: &mut Model, origin| m.update(Action::CurtainFrontLost.sent_by(origin));
        assert_eq!(fronts(&lost(&mut m, Origin::System)), 0, "down: nothing");
        up(&mut m);
        assert!(m.curtain_guarded());
        assert_eq!(m.refusal(&Action::CurtainFrontLost, Origin::Socket), Some(FRONT_SHELLS));
        for origin in [Origin::User, Origin::Socket] {
            assert_eq!(fronts(&lost(&mut m, origin)), 0, "{origin:?}'s does nothing");
        }
        assert_eq!(fronts(&lost(&mut m, Origin::System)), 1, "brought back");
        // macOS's sheet takes the front while it asks: left there; its no brings ottospace back.
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        assert_eq!(fronts(&lost(&mut m, Origin::System)), 0, "asking: the sheet's app stays in front");
        let no = m.update(Action::CurtainAnswer { since: 1_000, ok: false }.sent_by(Origin::System));
        assert_eq!(fronts(&no), 1, "a no: back in front");
        m.update(Action::CurtainStir { now: 3_000 }.sent_by(Origin::User));
        let yes = m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert_eq!((fronts(&yes), m.curtain_guarded()), (0, false), "lifted: unguarded, nothing pulled");
    }

    #[test]
    fn covers_stay_over_the_dock_and_menu_bar_under_macos_sheet() {
        assert_eq!(cover_level(false, Some(2_000), 0), COVER_LEVEL, "nothing asks: screen-saver level");
        assert_eq!(cover_level(true, None, 0), COVER_LEVEL, "not found yet: still over it all");
        assert_eq!(cover_level(true, Some(1_500), 50), COVER_LEVEL, "a sheet higher: never above screen saver");
        // A sheet over the menu bar: just under it, so the Dock (20) and the menu bar (24, 25) stay covered.
        assert_eq!(cover_level(true, Some(102), 50), 101);
        assert!(cover_level(true, Some(102), 50) > 25);
        // A low sheet shows all the same: the Dock and menu bar show with it.
        assert_eq!(cover_level(true, Some(8), 50), 7);
        assert_eq!(cover_level(true, Some(0), 50), UNDER_MODALS, "never under apps' windows");
        assert_eq!(cover_level(true, None, SHEET_WAIT_MS), UNDER_MODALS, "never found: under modals");
    }

    #[test]
    fn on_a_low_battery_its_hold_is_let_go_and_it_says_how_to_lock() {
        let power =
            |m: &mut Model, power, battery| m.update(Action::SetPower { power, battery }.sent_by(Origin::System));
        let mut m = Model::default();
        m.update(Action::Awake { mode: Mode::Off }.sent_by(Origin::User));
        power(&mut m, Power::Battery, Some(BATTERY_FLOOR));
        up(&mut m);
        assert_eq!((m.awake.held, m.curtain_low_battery()), (Hold::Unlocked, false), "at the floor: held");
        let low = power(&mut m, Power::Battery, Some(BATTERY_FLOOR - 1));
        assert_eq!((holds(&low), m.curtain_low_battery()), (vec![Hold::None], true), "below it: let go");
        let plugged = power(&mut m, Power::Adapter, Some(BATTERY_FLOOR - 1));
        assert_eq!((holds(&plugged), m.curtain_low_battery()), (vec![Hold::Unlocked], false), "plugged in");
        power(&mut m, Power::Battery, None);
        assert_eq!(m.awake.held, Hold::Unlocked, "no charge read: held");
        // A client makes up no battery.
        power(&mut m, Power::Battery, Some(5));
        m.update(Action::SetPower { power: Power::Adapter, battery: Some(90) }.sent_by(Origin::Socket));
        assert!(m.curtain_low_battery());
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert!(!m.curtain_low_battery(), "lifted: says nothing");
        // Stay awake's On still holds it unlocked: the line would not be true, so none.
        let mut m = Model::default();
        m.update(Action::AwakeUnlocked { on: true }.sent_by(Origin::User));
        m.update(Action::Awake { mode: Mode::On { until: 3_600_000, hours: 1 } }.sent_by(Origin::User));
        power(&mut m, Power::Battery, Some(5));
        up(&mut m);
        assert_eq!((m.awake.held, m.curtain_low_battery()), (Hold::Unlocked, false));
    }

    #[test]
    fn the_first_one_drawn_says_once_it_is_not_a_lock() {
        let saved = |e: &[Effect]| e.contains(&Effect::SaveCurtainNoted);
        let mut m = Model::default();
        let first = m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        assert!(saved(&first) && m.curtain.is_some_and(|c| c.note), "the first: noted, remembered");
        let again = m.update(Action::CurtainDraw { now: 1_500, seed: 7 }.sent_by(Origin::User));
        assert!(!saved(&again), "already up: nothing");
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        let second = m.update(Action::CurtainDraw { now: 3_000, seed: 7 }.sent_by(Origin::User));
        assert!(!saved(&second) && m.curtain.is_some_and(|c| !c.note), "the next: no note");
        // Remembered in the settings: a new run reads it.
        let mut m = Model::default();
        m.update(
            Action::SettingsRead { text: r#"{"curtain_noted": true}"#.into(), written: false }.sent_by(Origin::System),
        );
        let read = m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        assert!(!saved(&read) && m.curtain.is_some_and(|c| !c.note));
        // Read at start with a wrong key elsewhere: still remembered.
        let mut m = Model::default();
        let text = r#"{"curtain_noted": true, "terminal": 42}"#.into();
        m.update(Action::SettingsRead { text, written: false }.sent_by(Origin::System));
        let wrong = m.update(Action::CurtainDraw { now: 1_000, seed: 7 }.sent_by(Origin::User));
        assert!(!saved(&wrong), "a wrong key elsewhere brings it back");
    }

    #[test]
    fn what_it_draws_drifts_each_minute_but_under_reduce_motion() {
        assert_eq!(drift(1_000, 1_000 + DRIFT_MS - 1, false), (0., 0.), "the middle at first");
        let mut last = (0., 0.);
        for step in 1..40 {
            let at = drift(1_000, 1_000 + step * DRIFT_MS, false);
            assert!(at.0.abs() <= DRIFT_PT.0 && at.1.abs() <= DRIFT_PT.1, "{at:?} within reach");
            assert_ne!(at, last, "step {step} moved");
            assert_eq!(at, drift(1_000, 1_000 + step * DRIFT_MS + DRIFT_MS - 1, false), "a jump, then still");
            last = at;
        }
        assert_eq!(drift(1_000, 1_000 + 7 * DRIFT_MS, true), (0., 0.), "Reduce Motion: still");
    }
}
