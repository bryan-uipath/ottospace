//! The user's `config.ts` (`config_ts`): whether it is on, and what it registered. It runs as the user, so it runs
//! only as they turned it on: once the file differs it is off until they turn it on again. The shell reads and runs
//! it (`Effect::ConfigTsRun`). Design: `docs/ai/config-ts/plan.md`.

use super::{Confirm, Effect, Model, Origin};
use crate::ax::truncate;
use crate::features::Feature;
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// No file, or never turned on.
    Off,
    On,
    /// Turned on, and the file is another since, or gone: nothing of it runs.
    Changed,
    Failed,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Off => "off",
            Status::On => "on",
            Status::Changed => "changed",
            Status::Failed => "failed",
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct ConfigTs {
    file: Option<String>,
    pub(super) on: Option<String>,
    /// What the text turned on said, once it ran.
    ran: Option<Result<Vec<String>, String>>,
    /// The user has just turned it on: what it says is told.
    told: bool,
}

impl Model {
    pub(super) fn config_ts_refusal(step: &Step, origin: Origin) -> Option<&'static str> {
        match step {
            Step::Toggle => (origin != Origin::User).then_some(USERS_ALONE),
            Step::Read { .. } | Step::Ran { .. } => (origin != Origin::System).then_some(SHELLS_ALONE),
        }
    }

    pub fn config_ts_status(&self) -> Status {
        let ConfigTs { file, on, ran, .. } = &self.config_ts;
        match (on, ran) {
            (None, _) => Status::Off,
            _ if file != on => Status::Changed,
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
                if config.on != on {
                    config.ran = None;
                }
                (config.file, config.on) = (file, on);
                match self.config_ts_status() {
                    // Once for each change, never while it stays so.
                    Status::Changed if was != Status::Changed => {
                        self.config_ts.ran = None;
                        let text = "config.ts changed, so it is off: turn it on again from ⌘⇧P";
                        effects.push(Effect::Notice { text: text.into() });
                    }
                    Status::On if self.config_ts.ran.is_none() => {
                        effects.extend(self.config_ts.on.clone().map(|hash| Effect::ConfigTsRun { hash }));
                    }
                    _ => {}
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
                    Err(why) => effects.push(Effect::Notice { text: format!("config.ts failed: {why}") }),
                    Ok(commands) if told => {
                        let text = format!("config.ts is on: {}", counted(commands.len()));
                        effects.push(Effect::Notice { text });
                    }
                    Ok(_) => {}
                }
                self.config_ts.ran = Some(said);
            }
        }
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
        self.features.on(Feature::ConfigTs) && file.as_deref() == Some(hash) && on.as_deref() != Some(hash)
    }
}

/// e.g. "1 command".
pub fn counted(commands: usize) -> String {
    if commands == 1 { "1 command".into() } else { format!("{commands} commands") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Action;

    fn notices(effects: &[Effect]) -> Vec<&str> {
        let mut said = Vec::new();
        for effect in effects {
            if let Effect::Notice { text } = effect {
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
        assert_eq!(notices(&read(&mut m, Some("b"), Some("a"))).len(), 1);
        assert_eq!((m.config_ts_status(), m.config_ts_commands()), (Status::Changed, &[][..]));
        assert_eq!(read(&mut m, Some("c"), Some("a")), []);
        assert_eq!(read(&mut m, None, Some("a")), [], "gone");
        // Late: said of a text that is no longer the file's.
        ran(&mut m, "a", Ok(&["One"]));
        assert_eq!(m.config_ts_commands(), &[] as &[String]);
        // Put back as it was: on.
        assert_eq!(read(&mut m, Some("a"), Some("a")), [run("a")]);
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
