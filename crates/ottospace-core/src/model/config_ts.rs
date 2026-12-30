//! The user's `config.ts` (`config_ts`): whether it is on, and what it registered. It runs as the user, so it runs
//! only as they turned it on: once the file differs it is let go, off until they turn it on again. The shell reads and runs
//! it (`Effect::ConfigTsRun`), and a command of it as the user chooses its row in the palette (`Effect::ConfigTsCall`). Design: `docs/ai/config-ts/plan.md`.

use serde::Serialize;

use super::{Confirm, Effect, Model, Origin};
use crate::applets::{Call, Refused, stored};
use crate::ax::truncate;
use crate::spoken::one_line;

pub const USERS_ALONE: &str = "only the user turns config.ts on or off";
pub(crate) const SHELLS_ALONE: &str = "only Taloplex says what config.ts holds";
/// The most commands kept, and the longest title and error: the file is input.
const MOST: usize = 200;
const TITLE: usize = 80;
const ERROR: usize = 300;

/// One action (`Action::ConfigTs`).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The palette's: off if it is on, else asks to turn it on as it is now.
    Toggle,
    /// The SHA-256 of the file as it is, and of the text turned on; none: there is none.
    Read { file: Option<String>, on: Option<String> },
    /// What the text of `hash` registered, by title, or why it failed.
    Ran { hash: String, said: Result<Vec<String>, String> },
    /// What `config.builtins.ts`, the app's own, registered: read once a run.
    BuiltIn { said: Result<Vec<String>, String> },
    /// The command `title` the user ran ended: why it failed.
    Called { title: String, said: Result<(), String> },
}

/// What a command that runs asks, by its pipe: as an app's page, but for no yes of its own, as the user turned the file on.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Store(Call),
    /// The desktop's windows, titles too (`desktop::Listed`).
    Windows,
}

/// A line of its pipe.
pub fn ask(line: &str) -> Result<Ask, Refused> {
    let line: serde_json::Value = serde_json::from_str(line).map_err(|_| Refused::BadInput)?;
    if line["op"] == "windows" { Ok(Ask::Windows) } else { stored(&line).map(Ask::Store) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// No file, or never turned on.
    Off,
    On,
    /// Off, as the file became another since it was turned on, or went. Until ottospace quits.
    Changed,
    Failed,
}

#[derive(Debug, Default)]
pub(crate) struct ConfigTs {
    file: Option<String>,
    pub(super) on: Option<String>,
    /// The text let go as the file changed: off even if its copy could not be removed.
    let_go: Option<String>,
    /// The text on was given to run: once.
    runs: bool,
    /// What the text turned on said, once it ran.
    ran: Option<Result<Vec<String>, String>>,
    /// The user has just turned it on: what it says is told.
    told: bool,
}

impl Model {
    pub(super) fn config_ts_refusal(step: &Step, origin: Origin) -> Option<&'static str> {
        match step {
            Step::Toggle => (origin != Origin::User).then_some(USERS_ALONE),
            Step::Read { .. } | Step::Ran { .. } | Step::BuiltIn { .. } | Step::Called { .. } => {
                (origin != Origin::System).then_some(SHELLS_ALONE)
            }
        }
    }

    pub fn config_ts_status(&self) -> Status {
        let ConfigTs { on, let_go, ran, .. } = &self.config_ts;
        match (on, ran) {
            (None, _) if let_go.is_some() => Status::Changed,
            (None, _) => Status::Off,
            (_, Some(Err(_))) => Status::Failed,
            _ => Status::On,
        }
    }

    /// The commands registered, by title; none unless it is on.
    pub fn config_ts_commands(&self) -> &[String] {
        match &self.config_ts.ran {
            Some(Ok(commands)) if self.config_ts_status() == Status::On => commands,
            _ => &[],
        }
    }

    /// The commands that come with Taloplex, by title: on with the flag alone, as they are its own code.
    pub fn config_ts_built_in(&self) -> &[String] {
        if self.features.on(crate::features::Feature::ConfigTs) { &self.config_ts_built_in } else { &[] }
    }

    pub(super) fn config_ts_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        let was = self.config_ts_status();
        match step {
            Step::Toggle if matches!(was, Status::On | Status::Failed) => {
                self.config_ts = ConfigTs { file: self.config_ts.file.take(), ..Default::default() };
                effects.push(Effect::ConfigTsOff);
                effects.push(Effect::Notice { text: "config.ts is off".into() });
            }
            Step::Toggle => match self.config_ts.file.clone() {
                Some(hash) => {
                    // The question is ottospace's own UI: a live window would cover it.
                    self.leave(effects);
                    self.confirm = Some(Confirm { config_ts: Some(hash), ..Confirm::default() });
                }
                None => effects.push(Effect::Notice { text: "No config.ts in ~/.ottospace yet".into() }),
            },
            Step::Read { file, on } => {
                let config = &mut self.config_ts;
                let on = on.filter(|on| config.let_go.as_ref() != Some(on));
                if on.is_some() && file != on {
                    // For good: the old text put back is not a yes to it.
                    *config = ConfigTs { file, let_go: on, ..Default::default() };
                    effects.push(Effect::ConfigTsOff);
                    let text = "config.ts changed, so it is off: turn it on again from ⌘⇧P";
                    effects.push(Effect::Told { text: text.into() });
                    return;
                }
                if config.on != on {
                    (config.ran, config.runs) = (None, false);
                }
                (config.file, config.on) = (file, on);
                if let Some(hash) = config.on.clone().filter(|_| !config.runs) {
                    config.runs = true;
                    effects.push(Effect::ConfigTsRun { hash });
                }
            }
            // Of a text turned off or changed since: nothing.
            Step::Ran { hash, .. } if was != Status::On || self.config_ts.on.as_ref() != Some(&hash) => {}
            Step::Ran { said, .. } => {
                let told = std::mem::take(&mut self.config_ts.told);
                let title = |title: String| truncate(&one_line(&title), TITLE);
                let said = said
                    .map(|commands| commands.into_iter().take(MOST).map(title).collect::<Vec<_>>())
                    .map_err(|why| truncate(&one_line(&why), ERROR));
                match &said {
                    Err(why) => {
                        let text = format!("config.ts failed: {why}");
                        effects.push(Effect::ConfigTsFailed { title: None, text })
                    }
                    Ok(commands) if told => {
                        let text = format!("config.ts is on: {}", counted(commands.len()));
                        effects.push(Effect::Told { text });
                    }
                    Ok(_) => {}
                }
                self.config_ts.ran = Some(said);
            }
            Step::BuiltIn { said: Ok(titles) } => self.config_ts_built_in = titles,
            Step::BuiltIn { said: Err(why) } => {
                let text = format!("config.builtins.ts failed: {}", truncate(&one_line(&why), ERROR));
                effects.push(Effect::ConfigTsFailed { title: Some("config.builtins.ts".into()), text });
            }
            Step::Called { title, said } => {
                self.config_ts_calls.retain(|call| *call != title);
                // Done is said by what it did.
                if let Err(why) = said {
                    let text = format!("{title} failed: {}", truncate(&one_line(&why), ERROR));
                    effects.push(Effect::ConfigTsFailed { title: Some(title), text });
                }
            }
        }
    }

    /// The user chose the command `title` in the palette, theirs or one `built_in`: it runs, once at a time.
    pub(super) fn config_ts_call(&mut self, title: String, built_in: bool, effects: &mut Vec<Effect>) {
        // The file, or the flag, changed since the palette opened.
        let from = if built_in { self.config_ts_built_in() } else { self.config_ts_commands() };
        let hash = if built_in { None } else { self.config_ts.on.clone() };
        if !from.contains(&title) {
            return effects.push(Effect::Notice { text: "config.ts no longer has it".into() });
        }
        if self.config_ts_calls.contains(&title) {
            return effects.push(Effect::Notice { text: "It still runs: wait until it ends".into() });
        }
        self.config_ts_calls.push(title.clone());
        effects.push(Effect::ConfigTsCall { hash, title });
    }

    /// Yes to "Turn on config.ts?": the text asked about, if the file still is it.
    pub(super) fn config_ts_turn_on(&mut self, hash: String, effects: &mut Vec<Effect>) {
        if self.config_ts_asks(&hash) {
            self.config_ts = ConfigTs { file: Some(hash.clone()), told: true, ..Default::default() };
            effects.push(Effect::ConfigTsOn { hash });
        }
    }

    /// "Turn on config.ts?" stands: the file is still the text it asks about, and is not on.
    pub(super) fn config_ts_asks(&self, hash: &str) -> bool {
        let ConfigTs { file, on, .. } = &self.config_ts;
        file.as_deref() == Some(hash) && on.as_deref() != Some(hash)
    }
}

/// e.g. "1 command".
pub fn counted(commands: usize) -> String {
    if commands == 1 { "1 command".into() } else { format!("{commands} commands") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Row;
    use crate::model::Action;

    fn notices(effects: &[Effect]) -> Vec<&str> {
        let mut said = Vec::new();
        for effect in effects {
            if let Effect::Notice { text } | Effect::Told { text } | Effect::ConfigTsFailed { text, .. } = effect {
                said.push(text.as_str());
            }
        }
        said
    }

    fn step(m: &mut Model, step: Step) -> Vec<Effect> {
        let origin = if step == Step::Toggle { Origin::User } else { Origin::System };
        m.update(Action::ConfigTs(step).sent_by(origin))
    }

    fn read(m: &mut Model, file: Option<&str>, on: Option<&str>) -> Vec<Effect> {
        step(m, Step::Read { file: file.map(Into::into), on: on.map(Into::into) })
    }

    fn ran(m: &mut Model, hash: &str, said: Result<&[&str], &str>) -> Vec<Effect> {
        let said = said.map(|all| all.iter().map(|one| one.to_string()).collect()).map_err(String::from);
        step(m, Step::Ran { hash: hash.into(), said })
    }

    fn run(hash: &str) -> Effect {
        Effect::ConfigTsRun { hash: hash.into() }
    }

    #[test]
    fn a_file_runs_only_once_the_user_says_yes_to_its_text() {
        let mut m = Model::default();
        assert_eq!(notices(&step(&mut m, Step::Toggle)), ["No config.ts in ~/.ottospace yet"]);
        assert_eq!((read(&mut m, Some("a"), None), m.config_ts_status()), (vec![], Status::Off));
        step(&mut m, Step::Toggle);
        assert!(m.confirm.as_ref().is_some_and(|c| c.deliberate() && !c.quits() && !c.destroys()));
        let on = m.update(Action::QuitConfirm.sent_by(Origin::User));
        assert!(on.contains(&Effect::ConfigTsOn { hash: "a".into() }) && !on.contains(&Effect::Quit), "{on:?}");
        // The shell kept its text: it runs, and says what it has.
        assert_eq!(read(&mut m, Some("a"), Some("a")), [run("a")]);
        assert_eq!(notices(&ran(&mut m, "a", Ok(&["Toggle\nDock"]))), ["config.ts is on: 1 command"]);
        assert_eq!((m.config_ts_status(), m.config_ts_commands()), (Status::On, &["Toggle Dock".to_string()][..]));
        assert_eq!(read(&mut m, Some("a"), Some("a")), [], "once");
        assert!(step(&mut m, Step::Toggle).contains(&Effect::ConfigTsOff));
        assert_eq!((m.config_ts_status(), m.config_ts_commands()), (Status::Off, &[][..]));
    }

    #[test]
    fn a_changed_file_is_off_and_said_once_until_it_is_turned_on_again() {
        let mut m = Model::default();
        assert_eq!(read(&mut m, Some("a"), Some("a")), [run("a")], "on at the start");
        assert_eq!(ran(&mut m, "a", Ok(&["One"])), [], "a start says nothing");
        let changed = read(&mut m, Some("b"), Some("a"));
        assert!(changed.contains(&Effect::ConfigTsOff) && notices(&changed).len() == 1, "{changed:?}");
        assert_eq!((m.config_ts_status(), m.config_ts_commands()), (Status::Changed, &[][..]));
        assert_eq!(read(&mut m, Some("c"), None), []);
        assert_eq!(read(&mut m, None, None), [], "gone");
        // Late: said of a text that is no longer the file's.
        ran(&mut m, "a", Ok(&["One"]));
        assert_eq!(m.config_ts_commands(), &[] as &[String]);
        // Put back as it was, its copy not removed: still off, until a yes.
        assert_eq!(read(&mut m, Some("a"), Some("a")), []);
        assert_eq!(m.config_ts_status(), Status::Changed);
        step(&mut m, Step::Toggle);
        m.update(Action::QuitConfirm.sent_by(Origin::User));
        assert_eq!(read(&mut m, Some("a"), Some("a")), [run("a")]);
    }

    #[test]
    fn the_same_text_saved_again_while_it_runs_is_not_run_twice() {
        let mut m = Model::default();
        assert_eq!(read(&mut m, Some("a"), Some("a")), [run("a")]);
        assert_eq!(read(&mut m, Some("a"), Some("a")), []);
    }

    #[test]
    fn the_question_goes_once_the_file_is_another() {
        let mut m = Model::default();
        read(&mut m, Some("a"), None);
        step(&mut m, Step::Toggle);
        read(&mut m, Some("b"), None);
        assert!(m.confirm.is_none(), "a yes is to the text asked about");
    }

    #[test]
    fn a_failure_says_why_and_can_be_turned_off() {
        let mut m = Model::default();
        read(&mut m, Some("a"), Some("a"));
        assert_eq!(notices(&ran(&mut m, "a", Err("line 3: no\nsuch"))), ["config.ts failed: line 3: no such"]);
        assert_eq!(m.config_ts_status(), Status::Failed);
        assert_eq!(read(&mut m, Some("a"), Some("a")), [], "not tried again by itself");
        assert!(step(&mut m, Step::Toggle).contains(&Effect::ConfigTsOff));
    }

    #[test]
    fn a_command_is_a_row_of_the_palette_and_runs_once_at_a_time() {
        let mut m = Model::default();
        read(&mut m, Some("a"), Some("a"));
        ran(&mut m, "a", Ok(&["Toggle Dock", "Two"]));
        let choose = |m: &mut Model, origin| {
            m.update(Action::PaletteOpen.sent_by(Origin::User));
            m.update(Action::PaletteChoose { index: Some(0) }.sent_by(origin))
        };
        let call = Effect::ConfigTsCall { hash: Some("a".into()), title: "Toggle Dock".into() };
        assert!(!choose(&mut m, Origin::Socket).contains(&call), "a client's");
        m.update(Action::PaletteOpen.sent_by(Origin::User));
        let state = |m: &Model| serde_json::to_string(m).unwrap();
        assert!(!state(&m).contains("Toggle Dock"), "its row");
        assert!(choose(&mut m, Origin::User).contains(&call) && m.palette.is_none());
        assert!(!state(&m).contains("Toggle Dock"), "as it runs");
        let again = choose(&mut m, Origin::User);
        assert!(!again.contains(&call) && notices(&again).len() == 1, "{again:?}");
        // Its end, a failure said; then it may run again.
        let ended = Step::Called { title: "Toggle Dock".into(), said: Err("no\nDock".into()) };
        assert_eq!(notices(&step(&mut m, ended)), ["Toggle Dock failed: no Dock"]);
        assert!(choose(&mut m, Origin::User).contains(&call));
    }

    #[test]
    fn an_open_palettes_rows_stay_and_a_command_gone_since_runs_nothing() {
        let mut m = Model::default();
        read(&mut m, Some("a"), Some("a"));
        let rows = |m: &Model| m.palette.as_ref().unwrap().matches();
        m.update(Action::PaletteOpen.sent_by(Origin::User));
        let before = rows(&m);
        // Registered as it is open: nothing moves under the highlight.
        ran(&mut m, "a", Ok(&["Mine"]));
        assert_eq!(rows(&m), before);
        m.update(Action::ClosePalette.sent_by(Origin::User));
        m.update(Action::PaletteOpen.sent_by(Origin::User));
        assert_eq!(rows(&m)[0], Row::Own("Mine".into()));
        read(&mut m, Some("b"), Some("a"));
        let chosen = m.update(Action::PaletteChoose { index: Some(0) }.sent_by(Origin::User));
        assert!(!chosen.iter().any(|e| matches!(e, Effect::ConfigTsCall { .. })) && notices(&chosen).len() == 1);
    }

    #[test]
    fn a_command_that_comes_with_taloplex_needs_no_yes_and_the_users_of_its_title_wins() {
        let mut m = Model::default();
        let built_in = Step::BuiltIn { said: Ok(vec!["Toggle Dock".into()]) };
        assert!(m.update(Action::ConfigTs(built_in.clone()).sent_by(Origin::Socket)).is_empty());
        assert!(m.config_ts_built_in().is_empty(), "a client's");
        step(&mut m, built_in);
        // The first row found by its name, chosen: what it runs.
        let chosen = |m: &mut Model, origin| {
            m.update(Action::PaletteOpen.sent_by(Origin::User));
            let rows = m.palette.as_ref().unwrap().matches();
            let named = |row: &Row| matches!(row, Row::Own(title) | Row::BuiltIn(title) if title == "Toggle Dock");
            let at: Vec<usize> = (0..rows.len()).filter(|&at| named(&rows[at])).collect();
            assert!(at.len() < 2, "{at:?}");
            let effects = m.update(Action::PaletteChoose { index: at.first().copied() }.sent_by(origin));
            m.update(Action::ClosePalette.sent_by(Origin::User));
            step(m, Step::Called { title: "Toggle Dock".into(), said: Ok(()) });
            effects.into_iter().find(|e| matches!(e, Effect::ConfigTsCall { .. }))
        };
        let call =
            |hash: Option<&str>| Some(Effect::ConfigTsCall { hash: hash.map(Into::into), title: "Toggle Dock".into() });
        assert_eq!((chosen(&mut m, Origin::Socket), chosen(&mut m, Origin::User)), (None, call(None)));
        read(&mut m, Some("a"), Some("a"));
        ran(&mut m, "a", Ok(&["Toggle Dock"]));
        assert_eq!(chosen(&mut m, Origin::User), call(Some("a")));
        // Theirs off, or failed: ours again.
        ran(&mut m, "a", Err("no"));
        assert_eq!(chosen(&mut m, Origin::User), call(None));
        let features = m.features.with(crate::features::Feature::ConfigTs, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert!(m.config_ts_built_in().is_empty());
    }

    #[test]
    fn a_command_that_runs_is_known_while_the_flag_is_off() {
        let mut m = Model::default();
        let on = m.features.clone();
        let flag = |m: &mut Model, features| drop(m.update(Action::SetFeatures { features }.sent_by(Origin::System)));
        let run = |m: &mut Model| {
            read(m, Some("a"), Some("a"));
            ran(m, "a", Ok(&["One"]));
            m.update(Action::PaletteOpen.sent_by(Origin::User));
            let chosen = m.update(Action::PaletteChoose { index: Some(0) }.sent_by(Origin::User));
            chosen.iter().any(|e| matches!(e, Effect::ConfigTsCall { .. }))
        };
        let off = on.with(crate::features::Feature::ConfigTs, false);
        assert!(run(&mut m));
        flag(&mut m, off.clone());
        flag(&mut m, on.clone());
        assert!(!run(&mut m), "it still runs");
        // It ends while the flag is off.
        flag(&mut m, off);
        step(&mut m, Step::Called { title: "One".into(), said: Ok(()) });
        flag(&mut m, on);
        assert!(run(&mut m));
    }

    #[test]
    fn a_command_asks_for_windows_and_its_store_and_a_page_for_no_windows() {
        let of = |op: &str| format!(r#"{{"op":"{op}","key":"k","value":"1","token":"0123456789abcdef","id":1}}"#);
        assert_eq!(ask(&of("windows")), Ok(Ask::Windows));
        assert_eq!(ask(&of("get")), Ok(Ask::Store(Call::Get { key: "k".into() })));
        assert_eq!(ask(&of("set")), Ok(Ask::Store(Call::Set { key: "k".into(), value: "1".into() })));
        for not in [of("ready"), of("broke"), "no".into(), r#"{"op":"get","key":""}"#.into()] {
            assert_eq!(ask(&not), Err(Refused::BadInput), "{not}");
        }
        assert_eq!(crate::applets::ask(&of("windows")).unwrap().call, Err(Refused::BadInput));
    }

    #[test]
    fn only_the_user_turns_it_on_and_only_the_shell_says_what_it_holds() {
        let mut m = Model::default();
        for origin in [Origin::Socket, Origin::System] {
            assert!(m.update(Action::ConfigTs(Step::Toggle).sent_by(origin)).is_empty());
        }
        let read = Step::Read { file: Some("a".into()), on: Some("a".into()) };
        assert!(m.update(Action::ConfigTs(read).sent_by(Origin::Socket)).is_empty());
        assert_eq!(m.config_ts_status(), Status::Off);
        // No client answers the question.
        step(&mut m, Step::Read { file: Some("a".into()), on: None });
        step(&mut m, Step::Toggle);
        m.update(Action::QuitConfirm.sent_by(Origin::Socket));
        assert_eq!(m.config_ts_status(), Status::Off);
    }
}
