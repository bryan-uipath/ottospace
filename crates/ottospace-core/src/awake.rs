//! Stay awake: whether ottospace keeps the Mac from sleeping, and its screen unlocked
//! (`docs/ai/awake.md`). Pure: the shell passes the time, the power source and the agents at work.

use serde::{Deserialize, Serialize};

use crate::model::{Effect, Model};

/// What a socket request to keep the Mac awake answers.
pub const USERS_ALONE: &str = "only you keep the Mac awake";
/// What a client's made-up power source answers.
pub const POWER_SHELLS: &str = "only Taloplex reads the power source";

/// Auto holds this long after the last agent stops: a gap between turns keeps it.
pub const GRACE_MS: u64 = 5 * 60_000;
/// Auto holds while a routine's run or a Later start is due this soon (`later.md`'s
/// `later.awake.within`): the Mac is awake when it fires.
pub const WITHIN_MS: u64 = 12 * HOUR;

/// What the ☕ menu picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Off,
    /// While an agent works or a run is due, on the adapter.
    #[default]
    Auto,
    /// Until then (ms since 1970), battery too; Auto after. `hours`: as picked, for its ✓.
    On {
        until: u64,
        hours: u8,
    },
}

/// A row of the ☕ menu (`row_menu::MenuOf::Awake`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Off,
    Auto,
    /// On for this many hours.
    Hours(u8),
    /// Keep screen unlocked, turned over.
    Unlocked,
}

/// The menu's rows, in order.
pub const PICKS: [Pick; 6] = [Pick::Off, Pick::Auto, Pick::Hours(1), Pick::Hours(4), Pick::Hours(8), Pick::Unlocked];

const HOUR: u64 = 3_600_000;

/// The mode the settings file keeps (`awake`): a timed On is not kept across a restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Saved {
    Off,
    Auto,
}

/// The power assertion the shell holds, weakest first: the stronger of two asked is held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    #[default]
    None,
    /// No idle sleep (`caffeinate -i`); the display may sleep and lock.
    System,
    /// Also the display on and idle lock never firing (`caffeinate -d`, `-u` every 4 min).
    Unlocked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Power {
    /// On the adapter, or a Mac with no battery.
    #[default]
    Adapter,
    Battery,
}

/// The state: the user's pick and toggle, the power source, and when an agent last worked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Awake {
    pub mode: Mode,
    /// Keep screen unlocked: off by default, only sleep is stopped.
    pub unlocked: bool,
    pub power: Power,
    /// The battery's charge in percent; None with no battery, or unread.
    pub battery: Option<u8>,
    /// The last tick an agent worked at.
    pub worked: Option<u64>,
    /// The hold the shell was last told.
    pub held: Hold,
}

impl Default for Awake {
    fn default() -> Self {
        Awake {
            mode: Mode::Auto,
            unlocked: false,
            power: Power::Adapter,
            battery: None,
            worked: None,
            held: Hold::None,
        }
    }
}

impl Saved {
    /// The settings' mode and toggle, as the shell tells the core: none set is Auto, the screen
    /// free to lock.
    pub fn read(saved: Option<Saved>, unlocked: Option<bool>) -> (Mode, bool) {
        let mode = match saved {
            Some(Saved::Off) => Mode::Off,
            Some(Saved::Auto) | None => Mode::Auto,
        };
        (mode, unlocked.unwrap_or(false))
    }
}

impl Mode {
    /// What the settings file keeps of it: a timed On keeps Auto, where it ends.
    pub fn saved(self) -> Saved {
        match self {
            Mode::Off => Saved::Off,
            Mode::Auto | Mode::On { .. } => Saved::Auto,
        }
    }
}

impl Awake {
    /// What `pick` does at `now`: a mode, or the toggle turned over.
    pub fn action(&self, pick: Pick, now: u64) -> crate::model::Action {
        use crate::model::Action;
        match pick {
            Pick::Off => Action::Awake { mode: Mode::Off },
            Pick::Auto => Action::Awake { mode: Mode::Auto },
            Pick::Hours(hours) => {
                Action::Awake { mode: Mode::On { until: now.saturating_add(u64::from(hours) * HOUR), hours } }
            }
            Pick::Unlocked => Action::AwakeUnlocked { on: !self.unlocked },
        }
    }

    /// A timed On's time left at `now`.
    pub fn left(&self, now: u64) -> Option<u64> {
        match self.mode {
            Mode::On { until, .. } => Some(until.saturating_sub(now)),
            _ => None,
        }
    }

    /// A row's words, the one in force checked, with why: `✓ Auto · 1 working · on power`,
    /// `✓ Auto · next run in 3h · on power`, `✓ On for 4 hours · 3h 12m left`, `✓ Keep screen
    /// unlocked`. `due`: the soonest run due within `WITHIN_MS`.
    pub fn label(&self, pick: Pick, now: u64, (working, background): (usize, usize), due: Option<u64>) -> String {
        let check = |on: bool| if on { "✓ " } else { "" };
        match pick {
            Pick::Off => format!("{}Off", check(self.mode == Mode::Off)),
            Pick::Auto => {
                let why = match (self.power, working + background) {
                    (Power::Battery, _) => "paused on battery".to_string(),
                    (Power::Adapter, 0) if let Some(at) = due => {
                        format!("next run in {} · on power", crate::calendar::span(at.saturating_sub(now)))
                    }
                    // Auto's grace: still held a while after the last work or run due went.
                    (Power::Adapter, 0) if self.mode == Mode::Auto && self.held != Hold::None => {
                        "held 5 min more".to_string()
                    }
                    (Power::Adapter, 0) => "nothing at work or due".to_string(),
                    (Power::Adapter, _) if background == 0 => format!("{working} working · on power"),
                    (Power::Adapter, _) if working == 0 => format!("{background} in background · on power"),
                    (Power::Adapter, _) => format!("{working} working, {background} in background · on power"),
                };
                format!("{}Auto · {why}", check(self.mode == Mode::Auto))
            }
            Pick::Hours(hours) => {
                let unit = if hours == 1 { "hour" } else { "hours" };
                let on = matches!(self.mode, Mode::On { hours: h, .. } if h == hours);
                let left = self.left(now).filter(|_| on).map(|ms| format!(" · {} left", crate::calendar::span(ms)));
                format!("{}On for {hours} {unit}{}", check(on), left.unwrap_or_default())
            }
            Pick::Unlocked => format!("{}Keep screen unlocked", check(self.unlocked)),
        }
    }

    /// When the hold may end with no other change: a timed On's time, or Auto's grace.
    pub fn ends(&self) -> Option<u64> {
        match self.mode {
            Mode::On { until, .. } => Some(until),
            Mode::Auto if self.held != Hold::None => self.worked.map(|at| at.saturating_add(GRACE_MS)),
            Mode::Auto | Mode::Off => None,
        }
    }

    /// A timed On past its time turns to Auto.
    pub fn expire(&mut self, now: u64) {
        if matches!(self.mode, Mode::On { until, .. } if now >= until) {
            self.mode = Mode::Auto;
        }
    }

    /// At `now`, with `working` agents: a timed On past its time turns to Auto, then the hold.
    /// e.g. Auto on the adapter, an agent stopped 2 minutes ago: held.
    pub fn judge(&mut self, now: u64, working: bool) -> Hold {
        self.expire(now);
        if working {
            self.worked = Some(now);
        }
        let held = match self.mode {
            Mode::Off => false,
            Mode::On { .. } => true,
            Mode::Auto => {
                let recent = self.worked.is_some_and(|at| now.saturating_sub(at) < GRACE_MS);
                self.power == Power::Adapter && recent
            }
        };
        match (held, self.unlocked) {
            (false, _) => Hold::None,
            (true, false) => Hold::System,
            (true, true) => Hold::Unlocked,
        }
    }
}

impl Model {
    /// The hold after each step; the shell told only of a change. The Curtain's (`curtain_hold`)
    /// joins it, whatever Stay awake says.
    pub(crate) fn judge_awake(&mut self, effects: &mut Vec<Effect>) {
        // Counted only where it decides: Auto, on the adapter. On's end first, so a step judges as
        // the one before it did.
        self.awake.expire(self.now);
        let counts = self.awake.mode == Mode::Auto && self.awake.power == Power::Adapter;
        let working = counts && self.at_work();
        // A run only due keeps the Mac from sleeping, never the screen unlocked: its agent, once at
        // work, does.
        let hold = match self.awake.judge(self.now, working) {
            Hold::None if counts && self.awake_due().is_some() => Hold::System,
            hold => hold,
        };
        let hold = hold.max(self.curtain_hold());
        if hold != self.awake.held {
            self.awake.held = hold;
            effects.push(Effect::KeepAwake { hold });
        }
    }

    /// When a `Tick` is due for the hold (`Model::due`, `next_due`): its end, or a run coming
    /// within `WITHIN_MS`.
    pub(crate) fn awake_ends(&self) -> Option<u64> {
        // A run's coming counts only where it decides: a mode or power change judges again.
        let counts = self.awake.mode == Mode::Auto && self.awake.power == Power::Adapter;
        let next = self.awake_next().filter(|_| counts);
        let near = next.map(|at| at.saturating_sub(WITHIN_MS)).filter(|at| *at > self.now);
        // A grace already over while a run due still holds: no tick for it, or every frame is due.
        let ends = self.awake.ends().filter(|at| *at > self.now);
        ends.into_iter().chain(near).min()
    }

    /// The soonest run that may start by itself: an armed routine's, an armed Later task's, a
    /// sleeping agent's wake.
    fn awake_next(&self) -> Option<u64> {
        let routine = self.routines.next_armed(self.now);
        routine.into_iter().chain(self.later_armed_next()).chain(self.wakes_next()).min()
    }

    /// That run, when it is due within `WITHIN_MS`: Auto holds for it.
    pub(crate) fn awake_due(&self) -> Option<u64> {
        self.awake_next().filter(|at| *at <= self.now.saturating_add(WITHIN_MS))
    }

    /// The user's pick, to the settings file; the shell's own (read from it) is not written back.
    pub(crate) fn save_awake(&self, effects: &mut Vec<Effect>) {
        if self.by_user {
            effects.push(Effect::SaveAwake { mode: self.awake.mode.saved(), unlocked: self.awake.unlocked });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};

    const MIN: u64 = 60_000;

    #[test]
    fn auto_holds_while_an_agent_works_on_the_adapter_and_a_grace_after() {
        let mut a = Awake::default();
        assert_eq!(a.judge(0, false), Hold::None, "no agent yet");
        assert_eq!(a.judge(MIN, true), Hold::System);
        assert_eq!(a.judge(MIN + GRACE_MS - 1, false), Hold::System, "within the grace");
        assert_eq!(a.judge(MIN + GRACE_MS, false), Hold::None, "the grace is over");
    }

    #[test]
    fn auto_never_holds_on_battery() {
        let mut a = Awake { power: Power::Battery, ..Awake::default() };
        assert_eq!(a.judge(0, true), Hold::None);
        a.power = Power::Adapter;
        assert_eq!(a.judge(1, false), Hold::System, "plugged in within the grace");
    }

    #[test]
    fn on_holds_on_battery_until_its_time_then_turns_to_auto() {
        let mut a = Awake { mode: Mode::On { until: 10 * MIN, hours: 1 }, power: Power::Battery, ..Awake::default() };
        assert_eq!(a.judge(0, false), Hold::System);
        assert_eq!(a.judge(10 * MIN, false), Hold::None);
        assert_eq!(a.mode, Mode::Auto);
    }

    #[test]
    fn off_never_holds() {
        let mut a = Awake { mode: Mode::Off, ..Awake::default() };
        assert_eq!(a.judge(0, true), Hold::None);
    }

    #[test]
    fn by_default_only_sleep_is_stopped_and_keep_screen_unlocked_holds_the_display_too() {
        let mut a = Awake::default();
        assert_eq!(a.judge(0, true), Hold::System, "the screen free to lock");
        a.unlocked = true;
        assert_eq!(a.judge(0, true), Hold::Unlocked);
    }

    fn working(m: &mut Model) {
        let state = crate::tasks::State::Running;
        let assign = crate::tasks::Assign::default();
        let add = Action::TaskAdd { title: "t".into(), priority: 1, state, tab: None, assign };
        m.update(add.sent_by(Origin::Socket));
    }

    fn holds(effects: &[Effect]) -> Vec<Hold> {
        effects.iter().filter_map(|e| if let Effect::KeepAwake { hold } = e { Some(*hold) } else { None }).collect()
    }

    fn tick(m: &mut Model, now: u64) -> Vec<Hold> {
        holds(&m.update(Action::Tick { now }.sent_by(Origin::System)))
    }

    #[test]
    fn the_shell_is_told_of_each_change_of_hold_once() {
        let mut m = Model::default();
        assert_eq!(tick(&mut m, MIN), [], "nothing at work: none, as it was");
        let state = crate::tasks::State::Running;
        let add = Action::TaskAdd { title: "t".into(), priority: 1, state, tab: None, assign: Default::default() };
        let started = m.update(add.sent_by(Origin::Socket));
        assert_eq!(holds(&started), [Hold::System], "held at the step an agent starts, not the next tick");
        assert_eq!(tick(&mut m, 3 * MIN), [], "still held: not said again");
        let unplugged = m.update(Action::SetPower { power: Power::Battery, battery: None }.sent_by(Origin::System));
        assert_eq!(holds(&unplugged), [Hold::None], "unplugged: released at once");
    }

    #[test]
    fn only_the_user_picks_and_only_the_users_pick_is_saved() {
        let mut m = Model::default();
        let socket = m.update(Action::Awake { mode: Mode::On { until: 10 * MIN, hours: 1 } }.sent_by(Origin::Socket));
        assert_eq!((m.awake.mode, holds(&socket)), (Mode::Auto, vec![]), "a client keeps no Mac awake");
        m.update(Action::AwakeUnlocked { on: true }.sent_by(Origin::Socket));
        assert!(!m.awake.unlocked);
        m.update(Action::SetPower { power: Power::Battery, battery: None }.sent_by(Origin::Socket));
        assert_eq!(m.awake.power, Power::Adapter, "nor makes up the power source");

        let read = m.update(Action::Awake { mode: Mode::Off }.sent_by(Origin::System));
        assert!(!read.iter().any(|e| matches!(e, Effect::SaveAwake { .. })), "read from the file: not written back");
        let picked = m.update(Action::Awake { mode: Mode::On { until: 10 * MIN, hours: 1 } }.sent_by(Origin::User));
        assert!(picked.contains(&Effect::SaveAwake { mode: Saved::Auto, unlocked: false }), "{picked:?}");
        assert_eq!(holds(&picked), [Hold::System], "held at once");
        let toggled = m.update(Action::AwakeUnlocked { on: true }.sent_by(Origin::User));
        assert!(toggled.contains(&Effect::SaveAwake { mode: Saved::Auto, unlocked: true }));
        assert_eq!(holds(&toggled), [Hold::Unlocked]);
    }

    #[test]
    fn a_tick_is_due_when_the_hold_may_end_with_nothing_else_due() {
        let mut m = Model::default();
        m.update(Action::Awake { mode: Mode::On { until: 10 * MIN, hours: 1 } }.sent_by(Origin::User));
        assert_eq!(m.next_due(), Some(10 * MIN));
        assert!(!m.due(10 * MIN - 1) && m.due(10 * MIN));
        assert_eq!(tick(&mut m, 10 * MIN), [Hold::None], "its time: Auto, nothing at work, released");
        // Auto's grace: due when it ends.
        working(&mut m);
        tick(&mut m, 21 * MIN);
        m.tasks.list.clear();
        tick(&mut m, 22 * MIN);
        assert_eq!(m.next_due(), Some(21 * MIN + GRACE_MS), "from the last tick it worked at");
        assert_eq!(tick(&mut m, 21 * MIN + GRACE_MS), [Hold::None]);
        assert_eq!(m.next_due(), None);
    }

    #[test]
    fn a_grace_over_under_another_hold_asks_for_no_tick() {
        let mut m = Model::default();
        working(&mut m);
        tick(&mut m, MIN);
        m.tasks.list.clear();
        // The Curtain still holds once the grace is over: Auto's end is past, never due again.
        m.update(Action::CurtainDraw { now: 2 * MIN, seed: 7 }.sent_by(Origin::User));
        tick(&mut m, MIN + GRACE_MS + 1);
        assert_eq!(m.awake.held, Hold::Unlocked);
        assert!(!m.due(MIN + GRACE_MS + 2), "{:?}", m.next_due());
    }

    #[test]
    fn the_users_own_power_source_is_refused_too() {
        let mut m = Model::default();
        m.update(Action::SetPower { power: Power::Battery, battery: None }.sent_by(Origin::User));
        assert_eq!(m.awake.power, Power::Adapter);
    }

    #[test]
    fn the_settings_say_auto_and_the_screen_free_to_lock_unless_they_say_otherwise() {
        assert_eq!(Saved::read(None, None), (Mode::Auto, false));
        assert_eq!(Saved::read(Some(Saved::Off), Some(true)), (Mode::Off, true));
        let (settings, wrong) = crate::settings::Settings::read(r#"{"awake": "off", "awake_unlocked": true}"#);
        assert_eq!((settings.awake, settings.awake_unlocked, wrong.len()), (Some(Saved::Off), Some(true), 0));
    }

    #[test]
    fn the_menu_checks_what_is_in_force_and_says_why() {
        let mut a = Awake::default();
        assert_eq!(a.label(Pick::Auto, 0, (1, 0), None), "✓ Auto · 1 working · on power");
        assert_eq!(a.label(Pick::Auto, 0, (0, 1), None), "✓ Auto · 1 in background · on power");
        assert_eq!(a.label(Pick::Auto, 0, (2, 1), None), "✓ Auto · 2 working, 1 in background · on power");
        assert_eq!(a.label(Pick::Off, 0, (1, 0), None), "Off");
        assert_eq!(a.label(Pick::Unlocked, 0, (1, 0), None), "Keep screen unlocked");
        assert_eq!(a.label(Pick::Auto, 0, (0, 0), None), "✓ Auto · nothing at work or due");
        assert_eq!(a.label(Pick::Auto, 0, (0, 0), Some(3 * HOUR)), "✓ Auto · next run in 3h · on power");
        a.held = Hold::System;
        assert_eq!(a.label(Pick::Auto, 0, (0, 0), None), "✓ Auto · held 5 min more", "its grace");
        a.held = Hold::None;
        a.power = Power::Battery;
        assert_eq!(a.label(Pick::Auto, 0, (1, 0), None), "✓ Auto · paused on battery");
        let crate::model::Action::Awake { mode } = a.action(Pick::Hours(4), 0) else { panic!() };
        assert_eq!(mode, Mode::On { until: 4 * HOUR, hours: 4 });
        a.mode = mode;
        assert_eq!(a.label(Pick::Hours(4), 48 * MIN, (0, 0), None), "✓ On for 4 hours · 3h 12m left");
        assert_eq!(a.label(Pick::Hours(1), 48 * MIN, (0, 0), None), "On for 1 hour");
        assert_eq!(a.label(Pick::Auto, 0, (0, 0), None), "Auto · paused on battery");
        assert_eq!(a.action(Pick::Unlocked, 0), crate::model::Action::AwakeUnlocked { on: true });
        a.unlocked = true;
        assert_eq!(a.label(Pick::Unlocked, 0, (1, 0), None), "✓ Keep screen unlocked");
    }

    #[test]
    fn the_users_pick_in_the_menu_holds_and_a_clients_opens_none() {
        use crate::model::{Action, Effect, Envelope, Origin};
        use crate::row_menu::MenuOf;
        let mut m = Model::default();
        let open = Action::RowMenu { row: MenuOf::Awake, dots: None, keys: false };
        assert_eq!(m.refusal(&open, Origin::Socket), Some(USERS_ALONE));
        m.update(Envelope { action: open, origin: Origin::User });
        let effects = m.update(Envelope { action: Action::RowMenuChoose { index: Some(3) }, origin: Origin::User });
        assert_eq!(m.awake.mode, Mode::On { until: 4 * HOUR, hours: 4 });
        assert!(m.row_menu.is_none());
        assert!(effects.contains(&Effect::KeepAwake { hold: Hold::System }), "{effects:?}");
        assert!(effects.contains(&Effect::SaveAwake { mode: Saved::Auto, unlocked: false }), "{effects:?}");
    }

    #[test]
    fn a_timed_on_is_saved_as_auto() {
        assert_eq!(Mode::On { until: 1, hours: 1 }.saved(), Saved::Auto);
        assert_eq!(Mode::Off.saved(), Saved::Off);
    }
}
