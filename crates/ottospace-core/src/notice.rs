//! Notices: app-level messages, by level, drawn as toast cards over the window's bottom right.
//! They take no room: the panes never move for one.

use serde::Serialize;

use crate::model::Origin;

/// Why a client's dismissal does nothing.
pub const USERS_ALONE: &str = "only the user dismisses a notice";
/// A meeting's notice in the state: its title is other people's text, and every reply carries the state.
pub const MEETING: &str = "Meeting started";
/// A failure of the user's `config.ts` in the state: its title and error are the file's words.
pub const CONFIG_TS: &str = "config.ts failed";
/// And of one reloaded: which commands came or went are the user's words.
pub const CONFIG_TS_RELOADED: &str = "config.ts reloaded";

/// How pressing a notice is, least first: the bar's colour, and what may replace what. A
/// meeting that started is time-critical: over a warning, under an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Info,
    Warning,
    Meeting,
    Error,
}

/// What a notice is about: each kind of app-level message, classified once (`level`, `about`).
///
/// An answer to its sender is on the bar only when the user's own step said it: a client's or a
/// timer's is in the reply's `notice`, and moves nothing. The app's state shows whoever's step
/// found it (`on_bar`).
///
/// | Kind | Level | About | Another sender's on the bar |
/// |---|---|---|---|
/// | `failed` | error | the app: a step of the user's or a timer's that failed; of a client's, a shell or agent not started, a file not written, a window of the user's it moved | yes, never over the user's (`replaces`) |
/// | `refused` | warning | the sender: why its step did nothing | no |
/// | `unsaved` | error | the app | yes |
/// | `unstarted` | error | the app: timed starts refused, all not dismissed yet | yes |
/// | `told` | info | the sender: what its step did | no |
/// | `settings_problem`, `settings_restart` | error, info | the app | yes |
/// | `start` | error | the app | yes |
/// | `keys` | warning | the app | yes |
/// | `editor` | info | the app | yes |
/// | `undo` | info | the sender: a workspace deleted or updated (a tab saved again, added or removed), offered back (`Workbooks::notice`) | no |
/// | `config_ts` | error | the app: the user's `config.ts`, or a command of it, failed | yes |
/// | `config_ts_reloaded` | info | the app: a save of `config.ts` is on, offered back (`Model::config_ts_reloaded`) | yes |
/// | `meeting` | meeting | the app: a meeting started and no call is on (`Calendar::banner`) | yes |
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A step that failed: a shell or agent that did not start, a file not written.
    Failed,
    /// Why a step did nothing: the core's reason (`Effect::Notice`), or the shell's to a client.
    Refused,
    /// A task, mark, workbook or layout that could not be saved.
    Unsaved,
    /// Starts their time did not make, and why (`Model::unstarted_notice`): one for all, so none is lost.
    Unstarted,
    /// What the user's own step did (`Effect::Told`).
    Told,
    /// `settings.json` has a problem: the last good settings stay.
    SettingsProblem,
    /// `settings.json` changed a key that applies at the next start.
    SettingsRestart,
    /// Found at start: a config or font problem, a file of marks, workbooks or layout not read.
    Start,
    /// A global key (return, capture) that could not be registered.
    Keys,
    /// The user's editor gave its text back.
    Editor,
    /// A meeting started and no call is on. Its title is drawn, never in the state (`MEETING`).
    Meeting,
    /// The user's `config.ts` failed, or a command of it. Why is drawn, never in the state (`CONFIG_TS`).
    ConfigTs,
    /// A save of `config.ts` was reloaded. What changed is drawn, never in the state (`CONFIG_TS_RELOADED`).
    ConfigTsReloaded,
    /// The user's change that may be taken back for a few seconds: a workspace deleted or updated.
    Undo,
}

impl Kind {
    pub fn level(self) -> Level {
        match self {
            Kind::Failed | Kind::Unsaved | Kind::Unstarted | Kind::SettingsProblem | Kind::Start | Kind::ConfigTs => {
                Level::Error
            }
            Kind::Refused | Kind::Keys => Level::Warning,
            Kind::Told | Kind::SettingsRestart | Kind::Editor | Kind::Undo | Kind::ConfigTsReloaded => Level::Info,
            Kind::Meeting => Level::Meeting,
        }
    }

    /// Whom it is for: an answer is its sender's, the app's state is everyone's.
    pub fn about(self) -> About {
        match self {
            Kind::Refused | Kind::Told | Kind::Undo => About::Sender,
            _ => About::App,
        }
    }

    /// The one action the bar offers beside the text.
    pub fn offer(self) -> Option<Offer> {
        match self {
            Kind::SettingsProblem => Some(Offer::OpenSettings),
            // Only a meeting with an `https:` link: the shell asks the calendar.
            Kind::Meeting => Some(Offer::Join),
            // Taken only from the user's click: a client's is refused (`WorkbookUndo`).
            Kind::Undo | Kind::ConfigTsReloaded => Some(Offer::Undo),
            _ => None,
        }
    }

    /// How long its card shows before it goes by itself (`Clocks`), in ms. None: until dismissed,
    /// mended or over; an Undo's time is its offer's (`Model::undo_left`).
    pub fn lasts(self) -> Option<u64> {
        match (self, self.level()) {
            (Kind::Undo, _) => None,
            (_, Level::Info) => Some(INFO_MS),
            (_, Level::Warning) => Some(WARNING_MS),
            (_, Level::Meeting | Level::Error) => None,
        }
    }

    /// Zen holds its card back until it ends: news of the app or the calendar, not an answer to the
    /// user's step, a failure or unsaved work.
    pub fn waits_in_zen(self) -> bool {
        use Kind::*;
        matches!(self, Meeting | SettingsProblem | SettingsRestart | Start | Keys | ConfigTsReloaded)
    }

    /// How long its card's bar takes from whole to nothing, in ms. None: it has none.
    pub fn bar_ms(self) -> Option<u64> {
        if self == Kind::Undo { Some(crate::tasks::NOTICE_MS) } else { self.lasts() }
    }

    /// It is held in a slot, emptied on a dismissal: said again, it shows again. The others (the
    /// settings' line, what was found at start) stay as they are until fixed, so the core
    /// remembers them as dismissed (`Model::notice_hidden`). A meeting is held by the calendar:
    /// its × is `CalendarDismiss`.
    pub fn held(self) -> bool {
        !matches!(self, Kind::SettingsProblem | Kind::SettingsRestart | Kind::Start)
    }
}

/// Whom a notice is for (`Kind::about`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    /// An answer to the one whose step it was: why it did nothing, or what it did.
    Sender,
    /// The app's state: a file not read or not saved, a shell or agent that did not start.
    App,
}

/// An action a notice offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Offer {
    OpenSettings,
    /// The meeting's link: opened only on the user's click (`CalendarJoin`).
    Join,
    Undo,
}

impl Offer {
    pub fn label(self) -> &'static str {
        match self {
            Offer::OpenSettings => "Open settings",
            Offer::Join => "Join",
            Offer::Undo => "Undo",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub kind: Kind,
    pub text: String,
}

impl Notice {
    pub fn level(&self) -> Level {
        self.kind.level()
    }

    /// A level glyph, so the level is not said by colour alone. Never a cross: × is Dismiss.
    /// An error's `!` is drawn in a filled circle (`ui::notice_line`).
    pub fn glyph(&self) -> &'static str {
        match self.level() {
            Level::Error => "!",
            Level::Meeting => "◷",
            Level::Warning => "▲",
            Level::Info => "ⓘ",
        }
    }

    /// What the state says of it: a meeting's title is never there.
    pub fn public_text(&self) -> &str {
        match self.kind {
            Kind::Meeting => MEETING,
            Kind::ConfigTs => CONFIG_TS,
            Kind::ConfigTsReloaded => CONFIG_TS_RELOADED,
            _ => &self.text,
        }
    }
}

/// How long information and a warning show (`Kind::lasts`).
pub const INFO_MS: u64 = 15_000;
pub const WARNING_MS: u64 = 30_000;
/// How often a card's time is looked at while it runs. Its bar moves between two looks (only at one under Reduce Motion).
pub const BAR_MS: u64 = 250;
/// The most time one look takes off a card: a loop that slept or stalled ends none unseen.
pub const LOOK_MS: u64 = 1_000;

/// A live notice, and which saying of it this is: the same words said again are a new one.
pub type Said = (Notice, u64);

/// Whether `a` and `b` are one saying. A meeting's line ages: it is one while it is that meeting's.
fn one(a: &Said, b: &Said) -> bool {
    a == b || (a.0.kind == Kind::Meeting && b.0.kind == Kind::Meeting && a.1 == b.1)
}

/// Most notices the log keeps, and most characters of one its menu says.
pub const LOG_MOST: usize = 50;
const LOG_LINE: usize = 90;
/// Why a client may not read the log: it holds paths and meetings' titles.
pub const LOG_USERS: &str = "the notices said before are the user's to read";
/// Why only the shell adds to it.
pub const LOG_SHELLS: &str = "only Taloplex says what its toast showed";

/// A notice the toast had, and when (ms since 1970). `n`: its own number, never used again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Past {
    pub n: u32,
    pub at: u64,
    pub notice: Notice,
}

/// The notices the toast had, dismissed and replaced ones too, until ottospace quits. Never in the state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Log {
    past: std::collections::VecDeque<Past>,
    said: u32,
    /// What the open menu lists, kept whole: a notice that comes meanwhile moves no row and drops none.
    listed: Vec<Past>,
}

impl Log {
    pub(crate) fn add(&mut self, notice: Notice, at: u64) {
        // Said again and again (a key held down): one entry, at its last time. Two Undos are two things done.
        let again = |last: &&mut Past| last.notice == notice && notice.kind != Kind::Undo;
        if let Some(last) = self.past.front_mut().filter(again) {
            last.at = at;
            return;
        }
        self.said += 1;
        self.past.push_front(Past { n: self.said, at, notice });
        self.past.truncate(LOG_MOST);
    }

    /// Newest first.
    pub fn past(&self) -> impl Iterator<Item = &Past> {
        self.past.iter()
    }

    pub fn get(&self, n: u32) -> Option<&Past> {
        self.listed.iter().chain(&self.past).find(|past| past.n == n)
    }

    /// The menu opens: it lists what there is now.
    pub(crate) fn list(&mut self) {
        self.listed = self.past.iter().cloned().collect();
    }

    pub(crate) fn listed(&self) -> impl Iterator<Item = u32> {
        self.listed.iter().map(|past| past.n)
    }
}

impl Past {
    /// Its row: `09:41  No repository in /tmp`, cut; a click copies all of it.
    pub(crate) fn line(&self, zone: &crate::later::Zone) -> String {
        let at = crate::calendar::clock(self.at, zone.at(self.at));
        format!("{at}  {}", crate::ax::truncate(&self.notice.text, LOG_LINE))
    }
}

/// The time each card has left. It runs only while the card can be read: on show, not pointed
/// at, ottospace in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clocks {
    seen: Vec<Said>,
    /// Each with the time left, and whether it ran at the last look.
    left: Vec<(Said, u64, bool)>,
    at: u64,
}

impl Clocks {
    /// Those of `live` that came since this was last asked, to be logged.
    pub fn came(&mut self, live: &[Said]) -> Vec<Notice> {
        let new = live.iter().filter(|said| !self.seen.iter().any(|seen| one(seen, said)));
        let came = new.map(|said| said.0.clone()).collect();
        self.seen = live.to_vec();
        came
    }

    /// A look at `now` (a clock that only goes on): `live` are the notices there are, `runs` whether
    /// a card's time runs. Those whose time is up, to be taken off.
    pub fn look(&mut self, live: &[Said], runs: impl Fn(&Notice) -> bool, now: u64) -> Vec<Notice> {
        let passed = now.saturating_sub(self.at).min(LOOK_MS);
        self.at = now;
        self.left.retain(|(said, ..)| live.contains(said));
        for (said, left, ran) in &mut self.left {
            // What ran since the last look, also if it stops here: the bar has shown it gone. The time
            // away is not taken off at the return. One that stops here is not over: it was just pointed at.
            let run = runs(&said.0);
            if std::mem::replace(ran, run) {
                *left = left.saturating_sub(passed).max(u64::from(!run));
            }
        }
        for said in live {
            if let Some(lasts) = said.0.kind.lasts()
                && !self.left.iter().any(|(held, ..)| held == said)
            {
                self.left.push((said.clone(), lasts, runs(&said.0)));
            }
        }
        self.left.iter().filter(|(_, left, _)| *left == 0).map(|(said, ..)| said.0.clone()).collect()
    }

    /// How much of `notice`'s time is left, 1 to 0. None: it does not go by itself.
    pub fn left(&self, notice: &Notice) -> Option<f32> {
        let (_, left, _) = self.left.iter().find(|((held, _), ..)| held == notice)?;
        Some(*left as f32 / notice.kind.lasts()? as f32)
    }
}

/// The notice on top (the toast's first card, what Esc dismisses) of `live` (newest and most pressing first, as the shell lists
/// them): the first of the highest level, so an error is not replaced by information. One the
/// user dismissed (`hidden`) is not shown again while it says the same.
pub fn shown(live: &[Notice], hidden: &[Notice]) -> Option<Notice> {
    stack(live, hidden).0.into_iter().next()
}

/// How many cards the toast shows; the rest are "+N more".
pub const CARDS: usize = 3;

/// The toast's cards of `live` (as `shown` takes them): the most pressing first, of one level
/// the newer, so the first is `shown`'s. At most `CARDS`, and how many more there are. Undos
/// past them take the last places (both a workspace's and a task's), so none runs out unseen.
pub fn stack(live: &[Notice], hidden: &[Notice]) -> (Vec<Notice>, usize) {
    let mut all: Vec<Notice> = live.iter().filter(|notice| !hidden.contains(notice)).cloned().collect();
    // Stable: of one level, the order they came in.
    all.sort_by_key(|notice| std::cmp::Reverse(notice.level()));
    // Past the first `CARDS - undos` places, Undos first; the top card stays the most pressing.
    let undos = all.iter().filter(|notice| notice.kind == Kind::Undo).count().min(CARDS - 1);
    let head = (CARDS - undos).min(all.len());
    all[head..].sort_by_key(|notice| notice.kind != Kind::Undo);
    let more = all.len().saturating_sub(CARDS);
    all.truncate(CARDS);
    (all, more)
}

/// Whether a failure of `by`'s step may take the place of the one `shown_by` caused: a
/// client's never covers the user's.
pub fn replaces(by: Origin, shown_by: Option<Origin>) -> bool {
    !(by == Origin::Socket && shown_by == Some(Origin::User))
}

/// Whether what a step of `by` said shows on the user's bar. An answer shows to the user alone:
/// a client's refusal is in its reply's `notice`, and moves nothing of the user's.
pub fn on_bar(kind: Kind, by: Origin) -> bool {
    by == Origin::User || kind.about() == About::App
}

/// Whether a window that could not be hosted goes on the bar. `in_pane`: a pane waits for it
/// and says why. A step of the system's (a layout restored at start) leaves it to that pane.
pub fn unhosted_on_bar(by: Origin, in_pane: bool) -> bool {
    !(by == Origin::System && in_pane)
}

/// The kind of a step's line. `refused`: the core's own reason (`Effect::Notice`). `broke`: the
/// app's failure (a shell or agent not started, a file not written). A client's is otherwise
/// its answer: the shell's reason why its request did nothing.
pub fn said(refused: bool, broke: bool, by: Origin) -> Kind {
    if refused || (by == Origin::Socket && !broke) { Kind::Refused } else { Kind::Failed }
}

/// The bar's slot for a step's line: what it says, and whose step said it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub said: Option<Notice>,
    pub by: Option<Origin>,
    /// How many lines it has taken: the same words said again are another.
    pub count: u64,
}

impl Held {
    /// The slot after a step of `by` left `now` as its line (`None`: it cleared the line). An
    /// answer to another sender is not taken, nor a client's line over the user's; a client
    /// clears only a client's line, so its success closes no bar it did not open.
    pub fn after(&self, now: Option<Notice>, by: Origin) -> Held {
        let held_by = self.by.filter(|_| self.said.is_some());
        let takes = match &now {
            Some(notice) => on_bar(notice.kind, by) && replaces(by, held_by),
            None => by != Origin::Socket || held_by.is_none_or(|held_by| held_by == by),
        };
        let count = self.count + u64::from(now.is_some());
        if takes { Held { said: now, by: Some(by), count } } else { self.clone() }
    }
}

/// How long the toast takes to come in or go, in milliseconds.
pub const OPEN_MS: f32 = 180.;

#[cfg(test)]
mod tests {
    #[test]
    fn the_toast_stacks_three_most_pressing_first_and_an_undo_never_falls_off() {
        let said = |kind: Kind, text: &str| Notice { kind, text: text.into() };
        let undo = said(Kind::Undo, "Workspace closed");
        let (failed, unsaved) = (said(Kind::Failed, "no shell"), said(Kind::Unsaved, "not saved"));
        let (meeting, keys) = (said(Kind::Meeting, "standup"), said(Kind::Keys, "⌃⌥⌘Space"));
        assert_eq!(stack(&[], &[]), (vec![], 0));
        // Most pressing first, of one level the first listed: the first card is `shown`'s.
        let live = [keys.clone(), failed.clone(), meeting.clone(), unsaved.clone()];
        let (cards, more) = stack(&live, &[]);
        assert_eq!((cards.clone(), more), (vec![failed.clone(), unsaved.clone(), meeting.clone()], 1));
        assert_eq!(shown(&live, &[]).as_ref(), cards.first());
        // An Undo under three higher notices takes the last place: it does not run out unseen.
        let live = [meeting.clone(), failed.clone(), undo.clone(), unsaved.clone(), keys.clone()];
        assert_eq!(stack(&live, &[]), (vec![failed.clone(), unsaved.clone(), undo.clone()], 2));
        // Two Undos (a workspace's, a task's) under three higher: both stay in view.
        let done = said(Kind::Undo, "Done · fix it");
        let live = [meeting.clone(), failed.clone(), undo.clone(), done.clone(), unsaved.clone()];
        assert_eq!(stack(&live, &[]), (vec![failed.clone(), undo.clone(), done.clone()], 2));
        assert_eq!(shown(&live, &[]), Some(failed.clone()));
        // Dismissed: not a card, nor counted.
        assert_eq!(stack(&[failed.clone(), undo.clone()], std::slice::from_ref(&undo)), (vec![failed], 0));
    }

    use super::*;

    #[test]
    fn each_kind_of_message_has_one_level_and_offer() {
        use Kind::*;
        let table = [
            (Failed, Level::Error, None, true),
            (Refused, Level::Warning, None, true),
            (Unsaved, Level::Error, None, true),
            (Unstarted, Level::Error, None, true),
            (Told, Level::Info, None, true),
            (SettingsProblem, Level::Error, Some(Offer::OpenSettings), false),
            (SettingsRestart, Level::Info, None, false),
            (Start, Level::Error, None, false),
            (Keys, Level::Warning, None, true),
            (Editor, Level::Info, None, true),
            (Meeting, Level::Meeting, Some(Offer::Join), true),
            (Undo, Level::Info, Some(Offer::Undo), true),
            (ConfigTs, Level::Error, None, true),
            (ConfigTsReloaded, Level::Info, Some(Offer::Undo), true),
        ];
        for (kind, level, offer, held) in table {
            assert_eq!((kind.level(), kind.offer(), kind.held()), (level, offer, held), "{kind:?}");
        }
    }

    #[test]
    fn no_levels_glyph_reads_as_the_dismissal() {
        let kinds = [Kind::Failed, Kind::Meeting, Kind::Refused, Kind::Told];
        let glyphs: Vec<&str> = kinds.map(|kind| Notice { kind, text: String::new() }.glyph()).to_vec();
        assert_eq!(glyphs, ["!", "◷", "▲", "ⓘ"]);
    }

    #[test]
    fn an_answer_shows_to_the_user_alone_and_the_apps_state_to_everyone() {
        use Kind::*;
        use Origin::*;
        let all = [Failed, Refused, Unsaved, Told, SettingsProblem, SettingsRestart, Start, Keys];
        for kind in all.into_iter().chain([Editor, Meeting, Undo, ConfigTs, ConfigTsReloaded]) {
            let answer = matches!(kind, Refused | Told | Undo);
            assert_eq!(kind.about() == About::Sender, answer, "{kind:?}");
            // The user's own always shows; anyone else's only when it is about the app.
            assert_eq!((on_bar(kind, User), on_bar(kind, Socket), on_bar(kind, System)), (true, !answer, !answer));
        }
    }

    #[test]
    fn a_restored_pane_that_waits_for_its_window_raises_no_bar() {
        use Origin::*;
        // A layout restored at start: its pane says "Spotify is not running"; the bar does not.
        assert!(!unhosted_on_bar(System, true));
        // The user's "Open", a client's request, a window with no pane to wait in: on the bar.
        assert!(unhosted_on_bar(User, true) && unhosted_on_bar(Socket, true));
        assert!(unhosted_on_bar(System, false));
    }

    #[test]
    fn what_a_clients_step_says_is_its_answer_unless_the_app_broke() {
        use Origin::*;
        // (the core's reason, marked as broken, the sender) -> the kind
        for (refused, broke, by, kind) in [
            (true, false, User, Kind::Refused),
            (false, false, User, Kind::Failed),
            (false, true, User, Kind::Failed),
            (false, false, System, Kind::Failed),
            (true, false, System, Kind::Refused),
            (false, false, Socket, Kind::Refused),
            (true, false, Socket, Kind::Refused),
            (false, true, Socket, Kind::Failed),
        ] {
            assert_eq!(said(refused, broke, by), kind, "{refused} {broke} {by:?}");
        }
        // So a client's refusal never reaches the bar, and a shell it could not start does.
        assert!(!on_bar(said(false, false, Socket), Socket));
        assert!(on_bar(said(false, true, Socket), Socket));
    }

    #[test]
    fn a_refusal_of_another_sender_leaves_the_bar_as_it_was() {
        use Origin::*;
        let line = |kind, text: &str| Some(Notice { kind, text: text.into() });
        // Its count is `the_same_words_said_again_are_another_line`'s.
        let held = |said: &Option<Notice>, by| Held { said: said.clone(), by: Some(by), count: 0 };
        let line_of = |held: Held| Held { count: 0, ..held };
        let (refused, failed) =
            (line(Kind::Refused, "only the user renames a workspace"), line(Kind::Failed, "no shell"));
        let users = line(Kind::Refused, "No repository in /tmp");
        // An empty bar stays empty, and so closed: nothing under the top row moves.
        for by in [Socket, System] {
            assert_eq!(line_of(Held::default().after(refused.clone(), by)), Held::default(), "{by:?}");
        }
        // What stands, whoever said it, is neither covered nor cleared by the refusal.
        for stands in [held(&users, User), held(&failed, System), held(&failed, Socket)] {
            assert_eq!(line_of(stands.after(refused.clone(), Socket)), stands);
            assert_eq!(line_of(stands.after(refused.clone(), System)), stands);
        }
        // The user's own refusal shows, also over a client's failure.
        assert_eq!(line_of(Held::default().after(users.clone(), User)), held(&users, User));
        assert_eq!(line_of(held(&failed, Socket).after(users.clone(), User)), held(&users, User));
        // The app's failure shows whoever's step found it, but a client's never over the user's.
        assert_eq!(line_of(Held::default().after(failed.clone(), Socket)), held(&failed, Socket));
        assert_eq!(line_of(held(&failed, System).after(failed.clone(), Socket)), held(&failed, Socket));
        assert_eq!(line_of(held(&users, User).after(failed.clone(), Socket)), held(&users, User));
        assert_eq!(line_of(held(&users, User).after(failed.clone(), System)), held(&failed, System));
        // Nor does a client's step clear the user's or the system's: only a client's.
        assert_eq!(line_of(held(&users, User).after(None, Socket)), held(&users, User));
        assert_eq!(line_of(held(&failed, System).after(None, Socket)), held(&failed, System));
        assert_eq!(line_of(held(&failed, Socket).after(None, Socket)), held(&None, Socket));
        assert_eq!(line_of(held(&failed, Socket).after(None, System)), held(&None, System));
        assert_eq!(line_of(held(&users, User).after(None, User)), held(&None, User));
        // The user's line once cleared, a client's failure shows.
        assert_eq!(line_of(held(&None, User).after(failed.clone(), Socket)), held(&failed, Socket));
    }

    #[test]
    fn the_same_words_said_again_are_another_line() {
        let line = Some(Notice { kind: Kind::Refused, text: "No repository in /tmp".into() });
        let once = Held::default().after(line.clone(), Origin::User);
        let again = once.after(line.clone(), Origin::User);
        assert_eq!((once.count, again.count), (1, 2));
        // A client's refusal is not taken, so the user's card keeps its time.
        assert_eq!(again.after(line, Origin::Socket), again);
    }

    #[test]
    fn information_and_warnings_run_out_and_errors_meetings_and_undos_do_not() {
        use Kind::*;
        for kind in [Told, SettingsRestart, Editor, ConfigTsReloaded] {
            assert_eq!(kind.lasts(), Some(INFO_MS), "{kind:?}");
        }
        for kind in [Refused, Keys] {
            assert_eq!(kind.lasts(), Some(WARNING_MS), "{kind:?}");
        }
        for kind in [Failed, Unsaved, Unstarted, SettingsProblem, Start, Meeting, Undo, ConfigTs] {
            assert_eq!(kind.lasts(), None, "{kind:?}");
        }
        assert_eq!(
            (Undo.bar_ms(), Told.bar_ms(), Failed.bar_ms()),
            (Some(crate::tasks::NOTICE_MS), Some(INFO_MS), None)
        );
    }

    #[test]
    fn a_cards_time_runs_only_while_it_can_be_read() {
        let said = |kind, text: &str, n| (Notice { kind, text: text.into() }, n);
        let (told, failed) = (said(Kind::Told, "Made app-fix", 1), said(Kind::Failed, "no shell", 1));
        let live = [told.clone(), failed.clone()];
        let mut clocks = Clocks::default();
        assert!(clocks.look(&live, |_| true, 50_000).is_empty());
        assert_eq!((clocks.left(&told.0), clocks.left(&failed.0)), (Some(1.), None));
        // Paused (pointed at, or another app in front) 150 ms on: those are gone, as its bar showed,
        // then nothing more, however long.
        for s in 0..60 {
            assert!(clocks.look(&live, |_| false, 50_150 + s * 1_000).is_empty());
        }
        let paused = Some(14_850. / 15_000.);
        assert_eq!(clocks.left(&told.0), paused);
        // Back just before a look: the time away is not taken off.
        assert!(clocks.look(&live, |_| true, 110_000).is_empty());
        assert_eq!(clocks.left(&told.0), paused);
        // Running: down to nothing in its time, then it is up. The error stays.
        for s in 1..15 {
            assert!(clocks.look(&live, |_| true, 110_000 + s * 1_000).is_empty(), "{s}");
        }
        assert!((clocks.left(&told.0).unwrap() - 0.85 / 15.).abs() < 0.001);
        assert_eq!(clocks.look(&live, |_| true, 125_000), [told.0.clone()]);
        // Gone, then the same words again: a whole time anew.
        assert!(clocks.look(std::slice::from_ref(&failed), |_| true, 125_100).is_empty());
        let again = said(Kind::Told, "Made app-fix", 2);
        assert!(clocks.look(std::slice::from_ref(&again), |_| true, 125_200).is_empty());
        assert_eq!(clocks.left(&again.0), Some(1.));
    }

    #[test]
    fn a_card_pointed_at_as_its_time_ends_stays_until_the_pointer_goes() {
        let live = [(Notice { kind: Kind::Refused, text: "No repository in /tmp".into() }, 1)];
        let mut clocks = Clocks::default();
        for at in 0..30 {
            assert!(clocks.look(&live, |_| true, at * 1_000).is_empty());
        }
        assert!(clocks.look(&live, |_| false, 30_000).is_empty());
        assert!(clocks.look(&live, |_| true, 31_000).is_empty());
        assert_eq!(clocks.look(&live, |_| true, 31_016), [live[0].0.clone()]);
    }

    #[test]
    fn a_loop_that_slept_takes_one_look_off_a_card_and_said_again_it_starts_anew() {
        let said = |n| [(Notice { kind: Kind::Refused, text: "No repository in /tmp".into() }, n)];
        let mut clocks = Clocks::default();
        clocks.look(&said(1), |_| true, 0);
        assert!(clocks.look(&said(1), |_| true, 3_600_000).is_empty(), "asleep for an hour");
        assert_eq!(clocks.left(&said(1)[0].0), Some(29. / 30.));
        clocks.look(&said(2), |_| true, 3_600_250);
        assert_eq!(clocks.left(&said(2)[0].0), Some(1.));
    }

    #[test]
    fn each_saying_comes_once_and_an_ageing_meeting_is_one() {
        let said = |kind, text: &str, n| (Notice { kind, text: text.into() }, n);
        let mut clocks = Clocks::default();
        let mut came = |live: &[Said]| clocks.came(live).len();
        let error = said(Kind::Failed, "no shell", 1);
        assert_eq!((came(&[error.clone()]), came(&[error])), (1, 0));
        assert_eq!(came(&[said(Kind::Failed, "no shell", 2)]), 1, "said again");
        // The same meeting a minute on; then another.
        assert_eq!(came(&[said(Kind::Meeting, "Meeting: Sync · just started", 7)]), 1);
        assert_eq!(came(&[said(Kind::Meeting, "Meeting: Sync · started 1m ago", 7)]), 0);
        assert_eq!(came(&[said(Kind::Meeting, "Meeting: Sync · just started", 8)]), 1);
    }

    #[test]
    fn the_log_keeps_the_last_newest_first_and_an_open_menu_keeps_its_rows() {
        let mut log = Log::default();
        for n in 0..LOG_MOST as u64 + 5 {
            log.add(Notice { kind: Kind::Told, text: format!("step {n}") }, n);
        }
        assert_eq!((log.past().count(), log.past().next().map(|past| past.at)), (LOG_MOST, Some(LOG_MOST as u64 + 4)));
        log.list();
        let listed: Vec<u32> = log.listed().collect();
        log.add(Notice { kind: Kind::Told, text: "one more".into() }, 100);
        // The oldest went for it; no other row moved.
        assert_eq!(log.listed().collect::<Vec<_>>(), listed);
        // The row the log dropped meanwhile is still whole in the menu.
        let oldest = log.get(listed[LOG_MOST - 1]).map(|past| past.notice.text.clone());
        assert_eq!(oldest.as_deref(), Some("step 5"));
    }

    #[test]
    fn the_log_keeps_a_held_keys_line_once_and_two_undos_apart() {
        let mut log = Log::default();
        for at in 0..60 {
            log.add(Notice { kind: Kind::Refused, text: "Not found".into() }, at);
        }
        assert_eq!(log.past().map(|past| past.at).collect::<Vec<_>>(), [59]);
        for at in [100, 200] {
            log.add(Notice { kind: Kind::Undo, text: "Workspace closed".into() }, at);
        }
        assert_eq!(log.past().map(|past| past.at).collect::<Vec<_>>(), [200, 100, 59]);
    }

    #[test]
    fn the_bar_shows_the_first_of_the_highest_level_and_nothing_dismissed() {
        let notice = |kind, text: &str| Notice { kind, text: text.into() };
        let (told, refused) = (notice(Kind::Told, "Made app-fix"), notice(Kind::Refused, "No repository in /tmp"));
        let (failed, settings) = (notice(Kind::Failed, "terminal: no shell"), notice(Kind::SettingsProblem, "1:2"));
        assert_eq!(shown(&[], &[]), None);
        // An error is not replaced by information or a warning, wherever they stand.
        assert_eq!(shown(&[told.clone(), refused.clone(), settings.clone()], &[]), Some(settings.clone()));
        // Of one level, the first: the newer.
        assert_eq!(shown(&[failed.clone(), settings.clone()], &[]), Some(failed.clone()));
        assert_eq!(shown(&[told.clone(), refused.clone()], &[]), Some(refused.clone()));
        // Dismissed: the next takes its place; said differently, it shows again.
        assert_eq!(
            shown(&[failed, settings.clone(), told.clone()], std::slice::from_ref(&settings)).unwrap().kind,
            Kind::Failed
        );
        assert_eq!(shown(&[settings.clone(), told.clone()], std::slice::from_ref(&settings)), Some(told));
        assert_eq!(shown(&[notice(Kind::SettingsProblem, "3:4")], &[settings]).unwrap().text, "3:4");
    }

    #[test]
    fn a_meeting_outranks_a_warning_not_an_error_and_its_title_is_never_in_the_state() {
        let notice = |kind, text: &str| Notice { kind, text: text.into() };
        let meeting = notice(Kind::Meeting, "Design review · started 1m ago");
        let (refused, told) = (notice(Kind::Refused, "No repository in /tmp"), notice(Kind::Told, "Made app-fix"));
        let failed = notice(Kind::Failed, "terminal: no shell");
        assert_eq!(shown(&[refused.clone(), told.clone(), meeting.clone()], &[]), Some(meeting.clone()));
        assert_eq!(shown(&[meeting.clone(), failed.clone()], &[]), Some(failed.clone()));
        assert_eq!((meeting.public_text(), failed.public_text()), (MEETING, "terminal: no shell"));
        // Held by the calendar: a dismissal through the bar is `CalendarDismiss`, never remembered here.
        assert!(Kind::Meeting.held());
    }

    #[test]
    fn a_clients_failure_never_covers_the_users() {
        use Origin::*;
        for (by, over, may) in [
            (Socket, Some(User), false),
            (Socket, Some(Socket), true),
            (Socket, Some(System), true),
            (Socket, None, true),
            (User, Some(User), true),
            (User, Some(Socket), true),
            (System, Some(User), true),
        ] {
            assert_eq!(replaces(by, over), may, "{by:?} over {over:?}");
        }
    }
}
