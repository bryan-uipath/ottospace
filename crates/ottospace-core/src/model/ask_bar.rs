//! Ask (`ask` flag): the pop-up ⌥Space opens over any app, for quick asks. Words a local match
//! knows ("open Slack", "tile Slack and Zoom", "Zoom left", "undo") are done at once as the user's
//! own desktop actions; the rest go to the dispatcher (`Effect::AskDispatch`), whose decision is
//! checked by say's rule (`remote_say_decide`): the user's own words at once, the rest proposed.
//! Design: `docs/ai/desktop-tools.md`, "The front door: Ask".

use super::desktop::{self, Region, Window};
use super::remote::Grants;
use super::remote_say::{Context, Decision};
use super::{Action, Effect, Model, Origin};
use crate::compose;
use crate::features::Feature;
use crate::talk::Subject;

/// Why only the user opens, sends, confirms or closes Ask: its words are the user's.
pub const USERS_ALONE: &str = "only the user asks";
/// Why no client answers an ask: the dispatcher's answer comes through the shell.
pub const SHELLS_ALONE: &str = "only the dispatcher answers an ask";

/// What an ask's dispatcher is told while one already waits: no second router.
pub const STILL_ASKING: &str = "Still asking the dispatcher…";

/// The user, as strong as every grant a device may hold.
pub const USER: Grants = Grants { read: true, answer: true, start: true, control: true };

/// The open panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AskBar {
    /// What the last ask did, for the panel's line: `Opened Slack`. Never the words asked.
    pub said: Option<String>,
    /// The ask waiting for the dispatcher.
    pub(crate) asked: Option<Asked>,
    /// What the dispatcher proposes: carried out on ↵ (`AskBarConfirm`), dropped on close.
    pub proposal: Option<Decision>,
}

impl AskBar {
    /// An ask waits for the dispatcher.
    pub fn waiting(&self) -> bool {
        self.asked.is_some()
    }
}

/// An ask sent to the dispatcher: its id, and the words and context its answer is checked against.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Asked {
    pub(crate) id: u64,
    words: String,
    pub(crate) context: Context,
}

/// What a local match makes of the words.
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Open { app: String, region: Option<Region> },
    Place { app: String, region: Region },
    Tile { apps: Vec<String> },
    Undo,
}

/// `left`, `right`, `full` and their ways of saying it, at the end of `words`: the rest, and it.
fn region_at_end(words: &str) -> (&str, Option<Region>) {
    const SAID: &[(&str, Region)] = &[
        ("on the left", Region::Left),
        ("on the right", Region::Right),
        ("to the left", Region::Left),
        ("to the right", Region::Right),
        ("full screen", Region::Full),
        ("fullscreen", Region::Full),
        ("left", Region::Left),
        ("right", Region::Right),
        ("full", Region::Full),
    ];
    for (said, region) in SAID {
        if let Some(rest) = words.strip_suffix(said).filter(|rest| rest.is_empty() || rest.ends_with(' ')) {
            return (rest.trim_end(), Some(*region));
        }
    }
    (words, None)
}

/// The words as an intent, if a local match knows them: `open slack on the left`,
/// `tile slack and zoom`, `put zoom right`, `zoom full`, `undo`. Case and a trailing `.` ignored.
/// Apps are names as typed; `Model::ask_bar_submit` finds their windows.
pub(crate) fn intent(words: &str) -> Option<Intent> {
    let words = words.trim().trim_end_matches(['.', '!']).to_lowercase();
    let words = words.as_str();
    if words == "undo" || words == "undo that" {
        return Some(Intent::Undo);
    }
    if let Some(rest) = words.strip_prefix("open ") {
        let (app, region) = region_at_end(rest.trim());
        return (!app.is_empty()).then(|| Intent::Open { app: app.into(), region });
    }
    let rest = words.strip_prefix("put ").or_else(|| words.strip_prefix("move ")).unwrap_or(words);
    if let Some(list) = rest.strip_prefix("tile ") {
        let (list, region) = region_at_end(list.trim());
        let apps: Vec<String> =
            list.split([',', ' ']).filter(|w| !w.is_empty() && *w != "and").map(String::from).collect();
        return match (apps.len(), region) {
            (0, _) => None,
            (1, Some(region)) => Some(Intent::Place { app: apps[0].clone(), region }),
            (1, None) => None,
            (_, None) => Some(Intent::Tile { apps }),
            (_, Some(_)) => None,
        };
    }
    match region_at_end(rest) {
        (app, Some(region)) if !app.is_empty() && !app.contains(' ') => Some(Intent::Place { app: app.into(), region }),
        _ => None,
    }
}

/// The window an app's name stands for: its front window, else its first.
fn window_of<'a>(windows: &'a [Window], app: &str) -> Option<&'a Window> {
    let of = |w: &&Window| desktop::names(w, app);
    windows.iter().filter(of).find(|w| w.front).or_else(|| windows.iter().find(of))
}

impl Model {
    /// Ask's panel, while open.
    pub fn ask_bar(&self) -> Option<&AskBar> {
        self.ask_bar.as_ref()
    }

    /// Why `origin` may not send `action`, an Ask one: only the user may; the answer, no client.
    pub(super) fn ask_bar_refusal(&self, action: &Action, origin: Origin) -> Option<&'static str> {
        match action {
            Action::AskBarOpen | Action::AskBarClose | Action::AskBarSubmit { .. } | Action::AskBarConfirm
                if origin != Origin::User =>
            {
                Some(USERS_ALONE)
            }
            Action::AskBarRouted { .. } if origin == Origin::Socket => Some(SHELLS_ALONE),
            _ => None,
        }
    }

    pub(super) fn ask_bar_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::AskBarOpen => self.ask_bar = Some(AskBar::default()),
            Action::AskBarClose => self.ask_bar = None,
            Action::AskBarSubmit { text } => self.ask_bar_submit(text, effects),
            Action::AskBarRouted { id, answer } => self.ask_bar_routed(id, answer, effects),
            Action::AskBarConfirm => {
                let proposal = self.ask_bar.as_mut().and_then(|bar| bar.proposal.take());
                if let Some(decision) = proposal {
                    // Checked again: the model may have moved since it was proposed.
                    let said = self.ask_bar_carry(self.remote_say_check(decision, USER), effects);
                    self.ask_bar = Some(AskBar { said: Some(said), ..AskBar::default() });
                }
            }
            _ => {}
        }
    }

    /// What the user looks at as they ask: the conversation shown (a session's: no task), else
    /// the tab's task; the focused pane; the task's repository.
    fn ask_context(&self) -> Context {
        // An open conversation is what the user looks at: a past session's is no task's.
        let task = match self.talk.as_ref().filter(|talk| talk.open) {
            Some(talk) => talk.task.task(),
            None => self.tab_task(),
        };
        let path = task.and_then(|id| self.tasks.get(id)).and_then(|task| task.repo.clone());
        Context { task, pane: self.focused, repo: path.and_then(|path| self.repo_name(&path)), note: None }
    }

    /// The dispatcher's answer to ask `id`, if still the one waiting: the user's own words carried
    /// out at once, the router's kept as a proposal, a reply or why not said.
    fn ask_bar_routed(&mut self, id: u64, answer: Result<String, String>, effects: &mut Vec<Effect>) {
        let Some(asked) = self.ask_bar.as_mut().and_then(|bar| bar.asked.take_if(|asked| asked.id == id)) else {
            return;
        };
        let (said, proposal) = match answer {
            Err(why) => (Some(format!("The dispatcher: {why}")), None),
            Ok(answer) => match self.remote_say_decide(&answer, &asked.words, &asked.context, USER) {
                (decision, true) => (Some(self.ask_bar_carry(decision, effects)), None),
                (decision @ (Decision::Message { .. } | Decision::NewTask { .. } | Decision::Snooze { .. }), false) => {
                    (None, Some(decision))
                }
                (decision, false) => (Some(self.ask_bar_carry(decision, effects)), None),
            },
        };
        self.ask_bar = Some(AskBar { said, asked: None, proposal });
    }

    /// Carries out a checked `decision` as the user's: what the panel says of it.
    fn ask_bar_carry(&mut self, decision: Decision, effects: &mut Vec<Effect>) -> String {
        let named = |m: &Model, task| m.named(&Subject::Task(task));
        match decision {
            Decision::Message { task, text } => {
                self.remote_act(Action::RemoteMessage { task, text }, USER, effects);
                format!("Sent to {}", named(self, task))
            }
            Decision::Snooze { task, minutes } => {
                let until = self.now + u64::from(minutes) * 60_000;
                self.remote_act(Action::RemoteSnooze { task, until }, USER, effects);
                format!("Snoozed {}", named(self, task))
            }
            Decision::NewTask { ref title, ref repo, .. } => {
                let line = decision.line().unwrap_or_default();
                let line = match repo {
                    Some(name) => format!(">{} {line}", compose::escape(name)),
                    None => line,
                };
                effects.push(Effect::AskFile { line });
                // The tags reader files it after: never said filed before it is.
                format!("Filing {title}…")
            }
            Decision::Reply { text, .. } | Decision::Ask { text, .. } => text,
            Decision::Nothing { why } => why,
        }
    }

    /// The user's words: done here if the local match knows them and their windows are there,
    /// else the dispatcher's.
    pub(super) fn ask_bar_submit(&mut self, text: String, effects: &mut Vec<Effect>) {
        if text.trim().is_empty() {
            return;
        }
        // An ask still waiting: kept, done locally or not at all. One router at a time.
        let asked = self.ask_bar.as_mut().and_then(|bar| bar.asked.take());
        let local = self.features.on(Feature::DesktopTools).then(|| intent(&text)).flatten();
        let done = local.and_then(|intent| self.ask_bar_action(intent));
        let bar = match done {
            Some((action, said)) => {
                let before = effects.len();
                self.desktop_act(action, Origin::User, effects);
                // Nothing moved (no undo left, already there): it says so, never that it did.
                let said = if effects.len() > before { said } else { "Nothing to move".into() };
                AskBar { said: Some(said), asked, ..AskBar::default() }
            }
            None if asked.is_some() => AskBar { said: Some(STILL_ASKING.into()), asked, ..AskBar::default() },
            None => {
                self.ask_bar_asks += 1;
                let (id, context) = (self.ask_bar_asks, self.ask_context());
                effects.push(Effect::AskDispatch { id, words: text.clone(), context: context.clone() });
                AskBar { asked: Some(Asked { id, words: text, context }), ..AskBar::default() }
            }
        };
        self.ask_bar = Some(bar);
    }

    /// The desktop action an intent is, and what the panel says of it; none when a window it
    /// names is not there.
    fn ask_bar_action(&self, intent: Intent) -> Option<(Action, String)> {
        let windows = &self.desktop.windows;
        let named = |app: &str| window_of(windows, app).map(|w| w.name.clone()).unwrap_or_else(|| app.to_string());
        match intent {
            Intent::Undo => Some((Action::LayoutUndo, "Undid the last move".into())),
            // Only an app ottospace knows: installed, running or with a window. Else the words are
            // the dispatcher's ("open the PR Sam sent").
            Intent::Open { app, region } => {
                let (installed, running) = &self.installed;
                let known = installed.iter().any(|i| i.name.eq_ignore_ascii_case(&app))
                    || running.iter().any(|name| name.eq_ignore_ascii_case(&app))
                    || window_of(windows, &app).is_some();
                let said = format!("Opened {}", named(&app));
                known.then_some((Action::AppOpen { app, region }, said))
            }
            Intent::Place { app, region } => {
                let window = window_of(windows, &app)?;
                let said = format!("Moved {}", window.name);
                Some((Action::WindowPlace { window: window.id, display: None, region }, said))
            }
            Intent::Tile { apps } => {
                let found: Vec<&Window> = apps.iter().map(|app| window_of(windows, app)).collect::<Option<_>>()?;
                // One window named twice ("slack and slack") is no tile.
                if found.iter().enumerate().any(|(i, w)| found[..i].iter().any(|v| v.id == w.id)) {
                    return None;
                }
                let names: Vec<&str> = found.iter().map(|w| w.name.as_str()).collect();
                let said = format!("Tiled {}", names.join(" and "));
                Some((Action::WindowTile { windows: found.iter().map(|w| w.id).collect(), display: None }, said))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ax::Frame;
    use crate::features::Features;
    use crate::model::displays::Display;

    #[test]
    fn the_local_match_knows_open_tile_place_and_undo() {
        let open = |app: &str, region| Some(Intent::Open { app: app.into(), region });
        assert_eq!(intent("Open Slack"), open("slack", None));
        assert_eq!(intent("open slack on the left."), open("slack", Some(Region::Left)));
        assert_eq!(intent("open visual studio code"), open("visual studio code", None));
        let apps = |a: &[&str]| Some(Intent::Tile { apps: a.iter().map(|s| s.to_string()).collect() });
        assert_eq!(intent("tile Slack and Zoom"), apps(&["slack", "zoom"]));
        assert_eq!(intent("tile slack, zoom, notes"), apps(&["slack", "zoom", "notes"]));
        let place = |app: &str, region| Some(Intent::Place { app: app.into(), region });
        assert_eq!(intent("tile Zoom left"), place("zoom", Region::Left));
        assert_eq!(intent("put zoom to the right"), place("zoom", Region::Right));
        assert_eq!(intent("Zoom full screen"), place("zoom", Region::Full));
        assert_eq!(intent("undo"), Some(Intent::Undo));
        // Anything else is the dispatcher's.
        for words in ["what did Sam ask me in Slack?", "open", "tile", "tile zoom and slack left", "bright"] {
            assert_eq!(intent(words), None, "{words}");
        }
    }

    fn model() -> Model {
        let mut m = Model::default();
        let displays = vec![Display { uid: "a".into(), frame: Frame::new(0., 0., 1600., 1000.), scale: 2. }];
        m.update(Action::SetDisplays { displays, main: Some("a".into()) }.sent_by(Origin::System));
        let window = |id: u32, name: &str, front| Window {
            id,
            pid: id as i32,
            app: format!("com.example.{}", name.to_lowercase()),
            name: name.into(),
            frame: Frame::new(100., 100., 500., 400.),
            title: String::new(),
            front,
        };
        let windows = vec![window(1, "Slack", false), window(2, "Zoom", true)];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        m.update(Action::AskBarOpen.sent_by(Origin::User));
        m
    }

    fn submit(m: &mut Model, text: &str) -> Vec<Effect> {
        m.update(Action::AskBarSubmit { text: text.into() }.sent_by(Origin::User))
    }

    /// The effects are one ask of `words` to the dispatcher.
    fn dispatched(effects: &[Effect], words: &str) -> bool {
        matches!(effects, [Effect::AskDispatch { words: asked, .. }] if asked == words)
    }

    fn routed(m: &mut Model, id: u64, answer: &str) -> Vec<Effect> {
        m.update(Action::AskBarRouted { id, answer: Ok(answer.into()) }.sent_by(Origin::System))
    }

    fn said(m: &Model) -> Option<&str> {
        m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref())
    }

    /// Ask open with one task, "Rebase it" (1), that takes a message.
    fn with_task() -> Model {
        let mut m = model();
        let task = Action::TaskAdd {
            title: "Rebase it".into(),
            priority: 3,
            state: crate::tasks::State::Triaged,
            tab: None,
            assign: Default::default(),
        };
        m.update(task.sent_by(Origin::User));
        m.update(Action::AskBarOpen.sent_by(Origin::User));
        m
    }

    #[test]
    fn the_users_own_words_are_carried_out_at_once() {
        let mut m = with_task();
        let words = "fix the flaky test";
        assert!(dispatched(&submit(&mut m, words), words));
        let filed = r#"{"do":"new_task","title":"Fix the flaky test","text":"fix the flaky test"}"#;
        let line = "Fix the flaky test\nfix the flaky test".to_string();
        assert_eq!(routed(&mut m, 1, filed), [Effect::AskFile { line }]);
        assert_eq!(said(&m), Some("Filing Fix the flaky test…"));
        // In a listed repository: `>repo` first, as the box reads it.
        m.update(Action::SetRepos { repos: vec![app()] }.sent_by(Origin::System));
        submit(&mut m, "fix it");
        let filed = r#"{"do":"new_task","title":"Fix it","text":"fix it","repo":"app"}"#;
        assert_eq!(routed(&mut m, 2, filed), [Effect::AskFile { line: ">app Fix it\nfix it".into() }]);
    }

    fn app() -> crate::repos::Repo {
        crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] }
    }

    #[test]
    fn the_routers_words_are_a_proposal_carried_out_on_enter() {
        let mut m = with_task();
        submit(&mut m, "tell the rebase to hurry");
        // Words the router wrote, to a task the user did not look at: proposed, nothing sent.
        assert_eq!(routed(&mut m, 1, r#"{"do":"message","task":1,"text":"hurry up"}"#), []);
        let proposal = Some(Decision::Message { task: 1, text: "hurry up".into() });
        assert_eq!(m.ask_bar.as_ref().map(|bar| &bar.proposal), Some(&proposal));
        assert_eq!(said(&m), None);
        assert!(!m.update(Action::AskBarConfirm.sent_by(Origin::User)).is_empty());
        assert_eq!(said(&m), Some("Sent to Rebase it"));
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.proposal.is_none()));
        // Closed with a proposal: dropped, and ↵ after it sends nothing.
        submit(&mut m, "tell the rebase to hurry");
        routed(&mut m, 2, r#"{"do":"message","task":1,"text":"hurry up"}"#);
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(m.update(Action::AskBarConfirm.sent_by(Origin::User)), []);
    }

    #[test]
    fn a_reply_or_a_failure_is_said_and_a_stale_answer_dropped() {
        let mut m = with_task();
        submit(&mut m, "what is next?");
        assert_eq!(routed(&mut m, 1, r#"{"do":"reply","task":1,"text":"Rebase it waits on you."}"#), []);
        assert_eq!(said(&m), Some("Rebase it waits on you."));
        submit(&mut m, "what is next?");
        let failed = Action::AskBarRouted { id: 2, answer: Err("it took too long".into()) };
        m.update(failed.sent_by(Origin::System));
        assert_eq!(said(&m), Some("The dispatcher: it took too long"));
        // An answer to no ask waiting is dropped; closed, none is waited for.
        assert_eq!(routed(&mut m, 1, r#"{"do":"new_task","title":"Fix it","text":"fix it"}"#), []);
        submit(&mut m, "fix it");
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(routed(&mut m, 3, r#"{"do":"new_task","title":"Fix it","text":"fix it"}"#), []);
        assert_eq!(m.ask_bar, None);
    }

    #[test]
    fn an_open_conversation_is_what_an_ask_looks_at_a_past_sessions_no_tasks() {
        let mut m = with_task();
        m.update(Action::TaskTalk { id: 1 }.sent_by(Origin::User));
        assert_eq!(m.ask_context().task, Some(1));
        // A past session open over the task's space: no task, never the tab's.
        let session = Subject::Session { runner: "claude".into(), id: "s1".into() };
        m.talk = Some(crate::talk::Talk { task: session, open: true, keys: false });
        assert_eq!(m.tab_task(), Some(1));
        assert_eq!(m.ask_context().task, None);
        // Folded: the tab's task.
        m.talk.as_mut().unwrap().open = false;
        assert_eq!(m.ask_context().task, Some(1));
    }

    #[test]
    fn one_ask_waits_at_a_time_and_a_local_one_keeps_it() {
        let mut m = with_task();
        assert!(dispatched(&submit(&mut m, "fix it"), "fix it"));
        // A second while it waits: no router, the first still waited for.
        assert_eq!(submit(&mut m, "fix it now"), []);
        assert_eq!(said(&m), Some(STILL_ASKING));
        // Done here: the first still waited for too.
        assert!(!submit(&mut m, "tile slack and zoom").is_empty());
        assert_eq!(said(&m), Some("Tiled Slack and Zoom"));
        let filed = r#"{"do":"new_task","title":"Fix it","text":"fix it"}"#;
        assert_eq!(routed(&mut m, 1, filed), [Effect::AskFile { line: "Fix it\nfix it".into() }]);
        // Answered, the next goes to a router of its own.
        assert!(dispatched(&submit(&mut m, "fix it now"), "fix it now"));
    }

    #[test]
    fn only_the_shell_answers_an_ask() {
        let m = with_task();
        let answer = Action::AskBarRouted { id: 1, answer: Ok(String::new()) };
        assert_eq!(m.refusal(&answer, Origin::Socket), Some(SHELLS_ALONE));
        assert_eq!(m.refusal(&answer, Origin::System), None);
        assert_eq!(m.refusal(&Action::AskBarConfirm, Origin::Socket), Some(USERS_ALONE));
    }

    #[test]
    fn known_words_move_windows_at_once_even_the_one_the_user_is_in() {
        let mut m = model();
        let effects = submit(&mut m, "tile slack and zoom");
        assert!(matches!(&effects[..], [Effect::MoveWindows { moves }] if moves.len() == 2), "{effects:?}");
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Tiled Slack and Zoom"));
        assert!(matches!(&submit(&mut m, "undo")[..], [Effect::MoveWindows { .. }]));
        assert_eq!(submit(&mut m, "open slack"), [Effect::OpenApp { app: "slack".into() }]);
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Opened Slack"));
        // Nothing left to undo: it says so.
        assert_eq!(submit(&mut m, "undo"), []);
        assert_eq!(m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref()), Some("Nothing to move"));
    }

    #[test]
    fn an_app_it_does_not_know_and_one_window_named_twice_are_the_dispatchers() {
        let mut m = model();
        let asked = "open the PR Sam sent";
        assert!(dispatched(&submit(&mut m, asked), asked));
        routed(&mut m, 1, "prose");
        assert!(dispatched(&submit(&mut m, "tile slack and slack"), "tile slack and slack"));
        // Installed and not running: known.
        m.installed.0.push(crate::settings::Installed { name: "Notes".into(), path: "/Applications/Notes.app".into() });
        assert_eq!(submit(&mut m, "open notes"), [Effect::OpenApp { app: "notes".into() }]);
    }

    #[test]
    fn turning_ask_off_closes_its_panel() {
        let mut m = model();
        let features = Features::all().with(Feature::Ask, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert_eq!(m.ask_bar, None);
    }

    #[test]
    fn the_rest_goes_to_the_dispatcher() {
        let mut m = model();
        let asked = "what did Sam ask me in Slack?";
        assert!(dispatched(&submit(&mut m, asked), asked));
        assert!(m.ask_bar.as_ref().is_some_and(|bar| bar.asked.is_some() && bar.said.is_none()));
        // A window it names that is not there: the dispatcher's too.
        routed(&mut m, 1, "prose");
        assert!(dispatched(&submit(&mut m, "notes left"), "notes left"));
        assert_eq!(submit(&mut m, "  "), []);
    }

    #[test]
    fn without_desktop_tools_every_ask_is_dispatched() {
        let mut m = model();
        let features = Features::all().with(Feature::DesktopTools, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert!(dispatched(&submit(&mut m, "open slack"), "open slack"));
    }

    #[test]
    fn only_the_user_asks() {
        let mut m = model();
        for action in [Action::AskBarOpen, Action::AskBarClose, Action::AskBarSubmit { text: "open slack".into() }] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(USERS_ALONE));
            assert_eq!(m.update(action.sent_by(Origin::Socket)), []);
        }
        m.update(Action::AskBarClose.sent_by(Origin::User));
        assert_eq!(m.ask_bar, None);
    }
}
