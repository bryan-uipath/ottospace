//! What Ask does to ottospace itself: a setting changed, windows arranged, a command run. What the
//! router is told of each, and the check of what it chose.

use std::collections::BTreeMap;

use super::ask_bar::Intent;
use super::desktop::Region;
use super::remote_say::Decision;
use super::{Effect, Model};
use crate::commands::Command;

/// The settings Ask may change besides those an agent may propose: the user asks for these, sees
/// the value and says yes. Never one that grants, or names a program, a folder or an address.
const MORE: [&str; 7] =
    ["hide_dock", "editor", "restore_layout", "restore_apps", "return_double_cmd", "return_caps_lock", "done_style"];

/// The longest a setting's description is told, in characters.
const MAX_ABOUT: usize = 260;

/// Commands run at once: each shows or arranges something, and its key takes it back.
const QUICK: &[(Command, &str)] = &[
    (Command::SplitRight, "Split the pane right"),
    (Command::SplitDown, "Split the pane down"),
    (Command::NewWebPage, "Open a browser pane beside this one"),
    (Command::Equalize, "Even out the splits"),
    (Command::SwapLeft, "Swap with the pane on the left"),
    (Command::SwapRight, "Swap with the pane on the right"),
    (Command::SwapUp, "Swap with the pane above"),
    (Command::SwapDown, "Swap with the pane below"),
    (Command::NewTab, "Open a new tab"),
    (Command::NextTab, "Go to the next tab"),
    (Command::PrevTab, "Go to the tab before"),
    (Command::FileExplorer, "Open the file explorer"),
    (Command::CodeCity, "Open the code city"),
    (Command::ReviewChanges, "Open the review of these changes"),
    (Command::ShowChanges, "Show or hide the changed files"),
    (Command::ZoomOut, "Zoom out, or back in"),
    (Command::NextNeedsYou, "Go to the next task that needs you"),
    (Command::GoHome, "Go to Welcome"),
    (Command::GoBack, "Go back"),
    (Command::GoForward, "Go forward"),
    (Command::DrawerToggle, "Open or fold the conversation"),
    (Command::DrawerWide, "Widen the conversation, or put it back"),
    (Command::DialToggle, "Show or hide the agent dial"),
    (Command::SidebarToggle, "Open or fold the sidebar"),
    (Command::SidebarPin, "Pin or float the sidebar"),
    (Command::FillDisplay, "Fill the whole display, or restore the window"),
    (Command::ShowKeys, "Show the keys"),
    (Command::ShowNotices, "Show past notices"),
    (Command::EditSettings, "Open the settings"),
    (Command::Features, "Open Features"),
    (Command::ColorTheme, "Open the color themes"),
];

/// Commands that wait for the user's yes: each closes, stops or covers something.
const ASKED: &[(Command, &str)] = &[
    (Command::ClosePane, "Close this pane"),
    (Command::CloseTab, "Close this tab"),
    (Command::HideSpace, "Hide this task or workspace"),
    (Command::PauseRoutines, "Pause or resume routines"),
    (Command::DrawCurtain, "Draw the curtain"),
    (Command::BringBack, "Bring all windows back"),
];

/// Whether `command` runs with no yes first.
pub(super) fn quick(command: Command) -> bool {
    QUICK.iter().any(|(quick, _)| *quick == command)
}

/// Whether `command` closes what has the focus.
fn closes(command: Command) -> bool {
    matches!(command, Command::ClosePane | Command::CloseTab | Command::HideSpace)
}

/// Whether `command` acts on the pane with the focus, or beside it: a yes given later is for the one asked of.
pub(super) fn of_pane(command: Command) -> bool {
    use Command::*;
    matches!(command, SplitRight | SplitDown | NewWebPage | Equalize | SwapLeft | SwapRight | SwapUp | SwapDown)
        || matches!(command, FileExplorer | CodeCity | ReviewChanges | ShowChanges)
}

/// `command`'s id, as the router names it: `split_right`.
fn id(command: Command) -> String {
    serde_json::to_value(command).ok().and_then(|id| id.as_str().map(str::to_string)).unwrap_or_default()
}

/// What `command` does, for the card to ask: `Split the pane right`.
fn plain(command: Command) -> &'static str {
    let said = QUICK.iter().chain(ASKED).find(|(known, _)| *known == command);
    said.map_or(command.name(), |(_, said)| said)
}

/// The command `name` names, if Ask runs it.
pub(super) fn command(name: &str) -> Option<Command> {
    QUICK.iter().chain(ASKED).map(|(command, _)| *command).find(|command| id(*command) == name)
}

pub(super) fn settable() -> impl Iterator<Item = &'static str> {
    // `city_exclude`'s keys are folders of the user's: never told.
    crate::setting_ask::PROPOSABLE.into_iter().filter(|key| *key != "city_exclude").chain(MORE)
}

/// The settings Ask may change as the file `text` sets them, as JSON text: never another key's value.
pub fn known(text: &str) -> BTreeMap<String, String> {
    settable().filter_map(|key| Some((key.to_string(), crate::settings::value_of(text, key)?))).collect()
}

/// What setting `key` does, its first lines.
fn about(key: &str) -> String {
    let whole = crate::settings::description(key).unwrap_or_default();
    let line = crate::spoken::one_line(whole);
    crate::ax::truncate(&line, MAX_ABOUT)
}

/// `about`'s first clause, for the card: `The Dock is hidden while ottospace runs.`
fn brief(key: &str) -> String {
    let whole = about(key);
    let end = [". ", ": ", " ("].iter().filter_map(|stop| whole.find(stop)).min().unwrap_or(whole.len());
    format!("{}.", whole[..end].trim_end_matches('.'))
}

/// A value as the card says it: `on` for `true`.
fn said_value(value: Option<&str>) -> &str {
    match value {
        None => "default",
        Some("true") => "on",
        Some("false") => "off",
        Some(value) => value.trim_matches('"'),
    }
}

/// `value` as the file is to hold it, as JSON text: an object's fields join those there.
/// E.g. `{"font_size":15}` over `{"font":"Menlo"}` keeps the font.
fn joined(value: serde_json::Value, now: Option<&String>) -> String {
    use serde_json::Value::Object;
    let now = now.and_then(|now| serde_json::from_str(now).ok());
    match (value, now) {
        (Object(new), Some(Object(mut all))) => {
            all.extend(new);
            Object(all).to_string()
        }
        (value, _) => value.to_string(),
    }
}

/// What the card says from the user's yes until the file is read back with setting `key` in it.
pub(super) fn saving(key: &str) -> String {
    format!("Saving {key}…")
}

/// A setting Ask is writing, and what its card says once the file has it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Saving {
    pub(super) key: String,
    value: String,
    said: String,
}

impl Model {
    /// `settings.json` read again: the settings Ask knows are the file's, and one it wrote is said saved.
    pub(super) fn ask_settings_read(&mut self, text: &str, written: bool) {
        self.here_settings = known(text);
        for Saving { key, value, said } in std::mem::take(&mut self.here_saving) {
            if written && self.here_settings.get(&key) == Some(&value) {
                self.ask_setting_saved(&key, &said);
            }
        }
    }

    /// What the file is to hold for `key` once `change` is made to it as it is now.
    fn setting_then(&self, key: &str, change: &str) -> Option<String> {
        Some(joined(serde_json::from_str(change).ok()?, self.here_settings.get(key)))
    }

    /// Whether a command that closes would end an agent in a terminal: never Ask's to do.
    fn ends_agent(&self, command: Command) -> bool {
        let panes = match command {
            Command::ClosePane => self.focused.into_iter().collect(),
            Command::CloseTab => self.tab_panes().into_iter().nth(self.active).unwrap_or_default(),
            _ => Vec::new(),
        };
        self.in_panes.iter().any(|at| panes.contains(&at.pane) && self.in_pane_live(at))
    }

    /// The lines the router is told of ottospace itself.
    pub(super) fn ask_here_said(&self) -> String {
        let mut said = String::from("settings, each with its value now:\n");
        for key in settable() {
            let now = self.here_settings.get(key).map_or("not set", String::as_str);
            said.push_str(&format!("{key} = {now}: {}\n", about(key)));
        }
        said.push_str("commands:\n");
        for (command, _) in QUICK.iter().chain(ASKED) {
            // A toggle says how it stands, so "hide the sidebar" never opens it.
            let now = match command {
                Command::SidebarToggle if self.sidebar().is_some() => " Open now.",
                Command::SidebarToggle => " Hidden now.",
                _ => "",
            };
            said.push_str(&format!("{}: {}. {}.{now}\n", id(*command), command.name(), command.description()));
        }
        said
    }

    /// The names of the apps with a window on the desktop, each once: other people's words.
    pub(super) fn ask_windows_said(&self) -> String {
        let mut names: Vec<String> = Vec::new();
        for window in self.desktop().windows() {
            let name: String = crate::spoken::one_line(&window.name).chars().take(40).collect();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.join(", ")
    }

    /// The router's change of ottospace itself, checked: a setting it may change to a value the file
    /// takes, windows that are there. Else what to say.
    pub(super) fn ask_here_check(&self, decision: Decision) -> Decision {
        let none = |why: String| Decision::Nothing { why };
        match decision {
            Decision::Setting { key, value } => {
                if !settable().any(|known| known == key) {
                    let key = crate::capture::plain(&key, 64);
                    return none(format!("{key} is not a setting to change from here: Open Settings has them all"));
                }
                let Some(then) = self.setting_then(&key, &value) else { return none("the value is not JSON".into()) };
                if let Some(why) = crate::setting_ask::unfit(&key, &then) {
                    return none(why);
                }
                if self.here_settings.get(&key) == Some(&then) {
                    return Decision::Reply {
                        task: None,
                        text: format!("{key} is {} already.", said_value(Some(&then))),
                    };
                }
                // The change alone: made to the file as it is at the user's yes.
                Decision::Setting { key, value }
            }
            Decision::Windows(intent) if self.ask_bar_action(intent.clone()).is_none() => {
                none("no such window or app here".into())
            }
            // Asked of what had the focus as they spoke: never of what has it since.
            Decision::Command { command, at, .. } if at != self.focused && closes(command) => {
                none("something else has the focus now: say it again".into())
            }
            Decision::Command { command, .. } if self.ends_agent(command) => {
                none("an agent runs there: close it yourself (⌘W)".into())
            }
            decision => decision,
        }
    }

    /// What to say of a toggle that stands as `words`, those said last, ask: "hide the sidebar" never opens it.
    pub(super) fn ask_here_stands(&self, command: Command, words: &str) -> Option<&'static str> {
        let words = super::remote_say::lower_words(words);
        let any = |of: &[&str]| words.iter().any(|word| of.contains(&word.as_ref()));
        let (hide, show) = (any(&["hide", "close", "collapse"]), any(&["show", "open"]));
        match command {
            Command::SidebarToggle => match self.sidebar().is_some() {
                false if hide => Some("The sidebar is hidden already."),
                true if show => Some("The sidebar is open already."),
                _ => None,
            },
            Command::DrawerToggle => match self.talk.as_ref().is_some_and(|talk| talk.open) {
                false if hide => Some("The conversation is folded already."),
                true if show => Some("The conversation is open already."),
                _ => None,
            },
            Command::PauseRoutines => match self.routines.paused {
                true if any(&["pause", "stop"]) => Some("Your routines are paused already."),
                false if any(&["resume", "unpause", "restart"]) => Some("Your routines are not paused."),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether `decision`, one of ottospace itself, is done with no yes first: apps the user named, moved
    /// (Undo takes it back) or started; one that runs, brought forward; a `quick` command. A setting never.
    pub(super) fn ask_here_applies(&self, decision: &Decision, whole: &str) -> bool {
        // "Chrome" names Google Chrome; "Microsoft Word" does not name Microsoft Teams.
        let maker = |word: &&str| ["microsoft", "google", "adobe", "apple"].contains(&word.to_lowercase().as_str());
        let named = |app: &String| {
            let bare = app.split_whitespace().filter(|word| !maker(word)).collect::<Vec<_>>().join(" ");
            super::remote_say::of_words(if bare.is_empty() { app } else { &bare }, whole)
        };
        let back =
            || super::remote_say::lower_words(whole).iter().any(|w| ["undo", "back", "revert"].contains(&w.as_str()));
        match decision {
            // Misheard too ("Autospace"): to bring forward what runs harms nothing. Placed, it is as moved.
            Decision::Windows(Intent::Open { app, region }) => {
                let no = || super::remote_say::lower_words(whole).iter().any(|w| super::remote_say::is_no(w));
                super::remote_say::of_words(app, whole) || region.is_none() && self.app_runs(app) && !no()
            }
            Decision::Windows(Intent::Place { app, .. }) => named(app),
            Decision::Windows(Intent::Tile { apps }) => apps.iter().all(|app| named(app)),
            Decision::Windows(Intent::Undo) => back(),
            Decision::Command { command, .. } => quick(*command),
            _ => false,
        }
    }

    /// After the user's yes: the focus goes back to the pane `decision` was asked of, if it is of one.
    /// E.g. they came by ⌘J, from another tab.
    pub(super) fn ask_here_back(&mut self, decision: &Decision, effects: &mut Vec<Effect>) {
        if let Decision::Command { command, at: Some(at), .. } = *decision
            && of_pane(command)
            && self.focused != Some(at)
            && self.pane(at).is_some()
        {
            self.focus(at, effects);
        }
    }

    /// Does it, as the user's: what the card says.
    pub(super) fn ask_here_carry(&mut self, decision: Decision, effects: &mut Vec<Effect>) -> String {
        match decision {
            Decision::Setting { key, value } => {
                let Some(value) = self.setting_then(&key, &value) else { return "The value is not JSON".into() };
                let was = self.here_settings.get(&key).map(String::as_str);
                let when = if crate::settings::at_restart(&key, was, &value) { "from the next start" } else { "now" };
                let said = format!("{key} is {} {when}", said_value(Some(&value)));
                let card = saving(&key);
                self.here_saving.push(Saving { key: key.clone(), value: value.clone(), said });
                effects.push(Effect::WriteSetting { key, value });
                card
            }
            Decision::Command { command, .. } => {
                effects.push(Effect::RunCommand { command });
                plain(command).to_string()
            }
            Decision::Windows(intent) => self.ask_move(intent, effects).unwrap_or_else(|| "Nothing to move".into()),
            _ => String::new(),
        }
    }

    /// A change of ottospace itself in words: its title, and what the card holds for the user's yes.
    pub(super) fn ask_here_shown(&self, decision: &Decision) -> (String, String) {
        match decision {
            Decision::Setting { key, value } => {
                let was = self.here_settings.get(key).map(String::as_str);
                let value = &self.setting_then(key, value).unwrap_or_else(|| value.clone());
                let start = crate::settings::at_restart(key, was, value);
                let start = if start { "\nIt takes effect the next time Taloplex starts." } else { "" };
                let (now, then) = (said_value(was), said_value(Some(value)));
                (format!("{key}: {now} → {then}"), format!("{}{start}", brief(key)))
            }
            Decision::Command { command, at, .. } => {
                // Which one: the folder it is in, under what it does.
                let pane = at.filter(|_| *command == Command::ClosePane).and_then(|id| self.pane(id));
                let folder = pane.and_then(|pane| pane.cwd.as_deref()).map(|cwd| format!("\nIt is in {cwd}"));
                (plain(*command).into(), format!("{}{}", command.description(), folder.unwrap_or_default()))
            }
            Decision::Windows(intent) => {
                let on = |region: Option<Region>| match region {
                    Some(Region::Left) => " to the left",
                    Some(Region::Right) => " to the right",
                    Some(Region::Full) => " to the full screen",
                    _ => "",
                };
                let what = match intent {
                    Intent::Open { app, region } => format!("Open {app}{}", on(*region)),
                    Intent::Place { app, region } => format!("Move {app}{}", on(Some(*region))),
                    Intent::Tile { apps } => format!("Tile {}", apps.join(" and ")),
                    Intent::Undo => "Undo the last move".into(),
                };
                (what.clone(), what)
            }
            _ => Default::default(),
        }
    }
}

/// The router's `windows` decision: `act` with its apps, and a side.
pub(super) fn windows(act: &str, apps: Vec<String>, side: Option<&str>) -> Option<Intent> {
    let region = match side {
        None => None,
        Some("left") => Some(Region::Left),
        Some("right") => Some(Region::Right),
        Some("full") => Some(Region::Full),
        Some(_) => return None,
    };
    let one = || <[String; 1]>::try_from(apps.clone()).ok().map(|[app]| app);
    match (act, region) {
        ("open", region) => Some(Intent::Open { app: one()?, region }),
        ("place", Some(region)) => Some(Intent::Place { app: one()?, region }),
        ("tile", None) if (2..=6).contains(&apps.len()) => Some(Intent::Tile { apps }),
        ("undo", None) if apps.is_empty() => Some(Intent::Undo),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::remote_say::Context;
    use super::super::{Action, Origin, ask_bar::USER};
    use super::*;
    use crate::ax::Frame;

    fn asked(m: &Model, words: &str, answer: &str) -> (Decision, bool) {
        let context = Context { machines: true, ..Context::default() };
        m.remote_say_decide(answer, words, &context, USER)
    }

    fn with(settings: &str) -> Model {
        let mut m = Model::default();
        let here = Action::HereLoad { cpu: None, memory: None, settings: known(settings) };
        m.update(here.sent_by(Origin::System));
        m
    }

    #[test]
    fn a_setting_asked_for_is_shown_and_written_only_on_a_yes() {
        let m = with(r#"{"calendar_ics":"https://secret","terminal":{"font":"Menlo"}}"#);
        let input = m.remote_say_input("x", &Context { machines: true, ..Context::default() }, USER, &|s| s.into());
        assert!(input.contains("hide_dock = not set: ") && input.contains(r#"terminal = {"font":"Menlo"}"#), "{input}");
        assert!(!input.contains("secret") && !input.contains("agent_commands"), "a private key is never told");
        let (hide, at_once) = asked(&m, "hide the dock", r#"{"do":"setting","key":"hide_dock","value":true}"#);
        assert_eq!((&hide, at_once), (&Decision::Setting { key: "hide_dock".into(), value: "true".into() }, false));
        // One field of an object keeps the others.
        let (font, _) = asked(&m, "bigger text", r#"{"do":"setting","key":"terminal","value":{"font_size":15}}"#);
        let Decision::Setting { value, .. } = font else { panic!("{font:?}") };
        assert_eq!(value, r#"{"font_size":15}"#, "the change alone");
        assert_eq!(m.setting_then("terminal", &value).as_deref(), Some(r#"{"font":"Menlo","font_size":15}"#));
        // The user's yes writes it.
        let mut m = m;
        let mut effects = Vec::new();
        let shown = m.ask_here_shown(&hide);
        let start = "The Dock is hidden while Taloplex runs.\nIt takes effect the next time Taloplex starts.";
        assert_eq!(shown, ("hide_dock: default → on".into(), start.into()));
        let opacity = Decision::Setting { key: "opacity".into(), value: "0.8".into() };
        assert_eq!(m.ask_here_shown(&opacity).0, "opacity: default → 0.8");
        assert!(!m.ask_here_shown(&opacity).1.contains("starts"), "at once");
        // Said saved only once the file has it.
        assert_eq!(m.ask_here_carry(hide, &mut effects), "Saving hide_dock…");
        assert_eq!(effects, [Effect::WriteSetting { key: "hide_dock".into(), value: "true".into() }]);
        let bar = super::super::ask_bar::AskBar { said: Some("Saving hide_dock…".into()), ..Default::default() };
        m.ask_bar = Some(bar);
        let read = Action::SettingsRead { text: r#"{"hide_dock":true}"#.into(), written: true };
        m.update(read.sent_by(Origin::System));
        let said = m.ask_bar.as_ref().and_then(|bar| bar.said.clone());
        assert_eq!(said.as_deref(), Some("hide_dock is on from the next start"));
        let (same, _) = asked(&m, "hide the dock", r#"{"do":"setting","key":"hide_dock","value":true}"#);
        assert!(matches!(&same, Decision::Reply { text, .. } if text.contains("already")), "{same:?}");
    }

    #[test]
    fn a_yes_changes_the_file_as_it_is_then() {
        let mut m = with(r#"{"terminal":{"font":"Menlo"}}"#);
        let (size, _) = asked(&m, "bigger text", r#"{"do":"setting","key":"terminal","value":{"font_size":15}}"#);
        let text = r#"{"terminal":{"font":"Monaco"}}"#.into();
        m.update(Action::SettingsRead { text, written: false }.sent_by(Origin::System));
        let mut effects = Vec::new();
        m.ask_here_carry(m.ask_here_check(size), &mut effects);
        let value = r#"{"font":"Monaco","font_size":15}"#.into();
        assert_eq!(effects, [Effect::WriteSetting { key: "terminal".into(), value }]);
    }

    /// Moved to the background while it waits, its setting and its close wait for a yes there too.
    #[test]
    fn a_moved_ask_writes_and_closes_nothing_unasked() {
        for answer in [r#"{"do":"setting","key":"hide_dock","value":true}"#, r#"{"do":"command","id":"close_pane"}"#] {
            let mut m = with("{}");
            m.update(Action::AskBarSubmit { text: "made-up words".into() }.sent_by(Origin::User));
            m.update(Action::AskBarLater.sent_by(Origin::User));
            let effects = m.update(
                Action::AskBarRouted { id: 1, answer: Ok(answer.into()), given: Default::default() }
                    .sent_by(Origin::System),
            );
            let done = |e: &Effect| matches!(e, Effect::WriteSetting { .. } | Effect::RunCommand { .. });
            assert!(!effects.iter().any(done), "{effects:?}");
            assert!(m.dispatches[0].proposal.is_some(), "{answer}");
        }
    }

    #[test]
    fn a_setting_not_written_is_said_and_its_card_stays() {
        let mut m = with("{}");
        let mut effects = Vec::new();
        let said = m.ask_here_carry(Decision::Setting { key: "hide_dock".into(), value: "true".into() }, &mut effects);
        m.ask_bar = Some(super::super::ask_bar::AskBar { said: Some(said), ..Default::default() });
        let lost = || Action::SettingUnwritten { key: "hide_dock".into(), why: "no room".into() };
        m.update(lost().sent_by(Origin::Socket));
        assert_eq!(m.here_saving.len(), 1, "the shell's alone");
        m.update(lost().sent_by(Origin::System));
        let said = m.ask_bar.as_ref().and_then(|bar| bar.said.as_deref());
        assert_eq!((said, m.ask_life()), (Some("hide_dock not saved: no room"), None));
    }

    #[test]
    fn routines_paused_since_are_not_resumed_by_a_late_yes_and_a_follow_up_is_read_alone() {
        let mut m = with("{}");
        m.routines.paused = true;
        let pause = r#"{"do":"command","id":"pause_routines"}"#;
        assert!(matches!(asked(&m, "pause my routines", pause).0, Decision::Reply { .. }));
        let before = Some(("pause my routines".into(), "Your routines are paused already.".into()));
        let context = Context { machines: true, before, ..Context::default() };
        assert!(matches!(m.remote_say_decide(pause, "resume them then", &context, USER).0, Decision::Command { .. }));
        m.routines.paused = false;
        m.update(Action::AskBarSubmit { text: "pause my routines".into() }.sent_by(Origin::User));
        let id = m.ask_bar.as_ref().and_then(|bar| bar.asked.as_ref()).expect("asked").id;
        m.update(
            Action::AskBarRouted { id, answer: Ok(pause.into()), given: Default::default() }.sent_by(Origin::System),
        );
        m.routines.paused = true;
        let effects = m.update(Action::AskBarConfirm.sent_by(Origin::User));
        assert!(!effects.iter().any(|e| matches!(e, Effect::RunCommand { .. })), "{effects:?}");
    }

    #[test]
    fn a_close_is_of_the_pane_asked_about_and_never_ends_an_agent() {
        let mut m = with("{}");
        let close = |at| Decision::Command { command: Command::ClosePane, at, changes: None };
        let (here, elsewhere) = (m.focused, Some(999));
        assert_eq!(m.ask_here_check(close(here)), close(here));
        assert!(matches!(m.ask_here_check(close(elsewhere)), Decision::Nothing { .. }), "the focus moved");
        m.update(
            Action::Split { axis: super::super::Axis::Right, kind: super::super::Kind::Terminal }.sent_by(Origin::User),
        );
        let pane = m.focused.expect("a terminal");
        let at = r#"{"pane":0,"runner":"claude","id":"made-up"}"#;
        let at: crate::sessions::InPane = serde_json::from_str(at).expect("a session");
        let at = crate::sessions::InPane { pane, ..at };
        m.in_panes.push(at);
        for command in [Command::ClosePane, Command::CloseTab] {
            let ends = m.ask_here_check(Decision::Command { command, at: Some(pane), changes: None });
            assert!(matches!(ends, Decision::Nothing { .. }), "{ends:?}");
        }
    }

    #[test]
    fn a_key_that_grants_or_a_value_the_file_refuses_is_nothing() {
        let m = with("{}");
        for key in [
            "agent_mode",
            "agent_commands",
            "features",
            "dispatcher",
            "desktop_grants",
            "language_repos",
            "editor.language_servers",
            "remote",
            "city_exclude",
            "nope",
        ] {
            let answer = serde_json::json!({ "do": "setting", "key": key, "value": true }).to_string();
            assert!(matches!(asked(&m, "x", &answer).0, Decision::Nothing { .. }), "{key}");
        }
        let wrong = asked(&m, "x", r#"{"do":"setting","key":"hide_dock","value":"maybe"}"#).0;
        assert!(matches!(wrong, Decision::Nothing { .. }), "{wrong:?}");
        // A device's say changes nothing here.
        let device = Context::default();
        let hide = r#"{"do":"setting","key":"hide_dock","value":true}"#;
        assert!(matches!(m.remote_say_decide(hide, "hide the dock", &device, USER).0, Decision::Nothing { .. }));
    }

    #[test]
    fn a_command_that_closes_waits_for_a_yes_and_one_that_shows_does_not() {
        let mut m = with("{}");
        let run = |name: &str| format!(r#"{{"do":"command","id":"{name}"}}"#);
        // As asked already: said, never toggled the other way.
        assert!(asked(&m, "show the sidebar", &run("sidebar_toggle")).1);
        assert!(matches!(asked(&m, "hide the sidebar", &run("sidebar_toggle")).0, Decision::Reply { .. }));
        m.update(Action::ToggleSection { section: m.sidebar_toggled() }.sent_by(Origin::User));
        assert!(asked(&m, "hide the sidebar", &run("sidebar_toggle")).1);
        assert!(matches!(asked(&m, "show the sidebar", &run("sidebar_toggle")).0, Decision::Reply { .. }));
        assert_eq!(asked(&m, "close this pane", &run("close_pane")).1, false);
        for never in ["quit", "stop_agent", "agent_act", "start_fresh"] {
            assert!(matches!(asked(&m, "x", &run(never)).0, Decision::Nothing { .. }), "{never}");
        }
        let mut effects = Vec::new();
        m.ask_here_carry(Decision::Command { command: Command::SidebarToggle, at: None, changes: None }, &mut effects);
        assert_eq!(effects, [Effect::RunCommand { command: Command::SidebarToggle }]);
    }

    #[test]
    fn windows_there_are_arranged_at_once_and_others_are_nothing() {
        let mut m = with("{}");
        let window = |id: u32, name: &str| crate::model::desktop::Window {
            id,
            pid: 1,
            app: format!("com.{name}"),
            name: name.into(),
            frame: Frame::new(0., 0., 400., 300.),
            title: "made up".into(),
            front: false,
        };
        let windows = vec![window(1, "Slack"), window(2, "Notes")];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        let tile = r#"{"do":"windows","act":"tile","apps":["Slack","Notes"]}"#;
        let (decision, at_once) = asked(&m, "slack and my notes side by side", tile);
        assert!(matches!(decision, Decision::Windows(Intent::Tile { .. })) && at_once, "{decision:?}");
        let gone = r#"{"do":"windows","act":"place","apps":["Zoom"],"side":"left"}"#;
        assert!(matches!(asked(&m, "zoom left", gone).0, Decision::Nothing { .. }));
        // One that runs comes forward though misheard; one to start waits for a yes, unless named.
        let open = r#"{"do":"windows","act":"open","apps":["Slack"]}"#;
        assert!(asked(&m, "open slack please", open).1 && asked(&m, "bring slag back", open).1);
        assert!(!asked(&m, "don't bring slag back", open).1);
        let placed = r#"{"do":"windows","act":"open","apps":["Slack"],"side":"full"}"#;
        assert!(!asked(&m, "bring slag back", placed).1);
        let zoom = crate::settings::Installed { name: "Zoom".into(), path: "/Applications/Zoom.app".into() };
        let running = vec!["/Applications/ottospace.app".to_string()];
        m.update(Action::SetInstalled { apps: vec![zoom], running }.sent_by(Origin::System));
        let open = r#"{"do":"windows","act":"open","apps":["Zoom"]}"#;
        assert_eq!((asked(&m, "open zoom", open).1, asked(&m, "open my calls", open).1), (true, false));
        // Held on the card, the socket's state carries it.
        let held = serde_json::to_value(asked(&m, "open my calls", open).0).unwrap();
        assert_eq!(held, serde_json::json!({"do": "windows", "act": "open", "app": "Zoom", "region": null}));
        // No window of its own listed: known by its bundle.
        let open = r#"{"do":"windows","act":"open","apps":["ottospace"]}"#;
        assert!(asked(&m, "can you bring Autospace back to the foreground?", open).1);
        // Nor is one moved.
        let full = r#"{"do":"windows","act":"place","apps":["Slack"],"side":"full"}"#;
        assert_eq!((asked(&m, "slack full screen", full).1, asked(&m, "what is next?", full).1), (true, false));
        assert!(!asked(&m, "what is next?", tile).1);
        // A no to what was asked before moves nothing.
        let before = Some(("could you move slack left?".to_string(), "Left of what?".to_string()));
        let context = Context { machines: true, before, ..Context::default() };
        let left = r#"{"do":"windows","act":"place","apps":["Slack"],"side":"left"}"#;
        assert!(!m.remote_say_decide(left, "no, leave it", &context, USER).1);
        assert!(m.remote_say_decide(left, "of the screen", &context, USER).1);
        let windows = vec![window(1, "Microsoft Word"), window(2, "Microsoft Teams")];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        let place = |app: &str| format!(r#"{{"do":"windows","act":"place","apps":["{app}"],"side":"left"}}"#);
        let said = "put microsoft word on the left";
        assert!(asked(&m, said, &place("Microsoft Word")).1 && !asked(&m, said, &place("Microsoft Teams")).1);
    }
}
