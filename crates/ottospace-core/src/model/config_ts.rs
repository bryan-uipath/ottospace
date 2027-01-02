//! The user's `config.ts` (`config_ts`): whether it is on, and what it registered. It runs as the user, so it runs
//! only as they turned it on: this version alone, so once the file differs it is let go, off until they turn it on again; or
//! reloaded on save, so what is saved runs, and is kept if it registers without an error. The shell reads and runs it (`Effect::ConfigTsRun`), and a command of it as the user chooses its row in the palette (`Effect::ConfigTsCall`). Design: `docs/ai/config-ts/plan.md`.

use serde::Serialize;

use super::own_layers::{self, OwnLayer, Pin};
use super::own_sections::{self, OwnSection, Row};
use super::own_service::{self, OwnService};
use super::own_status::{self, Allowed, Item, OwnStatus};
use super::own_tags::{self, OwnTags, Tag};
use super::tag_context::Context;
use super::what_runs::{Last, Placed, What};
use super::{Action, Confirm, Effect, Model, Origin};
use crate::PaneId;
use crate::applets::{Call, Refused, stored};
use crate::ax::truncate;
use crate::layout::Axis;
use crate::notice::{Kind, Notice};
use crate::spoken::one_line;

pub const USERS_ALONE: &str = "only the user turns config.ts on or off, or runs a command of it";
pub(crate) const SHELLS_ALONE: &str = "only Taloplex says what config.ts holds";
/// The most commands kept, and the longest title and error: the file is input.
const MOST: usize = 200;
const TITLE: usize = 80;
const ERROR: usize = 300;

/// A command as registered.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Own {
    pub title: String,
    /// The key that runs it, e.g. `cmd-ctrl-y`.
    pub key: Option<String>,
}

/// What a text registers.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct Registered {
    pub commands: Vec<Own>,
    #[serde(default)]
    pub sections: Vec<OwnSection>,
    #[serde(default)]
    pub statuses: Vec<OwnStatus>,
    #[serde(default)]
    pub tags: Vec<OwnTags>,
    #[serde(default)]
    pub layers: Vec<OwnLayer>,
    #[serde(default)]
    pub services: Vec<OwnService>,
    /// Where each is registered.
    #[serde(default)]
    pub lines: Vec<Placed>,
}

#[cfg(test)]
impl From<Vec<Own>> for Registered {
    fn from(commands: Vec<Own>) -> Self {
        Self { commands, ..Self::default() }
    }
}

/// A key a command may have, as `taloplex.ts` writes it: ⌘⌃ and a letter, ⇧ too or not. None types text, and few are
/// Taloplex's. Checked again here: what a run says is input.
fn own_key(key: &str) -> bool {
    let letter = key.strip_prefix("cmd-ctrl-").unwrap_or("");
    matches!(letter.strip_prefix("shift-").unwrap_or(letter).as_bytes(), [b'a'..=b'z'])
}

/// One action (`Action::ConfigTs`).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The palette's: off if it is on, else asks to turn it on as it is now.
    Toggle,
    /// The question's other yes: on as it is now, and off once it changes.
    ThisVersion,
    /// The SHA-256 of the file as it is, and of the text turned on; none: there is none. `reloads`: they chose reload on save.
    /// `saved`: the file was written since the last look, so a text that failed is tried again. `items`: those they let run.
    Read { file: Option<String>, on: Option<String>, reloads: bool, saved: bool, items: Allowed },
    /// What the text of `hash` registered, or why it failed. `taken`: the keys of these that are Taloplex's own or
    /// macOS's, each with why, e.g. "⌘⌃T is Taloplex's Transcribe".
    Ran { hash: String, said: Result<Registered, String>, taken: Vec<(String, String)> },
    /// As `Ran`, of the file saved since (`Effect::ConfigTsTry`): kept if it did not fail.
    Tried { hash: String, said: Result<Registered, String>, taken: Vec<(String, String)> },
    /// The user takes back what the card says was reloaded.
    Undo,
    /// It could not be, e.g. on a full disk: all stays.
    NotUndone,
    /// What `config.builtins.ts`, the app's own, registered: read once a run.
    BuiltIn { said: Result<Registered, String> },
    /// The user pressed the key of the command `title`, theirs or one `built_in`.
    Key { title: String, built_in: bool },
    /// The command `title` the user ran ended: why it failed.
    Called { title: String, said: Result<(), String> },
    /// A section is due (`Model::own_due`): its rows are read.
    SectionRead,
    /// What the read `ask` said, `now` (ms).
    /// `named`: it asked for the `#` names (`Ask::Projects`).
    SectionRows { ask: u64, now: u64, named: bool, said: Result<Vec<Row>, String> },
    /// The status item `id` is due (`Model::item_next`): it is read.
    ItemRead { id: String },
    /// What that read said, `now` (ms).
    ItemSaid { now: u64, said: Result<Option<Item>, String> },
    /// What the live item `id` of the text of `hash` said, `now` (ms).
    ItemLive { hash: Option<String>, id: String, now: u64, said: Result<Option<Item>, String> },
    /// It froze too often: it is not called any more.
    ItemOff { hash: Option<String>, id: String },
    /// The user clicked the item `id`: what it opens, on `axis`; for one that waits, the question; one that is off is called again.
    ItemClick { id: String, axis: Axis },
    /// The user's click, or ↵, on the open section's row `key`: its file, folder or page, as Projects opens one, or what it
    /// runs (`Effect::ConfigTsPress`), its box ticked at once. Its path is theirs: no
    /// client opens it to read the path from the state.
    RowOpen { key: String, axis: Axis },
    /// The user chose the action at `at` of what the open section's row `key` offers, or with none the section itself: it
    /// opens or runs, or a line is typed for it first.
    RowAct { key: Option<String>, at: u8, axis: Axis },
    /// What a press ran (`Effect::ConfigTsPress`) ended.
    Pressed { said: Result<(), String> },
    /// A run of one ended, whatever came of it.
    Ended { what: What, last: Last },
    /// A run of the service `id` of the text of `hash` ended. `stops`: it crashed too often, and is not run again.
    ServiceEnded { hash: String, id: String, last: Last, stops: bool },
    /// What the lists of tags of the text of `hash` last gave, by title, as Taloplex starts.
    TagsKept { hash: String, lists: Vec<own_tags::Kept> },
    /// The list of tags `title` is due (`Model::tags_next`): it is read.
    TagsRead { title: String },
    /// What that read said, `now` (ms).
    TagsSaid { now: u64, said: Result<Vec<Tag>, String> },
    /// What the contexts asked as the start `ask` waits said, one a tag (`Effect::ConfigTsContext`).
    ContextSaid { ask: u64, said: Result<Vec<Context>, String> },
    /// The user turns the layer `layer` of `config.ts` on or off in the city of the checkout at `folder`.
    Layer { folder: String, layer: u16 },
    /// The user has it read again.
    LayerRefresh { folder: String, layer: u16 },
    /// The user presses its button `action` (its place), then it is read again.
    LayerAct { folder: String, layer: u16, action: u8 },
    /// The own file of the repository at `repo`, whose city is on show, is the text of `hash`; none: it has none.
    RepoRead { repo: String, hash: Option<String> },
    /// The layers that text registered (`Effect::ConfigTsRepo`), or why it failed.
    RepoRan { repo: String, hash: String, said: Result<Vec<OwnLayer>, String> },
    /// What the read `ask` of a layer said, `now` (ms).
    LayerPins { ask: u64, now: u64, said: Result<Vec<Pin>, String> },
    /// The user's click on the pin at `pin` of the read `read`: its page (`browser`: there), else its file, in
    /// or beside the city's pane.
    PinOpen { folder: String, layer: u16, read: u64, pin: usize, browser: bool, beside: Option<PaneId> },
    /// The command `title`, which runs, or a press of the section `title` opens a file in the viewer.
    Open { title: String, path: String },
}

/// What a command that runs asks, by its pipe: as an app's page, but for no yes of its own, as the user turned the file on.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Store(Call),
    /// The desktop's windows, titles too (`desktop::Listed`).
    Windows,
    /// The runners and their models (`agents::Listed`).
    Runners,
    /// The skills they can load (`skills::Listed`).
    Skills,
    /// The `#` names and their open tasks (`projects::Listed`).
    Projects,
    /// A setting, by its name in `settings.json`.
    Setting(Setting),
    /// The workspace it was run in: its repository's name and its folder.
    Workspace,
    /// The files git tracks in the checkout the city is of, and the texts of some, by their paths in it.
    RepoFiles,
    RepoRead(Vec<String>),
    /// The tasks, as they are now (`Model::remote_tasks`).
    Tasks,
    /// The listed repositories and their worktrees, the agents at work, the questions that wait (`Model::own_list`).
    Repos,
    Agents,
    Cards,
    /// This Mac and the workers, each listed repository's pull requests (`Model::own_list`).
    Machines,
    Prs,
    /// A task's conversation (`Model::own_conversation`).
    Conversation(crate::tasks::TaskId),
    /// The routines: what their files say, which the shell reads as it is asked.
    Routines(Vec<crate::routines::Routine>),
    /// What is new of the tasks, for its `follow` of this number (`super::follow`); none: that is over.
    Follow(u32, Option<super::follow::Whose>),
    /// A file in the viewer.
    Open(String),
    /// A file's text, where it still is `was` (none: no file): `file` is in the folder `within`.
    Write {
        file: String,
        within: String,
        text: String,
        was: Option<String>,
    },
}

/// The settings a file may read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    NotesDir,
    TodoNote,
}

/// The longest text `files.write` takes.
const MAX_WRITTEN: usize = 1 << 20;

/// A line of its pipe.
pub fn ask(line: &str) -> Result<Ask, Refused> {
    let line: serde_json::Value = serde_json::from_str(line).map_err(|_| Refused::BadInput)?;
    match line["op"].as_str() {
        Some("windows") => Ok(Ask::Windows),
        Some("runners") => Ok(Ask::Runners),
        Some("skills") => Ok(Ask::Skills),
        Some("projects") => Ok(Ask::Projects),
        Some("setting") => match line["key"].as_str() {
            Some("notes_dir") => Ok(Ask::Setting(Setting::NotesDir)),
            Some("todo_note") => Ok(Ask::Setting(Setting::TodoNote)),
            _ => Err(Refused::BadInput),
        },
        Some("workspace") => Ok(Ask::Workspace),
        Some("repo_files") => Ok(Ask::RepoFiles),
        Some("repo_read") => {
            let paths = line["paths"].as_array().ok_or(Refused::BadInput)?;
            let paths: Option<_> = paths.iter().map(|path| Some(path.as_str()?.to_string())).collect();
            paths.map(Ask::RepoRead).ok_or(Refused::BadInput)
        }
        Some("tasks") => Ok(Ask::Tasks),
        Some("repos") => Ok(Ask::Repos),
        Some("agents") => Ok(Ask::Agents),
        Some("cards") => Ok(Ask::Cards),
        Some("machines") => Ok(Ask::Machines),
        Some("routines") => Ok(Ask::Routines(Vec::new())),
        Some("prs") => Ok(Ask::Prs),
        Some("conversation") => {
            let id = line["id"].as_u64().and_then(|id| id.try_into().ok());
            id.map(Ask::Conversation).ok_or(Refused::BadInput)
        }
        Some(op @ ("follow" | "unfollow")) => {
            let n = line["n"].as_u64().and_then(|n| n.try_into().ok()).ok_or(Refused::BadInput)?;
            let whose = (op == "follow").then(|| whose(&line["tasks"]).ok_or(Refused::BadInput)).transpose()?;
            Ok(Ask::Follow(n, whose))
        }
        Some("open") => {
            let path = line["path"].as_str().filter(|path| crate::viewer::sound(path));
            path.map(|path| Ask::Open(path.into())).ok_or(Refused::BadInput)
        }
        Some("write") => {
            let path = |key: &str| line[key].as_str().filter(|path| crate::viewer::sound(path)).map(String::from);
            let was = match &line["was"] {
                serde_json::Value::Null => None,
                was => Some(was.as_str().ok_or(Refused::BadInput)?.to_string()),
            };
            let text = line["text"].as_str().ok_or(Refused::BadInput)?.to_string();
            if text.len() > MAX_WRITTEN {
                return Err(Refused::TooBig);
            }
            let (file, within) = path("path").zip(path("in")).ok_or(Refused::BadInput)?;
            Ok(Ask::Write { file, within, text, was })
        }
        _ => stored(&line).map(Ask::Store),
    }
}

/// `"open"`, or tasks' numbers; none if left out.
fn whose(tasks: &serde_json::Value) -> Option<super::follow::Whose> {
    use super::follow::Whose;
    match tasks {
        serde_json::Value::Null => Some(Whose::None),
        serde_json::Value::String(all) => (all == "open").then_some(Whose::Open),
        tasks => {
            let ids = tasks.as_array()?.iter().map(|id| id.as_u64()?.try_into().ok()).collect::<Option<_>>()?;
            Some(Whose::Tasks(ids))
        }
    }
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
    ran: Option<Result<Registered, String>>,
    /// What the text on before had, until this one has said its own: an Undo closes no section and moves no item.
    ran_before: Registered,
    /// The user has just turned it on: what it says is told.
    told: bool,
    /// They chose reload on save.
    pub(super) reloads: bool,
    /// The status items, lists of tags and services they let run by themselves.
    pub(crate) items: Allowed,
    /// The text saved since that was given to run: once.
    tried: Option<String>,
    /// What was on before the reloads the card says, while it is there.
    pub(super) before: Option<Before>,
    /// Its Undo was pressed, and the file is not read again yet: no service of the text it takes back runs.
    pub(super) undoing: bool,
    /// How many reloads there were: which saying of the card it is.
    reloaded: u64,
}

/// The text of `hash`, and what it registered.
#[derive(Debug)]
pub(super) struct Before {
    pub(super) hash: String,
    registered: Registered,
}

impl Model {
    pub(super) fn config_ts_refusal(step: &Step, origin: Origin) -> Option<&'static str> {
        match step {
            Step::Layer { .. } | Step::LayerRefresh { .. } | Step::LayerAct { .. } | Step::PinOpen { .. } => {
                (origin != Origin::User).then_some(crate::city_layers::USERS_ALONE)
            }
            Step::Toggle
            | Step::ThisVersion
            | Step::Undo
            | Step::Key { .. }
            | Step::ItemClick { .. }
            | Step::RowOpen { .. }
            | Step::RowAct { .. } => (origin != Origin::User).then_some(USERS_ALONE),
            Step::Read { .. }
            | Step::Ran { .. }
            | Step::Tried { .. }
            | Step::BuiltIn { .. }
            | Step::Called { .. }
            | Step::SectionRead
            | Step::SectionRows { .. }
            | Step::Pressed { .. }
            | Step::ItemRead { .. }
            | Step::ItemSaid { .. }
            | Step::ItemLive { .. }
            | Step::ItemOff { .. }
            | Step::Ended { .. }
            | Step::NotUndone
            | Step::ServiceEnded { .. }
            | Step::TagsKept { .. }
            | Step::TagsRead { .. }
            | Step::TagsSaid { .. }
            | Step::ContextSaid { .. }
            | Step::LayerPins { .. }
            | Step::RepoRead { .. }
            | Step::RepoRan { .. }
            | Step::Open { .. } => (origin != Origin::System).then_some(SHELLS_ALONE),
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

    /// Whether each save is reloaded, and whether the file as last read is the text on: a client that saved it reads here
    /// that it is.
    pub fn config_ts_reloads(&self) -> (bool, bool) {
        let ConfigTs { file, on, reloads, .. } = &self.config_ts;
        (*reloads, on.is_some() && file == on)
    }

    /// "config.ts reloaded: added Open Today's Note", and which saying of it this is.
    pub fn config_ts_reloaded(&self) -> Option<(Notice, u64)> {
        let before = self.config_ts.before.as_ref()?;
        let waits = match self.items_waiting().len() {
            0 => String::new(),
            1 => "; 1 status bar item waits for your click there".into(),
            n => format!("; {n} status bar items wait for your click there"),
        };
        // They have no place to click: said first, as a card cuts its end.
        let tags = match self.tag_lists_waiting() {
            0 => "",
            _ => "turn it off and on for its new tags; ",
        };
        let services = if self.services_waiting() == 0 { "" } else { "turn it off and on for its new services; " };
        let text = format!(
            "config.ts reloaded: {tags}{services}{}{waits}",
            changes(&before.registered, self.config_ts_registered()?)
        );
        Some((Notice { kind: Kind::ConfigTsReloaded, text }, self.config_ts.reloaded))
    }

    /// What it registered; none unless it is on.
    pub(super) fn config_ts_registered(&self) -> Option<&Registered> {
        match &self.config_ts.ran {
            Some(Ok(all)) if self.config_ts_status() == Status::On => Some(all),
            _ => None,
        }
    }

    pub fn config_ts_commands(&self) -> &[Own] {
        self.config_ts_registered().map_or(&[], |all| &all.commands)
    }

    pub(super) fn config_ts_sections(&self) -> &[OwnSection] {
        if self.config_ts_pending() {
            return &self.config_ts.ran_before.sections;
        }
        self.config_ts_registered().map_or(&[], |all| &all.sections)
    }

    pub(super) fn config_ts_statuses(&self) -> &[OwnStatus] {
        if self.config_ts_pending() {
            return &self.config_ts.ran_before.statuses;
        }
        self.config_ts_registered().map_or(&[], |all| &all.statuses)
    }

    pub(super) fn config_ts_tags(&self) -> &[OwnTags] {
        if self.config_ts_pending() {
            return &self.config_ts.ran_before.tags;
        }
        self.config_ts_registered().map_or(&[], |all| &all.tags)
    }

    pub(super) fn config_ts_layers(&self) -> &[OwnLayer] {
        if self.config_ts_pending() {
            return &self.config_ts.ran_before.layers;
        }
        self.config_ts_registered().map_or(&[], |all| &all.layers)
    }

    pub(super) fn config_ts_layers_built_in(&self) -> &[OwnLayer] {
        let on = self.features.on(crate::features::Feature::ConfigTs);
        if on { &self.config_ts_built_in.layers } else { &[] }
    }

    /// Ours run with no yes, so a live one alone: it can run no program.
    pub(super) fn config_ts_statuses_built_in(&self) -> &[OwnStatus] {
        let on = self.features.on(crate::features::Feature::ConfigTs);
        if on { &self.config_ts_built_in.statuses } else { &[] }
    }

    /// A text is on that has not said yet what it registers.
    pub(super) fn config_ts_pending(&self) -> bool {
        self.config_ts.on.is_some() && self.config_ts.ran.is_none()
    }

    /// Those that come with Taloplex, as Skills: there with the flag off too, which is of the user's own file.
    pub(super) fn config_ts_sections_built_in(&self) -> &[OwnSection] {
        &self.config_ts_built_in.sections
    }

    /// The commands that come with Taloplex: on with the flag alone, as they are its own code. Not one whose title is
    /// a command's of the user: theirs is run in its place.
    pub fn config_ts_built_in(&self) -> impl Iterator<Item = &Own> {
        let on = self.features.on(crate::features::Feature::ConfigTs);
        let theirs = self.config_ts_commands();
        let all = if on { &self.config_ts_built_in.commands[..] } else { &[] };
        all.iter().filter(|ours| !theirs.iter().any(|own| own.title == ours.title))
    }

    /// The keys bound now, each with its command's title and whether it is a built-in one. A key of the user's is theirs alone.
    pub fn config_ts_keys(&self) -> Vec<(String, String, bool)> {
        let key = |own: &Own, built_in| Some((own.key.clone()?, own.title.clone(), built_in));
        let mut keys: Vec<_> = self.config_ts_commands().iter().filter_map(|own| key(own, false)).collect();
        for ours in self.config_ts_built_in().filter_map(|own| key(own, true)) {
            if !keys.iter().any(|(key, ..)| *key == ours.0) {
                keys.push(ours);
            }
        }
        keys
    }

    pub(super) fn config_ts_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        self.config_ts_stepped(step, effects);
        self.own_settle();
        self.items_settle();
        self.tags_settle();
        self.services_settle();
        self.what_settle();
        self.own_layers_settle(effects);
    }

    fn config_ts_stepped(&mut self, step: Step, effects: &mut Vec<Effect>) {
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
            Step::ThisVersion => {
                if let Some(hash) = self.confirm.take_if(|c| c.config_ts.is_some()).and_then(|c| c.config_ts) {
                    self.config_ts_turn_on(hash, false, effects);
                }
            }
            Step::Read { file, on, reloads, saved, items } => {
                let config = &mut self.config_ts;
                let on = on.filter(|on| config.let_go.as_ref() != Some(on));
                // One that went is off, also where saves are reloaded.
                if on.is_some() && file != on && !(reloads && file.is_some()) {
                    // For good: the old text put back is not a yes to it.
                    *config = ConfigTs { file, let_go: on, ..Default::default() };
                    effects.push(Effect::ConfigTsOff);
                    let text = "config.ts changed, so it is off: turn it on again from ⌘⇧P";
                    effects.push(Effect::Told { text: text.into() });
                    return;
                }
                if config.on != on {
                    // A reload that could not be kept is not tried again.
                    config.tried = config.on.take().filter(|_| on.is_some());
                    if let Some(Ok(all)) = config.ran.take() {
                        config.ran_before = all;
                    }
                    (config.runs, config.before) = (false, None);
                }
                config.tried.take_if(|_| saved);
                config.undoing = false;
                (config.file, config.on, config.reloads, config.items) = (file, on, reloads, items);
                if let Some(hash) = config.on.clone().filter(|_| !config.runs) {
                    config.runs = true;
                    effects.push(Effect::ConfigTsRun { hash });
                }
                // The ids it was a yes to could not be kept: it is still to this text's alone.
                if self.config_ts.ran.is_some() {
                    self.items_settle_yes(&mut Vec::new());
                }
                self.config_ts_try(effects);
            }
            // Of a text turned off or changed since: nothing.
            Step::Ran { hash, .. } if was != Status::On || self.config_ts.on.as_ref() != Some(&hash) => {}
            Step::Ran { said, taken, .. } => {
                let told = std::mem::take(&mut self.config_ts.told);
                let said = registered(said, &taken, effects);
                match &said {
                    Err(why) => {
                        let text = format!("config.ts failed: {why}");
                        effects.push(Effect::ConfigTsFailed { title: None, text })
                    }
                    Ok(all) if told => {
                        let how = if self.config_ts.reloads { ", reloads on save" } else { "" };
                        let text = format!("config.ts is on{how}: {}", counted(all));
                        effects.push(Effect::Told { text });
                    }
                    Ok(_) => {}
                }
                self.config_ts.ran = Some(said);
                self.items_settle_yes(effects);
                self.config_ts_try(effects);
            }
            // Of a text saved over since, or turned off: nothing.
            Step::Tried { hash, .. }
                if self.config_ts.tried.as_ref() != Some(&hash) || self.config_ts.file.as_ref() != Some(&hash) => {}
            Step::Tried { hash, said, taken } => match registered(said, &taken, effects) {
                Err(why) => {
                    let still = if was == Status::On { ", the last version still runs" } else { "" };
                    let text = format!("config.ts not reloaded{still}: {why}");
                    effects.push(Effect::ConfigTsFailed { title: None, text });
                }
                Ok(all) => {
                    let config = &mut self.config_ts;
                    config.tried = None;
                    let was_on = config.on.replace(hash.clone());
                    let ran = config.ran.replace(Ok(all.clone()));
                    // Saves in a row are one card, and one Undo.
                    let before =
                        config.before.take().or_else(|| Some(Before { hash: was_on?, registered: ran?.ok()? }));
                    config.reloaded += 1;
                    let kept = before.as_ref().map(|before| before.hash.clone());
                    if before.is_none() {
                        // The version before failed: there is nothing to go back to.
                        let text = format!("config.ts is on: {}", counted(&all));
                        effects.push(Effect::Told { text });
                    }
                    config.before = before.filter(|before| before.hash != hash);
                    effects.push(Effect::ConfigTsReloaded { before: kept });
                }
            },
            Step::Undo => {
                // Read again once the file is put back; until then, or where it could not be, all stays.
                if self.config_ts.before.is_some() {
                    // Nor is a save that runs now kept over it.
                    self.config_ts.tried = None;
                    self.config_ts.undoing = true;
                    effects.push(Effect::ConfigTsUndo);
                }
            }
            Step::NotUndone => self.config_ts.undoing = false,
            // Ours have no tags yet.
            Step::BuiltIn { said: Ok(Registered { commands, sections, mut statuses, layers, lines, .. }) } => {
                statuses.retain(|own| own.live);
                statuses.truncate(own_status::PLACES - own_status::MOST);
                let statuses = own_status::registered(statuses);
                let (sections, layers) = (own_sections::registered(sections), own_layers::registered(layers));
                self.config_ts_built_in =
                    Registered { commands, sections, statuses, layers, lines, ..Registered::default() }
            }
            Step::SectionRead
            | Step::SectionRows { .. }
            | Step::RowOpen { .. }
            | Step::RowAct { .. }
            | Step::Pressed { .. } => self.own_step(step, effects),
            Step::ItemRead { .. }
            | Step::ItemSaid { .. }
            | Step::ItemLive { .. }
            | Step::ItemOff { .. }
            | Step::ItemClick { .. } => self.item_step(step, effects),
            Step::Ended { what, last } => self.what_ended(what, last),
            Step::ServiceEnded { hash, id, last, stops } => self.service_ended((hash, id), last, stops, effects),
            Step::Layer { .. }
            | Step::LayerRefresh { .. }
            | Step::LayerAct { .. }
            | Step::LayerPins { .. }
            | Step::RepoRead { .. }
            | Step::RepoRan { .. }
            | Step::PinOpen { .. } => self.own_layer_step(step, effects),
            Step::TagsKept { .. } | Step::TagsRead { .. } | Step::TagsSaid { .. } => self.tags_step(step, effects),
            Step::ContextSaid { ask, said } => self.context_said(ask, said, effects),
            // One that ended opens nothing over what the user does by then.
            Step::Open { title, path } if self.config_ts_calls.contains(&title) || self.own_pressing(&title) => {
                let axis = crate::layout::Axis::Right;
                let open = Action::OpenFile {
                    path: path.clone(),
                    axis,
                    beside: None,
                    reuse: false,
                    at: None,
                    owner: None,
                    tab: false,
                };
                // Nor under what has the keyboard by now, as a client's.
                let sneaks = self.sneak.is_some().then_some("sneak mode is on");
                match self.waits_for(&open, Origin::System).or(sneaks) {
                    Some(why) => effects.push(Effect::Notice { text: format!("No file opened: {why}") }),
                    None => self.open_file(path, axis, None, false, None, false, effects),
                }
            }
            Step::Open { .. } => {}
            Step::BuiltIn { said: Err(why) } => {
                let text = format!("config.builtins.ts failed: {}", truncate(&one_line(&why), ERROR));
                effects.push(Effect::ConfigTsFailed { title: Some("config.builtins.ts".into()), text });
            }
            Step::Key { title, built_in } => self.config_ts_call(title, built_in, effects),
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

    /// The user chose the command `title` in the palette or by its key, theirs or one `built_in`: it runs, once at a time.
    pub(super) fn config_ts_call(&mut self, title: String, built_in: bool, effects: &mut Vec<Effect>) {
        // The file, or the flag, changed since the palette opened.
        let named = |own: &Own| own.title == title;
        let known =
            if built_in { self.config_ts_built_in().any(named) } else { self.config_ts_commands().iter().any(named) };
        let hash = if built_in { None } else { self.config_ts.on.clone() };
        if !known {
            return effects.push(Effect::Notice { text: "config.ts no longer has it".into() });
        }
        if self.config_ts_calls.contains(&title) {
            return effects.push(Effect::Notice { text: "It still runs: wait until it ends".into() });
        }
        self.config_ts_calls.push(title.clone());
        effects.push(Effect::ConfigTsCall { hash, title });
    }

    /// Where saves are reloaded, the file saved since the text on is run, once that has said what it registers.
    fn config_ts_try(&mut self, effects: &mut Vec<Effect>) {
        let config = &mut self.config_ts;
        if !config.reloads || config.ran.is_none() {
            return;
        }
        if config.file == config.on {
            config.tried = None;
        } else if config.tried != config.file
            && let Some(hash) = config.file.clone()
        {
            config.tried = Some(hash.clone());
            effects.push(Effect::ConfigTsTry { hash });
        }
    }

    /// Yes to "Turn on config.ts?": the text asked about, if the file still is it. `reloads`: and each one saved after it.
    pub(super) fn config_ts_turn_on(&mut self, hash: String, reloads: bool, effects: &mut Vec<Effect>) {
        if self.config_ts_asks(&hash) {
            self.config_ts = ConfigTs { file: Some(hash.clone()), told: true, ..Default::default() };
            effects.push(Effect::ConfigTsOn { hash, reloads });
        }
    }

    /// "Turn on config.ts?" stands: the file is still the text it asks about, and is not on.
    pub(super) fn config_ts_asks(&self, hash: &str) -> bool {
        let ConfigTs { file, on, .. } = &self.config_ts;
        file.as_deref() == Some(hash) && on.as_deref() != Some(hash)
    }
}

/// What a run said, as kept; each key that is `taken` said, and not kept.
fn registered(
    said: Result<Registered, String>,
    taken: &[(String, String)],
    effects: &mut Vec<Effect>,
) -> Result<Registered, String> {
    let own = |Own { title, key }: Own| {
        let title = truncate(&one_line(&title), TITLE);
        let key = key.filter(|key| own_key(key));
        if let Some((_, why)) = taken.iter().find(|(taken, _)| key.as_ref() == Some(taken)) {
            // The command stays: a new Taloplex may take a key it did not have.
            // Not whose it was: a title is the user's words, and this is in the state.
            effects.push(Effect::ConfigTsKeyTaken { text: format!("A command has no key: {why}") });
            return Own { title, key: None };
        }
        Own { title, key }
    };
    said.map(|all| Registered {
        commands: all.commands.into_iter().take(MOST).map(own).collect(),
        sections: own_sections::registered(all.sections),
        statuses: own_status::registered(all.statuses),
        lines: all.lines.into_iter().take(4 * MOST).collect(),
        tags: own_tags::registered(all.tags),
        layers: own_layers::registered(all.layers),
        services: own_service::registered(all.services),
    })
    .map_err(|why| truncate(&one_line(&why), ERROR))
}

/// What differs in `now`, e.g. "added “A”, “B” and 2 more; removed “C”; key changed for “D”": quoted, as an agent may have
/// written them.
fn changes(before: &Registered, now: &Registered) -> String {
    // A command, a section, a layer and an item may have one title: each with which it is.
    let all = |of: &Registered| -> Vec<(u8, Own)> {
        let titled = |what: u8, title: &String| (what, Own { title: title.clone(), key: None });
        let sections = of.sections.iter().map(|own| titled(1, &own.title));
        let layers = of.layers.iter().map(|own| titled(2, &own.title));
        let items = of.statuses.iter().map(|own| titled(3, &own.title));
        let tags = of.tags.iter().map(|own| titled(4, &own.title));
        let services = of.services.iter().map(|own| titled(5, &own.title));
        let more = sections.chain(layers).chain(items).chain(tags).chain(services);
        of.commands.iter().map(|own| (0, own.clone())).chain(more).collect()
    };
    let (before, now) = (&all(before)[..], &all(now)[..]);
    let same = |a: &(u8, Own), b: &(u8, Own)| a.0 == b.0 && a.1.title == b.1.title;
    let lacks = |all: &[(u8, Own)], own: &(u8, Own)| !all.iter().any(|other| same(other, own));
    let moved = |own: &&(u8, Own)| before.iter().any(|was| same(was, own) && was.1.key != own.1.key);
    let said = |what: &str, all: Vec<&(u8, Own)>| {
        let titles: Vec<String> = all.iter().take(3).map(|(_, own)| format!("“{}”", own.title)).collect();
        let more = if all.len() > 3 { format!(" and {} more", all.len() - 3) } else { String::new() };
        (!all.is_empty()).then(|| format!("{what} {}{more}", titles.join(", ")))
    };
    let all = [
        said("added", now.iter().filter(|own| lacks(before, own)).collect()),
        said("removed", before.iter().filter(|own| lacks(now, own)).collect()),
        said("key changed for", now.iter().filter(moved).collect()),
    ];
    let all: Vec<String> = all.into_iter().flatten().collect();
    if all.is_empty() { "nothing added or removed, changed inside".into() } else { all.join("; ") }
}

/// e.g. "1 command", or "2 commands, 1 section, 1 status bar item".
pub fn counted(all: &Registered) -> String {
    let some = |n: usize, what: &str| match what {
        "list of tags" if n != 1 => format!("{n} lists of tags"),
        _ => format!("{n} {what}{}", if n == 1 { "" } else { "s" }),
    };
    let commands = some(all.commands.len(), "command");
    let (items, tags, layers) = (all.statuses.len(), all.tags.len(), all.layers.len());
    let more = [
        (all.sections.len(), "section"),
        (items, "status bar item"),
        (tags, "list of tags"),
        (layers, "city layer"),
        (all.services.len(), "service"),
    ];
    let more = more.into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!(", {}", some(n, what)));
    commands + &more.collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Row;

    fn notices(effects: &[Effect]) -> Vec<&str> {
        let mut said = Vec::new();
        for effect in effects {
            if let Effect::Notice { text }
            | Effect::Told { text }
            | Effect::ConfigTsKeyTaken { text }
            | Effect::ConfigTsFailed { text, .. } = effect
            {
                said.push(text.as_str());
            }
        }
        said
    }

    fn step(m: &mut Model, step: Step) -> Vec<Effect> {
        let origin =
            if matches!(step, Step::Toggle | Step::ThisVersion | Step::Undo) { Origin::User } else { Origin::System };
        m.update(Action::ConfigTs(step).sent_by(origin))
    }

    fn read(m: &mut Model, file: Option<&str>, on: Option<&str>) -> Vec<Effect> {
        step(
            m,
            Step::Read {
                file: file.map(Into::into),
                on: on.map(Into::into),
                reloads: false,
                saved: true,
                items: Default::default(),
            },
        )
    }

    /// As `read`, where the user chose reload on save.
    fn saved(m: &mut Model, file: Option<&str>, on: &str) -> Vec<Effect> {
        step(
            m,
            Step::Read {
                file: file.map(Into::into),
                on: Some(on.into()),
                reloads: true,
                saved: false,
                items: Default::default(),
            },
        )
    }

    fn tried(m: &mut Model, hash: &str, said: Result<&[&str], &str>) -> Vec<Effect> {
        let said =
            said.map(|all| all.iter().map(|one| own(one, None)).collect::<Vec<_>>().into()).map_err(String::from);
        step(m, Step::Tried { hash: hash.into(), said, taken: vec![] })
    }

    fn tries(hash: &str) -> Effect {
        Effect::ConfigTsTry { hash: hash.into() }
    }

    #[test]
    fn a_section_and_a_command_of_one_title_are_two() {
        let section =
            OwnSection { title: "A".into(), icon: own_sections::Icon::Book, empty: String::new(), actions: vec![] };
        let commands = vec![Own { title: "A".into(), key: Some("cmd-ctrl-y".into()) }];
        let both = Registered { commands: commands.clone(), sections: vec![section], ..Registered::default() };
        assert_eq!(changes(&both, &both), "nothing added or removed, changed inside");
        assert_eq!(changes(&both, &commands.into()), "removed “A”");
    }

    fn card(m: &Model) -> Option<String> {
        m.config_ts_reloaded().map(|(card, _)| card.text)
    }

    fn ran(m: &mut Model, hash: &str, said: Result<&[&str], &str>) -> Vec<Effect> {
        let said =
            said.map(|all| all.iter().map(|one| own(one, None)).collect::<Vec<_>>().into()).map_err(String::from);
        step(m, Step::Ran { hash: hash.into(), said, taken: vec![] })
    }

    fn own(title: &str, key: Option<&str>) -> Own {
        Own { title: title.into(), key: key.map(Into::into) }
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
        assert!(
            on.contains(&Effect::ConfigTsOn { hash: "a".into(), reloads: true }) && !on.contains(&Effect::Quit),
            "{on:?}"
        );
        // The shell kept its text: it runs, and says what it has.
        assert_eq!(read(&mut m, Some("a"), Some("a")), [run("a")]);
        assert_eq!(notices(&ran(&mut m, "a", Ok(&["Toggle\nDock"]))), ["config.ts is on: 1 command"]);
        assert_eq!((m.config_ts_status(), m.config_ts_commands()), (Status::On, &[own("Toggle Dock", None)][..]));
        assert_eq!(read(&mut m, Some("a"), Some("a")), [], "once");
        assert!(step(&mut m, Step::Toggle).contains(&Effect::ConfigTsOff));
        assert_eq!((m.config_ts_status(), m.config_ts_commands()), (Status::Off, &[][..]));
    }

    #[test]
    fn the_other_yes_is_to_this_version_alone_and_the_users() {
        let mut m = Model::default();
        read(&mut m, Some("a"), None);
        assert_eq!(step(&mut m, Step::ThisVersion), [], "nothing asked");
        step(&mut m, Step::Toggle);
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.update(Action::ConfigTs(Step::ThisVersion).sent_by(origin)), []);
        }
        assert!(m.confirm.is_some());
        let on = step(&mut m, Step::ThisVersion);
        assert!(on.contains(&Effect::ConfigTsOn { hash: "a".into(), reloads: false }) && m.confirm.is_none(), "{on:?}");
    }

    #[test]
    fn a_save_is_run_and_kept_and_said_with_an_undo() {
        let mut m = Model::default();
        // Saved while Taloplex was off: tried once the text on has said what it had.
        assert_eq!(saved(&mut m, Some("b"), "a"), [run("a")]);
        assert_eq!(ran(&mut m, "a", Ok(&["One", "Two"])), [tries("b")]);
        assert_eq!(saved(&mut m, Some("b"), "a"), [], "once");
        assert_eq!((m.config_ts_commands().len(), m.config_ts_reloads()), (2, (true, false)), "until it is run");
        let kept = Effect::ConfigTsReloaded { before: Some("a".into()) };
        assert_eq!(tried(&mut m, "b", Ok(&["Two", "Three"])), [kept]);
        assert_eq!(m.config_ts_commands(), [own("Two", None), own("Three", None)]);
        assert_eq!((saved(&mut m, Some("b"), "b"), m.config_ts_reloads()), (vec![], (true, true)));
        assert_eq!(card(&m).as_deref(), Some("config.ts reloaded: added “Three”; removed “One”"));
        // Saved again while the card is there: one card, and one way back.
        assert_eq!(saved(&mut m, Some("c"), "b"), [tries("c")]);
        let kept = Effect::ConfigTsReloaded { before: Some("a".into()) };
        assert_eq!(tried(&mut m, "c", Ok(&["One", "Two"])), [kept]);
        assert_eq!(card(&m).as_deref(), Some("config.ts reloaded: nothing added or removed, changed inside"));
        assert_eq!(m.update(Action::ConfigTs(Step::Undo).sent_by(Origin::Socket)), [], "a client's");
        // Said and done only once the file is back: one that cannot be written keeps its Undo.
        assert_eq!(saved(&mut m, Some("d"), "c"), [tries("d")]);
        assert_eq!(step(&mut m, Step::Undo), [Effect::ConfigTsUndo]);
        assert_eq!(tried(&mut m, "d", Ok(&["Four"])), [], "one that ran meanwhile");
        assert!(card(&m).is_some() && m.config_ts_commands().len() == 2);
        assert_eq!((saved(&mut m, Some("a"), "a"), card(&m)), (vec![run("a")], None));
        assert_eq!(ran(&mut m, "a", Ok(&["One", "Two"])), []);
        assert_eq!(step(&mut m, Step::Undo), [], "once");
    }

    #[test]
    fn the_card_gone_the_next_save_goes_back_to_the_last() {
        let mut m = Model::default();
        saved(&mut m, Some("a"), "a");
        ran(&mut m, "a", Ok(&["One"]));
        saved(&mut m, Some("b"), "a");
        tried(&mut m, "b", Ok(&["One", "Two"]));
        let text = card(&m).unwrap();
        m.update(Action::NoticeDismiss { notice: Kind::ConfigTsReloaded, text }.sent_by(Origin::System));
        assert_eq!(card(&m), None);
        saved(&mut m, Some("c"), "b");
        let kept = Effect::ConfigTsReloaded { before: Some("b".into()) };
        assert_eq!(tried(&mut m, "c", Ok(&["One"])), [kept]);
        assert_eq!(card(&m).as_deref(), Some("config.ts reloaded: removed “Two”"));
    }

    #[test]
    fn a_save_that_fails_leaves_the_version_before_on() {
        let mut m = Model::default();
        saved(&mut m, Some("a"), "a");
        ran(&mut m, "a", Ok(&["One"]));
        saved(&mut m, Some("b"), "a");
        let failed = tried(&mut m, "b", Err("line 1: no"));
        assert_eq!(notices(&failed), ["config.ts not reloaded, the last version still runs: line 1: no"]);
        assert_eq!((m.config_ts_status(), m.config_ts_commands().len(), card(&m)), (Status::On, 1, None));
        assert_eq!(saved(&mut m, Some("b"), "a"), [], "not tried again by itself");
        let again = Step::Read {
            file: Some("b".into()),
            on: Some("a".into()),
            reloads: true,
            saved: true,
            items: Default::default(),
        };
        assert_eq!(step(&mut m, again), [tries("b")], "but by a save: what it imports may be right now");
        // Late, of a text saved over since.
        assert_eq!(saved(&mut m, Some("c"), "a"), [tries("c")]);
        assert_eq!(tried(&mut m, "b", Ok(&["Bad"])), []);
        // Kept nowhere (a full disk): the text on is run again, that one is not.
        tried(&mut m, "c", Ok(&["Two"]));
        assert_eq!(saved(&mut m, Some("c"), "a"), [run("a")]);
        assert_eq!((ran(&mut m, "a", Ok(&["One"])), card(&m)), (vec![], None));
    }

    #[test]
    fn a_file_that_failed_as_it_was_turned_on_is_on_once_saved_right() {
        let mut m = Model::default();
        saved(&mut m, Some("a"), "a");
        ran(&mut m, "a", Err("no"));
        assert_eq!(saved(&mut m, Some("b"), "a"), [tries("b")]);
        assert_eq!(notices(&tried(&mut m, "b", Ok(&["One"]))), ["config.ts is on: 1 command"]);
        assert_eq!((m.config_ts_status(), card(&m)), (Status::On, None));
    }

    #[test]
    fn off_or_a_file_that_went_ends_reloading() {
        let mut m = Model::default();
        saved(&mut m, Some("a"), "a");
        ran(&mut m, "a", Ok(&["One"]));
        saved(&mut m, Some("b"), "a");
        assert!(step(&mut m, Step::Toggle).contains(&Effect::ConfigTsOff));
        assert_eq!((tried(&mut m, "b", Ok(&["Two"])), m.config_ts_status()), (vec![], Status::Off));
        let mut m = Model::default();
        saved(&mut m, Some("a"), "a");
        ran(&mut m, "a", Ok(&["One"]));
        assert!(saved(&mut m, None, "a").contains(&Effect::ConfigTsOff));
        assert_eq!(m.config_ts_status(), Status::Changed);
    }

    #[test]
    fn what_changed_is_named_briefly() {
        let all: Vec<Own> = ["A", "B", "C", "D", "E"].map(|title| own(title, None)).into();
        assert_eq!(changes(&Registered::default(), &all.clone().into()), "added “A”, “B”, “C” and 2 more");
        assert_eq!(
            changes(&all[..1].to_vec().into(), &vec![own("A", Some("cmd-ctrl-y"))].into()),
            "key changed for “A”"
        );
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
        assert_eq!(m.config_ts_commands(), &[]);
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
        let built_in = Step::BuiltIn { said: Ok(vec![own("Toggle Dock", None)].into()) };
        assert!(m.update(Action::ConfigTs(built_in.clone()).sent_by(Origin::Socket)).is_empty());
        assert_eq!(m.config_ts_built_in().count(), 0, "a client's");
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
        assert_eq!(m.config_ts_built_in().count(), 0);
    }

    #[test]
    fn a_key_is_command_control_and_a_letter() {
        assert!(own_key("cmd-ctrl-d") && own_key("cmd-ctrl-shift-d"));
        for no in [
            "",
            "d",
            "cmd-d",
            "ctrl-d",
            "cmd-ctrl",
            "cmd-ctrl-",
            "cmd-ctrl-1",
            "cmd-ctrl-D",
            "cmd-ctrl-é",
            "ctrl-cmd-d",
        ] {
            assert!(!own_key(no), "{no}");
        }
    }

    #[test]
    fn a_key_runs_its_command_for_the_user_alone_and_theirs_wins() {
        let mut m = Model::default();
        step(
            &mut m,
            Step::BuiltIn {
                said: Ok(vec![own("Toggle Dock", Some("cmd-ctrl-d")), own("Ours", Some("cmd-ctrl-y"))].into()),
            },
        );
        let bound = |m: &Model| -> Vec<String> {
            m.config_ts_keys().iter().map(|(key, title, built_in)| format!("{key} {title} {built_in}")).collect()
        };
        assert_eq!(bound(&m), ["cmd-ctrl-d Toggle Dock true", "cmd-ctrl-y Ours true"]);
        let press = |m: &mut Model, title: &str, built_in, origin| {
            m.update(Action::ConfigTs(Step::Key { title: title.into(), built_in }).sent_by(origin))
        };
        let call =
            |hash: Option<&str>, title: &str| Effect::ConfigTsCall { hash: hash.map(Into::into), title: title.into() };
        for origin in [Origin::Socket, Origin::System] {
            assert!(!press(&mut m, "Ours", true, origin).contains(&call(None, "Ours")), "{origin:?}");
        }
        assert_eq!(press(&mut m, "Ours", true, Origin::User), [call(None, "Ours")]);
        // Theirs: one of a built-in's title, one with a built-in's key, one with Taloplex's own, one that is no key.
        read(&mut m, Some("a"), Some("a"));
        let said = Ok(vec![
            own("Toggle Dock", None),
            own("Mine", Some("cmd-ctrl-y")),
            own("Lost", Some("cmd-ctrl-t")),
            own("Bad", Some("nope")),
        ]
        .into());
        let taken = vec![("cmd-ctrl-t".into(), "⌘⌃T is Taloplex's Transcribe".into())];
        let told = step(&mut m, Step::Ran { hash: "a".into(), said, taken });
        assert_eq!(notices(&told), ["A command has no key: ⌘⌃T is Taloplex's Transcribe"]);
        assert_eq!((bound(&m), m.config_ts_commands().len()), (vec!["cmd-ctrl-y Mine false".to_string()], 4));
        assert_eq!(press(&mut m, "Mine", false, Origin::User), [call(Some("a"), "Mine")]);
        // Off since: nothing of it runs, and ours have their keys again.
        read(&mut m, Some("b"), Some("a"));
        assert_eq!(bound(&m), ["cmd-ctrl-d Toggle Dock true", "cmd-ctrl-y Ours true"]);
        assert_eq!(notices(&press(&mut m, "Mine", false, Origin::User)).len(), 1);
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
        assert_eq!((ask(&of("runners")), ask(&of("skills"))), (Ok(Ask::Runners), Ok(Ask::Skills)));
        assert_eq!(ask(&of("tasks")), Ok(Ask::Tasks));
        assert_eq!(
            ["repos", "agents", "cards"].map(|op| ask(&of(op))),
            [Ok(Ask::Repos), Ok(Ask::Agents), Ok(Ask::Cards)]
        );
        assert_eq!(
            ["machines", "routines", "prs"].map(|op| ask(&of(op))),
            [Ok(Ask::Machines), Ok(Ask::Routines(Vec::new())), Ok(Ask::Prs)]
        );
        assert_eq!(ask(&of("get")), Ok(Ask::Store(Call::Get { key: "k".into() })));
        assert_eq!(ask(&of("set")), Ok(Ask::Store(Call::Set { key: "k".into(), value: "1".into() })));
        assert_eq!(ask(&of("projects")), Ok(Ask::Projects));
        let notes = ask(r#"{"op":"setting","key":"notes_dir"}"#);
        assert_eq!(notes, Ok(Ask::Setting(Setting::NotesDir)));
        assert_eq!(ask(&of("conversation")), Ok(Ask::Conversation(1)));
        use crate::model::follow::Whose;
        let follow = |tasks: &str| ask(&format!(r#"{{"op":"follow","n":2{tasks}}}"#));
        assert_eq!(follow(""), Ok(Ask::Follow(2, Some(Whose::None))));
        assert_eq!(follow(r#","tasks":"open""#), Ok(Ask::Follow(2, Some(Whose::Open))));
        assert_eq!(follow(r#","tasks":[3,4]"#), Ok(Ask::Follow(2, Some(Whose::Tasks(vec![3, 4])))));
        assert_eq!(ask(r#"{"op":"unfollow","n":2}"#), Ok(Ask::Follow(2, None)));
        for not in [r#","tasks":"all""#, r#","tasks":[-1]"#, r#","tasks":{}"#] {
            assert_eq!(follow(not), Err(Refused::BadInput), "{not}");
        }
        for not in [r#"{"op":"conversation","id":"1"}"#, r#"{"op":"conversation","id":-1}"#] {
            assert_eq!(ask(not), Err(Refused::BadInput), "{not}");
        }
        for not in [of("setting"), of("ready"), of("broke"), "no".into(), r#"{"op":"get","key":""}"#.into()] {
            assert_eq!(ask(&not), Err(Refused::BadInput), "{not}");
        }
        for not in ["windows", "tasks", "repos", "agents", "cards", "machines", "routines", "prs", "conversation"] {
            assert_eq!(crate::applets::ask(&of(not)).unwrap().call, Err(Refused::BadInput), "{not}");
        }
    }

    #[test]
    fn only_the_user_turns_it_on_and_only_the_shell_says_what_it_holds() {
        let mut m = Model::default();
        for origin in [Origin::Socket, Origin::System] {
            assert!(m.update(Action::ConfigTs(Step::Toggle).sent_by(origin)).is_empty());
        }
        let read = Step::Read {
            file: Some("a".into()),
            on: Some("a".into()),
            reloads: false,
            saved: false,
            items: Default::default(),
        };
        assert!(m.update(Action::ConfigTs(read).sent_by(Origin::Socket)).is_empty());
        assert_eq!(m.config_ts_status(), Status::Off);
        // No client answers the question.
        step(
            &mut m,
            Step::Read { file: Some("a".into()), on: None, reloads: false, saved: false, items: Default::default() },
        );
        step(&mut m, Step::Toggle);
        m.update(Action::QuitConfirm.sent_by(Origin::Socket));
        assert_eq!(m.config_ts_status(), Status::Off);
    }
}
