//! The Curtain (`curtain` flag, `docs/ai/curtain/proposals.md`): ottospace's window covered while
//! the person is away, the Mac kept awake and unlocked. Only the person draws it; Touch ID or the
//! password lifts it, as the system answers. Not a lock: Force Quit still gets past it. Pure: the
//! shell passes the time and the system's answer.

use serde::Serialize;

use crate::awake::Hold;
use crate::ax::Frame;
use crate::features::Feature;
use crate::model::{Effect, Model};

/// What a client's draw or key answers.
pub const USERS_ALONE: &str = "only you draw the Curtain or open its prompt";
/// What anyone's made-up answer answers: only the system's lifts it.
pub const SYSTEMS_ALONE: &str = "only the system's answer lifts the Curtain";
/// What anyone's made-up "another app came forward" answers.
pub const FRONT_SHELLS: &str = "only ottospace sees another app come to the front";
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Curtain {
    /// When it was drawn.
    pub since: u64,
    /// The prompt shows until then: a key or click opened it.
    pub prompt_until: Option<u64>,
    /// The system was asked for a prompt the user opened: its answer lifts the Curtain, or not.
    pub asking: bool,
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

impl Model {
    /// Drawn now, its prompt closed; already up, it stays as it is.
    pub(crate) fn curtain_draw(&mut self, now: u64) {
        if self.curtain.is_none() {
            self.curtain = Some(Curtain { since: now.max(self.now), prompt_until: None, asking: false });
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

    /// The system's answer, to an ask the user's prompt made of this Curtain: yes lifts it at
    /// once, no keeps it (the next key asks again) and brings ottospace back in front of the
    /// sheet's app. An answer no prompt asked for, or one for a Curtain drawn before, does nothing.
    pub(crate) fn curtain_answer(&mut self, since: u64, ok: bool, effects: &mut Vec<Effect>) {
        if let Some(curtain) = self.curtain.as_mut().filter(|c| c.asking && c.since == since) {
            curtain.asking = false;
            if ok {
                self.curtain = None;
            } else {
                effects.push(Effect::CurtainFront);
            }
        }
    }

    /// Another app came forward, or another Space shows: ottospace is brought back, so keys reach
    /// no hidden app. Not while macOS asks: its sheet's app is in front then.
    pub(crate) fn curtain_front_lost(&self, effects: &mut Vec<Effect>) {
        if self.curtain.is_some_and(|c| !c.asking) && self.features.on(Feature::Curtain) {
            effects.push(Effect::CurtainFront);
        }
    }

    /// Whether the shell keeps ⌘Tab, the Dock and the menu bar away while ottospace is in front
    /// (its presentation options), and its main window on every Space: while the Curtain is up.
    pub fn curtain_guarded(&self) -> bool {
        self.curtain.is_some() && self.features.on(Feature::Curtain)
    }

    /// The prompt's time over: it closes (an ask still out may still lift it).
    pub(crate) fn curtain_tick(&mut self, now: u64) {
        if let Some(curtain) = self.curtain.as_mut().filter(|c| !c.prompt(now)) {
            curtain.prompt_until = None;
        }
    }

    /// When a `Tick` is due to close the prompt.
    pub(crate) fn curtain_ends(&self) -> Option<u64> {
        self.curtain.and_then(|c| c.prompt_until).filter(|_| self.features.on(Feature::Curtain))
    }

    /// While it is up, a window over each display, in screen order; the counts and prompt on the
    /// main window's display, else the first. None while it is down, or no display is known.
    pub fn curtain_covers(&self) -> Vec<Cover> {
        if self.curtain.is_none() || !self.features.on(Feature::Curtain) {
            return Vec::new();
        }
        let prompt = self.main_display().unwrap_or(0);
        self.displays().iter().enumerate().map(|(at, d)| Cover { frame: d.frame, prompt: at == prompt }).collect()
    }

    /// While it is up the display stays on and unlocked, whatever Stay awake's pick.
    pub(crate) fn curtain_hold(&self) -> Hold {
        if self.curtain.is_some() && self.features.on(Feature::Curtain) { Hold::Unlocked } else { Hold::None }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::awake::Mode;
    use crate::features::Features;
    use crate::model::{Action, Origin};

    fn up(m: &mut Model) {
        m.update(Action::CurtainDraw { now: 1_000 }.sent_by(Origin::User));
        assert!(m.curtain.is_some(), "drawn");
    }

    fn holds(effects: &[Effect]) -> Vec<Hold> {
        effects.iter().filter_map(|e| if let Effect::KeepAwake { hold } = e { Some(*hold) } else { None }).collect()
    }

    #[test]
    fn only_the_user_draws_it_and_opens_its_prompt() {
        let mut m = Model::default();
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&Action::CurtainDraw { now: 0 }, origin), Some(USERS_ALONE));
            m.update(Action::CurtainDraw { now: 0 }.sent_by(origin));
            assert_eq!(m.curtain, None, "{origin:?} draws none");
        }
        up(&mut m);
        let asked = m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::Socket));
        assert!(!asked.contains(&Effect::CurtainAsk { since: 1_000 }), "a client's key opens no prompt");
        assert_eq!(m.curtain.and_then(|c| c.prompt_until), None);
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
        m.update(Action::CurtainDraw { now: 9_000 }.sent_by(Origin::User));
        assert_eq!(m.curtain.map(|c| c.since), since);
    }

    #[test]
    fn an_answer_to_a_curtain_drawn_before_lifts_none() {
        let mut m = Model::default();
        up(&mut m);
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        // Its flag off and on, drawn again and asked again: the first ask's yes comes late.
        m.update(
            Action::SetFeatures { features: Features::all().with(Feature::Curtain, false) }.sent_by(Origin::System),
        );
        m.update(Action::SetFeatures { features: Features::all() }.sent_by(Origin::System));
        m.update(Action::CurtainDraw { now: 3_000 }.sent_by(Origin::User));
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
        let drawn = m.update(Action::CurtainDraw { now: 1_000 }.sent_by(Origin::User));
        assert_eq!(holds(&drawn), [Hold::Unlocked], "☕ off and unlocked off: still held");
        let awake_off = Features::all().with(Feature::Awake, false);
        let off = m.update(Action::SetFeatures { features: awake_off }.sent_by(Origin::System));
        assert_eq!((holds(&off), m.awake.held), (vec![], Hold::Unlocked), "Stay awake's flag off: held");
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        let lifted = m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert_eq!(holds(&lifted), [Hold::None], "lifted: released");
    }

    #[test]
    fn stay_awakes_hold_wins_when_it_is_the_stronger() {
        let mut m = Model::default();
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
        let display =
            |uid: &str, x: f64| Display { uid: uid.into(), frame: Frame::new(x, 0., 1728., 1117.), scale: 2. };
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
        m.update(
            Action::SetFeatures { features: Features::all().with(Feature::Curtain, false) }.sent_by(Origin::System),
        );
        assert!(m.curtain_covers().is_empty(), "its flag off: lifted");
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
    fn its_flag_off_lifts_it_and_releases_the_hold() {
        let mut m = Model::default();
        m.update(Action::Awake { mode: Mode::Off }.sent_by(Origin::User));
        up(&mut m);
        let off = Features::all().with(Feature::Curtain, false);
        let effects = m.update(Action::SetFeatures { features: off.clone() }.sent_by(Origin::System));
        assert_eq!((m.curtain, holds(&effects)), (None, vec![Hold::None]));
        m.update(Action::CurtainDraw { now: 2_000 }.sent_by(Origin::User));
        assert_eq!(m.curtain, None, "off: drawn by nobody");
    }
}
