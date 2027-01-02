//! The user's `config.ts` (`config_ts`), read and run: `<home>/config.ts`, and the text of it they turned on, kept in
//! `<home>/config-on/config.ts`. What runs is that text, never the file as it is now; where they chose reload on save
//! (`config-on/reload` is there), a save is run once and then is that text. It runs in bun, once, in a
//! folder of its own that goes after; `ottospace config check` runs the file itself, asked by hand.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gpui::{Context, KeyBinding, Keystroke, Window};
use ottospace_core::agents;
use ottospace_core::applets::{API, Refused};
use ottospace_core::commands::ALL;
use ottospace_core::features::Feature;
use ottospace_core::model::config_ts::{Ask, Own, Registered, Setting, Status, Step, ask, counted};
use ottospace_core::model::desktop::Listed;
use ottospace_core::model::own_layers::Pin;
use ottospace_core::model::own_sections::Row;
use ottospace_core::model::own_service;
use ottospace_core::model::own_status::{self, Allowed, Item, Looks, OwnStatus};
use ottospace_core::model::own_tags::{Kept, Mark, Tag, tags_title};
use ottospace_core::model::tag_context::{Context as TagContext, context_title};
use ottospace_core::model::what_runs;
use ottospace_core::projects::{Listed as Named, READ_EVERY_MS};
use ottospace_core::{Action, Effect, Origin, skills};
use ottospace_routines::hash;
use ottospace_routines::skills::Globals;
use serde::Deserialize;

use crate::config::Stamp;
use crate::follows;
use crate::live::{Live, Said as LiveSaid};
use crate::service::{Over, Service};
use crate::{Workspace, applets, child, commands, config};
use ottospace_core::live::OURS;

mod boxed;
mod checkout;
mod repos;

use checkout::Checkout;

const FILE: &str = "config.ts";
/// `sh` moves a run's pipe, which comes as its stdin, to 3: what reads stdin still finds none.
const PIPED: &str = "exec 3<&0 </dev/null && exec \"$@\"";
/// Beside the text turned on: each save is reloaded; and what the last Undo took back.
const RELOAD: &str = "reload";
const UNDONE: &str = "undone.ts";
/// And the ids of the status items and lists of tags that may run by themselves, as JSON; `{"all":"<hash>"}`: those of the text of that hash, just turned on.
const ITEMS: &str = "items.json";
/// And what its lists of tags last gave, as JSON: `{"hash":"<text>","lists":[["<title>","#",[…]]]}`.
const TAGS: &str = "tags.json";
const HOST: &str = include_str!("../assets/config-ts/host.ts");
const SERVICE: &str = include_str!("../assets/config-ts/service.ts");
const LIVE: [(&str, &str); 2] = [
    ("live.ts", include_str!("../assets/config-ts/live.ts")),
    ("live-thread.ts", include_str!("../assets/config-ts/live-thread.ts")),
];
const TALOPLEX: &str = include_str!("../assets/config-ts/taloplex.ts");
/// The commands that come with Taloplex: its own code, so nobody turns it on.
pub(crate) const BUILT_INS: &str = include_str!("../assets/config-ts/config.builtins.ts");
/// Its Projects, which it imports.
const PROJECTS: (&str, &str) = ("projects.builtins.ts", include_str!("../assets/config-ts/projects.builtins.ts"));
/// The most read of what a run prints.
const MAX_SAID: u64 = 1 << 20;
/// The most a run says: 3,000 rows of a section are well under it.
const MAX_ANSWER: u64 = 16 << 20;
const TIMEOUT: Duration = Duration::from_secs(5);
/// The most a status item or a list of tags may take: it asks the network.
const ITEM_TIMEOUT: Duration = Duration::from_secs(15);
/// The most a start waits for what its tags say; `contextOf` in `taloplex.ts` gives each a little less.
const CONTEXT_TIMEOUT: Duration = Duration::from_secs(5);
/// Beside `host.ts`: what it is asked about, no argument, which any program may read.
const ASKED: &str = "asked.json";
/// The most a command may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The most a run waits for the main loop to read the model: under `TIMEOUT`, so a section says what failed.
const MODEL_TIMEOUT: Duration = Duration::from_secs(3);
const NO_BUN: &str = "this build of Taloplex carries no bun, and none is installed (https://bun.sh)";

type Stamps = (Option<Stamp>, Option<Stamp>);
/// What a run said, and the text of a save that ran.
type Heard = (Step, String);
/// A run's question for the model, and where its answer, as JSON, goes.
/// None after `Instant`: the run may have given up by then.
type Asked = (Ask, Sender<Result<String, Refused>>, Instant);

pub(crate) struct ConfigTs {
    /// The file and the text turned on at the last look, and as last read into the core.
    looked: Stamps,
    pub(crate) read: Option<Stamps>,
    /// The file's stamp as last read: `read` is forgotten to look again, and that is no save.
    file_read: Option<Option<Stamp>>,
    /// When Taloplex's own file is run: once, and again a while after a run that failed. None: it runs, or has.
    built_in_due: Option<u64>,
    built_in_failed: bool,
    ran: (Sender<Heard>, Receiver<Heard>),
    /// What runs ask of the model: answered on the main loop (`answer_config_ts`).
    asked: (Sender<Asked>, Receiver<Asked>),
    /// The runs that go on, to end with ottospace.
    runs: Vec<JoinHandle<()>>,
    quits: Arc<AtomicBool>,
    /// The windows in a pane now, for what a command asks as it runs.
    pub(crate) hosted: Arc<Mutex<Vec<u32>>>,
    /// The keys bound now (`Model::config_ts_keys`).
    keys: Vec<(String, String, bool)>,
    /// What failed, by command (none: the file), until dismissed or run again.
    pub(crate) failed: Vec<(Option<String>, String)>,
    /// The text an Undo puts back, and its hash.
    before: Option<(String, String)>,
    /// When status items may run, and when the next is due while the bar is on show.
    pub(crate) looks: Looks,
    pub(crate) items_at: Option<u64>,
    /// When the next list of tags is due while names show.
    pub(crate) tags_at: Option<u64>,
    /// The list that is read now.
    tags_read: Option<String>,
    /// What each start waits for, until when, and the lists asked.
    contexts: Vec<(u64, std::time::Instant, Vec<String>)>,
    /// The repositories' own files, of those whose city is on show.
    repos: repos::Looks,
    /// The services that run, and what they ask with: as all is at each question, as they stay up.
    services: Vec<Service>,
    /// Those told to end that may not have yet: the next starts once they have.
    ending: Vec<Over>,
    pub(crate) follows: follows::Follows,
    fresh: (Sender<(Ask, Sender<Answers>)>, Receiver<(Ask, Sender<Answers>)>),
    /// What stays up for the live items, once there is one.
    pub(crate) live: Option<Live>,
    /// What the save now heard of was: what is kept is what ran, not the file as it is by then.
    saved: String,
}

/// What a run is for.
enum For {
    /// What the text turned on, of this hash, registers; `Saved`: the file as saved since.
    On(String),
    Saved(String),
    BuiltIns,
    /// A command, by title: of the text of this hash, or none, of `BUILT_INS`.
    Call(Option<String>, String),
    /// The rows of a section, by title, as asked by this number, with what is unfolded in it: of a text as `Call`'s.
    Rows(Option<String>, String, u64, Vec<String>),
    /// A press on a row of a section, by title: what its `run` runs, as JSON (`ASKED`), and the workspace's folder then.
    Press(Option<String>, String, String, Option<String>),
    /// A status item, by id: of the text of this hash.
    Item(String, String),
    /// A list of tags, by title: of the text of this hash.
    Tags(String, String),
    /// What lists say of tags, for the start of this number: of the text of this hash.
    Context(String, u64, Vec<(String, Tag)>),
    /// The pins, or heat, of a city layer, by title, likewise, for the checkout at this folder, its button
    /// of this name run before.
    Pins(Option<String>, String, u64, String, Option<String>),
}

impl Default for ConfigTs {
    fn default() -> Self {
        Self {
            looked: Default::default(),
            read: None,
            file_read: None,
            built_in_due: Some(0),
            built_in_failed: false,
            ran: channel(),
            asked: channel(),
            runs: Vec::new(),
            quits: Default::default(),
            hosted: Default::default(),
            keys: Vec::new(),
            failed: Vec::new(),
            before: None,
            looks: Default::default(),
            items_at: None,
            tags_at: None,
            tags_read: None,
            contexts: Vec::new(),
            repos: Default::default(),
            services: Vec::new(),
            ending: Vec::new(),
            follows: Default::default(),
            fresh: channel(),
            live: None,
            saved: Default::default(),
        }
    }
}

impl ConfigTs {
    /// What failed, one line of all: none hides another.
    pub(crate) fn failure(&self) -> Option<String> {
        let all: Vec<&str> = self.failed.iter().map(|(_, text)| text.as_str()).collect();
        (!all.is_empty()).then(|| all.join(" · "))
    }

    /// Tells each service to end, without a wait.
    fn end_services(&mut self) {
        self.ending.extend(self.services.drain(..).map(Service::end));
    }

    /// Ends each run with all it started, and its folder.
    pub(crate) fn quit(&mut self) {
        self.quits.store(true, Relaxed);
        self.live = None;
        self.end_services();
        // A moment, for their folders: none waits for this loop, and what closes with Taloplex ends them too.
        let until = Instant::now() + Duration::from_secs(1);
        while !self.ending.iter().all(|over| over.load(Relaxed)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.runs.drain(..).for_each(|run| drop(run.join()));
    }
}

/// The folder of the text turned on.
fn on_dir(home: &Path) -> PathBuf {
    home.join("config-on")
}

/// The stamp of the file: one that cannot be read (too large, a folder) has its own, so it is not one that went.
fn file_stamp(home: &Path) -> Option<Stamp> {
    let file = home.join(FILE);
    config::stamp(&file).or_else(|| file.exists().then_some((std::time::UNIX_EPOCH, 0)))
}

/// The text of `config.ts` in `dir`, if it is a small plain file.
fn text(dir: &Path) -> Option<String> {
    config::stamp(&dir.join(FILE))?;
    std::fs::read_to_string(dir.join(FILE)).ok()
}

/// The text of `config.ts` in `dir`, if it is that of `asked`.
fn text_of(dir: &Path, asked: &str) -> Option<String> {
    text(dir).filter(|text| hash(text) == asked)
}

/// Whether the user's file still is that of `asked`, or one saved since that is to be reloaded.
fn still(home: &Path, asked: &str) -> bool {
    text_of(home, asked).is_some() || on_dir(home).join(RELOAD).is_file() && home.join(FILE).exists()
}

/// Keeps the file's text as the one turned on, if it still is that of `asked`, and whether each save after it is.
fn turn_on(home: &Path, asked: &str, reloads: bool) -> Result<(), String> {
    let text = text_of(home, asked).ok_or("config.ts changed meanwhile: turn it on again")?;
    let dir = on_dir(home);
    // The mark goes before the text comes, and comes after it: a crash between the two leaves the lesser yes.
    let kept = config::removed(std::fs::remove_file(dir.join(RELOAD)))
        .and_then(|()| config::removed(std::fs::remove_file(dir.join(ITEMS))))
        .and_then(|()| config::write_private(&dir, FILE, text.as_bytes()))
        // The question said that its status items run by themselves.
        .and_then(|()| config::write_private(&dir, ITEMS, serde_json::json!({ "all": asked }).to_string().as_bytes()))
        .and_then(|()| if reloads { config::write_private(&dir, RELOAD, b"") } else { Ok(()) });
    kept.map_err(|err| format!("config.ts is not on: {err}"))
}

fn turn_off(home: &Path) -> Result<(), String> {
    let gone = |name: &str| config::removed(std::fs::remove_file(on_dir(home).join(name)));
    // All, whichever fails.
    gone(RELOAD)
        .and(gone(ITEMS))
        .and(gone(TAGS))
        .and(gone(FILE))
        .map_err(|err| format!("config.ts could not be turned off: {err}"))
}

/// The status items and lists of tags that may run by themselves: none, where the yes is from before there were any.
fn items_let(home: &Path) -> Allowed {
    let kept = std::fs::read_to_string(on_dir(home).join(ITEMS)).unwrap_or_default();
    let on = || text(&on_dir(home)).map(|text| hash(&text));
    match serde_json::from_str(&kept) {
        // To that text alone: one kept since by a reload is another.
        Ok(serde_json::Value::Object(all)) if all.get("all").and_then(|of| of.as_str()) == on().as_deref() => {
            Allowed::All
        }
        Ok(ids) => Allowed::These(serde_json::from_value(ids).unwrap_or_default()),
        Err(_) => Allowed::default(),
    }
}

/// What the lists of tags of the text on last gave, as kept, with that text's hash.
#[derive(Deserialize)]
struct KeptTags {
    hash: String,
    lists: Vec<Kept>,
}

fn kept_tags(home: &Path) -> Option<KeptTags> {
    serde_json::from_str(&std::fs::read_to_string(on_dir(home).join(TAGS)).ok()?).ok()
}

/// Keeps `text`, a save that ran, as the text on.
fn keep(home: &Path, text: &str) -> Result<(), String> {
    config::write_private(&on_dir(home), FILE, text.as_bytes()).map_err(|err| format!("config.ts not reloaded: {err}"))
}

/// Puts `before` back as the file and as the text on. What the file was is kept aside first: it may be an agent's hour.
fn undo(home: &Path, before: &str) -> Result<(), String> {
    let undone = || {
        let (file, dir, name) = config::linked_file(home.join(FILE))?;
        // A pipe's read would hang.
        if file.exists() && !file.is_file() {
            return Err("it is not a file".into());
        }
        let aside = match std::fs::read(&file) {
            Ok(now) => config::write_private(&on_dir(home), UNDONE, &now),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        };
        aside
            .and_then(|()| config::write_private(&dir, &name, before.as_bytes()))
            .and_then(|()| config::write_private(&on_dir(home), FILE, before.as_bytes()))
            .map_err(|err| err.to_string())
    };
    undone().map_err(|err: String| format!("config.ts could not be put back: {err}"))
}

/// Puts `taloplex.ts` where an editor looks for what `config.ts` imports, the types it shares with apps, and the
/// built-in commands, to read and copy from. Nothing runs them.
fn put_types(home: &Path) {
    let dir = home.join("node_modules/taloplex");
    for (name, text) in [("index.ts", TALOPLEX), ("api.ts", API), ("config.builtins.ts", BUILT_INS), PROJECTS] {
        if std::fs::read_to_string(dir.join(name)).ok().as_deref() != Some(text) {
            let _ = config::write_private(&dir, name, text.as_bytes());
        }
    }
}

/// The app's own bun (`scripts/web-bundle`); a bare cargo build, which has none, uses the user's. A test run:
/// `OTTOSPACE_BUN`, else the app's, never the user's.
pub(crate) fn bun() -> Result<PathBuf, String> {
    let test = std::env::var_os("OTTOSPACE_E2E").is_some();
    if let Some(bun) = std::env::var_os("OTTOSPACE_BUN").filter(|_| test) {
        return Some(PathBuf::from(bun)).filter(|bun| bun.is_absolute() && bun.is_file()).ok_or(NO_BUN.into());
    }
    let exe = std::env::current_exe().and_then(|exe| exe.canonicalize()).ok();
    // `ottospace.app/Contents/MacOS/ottospace`: beside `MacOS`.
    let ours = exe.and_then(|exe| Some(exe.ancestors().nth(2)?.join("Helpers/bun"))).filter(|bun| bun.is_file());
    let theirs = || child::installed("bun", &[Path::new(&config::user_home()).join(".bun/bin")]).filter(|_| !test);
    ours.or_else(theirs).ok_or(NO_BUN.into())
}

/// A folder of one run's, gone on drop.
pub(crate) struct RunDir(PathBuf);

impl RunDir {
    fn new(text: &str) -> std::io::Result<Self> {
        let dir = Self::of(&[("host.ts", HOST)])?;
        dir.write("", text)?;
        Ok(dir)
    }

    /// A service's, of the file's `text`.
    pub(crate) fn service(text: &str) -> std::io::Result<Self> {
        let dir = Self::of(&[("service.ts", SERVICE)])?;
        dir.write("", text)?;
        Ok(dir)
    }

    /// The live process's: a file's text comes as its thread starts (`put`).
    pub(crate) fn live() -> std::io::Result<Self> {
        Self::of(&LIVE)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn put(&self, folder: &str, text: &str) -> Result<(), String> {
        self.write(folder, text).map_err(|err| format!("it could not be written to run: {err}"))
    }

    /// A file, and for ours the one it imports.
    fn write(&self, folder: &str, text: &str) -> std::io::Result<()> {
        let dir = self.0.join(folder);
        config::write_private(&dir, FILE, text.as_bytes())?;
        if text == BUILT_INS {
            config::write_private(&dir, PROJECTS.0, PROJECTS.1.as_bytes())?;
        }
        Ok(())
    }

    fn of(files: &[(&str, &str)]) -> std::io::Result<Self> {
        static RUNS: AtomicU32 = AtomicU32::new(0);
        let name = format!("ottospace-config-{}-{}", std::process::id(), RUNS.fetch_add(1, Relaxed));
        // Its real path, as bun's errors say it.
        let dir = Self(std::env::temp_dir().canonicalize()?.join(name));
        for (name, text) in files {
            config::write_private(&dir.0, name, text.as_bytes())?;
        }
        config::write_private(&dir.0.join("node_modules/taloplex"), "index.ts", TALOPLEX.as_bytes())?;
        Ok(dir)
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What `host.ts` says, in `said.json` beside it: what the file prints is no answer.
#[derive(Deserialize)]
#[serde(untagged)]
enum Said {
    Registered(Registered),
    Rows {
        rows: Vec<Row>,
    },
    Tags {
        tagged: Vec<Tag>,
    },
    Contexts {
        contexts: Vec<TagContext>,
    },
    Pins {
        pins: Vec<Pin>,
    },
    Pressed {
        pressed: bool,
    },
    Error {
        error: String,
        line: Option<u32>,
    },
    /// Last: it has no field it must have.
    Item {
        item: Option<Item>,
    },
}

/// A command run by its key: one of `config.ts`, or of `config.builtins.ts`.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = ottospace, no_json)]
pub(crate) struct OwnCommand {
    pub(crate) title: String,
    pub(crate) built_in: bool,
}

/// The keys of `commands` that are Taloplex's own or macOS's, each with why.
fn taken(commands: &[Own]) -> Vec<(String, String)> {
    let ours = crate::keymap();
    let why = |own: &Own| {
        let key = own.key.clone()?;
        let stroke = Keystroke::parse(&key).ok()?;
        let whose = match key.as_str() {
            // macOS takes these before any app hears them.
            "cmd-ctrl-d" => "macOS's Look Up".into(),
            "cmd-ctrl-q" => "macOS's Lock Screen".into(),
            crate::BUG_KEY => "Taloplex's bug report".into(),
            _ => {
                let of = ours.iter().find(|b| matches!(b.keystrokes(), [one] if *one.inner() == stroke))?;
                let named = |c: &&ottospace_core::commands::Command| commands::action(**c).name() == of.action().name();
                format!("Taloplex's {}", ALL.iter().find(named).map_or("own", |command| command.name()))
            }
        };
        let why = format!("{} is {whose}", commands::key_text(&stroke));
        Some((key, why))
    };
    commands.iter().filter_map(why).collect()
}

/// The most asks of each kind a step answers: one that asks without end holds no key.
const ANSWERS: usize = 8;

/// What a command that runs may ask of Taloplex (`store`, `windows`, `projects`… in `taloplex.ts`), and where from.
pub(crate) struct Answers {
    /// The folder of what it keeps.
    pub(crate) data: PathBuf,
    pub(crate) windows: Box<dyn Fn() -> Vec<Listed> + Send>,
    pub(crate) runners: Vec<agents::Listed>,
    /// Where skills are looked for, if anywhere, and the folder of the workspace the command was run in.
    pub(crate) skills: (Option<Globals>, Option<PathBuf>),
    /// Where routines are, if anywhere, and the listed repositories, which can have some too.
    pub(crate) routines: (Option<PathBuf>, Vec<String>),
    /// That folder's repository, by name.
    pub(crate) workspace: Option<String>,
    /// Asks the main loop, which has the model, and waits.
    pub(crate) model: Box<dyn Fn(Ask) -> Result<String, Refused> + Send>,
    /// The checkout a city layer is read for.
    pub(crate) checkout: Option<Checkout>,
    /// The `#` names as the run starts. The flag: they were asked for.
    pub(crate) projects: (Vec<Named>, Arc<AtomicBool>),
    /// The notes folder, and `todo_note` as the settings have it.
    pub(crate) notes: (Option<String>, Option<String>),
    /// The remote's, hidden in what it is told, as live passes are. Read off the main loop: it may be in a file.
    pub(crate) token: Box<dyn Fn() -> String + Send>,
    /// Opens a file in the viewer; none while a section, a status item, a list of tags or its context is read, which nobody pressed.
    pub(crate) open: Option<Box<dyn Fn(String) + Send>>,
    /// Where a service's `follow` asks: the main loop.
    pub(crate) follows: Option<Sender<follows::Asked>>,
}

impl Answers {
    /// A test's: no window and no skill.
    #[cfg(test)]
    pub(crate) fn kept_in(data: PathBuf) -> Self {
        let runners = agents::Models::default().listed();
        Self {
            data,
            windows: Box::new(Vec::new),
            runners,
            skills: (None, None),
            routines: (None, Vec::new()),
            workspace: None,
            model: Box::new(|_| Err(Refused::Unavailable)),
            checkout: None,
            projects: Default::default(),
            notes: (None, None),
            token: Box::new(String::new),
            open: None,
            follows: None,
        }
    }

    /// What a `follow` is told, with no live pass nor the remote's token: read here, off the main loop.
    pub(crate) fn hidden(&self, new: Vec<serde_json::Value>) -> serde_json::Value {
        let mut new = serde_json::Value::Array(new);
        hide(&mut new, &(self.token)());
        new
    }

    /// Whether the main loop was asked.
    pub(crate) fn follow(&self, asked: follows::Asked) -> bool {
        let sent = self.follows.as_ref().is_some_and(|follows| follows.send(asked).is_ok());
        ottospace_mac::wake::post();
        sent
    }

    /// Answers each line of `pipe` until its other end closes. No program but bun has that end, as any has of the
    /// control socket: bun gives what it starts its own stdio alone. `acts`: the user pressed what runs, so it may write.
    fn serve(&self, pipe: UnixStream, acts: bool) {
        for line in BufReader::new(&pipe).lines().map_while(Result::ok) {
            if writeln!(&pipe, "{}", self.answer(ask(&line), acts, &|| false)).is_err() {
                return;
            }
        }
    }

    /// The answer to a line of the pipe. `gone`: who asked may not any more, so nothing is kept.
    pub(crate) fn answer(&self, asked: Result<Ask, Refused>, acts: bool, gone: &dyn Fn() -> bool) -> serde_json::Value {
        static KEEPS: Mutex<()> = Mutex::new(());
        let hidden = |mut said: serde_json::Value| {
            hide(&mut said, &(self.token)());
            Ok(said.to_string())
        };
        let answer = asked.and_then(|ask| match ask {
            Ask::Store(call) => store(&KEEPS, &self.data, call, gone),
            Ask::RepoFiles => self.checkout.as_ref().ok_or(Refused::Unavailable)?.files(),
            Ask::RepoRead(paths) => self.checkout.as_ref().ok_or(Refused::Unavailable)?.read(&paths),
            Ask::Windows => hidden(serde_json::json!((self.windows)())),
            Ask::Runners => hidden(serde_json::json!(self.runners)),
            Ask::Projects => {
                self.projects.1.store(true, Relaxed);
                hidden(serde_json::json!(self.projects.0))
            }
            Ask::Setting(Setting::NotesDir) => hidden(serde_json::json!(self.notes.0)),
            Ask::Setting(Setting::TodoNote) => hidden(serde_json::json!(self.notes.1)),
            Ask::Workspace => {
                let named = self.workspace.as_ref().zip(self.skills.1.as_ref());
                let now = named.map(|(name, folder)| serde_json::json!({ "name": name, "folder": folder }));
                hidden(serde_json::json!(now))
            }
            ask @ (Ask::Tasks
            | Ask::Repos
            | Ask::Agents
            | Ask::Cards
            | Ask::Machines
            | Ask::Prs
            | Ask::Conversation(_)) => (self.model)(ask),
            // Taloplex reads them only while something shows them: read here, where the run waits for it.
            Ask::Routines(_) => match &self.routines {
                (Some(dir), repos) => {
                    (self.model)(Ask::Routines(ottospace_routines::read(dir, repos, crate::now_ms()).0))
                }
                (None, _) => Err(Refused::Unavailable),
            },
            // On the main loop, which knows what is not saved, and saves.
            ask @ Ask::Write { .. } if acts => (self.model)(ask),
            Ask::Write { .. } => Err(Refused::Unavailable),
            // A service's alone, whose pipe it goes by (`service.rs`).
            Ask::Follow(..) => Err(Refused::Unavailable),
            Ask::Open(path) => match &self.open {
                Some(open) => {
                    open(path);
                    Ok("null".into())
                }
                None => Err(Refused::Unavailable),
            },
            Ask::Skills => {
                let (globals, dir) = &self.skills;
                let read = globals.as_ref().map(|globals| ottospace_routines::skills::read(globals, dir.as_deref()));
                hidden(serde_json::json!(skills::listed(read.unwrap_or_default())))
            }
        });
        told(answer)
    }
}

/// Answers a call of `store`, of what is kept in `dir`; `keeps`, as two runs at once keep in one file. `gone`: who asked may not any more.
fn store(
    keeps: &Mutex<()>,
    dir: &Path,
    call: ottospace_core::applets::Call,
    gone: &dyn Fn() -> bool,
) -> Result<String, Refused> {
    let _one = keeps.lock().unwrap_or_else(|held| held.into_inner());
    if gone() {
        return Err(Refused::Unavailable);
    }
    applets::answered(dir, call)
}

/// An answer as `taloplex.ts` reads it.
fn told(answer: Result<String, Refused>) -> serde_json::Value {
    match answer {
        Ok(value) => serde_json::json!({ "value": value }),
        Err(refused) => serde_json::json!({ "code": refused.code() }),
    }
}

/// No live pass nor `token` in any text of `said`: hidden in each, as in its JSON `\\b` may be half an escape.
fn hide(said: &mut serde_json::Value, token: &str) {
    match said {
        serde_json::Value::String(text) => *text = crate::remote::hidden(text, token),
        serde_json::Value::Array(all) => all.iter_mut().for_each(|one| hide(one, token)),
        serde_json::Value::Object(all) => all.values_mut().for_each(|one| hide(one, token)),
        _ => {}
    }
}

/// `files.write`: `text` in `file` if its text still is `was` (none: it is not there), its folders made. Never past a link
/// on the way from `within`, which it must be in, nor one itself.
fn write(
    file: &str,
    within: &str,
    text: &str,
    was: Option<&str>,
    unsaved: impl Fn(&str) -> bool,
) -> Result<(), Refused> {
    let failed = |err: std::io::Error| {
        eprintln!("config.ts: files.write: {err}");
        Refused::Unavailable
    };
    let inside = Path::new(file).strip_prefix(within).map_err(|_| Refused::BadInput)?;
    let parts: Vec<_> = inside.components().collect();
    let plain = parts.iter().all(|part| matches!(part, std::path::Component::Normal(_)));
    let Some((name, folders)) = parts.split_last().filter(|_| plain) else { return Err(Refused::BadInput) };
    let mut dir = Path::new(within).canonicalize().map_err(failed)?;
    for folder in folders {
        dir.push(folder);
        match std::fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(Refused::BadInput),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound && was.is_none() => {
                std::fs::create_dir(&dir).map_err(failed)?
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Err(Refused::Changed),
            Err(err) => return Err(failed(err)),
        }
    }
    let path = dir.join(name);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => return Err(Refused::BadInput),
        Ok(_) if was.is_none() => return Err(Refused::Changed),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && was.is_some() => return Err(Refused::Changed),
        _ => {}
    }
    // By its name on disk, as an open page's.
    let path = path.canonicalize().unwrap_or(path);
    let path = path.to_str().ok_or(Refused::BadInput)?;
    if unsaved(path) {
        return Err(Refused::Unsaved);
    }
    if was.is_none() && text.is_empty() {
        // No change of its text, so `note_change` makes none.
        return std::fs::File::create_new(path).map(drop).map_err(|err| match err.kind() {
            std::io::ErrorKind::AlreadyExists => Refused::Changed,
            _ => failed(err),
        });
    }
    const CHANGED: &str = "changed";
    let made = |now: &str| if was.unwrap_or_default() == now { Ok(text.to_string()) } else { Err(CHANGED) };
    crate::editing::note_change(path, made).map_err(|why| {
        // One that changed as it was written says so in words of its own.
        if why.starts_with(CHANGED) || why.starts_with("it changed") { Refused::Changed } else { Refused::Unavailable }
    })
}

/// Sends a run's questions to the main loop, which `wake` wakes, and waits `most` for each answer.
fn of_model(asks: Sender<Asked>, wake: fn(), most: Duration) -> Box<dyn Fn(Ask) -> Result<String, Refused> + Send> {
    Box::new(move |ask| {
        let (answer, answered) = channel();
        // Halfway: what is begun by then is done while the run still waits.
        asks.send((ask, answer, Instant::now() + most / 2)).map_err(|_| Refused::Unavailable)?;
        wake();
        answered.recv_timeout(most).unwrap_or(Err(Refused::Unavailable))
    })
}

/// What is run of a text: a command, a section's rows, a status item, a list of tags, or a city layer's pins for a repository (its folder, its name, and the one the layer is for, or none).
#[derive(Clone, Copy, PartialEq)]
enum Of<'a> {
    Command,
    /// What is unfolded, as JSON, `ASKED`.
    Rows(&'a str),
    /// What is pressed, as JSON, `ASKED`.
    Press(&'a str),
    Item,
    Tags,
    /// As JSON, `ASKED`.
    Context(&'a str),
    Pins([&'a str; 3], Option<&'a str>),
}

/// Runs `text`, then its command `call` if one is named, with what it may ask, for the titles it registers. `Err`: why
/// not, e.g. "line 3: x is not defined". `quits`: the app's, which ends it with all it started; none by hand, where
/// ⌃C must reach it, and nothing is answered.
pub(crate) fn run(
    bun: &Path,
    text: &str,
    call: Option<(&str, Answers)>,
    quits: Option<&AtomicBool>,
) -> Result<Registered, String> {
    match said(bun, text, call.map(|(title, answers)| (Of::Command, title, answers)), quits)? {
        Said::Registered(all) => Ok(all),
        _ => Err("it gave rows, not what it registers".into()),
    }
}

/// Runs `text`, then `rows` of its section `title`.
fn rows(
    bun: &Path,
    text: &str,
    (title, unfolded): (&str, &[String]),
    answers: Answers,
    quits: &AtomicBool,
) -> Result<Vec<Row>, String> {
    let json = serde_json::json!(unfolded).to_string();
    match said(bun, text, Some((Of::Rows(&json), title, answers)), Some(quits))? {
        Said::Rows { rows } => Ok(rows),
        _ => Err("it gave no rows".into()),
    }
}

/// Runs `text`, then what was `pressed` in its section `title`.
fn press(
    bun: &Path,
    text: &str,
    title: &str,
    pressed: &str,
    answers: Answers,
    quits: &AtomicBool,
) -> Result<(), String> {
    match said(bun, text, Some((Of::Press(pressed), title, answers)), Some(quits))? {
        Said::Pressed { pressed: true } => Ok(()),
        _ => Err("it did not say that it ran".into()),
    }
}

/// Runs `text`, then `item` of its status item `id`.
fn item(bun: &Path, text: &str, id: &str, answers: Answers, quits: &AtomicBool) -> Result<Option<Item>, String> {
    match said(bun, text, Some((Of::Item, id, answers)), Some(quits))? {
        Said::Item { item } => Ok(item),
        _ => Err("it gave no item".into()),
    }
}

/// Runs `text`, then `list` of its tags `title`.
fn tagged(bun: &Path, text: &str, title: &str, answers: Answers, quits: &AtomicBool) -> Result<Vec<Tag>, String> {
    match said(bun, text, Some((Of::Tags, title, answers)), Some(quits))? {
        Said::Tags { tagged } => Ok(tagged),
        _ => Err("it gave no tags".into()),
    }
}

/// Runs `text`, then `context` of each list for its tag: one answer each.
fn contexts(
    bun: &Path,
    text: &str,
    asked: &[(String, Tag)],
    answers: Answers,
    quits: &AtomicBool,
) -> Result<Vec<TagContext>, String> {
    let json = serde_json::json!(asked).to_string();
    match said(bun, text, Some((Of::Context(&json), "", answers)), Some(quits))? {
        Said::Contexts { contexts } if contexts.len() == asked.len() => Ok(contexts),
        _ => Err("it gave no context".into()),
    }
}

/// Runs `text`, then `pins`, or `heat`, of its city layer `title` for `repo` (as `Of::Pins`), and before it the
/// layer's button `action`, if one is named.
fn pins(
    bun: &Path,
    text: &str,
    title: &str,
    (repo, action): ([&str; 3], Option<&str>),
    answers: Answers,
    quits: &AtomicBool,
) -> Result<Vec<Pin>, String> {
    match said(bun, text, Some((Of::Pins(repo, action), title, answers)), Some(quits))? {
        Said::Pins { pins } => Ok(pins),
        _ => Err("it gave no pins".into()),
    }
}

fn said(bun: &Path, text: &str, call: Option<(Of, &str, Answers)>, quits: Option<&AtomicBool>) -> Result<Said, String> {
    let dir = RunDir::new(text).map_err(|err| format!("it could not be written to run: {err}"))?;
    // `PIPED`, not `pre_exec`, which forks: that can crash with Chromium loaded.
    let mut command = Command::new(if call.is_some() { Path::new("/bin/sh") } else { bun });
    if call.is_some() {
        command.args(["-c", PIPED, "sh"]).arg(bun);
    }
    // Its own folder: no `.env` or `bunfig.toml` of another is read. No package is fetched.
    let (of, title) = call.as_ref().map(|(of, title, _)| (*of, *title)).unzip();
    if let Some(Of::Rows(asked) | Of::Press(asked) | Of::Context(asked)) = of {
        config::write_private(&dir.0, ASKED, asked.as_bytes())
            .map_err(|err| format!("it could not be asked: {err}"))?;
    }
    let (reads, timeout) = match of {
        Some(Of::Command) => (vec![], CALL_TIMEOUT),
        Some(Of::Rows(_)) => (vec!["rows"], TIMEOUT),
        Some(Of::Press(_)) => (vec!["press"], CALL_TIMEOUT),
        Some(Of::Item) => (vec!["item"], ITEM_TIMEOUT),
        Some(Of::Tags) => (vec!["tags"], ITEM_TIMEOUT),
        Some(Of::Context(_)) => (vec!["context"], CONTEXT_TIMEOUT),
        Some(Of::Pins([folder, name, only], None)) => (vec!["pins", folder, name, only], CALL_TIMEOUT),
        // The button's, then the read's.
        Some(Of::Pins([folder, name, only], Some(button))) => {
            (vec!["pins", folder, name, only, button], 2 * CALL_TIMEOUT)
        }
        None => (vec![], TIMEOUT),
    };
    command.args(["--no-install", "host.ts"]).args(title).args(reads).current_dir(&dir.0).env("NO_COLOR", "1");
    // Its full path, whatever the app was given: the run is in another folder.
    command.envs(config::settings_dir().map(|home| ("OTTOSPACE_HOME", home)));
    command.stdin(match call {
        Some((.., answers)) => {
            let (ours, theirs) = UnixStream::pair().map_err(|err| format!("it has no pipe: {err}"))?;
            let acts = matches!(of, Some(Of::Command | Of::Press(_)));
            std::thread::spawn(move || answers.serve(ours, acts));
            Stdio::from(std::os::fd::OwnedFd::from(theirs))
        }
        None => Stdio::null(),
    });
    let said = match quits {
        Some(quits) => child::run_group(command, timeout, MAX_SAID, &|| quits.load(Relaxed)),
        None => child::run(command, timeout, MAX_SAID),
    };
    // `sh` became bun.
    let said = said.map_err(|why| if title.is_some() { why.replacen("sh ", "bun ", 1) } else { why })?;
    let answer = dir.0.join("said.json");
    if std::fs::metadata(&answer).is_ok_and(|answer| answer.len() > MAX_ANSWER) {
        return Err("what it gave is over 16 MB".into());
    }
    answered(&std::fs::read_to_string(answer).unwrap_or_default(), &said, &dir)
}

/// What `host.ts` said as it ended, or why it did not.
fn answered(answer: &str, ended: &child::Said, dir: &RunDir) -> Result<Said, String> {
    let Some(answer) = serde_json::from_str(answer).ok().filter(|_| ended.ok) else {
        // It ended by itself (`process.exit`), or bun did not start it.
        let why = ended.err.lines().find(|line| !line.trim().is_empty()).unwrap_or("it ended before it was done");
        return Err(why.trim().to_string());
    };
    let (error, line) = match answer {
        Said::Error { error, line } => (error, line),
        said => return Ok(said),
    };
    // e.g. "Cannot find module './x' from '/tmp/…/config.ts'": the file the user knows.
    let error = error.replace(&format!("{}/", dir.0.display()), "");
    Err(match line {
        Some(line) => format!("line {line}: {error}"),
        None => error,
    })
}

/// `ottospace config check [file]`: what the file registers, or why it fails.
pub(crate) fn command(args: &[String]) -> ! {
    let said = match args {
        [check, file @ ..] if check == "check" && file.len() < 2 => check_file(file.first()),
        _ => Err("usage: ottospace config check [file]".into()),
    };
    match said {
        Ok(said) => {
            println!("{said}");
            std::process::exit(0)
        }
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(1)
        }
    }
}

fn check_file(file: Option<&String>) -> Result<String, String> {
    let file = match file {
        Some(file) => PathBuf::from(file),
        None => config::settings_dir().ok_or("no Taloplex folder in this run")?.join(FILE),
    };
    let text = std::fs::read_to_string(&file).map_err(|err| format!("{}: {err}", file.display()))?;
    let boxed = boxed::is_for(&file, config::settings_dir().as_deref());
    let all = if boxed { boxed::run(&bun()?, &text, &|| false) } else { run(&bun()?, &text, None, None) };
    let all = all.map_err(|why| format!("{}: {why}", file.display()))?;
    let taken = taken(&all.commands);
    let row = |Own { title, key }: &Own| {
        let Some(key) = key else { return format!("\n  {title}") };
        match taken.iter().find(|(taken, _)| taken == key) {
            Some((_, why)) => format!("\n  {title}: no key, as {why}"),
            None => format!("\n  {title}: {key}"),
        }
    };
    let rows: String = all.commands.iter().map(row).collect();
    let sections: String = all.sections.iter().map(|own| format!("\n  {} (a section)", own.title)).collect();
    let status = |(at, own): (usize, &OwnStatus)| {
        let (title, what) = (&own.title, format!("a status bar item, {}", own.when()));
        let left = if at < own_status::MOST { "" } else { ": left out, 4 have a place" };
        format!("\n  {title} ({what}){left}")
    };
    let statuses: String = all.statuses.iter().enumerate().map(status).collect();
    let tags = all.tags.iter().map(|own| {
        let mark = if own.mark == Mark::PartOf { '#' } else { '^' };
        let context = if own.context { ", with context" } else { "" };
        format!("\n  {} (tags for {mark}, {}{context})", own.title, own_status::every(own.every))
    });
    let tags: String = tags.collect();
    let layers: String = all
        .layers
        .iter()
        .map(|own| {
            let only = own.repo.as_ref().map(|repo| format!(" of {repo} alone")).unwrap_or_default();
            format!("\n  {} (a city layer{only})", own.title)
        })
        .collect();
    let services: String =
        all.services.iter().map(|own| format!("\n  {} (a service, all the time)", own.title)).collect();
    Ok(format!("{}: {}{rows}{sections}{statuses}{tags}{layers}{services}", file.display(), counted(&all)))
}

impl Workspace {
    /// The file and the text turned on to the core when either changed, and what a run said.
    pub(crate) fn sync_config_ts(&mut self, window: &Window, cx: &mut Context<Self>) {
        let mut steps: Vec<_> = self.config_ts.ran.1.try_iter().collect();
        // A run slow to end (a program it left holds its pipes) holds no start: what it says later is dropped.
        let late = self.config_ts.contexts.iter().filter(|(_, until, _)| *until <= std::time::Instant::now());
        steps.extend(
            late.map(|(ask, ..)| {
                (Step::ContextSaid { ask: *ask, said: Err("it took too long".into()) }, String::new())
            }),
        );
        for (step, saved) in steps {
            // Saved over or taken away while it was tried: nothing of it runs, as the next look finds. One that failed says so.
            if let Step::Tried { hash, said: Ok(_), .. } = &step
                && config::settings_dir().is_none_or(|home| text_of(&home, hash).is_none())
            {
                continue;
            }
            self.config_ts.saved = saved;
            // Skills is one of its sections: a Mac too busy as Taloplex starts must not leave it out until the next start.
            if let Step::BuiltIn { said } = &step {
                self.config_ts.built_in_due = said.is_err().then(|| crate::now_ms() + READ_EVERY_MS);
                // Told once: a card closed stays closed, and one that worked since takes it away.
                if std::mem::replace(&mut self.config_ts.built_in_failed, said.is_err()) && said.is_err() {
                    continue;
                }
                self.config_ts.failed.retain(|(of, _)| of.as_deref() != Some("config.builtins.ts"));
            }
            // What a list told a start again: the card that it did not goes.
            if let Step::ContextSaid { ask, said } = &step
                && let Some(at) = self.config_ts.contexts.iter().position(|(of, ..)| of == ask)
            {
                for (title, said) in self.config_ts.contexts.remove(at).2.iter().zip(said.iter().flatten()) {
                    let title = context_title(title);
                    self.config_ts.failed.retain(|(of, _)| said.error.is_some() || of.as_ref() != Some(&title));
                }
            }
            // A list that failed and is right again: its card goes.
            if let Step::TagsSaid { said: Ok(_), .. } = &step
                && let Some(title) = self.config_ts.tags_read.take()
            {
                let title = tags_title(&title);
                self.config_ts.failed.retain(|(of, _)| of.as_ref() != Some(&title));
            }
            self.dispatch(Action::ConfigTs(step), Origin::System, window, cx);
            cx.notify();
        }
        self.bind_config_ts(cx);
        self.sync_services();
        let Some(home) = config::settings_dir() else { return };
        // Not in a test run with the app's bun: one of these sets the Mac's Dock.
        let stands_in = std::env::var_os("OTTOSPACE_E2E").is_none() || std::env::var_os("OTTOSPACE_BUN").is_some();
        if stands_in && self.config_ts.built_in_due.take_if(|due| crate::now_ms() >= *due).is_some() {
            self.run_config_ts(home.clone(), For::BuiltIns);
        }
        // The flag is of the user's own file.
        if !self.model.features.on(Feature::ConfigTs) {
            // On again, each is heard of again.
            self.config_ts.repos = Default::default();
            return;
        }
        self.sync_repo_configs(&home, window, cx);
        self.config_ts_hosted();
        let now = (file_stamp(&home), config::stamp(&on_dir(&home).join(FILE)));
        // A file an editor is still writing is not read: it must hold for one look, as `settings.json`.
        let held = std::mem::replace(&mut self.config_ts.looked, now) == now;
        if held && self.config_ts.read != Some(now) {
            let last = self.config_ts.file_read.replace(now.0);
            let saved = last.is_some_and(|last| last != now.0);
            self.config_ts.read = Some(now);
            put_types(&home);
            let of = |dir: &Path| text(dir).map(|text| hash(&text));
            let (file, on) = (of(&home), of(&on_dir(&home)));
            let reloads = on_dir(&home).join(RELOAD).is_file();
            let items = items_let(&home);
            // There, but no text to run (too large, not UTF-8): a save that fails, not a file that went.
            let file = file.or_else(|| (reloads && home.join(FILE).exists()).then(|| "unread".into()));
            // The file is back as the text on: a save that failed is over.
            if file == on && self.model.config_ts_status() == Status::On {
                self.config_ts.failed.retain(|(of, _)| of.is_some());
            }
            let read = Step::Read { file, on, reloads, saved, items };
            self.dispatch(Action::ConfigTs(read), Origin::System, window, cx);
            // Only as Taloplex starts: from then on the core has them.
            if last.is_none()
                && let Some(KeptTags { hash, lists }) = kept_tags(&home)
            {
                self.dispatch(Action::ConfigTs(Step::TagsKept { hash, lists }), Origin::System, window, cx);
            }
            cx.notify();
        }
    }

    /// A quit waits for what the user pressed in a section: a box ticked is written, 3 s at most. No window is there.
    pub(crate) fn config_ts_pressed(&mut self) {
        self.config_ts.end_services();
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while self.model.own_presses() && std::time::Instant::now() < until {
            self.answer_config_ts();
            let steps: Vec<Heard> = self.config_ts.ran.1.try_iter().collect();
            for (step, _) in steps.into_iter().filter(|(step, _)| matches!(step, Step::Pressed { .. })) {
                for effect in self.model.update(Action::ConfigTs(step).sent_by(Origin::System)) {
                    if matches!(effect, Effect::ConfigTsPress { .. }) {
                        self.config_ts_effect(&effect);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Answers what runs ask of the model, as it is now. Each step: a run waits for it.
    pub(crate) fn answer_config_ts(&mut self) {
        self.config_ts.follows.step(&self.model, Instant::now());
        for (ask, answer) in self.config_ts.fresh.1.try_iter().take(ANSWERS) {
            let data = config::settings_dir().unwrap_or_default().join("config-data");
            let folder = self.model.workspace_folder();
            let workspace = folder.filter(|_| ask == Ask::Workspace).map(|dir| self.repo_named(dir));
            if ask == Ask::Windows {
                self.config_ts_hosted();
            }
            let _ = answer.send(Answers { workspace, ..self.answers(data, folder, Some(&ask)) });
        }
        for (ask, answer, until) in self.config_ts.asked.1.try_iter().take(ANSWERS) {
            let said = match ask {
                _ if Instant::now() > until => Err(Refused::Unavailable),
                Ask::Write { file, within, text, was } => {
                    let unsaved = |path: &str| self.model.note_unsaved(path).is_some();
                    write(&file, &within, &text, was.as_deref(), unsaved).map(|()| "null".into())
                }
                ask => {
                    let said = self.model.own_list(&ask, crate::now_ms(), &self.status_usage);
                    said.map(|mut said| {
                        hide(&mut said, &self.remote.secret(config::get().home.as_deref()));
                        said.to_string()
                    })
                }
            };
            // A run that gave up has gone.
            let _ = answer.send(said);
        }
    }

    /// Binds the commands' keys as they are now, after Taloplex's own: GPUI takes no single binding back.
    fn bind_config_ts(&mut self, cx: &mut Context<Self>) {
        let keys = self.model.config_ts_keys();
        if self.config_ts.keys != keys {
            cx.clear_key_bindings();
            cx.bind_keys(crate::keymap());
            cx.bind_keys(
                keys.iter()
                    .cloned()
                    .map(|(key, title, built_in)| KeyBinding::new(&key, OwnCommand { title, built_in }, None)),
            );
            self.config_ts.keys = keys;
        }
    }

    /// Says which windows are in a pane: they are not the desktop's.
    fn config_ts_hosted(&self) {
        let hosted = self.hosted.values().map(|hosted| hosted.window_id).collect();
        *self.config_ts.hosted.lock().unwrap_or_else(|held| held.into_inner()) = hosted;
    }

    pub(crate) fn config_ts_effect(&mut self, effect: &Effect) {
        let Some(home) = config::settings_dir() else { return };
        let done = match effect {
            Effect::ConfigTsOn { hash, reloads } => turn_on(&home, hash, *reloads),
            Effect::ConfigTsOff => {
                self.config_ts.failed.retain(|(of, _)| of.is_some());
                self.services_change();
                turn_off(&home)
            }
            Effect::ConfigTsReloaded { before } => {
                self.config_ts.failed.retain(|(of, _)| of.is_some());
                // The text on until now, unless the card's Undo already goes further back.
                if self.config_ts.before.as_ref().map(|(of, _)| of) != before.as_ref() {
                    let on = before.clone().and_then(|of| Some((of.clone(), text_of(&on_dir(&home), &of)?)));
                    self.config_ts.before = on;
                }
                let done = keep(&home, &self.config_ts.saved);
                // Now that its text is there to run.
                self.services_change();
                done
            }
            Effect::ConfigTsUndo => {
                // None: a second click, before the file was read again.
                let Some((_, before)) = &self.config_ts.before else { return };
                let done = undo(&home, before);
                if done.is_ok() {
                    self.services_change();
                    self.config_ts.before = None;
                    let text = "Undone. What you undid is in ~/.ottospace/config-on/undone.ts".to_string();
                    self.told = Some((text, std::time::Instant::now()));
                } else {
                    let _ = self.config_ts.ran.0.send((Step::NotUndone, String::new()));
                }
                done
            }
            Effect::ConfigTsTry { hash } => return self.run_config_ts(home, For::Saved(hash.clone())),
            Effect::ConfigTsRun { hash } => return self.run_config_ts(home, For::On(hash.clone())),
            Effect::ConfigTsCall { hash, title } => {
                return self.run_config_ts(home, For::Call(hash.clone(), title.clone()));
            }
            Effect::ConfigTsRows { hash, title, ask, unfolded } => {
                return self.run_config_ts(home, For::Rows(hash.clone(), title.clone(), *ask, unfolded.clone()));
            }
            Effect::ConfigTsPress { hash, title, run, with, folder, first } => {
                let pressed = serde_json::json!({ "run": run, "with": with }).to_string();
                // The card of one that failed before; not of the one it waited for, which nobody saw yet.
                self.config_ts.failed.retain(|(of, _)| !first || of.as_ref() != Some(title));
                return self.run_config_ts(home, For::Press(hash.clone(), title.clone(), pressed, folder.clone()));
            }
            Effect::ConfigTsItem { hash, id } => {
                return self.run_config_ts(home, For::Item(hash.clone(), id.clone()));
            }
            Effect::ConfigTsTagsRead { hash, title } => {
                self.config_ts.tags_read = Some(title.clone());
                return self.run_config_ts(home, For::Tags(hash.clone(), title.clone()));
            }
            Effect::ConfigTsContext { hash, ask, asked } => {
                let lists = asked.iter().map(|(title, _)| title.clone()).collect();
                self.config_ts.contexts.push((*ask, std::time::Instant::now() + CONTEXT_TIMEOUT, lists));
                return self.run_config_ts(home, For::Context(hash.clone(), *ask, asked.clone()));
            }
            Effect::ConfigTsTagsKeep { hash, lists } => {
                let all = serde_json::json!({ "hash": hash, "lists": lists }).to_string();
                // Not kept, the next start reads them by bun.
                if let Err(err) = config::write_private(&on_dir(&home), TAGS, all.as_bytes()) {
                    self.error = Some(format!("the tags of config.ts are not kept: {err}"));
                }
                return;
            }
            Effect::ConfigTsAgain { id, built_in } => {
                let name = crate::live::name(*built_in);
                return self.config_ts.live.iter().for_each(|live| live.again(name.into(), id.clone()));
            }
            Effect::ConfigTsItems { ids } => {
                let kept = config::write_private(&on_dir(&home), ITEMS, serde_json::json!(ids).to_string().as_bytes());
                kept.map_err(|err| format!("what you let config.ts run by itself is not kept: {err}"))
            }
            Effect::ConfigTsRepo { repo, hash } => return self.run_repo_config(home, repo.clone(), hash.clone()),
            Effect::ConfigTsPins { hash: Some(hash), repo: Some(repo), title, folder, ask, action } => {
                let of = (title.clone(), folder.clone(), action.clone());
                return self.run_repo_pins(home, (repo.clone(), hash.clone()), of, *ask);
            }
            Effect::ConfigTsPins { hash, repo: _, title, folder, ask, action } => {
                let what = For::Pins(hash.clone(), title.clone(), *ask, folder.clone(), action.clone());
                return self.run_config_ts(home, what);
            }
            Effect::ConfigTsFailed { title, text } => {
                // A list may fail at each start: its last card alone.
                self.config_ts.failed.retain(|(of, _)| title.is_none() || of != title);
                return self.config_ts.failed.push((title.clone(), text.clone()));
            }
            Effect::ConfigTsKeyTaken { text } => return self.key_notice = Some(text.clone()),
            _ => return,
        };
        // Told again at the next look, whichever way it went.
        self.config_ts.read = None;
        if let Err(why) = done {
            self.error = Some(why);
        }
    }

    /// The thread that keeps the live process, started with the first live item.
    pub(crate) fn live_process(&mut self) -> Option<&mut Live> {
        let home = config::settings_dir()?;
        let tx = &self.config_ts.ran.0;
        Some(self.config_ts.live.get_or_insert_with(|| {
            let tx = tx.clone();
            let texts = move |name: &str, asked: &str| match name {
                OURS => Ok(BUILT_INS.into()),
                _ => text_of(&on_dir(&home), asked).ok_or("its text is gone".to_string()),
            };
            // None: ours.
            let hash = |file: ottospace_core::live::File| (file.name != OURS).then_some(file.hash);
            Live::new(bun, Box::new(texts), ottospace_mac::window::screen_locked, move |said| {
                let step = match said {
                    LiveSaid::Item { file, id, said } => {
                        Step::ItemLive { hash: hash(file), id, now: crate::now_ms(), said }
                    }
                    LiveSaid::Off { file, id } => Step::ItemOff { hash: hash(file), id },
                };
                let _ = tx.send((step, String::new()));
                ottospace_mac::wake::post();
            })
        }))
    }

    /// What a run may ask, as it is now: kept in `data`, in the workspace at `folder`. `only`: what it asked; else anything.
    fn answers(&self, data: PathBuf, folder: Option<&str>, only: Option<&Ask>) -> Answers {
        let asks = |what: fn(&Ask) -> bool| only.is_none_or(what);
        let repos = self.model.repos.iter().filter(|_| asks(|ask| matches!(ask, Ask::Routines(_))));
        Answers {
            data,
            open: None,
            follows: Some(self.config_ts.follows.asks()),
            workspace: None,
            windows: self.windows_lister(),
            model: of_model(self.config_ts.asked.0.clone(), ottospace_mac::wake::post, MODEL_TIMEOUT),
            runners: if asks(|ask| *ask == Ask::Runners) { self.model.models().listed() } else { Vec::new() },
            skills: (config::skills_globals(), folder.map(PathBuf::from)),
            routines: (config::routine_files(), repos.map(|repo| repo.path.clone()).collect()),
            projects: (
                if asks(|ask| *ask == Ask::Projects) { self.model.names_listed() } else { Vec::new() },
                Arc::default(),
            ),
            checkout: None,
            token: self.remote.secret_later(config::get().home.clone()),
            notes: (config::notes_dir().map(|(dir, _)| dir.to_string_lossy().into_owned()), config::todo_pattern()),
        }
    }

    fn repo_named(&self, dir: &str) -> String {
        self.model.where_at(dir, None).repo.unwrap_or_else(|| ottospace_core::repos::name_of(dir))
    }

    /// The text that is on changed, or none is: what a service of the one before said goes, and it is told nothing more.
    pub(crate) fn services_change(&mut self) {
        self.config_ts.failed.retain(|(of, _)| of.as_deref().is_none_or(|of| !own_service::card(of)));
        self.sync_services();
    }

    /// Ends the services that are not to run any more, and starts those that are.
    fn sync_services(&mut self) {
        let want = self.model.services_run();
        let (stay, go): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.config_ts.services).into_iter().partition(|service| want.contains(&service.of));
        self.config_ts.services = stay;
        self.config_ts.ending.retain(|over| !over.load(Relaxed));
        self.config_ts.ending.extend(go.into_iter().map(Service::end));
        let Some(home) = config::settings_dir() else { return };
        for of in want {
            if self.config_ts.services.iter().any(|service| service.of == of) {
                continue;
            }
            let (dir, asked) = (on_dir(&home), of.0.clone());
            let there = {
                let (home, asked) = (home.clone(), asked.clone());
                move || still(&home, &asked)
            };
            let text = move || text_of(&dir, &asked).ok_or("its text is gone".to_string());
            let (asks, tx) = (self.config_ts.fresh.0.clone(), self.config_ts.ran.0.clone());
            let fresh = move |ask: &Ask| {
                let (answer, answered) = channel();
                asks.send((ask.clone(), answer)).ok()?;
                ottospace_mac::wake::post();
                answered.recv_timeout(MODEL_TIMEOUT).ok()
            };
            let say = move |(hash, id): (String, String), last, stops| {
                let _ = tx.send((Step::ServiceEnded { hash, id, last, stops }, String::new()));
                ottospace_mac::wake::post();
            };
            let (after, kept) =
                (self.config_ts.ending.clone(), self.answers(home.join("config-data"), None, Some(&Ask::Tasks)));
            self.config_ts.services.push(Service::start(of, after, bun, (text, there), kept, fresh, say));
        }
    }

    /// Runs a text for `what`, off the main thread, if it still is that of its hash. A failure it said before is over.
    fn run_config_ts(&mut self, home: PathBuf, what: For) {
        let title = if let For::Call(_, title) = &what { Some(title.clone()) } else { None };
        // A section's failure is said in its list, an item's in its hover, a layer's in its city, not on a card; a list of tags' card goes once it is right; one of ours is no
        // news of the user's file.
        let other = matches!(
            what,
            For::Rows(..)
                | For::Press(..)
                | For::Item(..)
                | For::Tags(..)
                | For::Context(..)
                | For::Pins(..)
                | For::BuiltIns
        );
        self.config_ts.failed.retain(|(of, _)| other || *of != title);
        let (tx, quits) = (self.config_ts.ran.0.clone(), self.config_ts.quits.clone());
        self.config_ts_hosted();
        // Ours keep apart from the user's.
        let ours = matches!(
            what,
            For::BuiltIns | For::Call(None, _) | For::Rows(None, ..) | For::Press(None, ..) | For::Pins(None, ..)
        );
        let data = home.join(if ours { "config-builtins-data" } else { "config-data" });
        let folder = match &what {
            For::Press(.., folder) => folder.as_deref(),
            _ => self.model.workspace_folder(),
        };
        let workspace = folder.map(|dir| self.repo_named(dir));
        let (repo, only) = if let For::Pins(_, title, _, dir, _) = &what {
            let own = self.model.own_layers_at(dir).into_iter().find(|own| own.layer.title == *title);
            (self.repo_named(dir), own.and_then(|own| own.layer.repo.clone()).unwrap_or_default())
        } else {
            Default::default()
        };
        let opens = if let For::Press(_, title, ..) = &what { Some(title.clone()) } else { title.clone() };
        let open = opens.map(|title| {
            let tx = tx.clone();
            Box::new(move |path| {
                let _ = tx.send((Step::Open { title: title.clone(), path }, String::new()));
                ottospace_mac::wake::post();
            }) as Box<dyn Fn(String) + Send>
        });
        let checkout = if let For::Pins(.., dir, _) = &what { Some(Checkout::at(dir)) } else { None };
        let answers = Answers { open, workspace, checkout, ..self.answers(data, folder, None) };
        self.config_ts.runs.retain(|run| !run.is_finished());
        self.config_ts.runs.push(std::thread::spawn(move || {
            // Saved over before it was read: the next look runs that one.
            if let For::Saved(asked) = &what
                && text(&home).is_some_and(|now| hash(&now) != *asked)
            {
                return;
            }
            let kept = match &what {
                For::On(asked)
                | For::Call(Some(asked), _)
                | For::Rows(Some(asked), ..)
                | For::Press(Some(asked), ..)
                | For::Item(asked, ..)
                | For::Tags(asked, ..)
                | For::Context(asked, ..)
                | For::Pins(Some(asked), ..) => text_of(&on_dir(&home), asked),
                For::Saved(asked) => text_of(&home, asked),
                For::BuiltIns
                | For::Call(None, _)
                | For::Rows(None, ..)
                | For::Press(None, ..)
                | For::Pins(None, ..) => Some(BUILT_INS.into()),
            };
            let saves = matches!(what, For::Saved(_));
            // What ran, for What Runs….
            let ran = match &what {
                For::Call(of, id) => Some((what_runs::Of::Command, of.is_none(), id.clone())),
                For::Rows(of, id, ..) => Some((what_runs::Of::Section, of.is_none(), id.clone())),
                For::Item(_, id) => Some((what_runs::Of::Status, false, id.clone())),
                For::Pins(of, id, ..) => Some((what_runs::Of::Layer, of.is_none(), id.clone())),
                // Not listed there yet.
                For::Press(..) | For::Tags(..) | For::Context(..) => None,
                For::On(_) | For::Saved(_) | For::BuiltIns => None,
            };
            let began = std::time::Instant::now();
            let ended = |failed: Option<&String>| {
                let Some((of, built_in, id)) = ran else { return };
                let took = began.elapsed().as_millis() as u64;
                let last = what_runs::Last { at: crate::now_ms(), took, failed: failed.cloned() };
                let _ = tx.send((Step::Ended { what: what_runs::What { of, built_in, id }, last }, String::new()));
            };
            let gone = if saves { "it is not a text file of 1 MB or less" } else { "its text is gone" };
            let kept = kept.ok_or_else(|| gone.to_string());
            let text = kept.clone().ok().filter(|_| saves).unwrap_or_default();
            if let For::Rows(_, title, ask, unfolded) = what {
                let asked = answers.projects.1.clone();
                let said = kept.and_then(|text| rows(&bun()?, &text, (&title, &unfolded), answers, &quits));
                ended(said.as_ref().err());
                let (now, named) = (crate::now_ms(), asked.load(Relaxed));
                let _ = tx.send((Step::SectionRows { ask, now, named, said }, String::new()));
                return ottospace_mac::wake::post();
            }
            if let For::Press(_, title, pressed, _) = what {
                let said = kept.and_then(|text| press(&bun()?, &text, &title, &pressed, answers, &quits));
                let _ = tx.send((Step::Pressed { said }, String::new()));
                return ottospace_mac::wake::post();
            }
            if let For::Item(_, id) = what {
                let said = kept.and_then(|text| item(&bun()?, &text, &id, answers, &quits));
                ended(said.as_ref().err());
                let _ = tx.send((Step::ItemSaid { now: crate::now_ms(), said }, String::new()));
                return ottospace_mac::wake::post();
            }
            if let For::Tags(_, title) = what {
                let said = kept.and_then(|text| tagged(&bun()?, &text, &title, answers, &quits));
                let _ = tx.send((Step::TagsSaid { now: crate::now_ms(), said }, String::new()));
                return ottospace_mac::wake::post();
            }
            if let For::Context(_, ask, asked) = what {
                let said = kept.and_then(|text| contexts(&bun()?, &text, &asked, answers, &quits));
                let _ = tx.send((Step::ContextSaid { ask, said }, String::new()));
                return ottospace_mac::wake::post();
            }
            if let For::Pins(_, title, ask, folder, action) = what {
                let of = ([folder.as_str(), &repo, &only], action.as_deref());
                let said = kept.and_then(|text| pins(&bun()?, &text, &title, of, answers, &quits));
                ended(said.as_ref().err());
                let _ = tx.send((Step::LayerPins { ask, now: crate::now_ms(), said }, String::new()));
                return ottospace_mac::wake::post();
            }
            let call = title.as_deref().map(|title| (title, answers));
            let said = kept.and_then(|text| run(&bun()?, &text, call, Some(&quits)));
            ended(said.as_ref().err());
            let taken = || said.as_ref().map(|all| taken(&all.commands)).unwrap_or_default();
            let step = match what {
                For::Call(_, title) => Step::Called { title, said: said.map(drop) },
                For::On(hash) => Step::Ran { hash, taken: taken(), said },
                For::Saved(hash) => Step::Tried { hash, taken: taken(), said },
                For::BuiltIns => Step::BuiltIn { said },
                For::Rows(..) | For::Press(..) | For::Item(..) | For::Tags(..) | For::Context(..) | For::Pins(..) => {
                    return;
                }
            };
            let _ = tx.send((step, text));
            ottospace_mac::wake::post();
        }));
    }

    /// The state's `config_ts`: no title, no error, as both are the user's words.
    pub(crate) fn config_ts_json(&self) -> serde_json::Value {
        let commands = self.model.config_ts_commands().len();
        let (reloads, current) = self.model.config_ts_reloads();
        // Saved since it was read: not known yet.
        let stamp = config::settings_dir().and_then(|home| file_stamp(&home));
        let current = current && self.config_ts.file_read == Some(stamp);
        let status = self.model.config_ts_status();
        serde_json::json!({ "status": status, "commands": commands, "reloads": reloads, "current": current,
            "sections": self.own_sections_json(),
            "items": self.status_items_json(),
            "tags": self.tag_lists_json(),
            "services": self.model.services_stand().iter().map(|own| serde_json::json!({ "waits": own.waits, "failed": own.failed, "stopped": own.stopped })).collect::<Vec<_>>(),
            "layers": self.model.own_layers().iter().map(|own| serde_json::json!({ "layer": own.id, "built_in": own.built_in })).collect::<Vec<_>>() })
    }
}

#[cfg(test)]
mod tests {
    use ottospace_core::model::own_sections::{Act, Offer, Tone};
    use ottospace_core::model::own_tags::Link;

    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn only_the_text_asked_about_is_kept_and_off_forgets_it() {
        let home = Scratch::dir(&format!("ottospace-config-ts-{}", std::process::id()));
        std::fs::write(home.join(FILE), "one").unwrap();
        assert!(turn_on(&home, &hash("other"), true).is_err());
        assert_eq!(text(&on_dir(&home)), None);
        let reloads = || on_dir(&home).join(RELOAD).is_file();
        assert_eq!((turn_on(&home, &hash("one"), true), reloads()), (Ok(()), true));
        assert_eq!((turn_on(&home, &hash("one"), false), reloads()), (Ok(()), false));
        assert_eq!((turn_on(&home, &hash("one"), true), reloads()), (Ok(()), true));
        std::fs::write(home.join(FILE), "two").unwrap();
        assert_eq!(text(&on_dir(&home)).as_deref(), Some("one"), "not the file as it is now");
        assert_eq!((turn_off(&home), turn_off(&home)), (Ok(()), Ok(())));
        assert_eq!((text(&on_dir(&home)), reloads()), (None, false));
    }

    #[test]
    fn a_yes_lets_the_texts_items_run_and_one_from_before_items_none() {
        let home = Scratch::dir(&format!("ottospace-config-ts-items-{}", std::process::id()));
        std::fs::write(home.join(FILE), "one").unwrap();
        config::write_private(&on_dir(&home), FILE, b"one").unwrap();
        assert_eq!(items_let(&home), Allowed::default(), "a yes that did not say so");
        turn_on(&home, &hash("one"), true).unwrap();
        assert_eq!(items_let(&home), Allowed::All);
        // A reload kept another text before the ids were: no yes to its items.
        keep(&home, "two").unwrap();
        assert_eq!(items_let(&home), Allowed::default());
        config::write_private(&on_dir(&home), ITEMS, br#"["ci"]"#).unwrap();
        assert_eq!(items_let(&home), Allowed::These(vec!["ci".into()]));
        config::write_private(&on_dir(&home), ITEMS, b"{").unwrap();
        assert_eq!(items_let(&home), Allowed::default());
        turn_off(&home).unwrap();
        assert!(!on_dir(&home).join(ITEMS).exists());
    }

    #[test]
    fn an_undo_puts_the_text_back_through_a_link_and_keeps_what_it_took_back() {
        let home = Scratch::dir(&format!("ottospace-config-ts-undo-{}", std::process::id()));
        std::fs::create_dir(home.join("dotfiles")).unwrap();
        let real = home.join("dotfiles/mine.ts");
        std::fs::write(&real, "one").unwrap();
        std::os::unix::fs::symlink(&real, home.join(FILE)).unwrap();
        turn_on(&home, &hash("one"), true).unwrap();
        std::fs::write(&real, "two").unwrap();
        assert_eq!((keep(&home, "two"), text(&on_dir(&home)).as_deref()), (Ok(()), Some("two")));
        assert_eq!(undo(&home, "one"), Ok(()));
        assert!(std::fs::symlink_metadata(home.join(FILE)).unwrap().is_symlink());
        let kept = std::fs::read_to_string(on_dir(&home).join(UNDONE)).unwrap();
        assert_eq!((std::fs::read_to_string(&real).unwrap(), kept), ("one".into(), "two".into()));
        assert_eq!(text(&on_dir(&home)).as_deref(), Some("one"));
        // A link to nowhere is the user's to mend: nothing is written.
        std::fs::remove_file(&real).unwrap();
        assert!(undo(&home, "zero").is_err() && !real.exists());
        assert_eq!(text(&on_dir(&home)).as_deref(), Some("one"));
    }

    /// Whose a key is, by name; none of a command that comes with Taloplex is taken.
    #[test]
    fn a_key_of_taloplexs_or_macos_own_is_known() {
        let own = |key: &str| Own { title: "A".into(), key: Some(key.into()) };
        let why = |key: &str| taken(&[own(key)]).pop().map(|(_, why)| why);
        assert_eq!(why("cmd-ctrl-f").as_deref(), Some("⌘⌃F is Taloplex's Fill the Whole Display"));
        assert_eq!(why("cmd-ctrl-b").as_deref(), Some("⌘⌃B is Taloplex's bug report"));
        assert_eq!(why("cmd-ctrl-d").as_deref(), Some("⌘⌃D is macOS's Look Up"));
        assert_eq!((why("cmd-ctrl-y"), why("cmd-ctrl-shift-f")), (None, None));
        for key in ('a'..='z').filter_map(|letter| why(&format!("cmd-ctrl-{letter}"))) {
            assert!(!key.ends_with(" own"), "{key} has no name");
        }
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let built_in = run(&bun, BUILT_INS, None, None).unwrap().commands;
        assert!(built_in.iter().any(|own| own.key.is_some()) && taken(&built_in).is_empty(), "{built_in:?}");
    }

    /// Stand-ins for bun: no answer of the host's, one of a run that failed, and one that leaves a child behind.
    #[test]
    fn only_the_hosts_answer_counts_and_what_a_run_started_ends_with_it() {
        let dir = Scratch::dir(&format!("ottospace-config-ts-bun-{}", std::process::id()));
        let says = |script: &str, quits: bool| {
            let bun = dir.join("bun");
            std::fs::write(&bun, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&bun, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            run(&bun, "", None, Some(&AtomicBool::new(quits))).map(|all| all.commands)
        };
        assert!(says("echo '{}' > said.json", false).is_err());
        assert!(says("echo '{\"commands\":[{\"title\":\"A\"}]}' > said.json; exit 1", false).is_err());
        let gone = |file: &str| {
            let pid: i32 = std::fs::read_to_string(dir.join(file)).unwrap().trim().parse().unwrap();
            // SAFETY: signal 0 only asks whether the process is there.
            (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                unsafe { libc::kill(pid, 0) != 0 }
            })
        };
        let child = format!(
            "sleep 60 & echo $! > {}/left; echo '{{\"commands\":[{{\"title\":\"A\"}}]}}' > said.json",
            dir.display()
        );
        assert_eq!(says(&child, false), Ok(vec![Own { title: "A".into(), key: None }]));
        assert!(gone("left"));
        // ottospace quits: at once, not at the time limit.
        let began = std::time::Instant::now();
        assert!(says("sleep 60", true).is_err() && began.elapsed() < TIMEOUT);
    }

    /// With the bun of this machine; nothing where there is none.
    #[test]
    fn bun_reads_an_item_of_the_workspace_and_says_what_is_wrong_with_one() {
        // As the tests beside it: a Mac with no bun has nothing to run.
        let Ok(bun) = bun() else { return };
        let dir = Scratch::dir(&format!("ottospace-config-item-{}", std::process::id()));
        let read = |item: &str| {
            let text = format!(
                "import {{ status }} from \"taloplex\";\nstatus(\"CI\", {{ every: \"5m\", id: \"ci\", on: [\"workspace\"], item: {item} }});"
            );
            let all = run(&bun, &text, None, None).unwrap();
            assert_eq!((all.statuses[0].every, all.statuses[0].chars, all.statuses[0].workspace), (300_000, 12, true));
            let mut answers = Answers::kept_in(dir.join("data"));
            (answers.workspace, answers.skills.1) = (Some("app".into()), Some("/code/app".into()));
            super::item(&bun, &text, "ci", answers, &AtomicBool::new(false))
        };
        let said = read("async ({ workspace }) => ({ text: workspace.name, tone: \"warning\", open: \"/a\" })")
            .unwrap()
            .unwrap();
        assert_eq!(
            (said.text.as_str(), said.tone, said.open.as_deref()),
            ("app", Some(own_status::Tone::Warning), Some("/a"))
        );
        assert_eq!(read("() => null"), Ok(None));
        assert_eq!(read("() => ({ text: 1 })"), Err("item: it has no text".into()));
        assert_eq!(read("() => { throw new Error(\"no\"); }"), Err("line 2: no".into()));
        let parts =
            read("() => ({ text: [{ text: \"CPU 9%\", tone: \"error\", dots: [7.6, 100] }, { text: \"GPU\" }] })");
        let said = parts.unwrap().unwrap();
        assert_eq!((said.parts[0].text.as_str(), said.parts.len()), ("CPU 9%", 2));
        assert_eq!((said.parts[0].tone, said.parts[0].dots.as_slice()), (Some(own_status::Tone::Error), &[8, 100][..]));
        assert_eq!(read("() => ({ text: [] })"), Err("item: it has no text".into()));
        for dots in ["[101]", "[1, , 2]", "[null]", "[\"9\"]", "[NaN]", "9"] {
            let dots = read(&format!("() => ({{ text: [{{ text: \"a\", dots: {dots} }}] }})"));
            assert_eq!(dots, Err("item: a part of its text has dots that are not numbers from 0 to 100".into()));
        }
        let every = "import { status } from \"taloplex\";\nstatus(\"A\", { every: \"2s\", item: () => null });";
        assert!(run(&bun, every, None, None).is_err_and(|why| why.starts_with("line 2: status \"A\": its every")));
    }

    /// With the bun of this machine; nothing where there is none.
    #[test]
    fn bun_reads_a_list_of_tags_and_says_what_is_wrong_with_one() {
        let Ok(bun) = bun() else { return };
        let dir = Scratch::dir(&format!("ottospace-config-tags-{}", std::process::id()));
        let read = |list: &str| {
            let text = format!(
                "import {{ tags, workspace }} from \"taloplex\";\ntags(\"Mine\", {{ mark: \"#\", list: {list} }});"
            );
            let all = run(&bun, &text, None, None).unwrap();
            assert_eq!((all.tags[0].title.as_str(), all.tags[0].every), ("Mine", 10_000));
            let mut answers = Answers::kept_in(dir.join("data"));
            (answers.workspace, answers.skills.1) = (Some("app".into()), Some("/code/app".into()));
            tagged(&bun, &text, "Mine", answers, &AtomicBool::new(false))
        };
        let said = read(
            "async () => [{ name: \" atlas \", kind: \"area\", folder: (await workspace.current()).folder, about: { due: \"2027-01-15\" }, links: [{ text: \"app\", open: \"/w\" }] }]",
        );
        let about = [("due".to_string(), "2027-01-15".to_string())].into();
        let links = vec![Link { text: "app".into(), open: "/w".into() }];
        let folder = Some("/code/app".into());
        assert_eq!(
            said,
            Ok(vec![Tag { name: "atlas".into(), kind: Some("area".into()), folder, about, links, ..Tag::default() }])
        );
        assert_eq!(read("() => []"), Ok(vec![]));
        assert_eq!(read("() => [{ name: \"a\", note: \"b\" }]"), Err("tag \"a\": its note is not a full path".into()));
        let marked = "import { tags } from \"taloplex\";\ntags(\"A\", { mark: \"@\", list: () => [] });";
        assert_eq!(run(&bun, marked, None, None), Err("line 2: tags \"A\": its mark is neither # nor ^".into()));
    }

    /// With the bun of this machine; nothing where there is none.
    #[test]
    fn bun_gives_what_lists_say_of_a_tag_and_one_that_hangs_holds_no_other() {
        let Ok(bun) = bun() else { return };
        let dir = Scratch::dir(&format!("ottospace-config-context-{}", std::process::id()));
        let text = "import { shell, tags } from \"taloplex\";\n\
            tags(\"Tickets\", { mark: \"^\", list: () => [{ name: \"T-1\", kind: \"ticket\" }], context: async ({ name, title }) => {\n\
              if (name === \"T-2\") await shell.cmd(\"sleep 60\");\n\
              if (name === \"T-3\") throw new Error(\"no such ticket\");\n\
              return name === \"T-4\" ? null : name === \"T-5\" ? 5 : `${name} ${title}`;\n\
            } });";
        let all = run(&bun, text, None, None).unwrap();
        assert_eq!((all.tags[0].mark, all.tags[0].context), (Mark::PointsAt, true));
        let quits = AtomicBool::new(false);
        let listed = tagged(&bun, text, "Tickets", Answers::kept_in(dir.join("data")), &quits).unwrap();
        assert_eq!(listed[0].kind.as_deref(), Some("ticket"));
        let tag = |name: &str| Tag { name: name.into(), title: Some("Export".into()), ..Tag::default() };
        let asked = ["T-1", "T-2", "T-3", "T-4", "T-5"].map(|name| ("Tickets".to_string(), tag(name)));
        let gave = |text: &str| TagContext { text: Some(text.into()), error: None };
        let failed = |why: &str| TagContext { text: None, error: Some(why.into()) };
        let said = contexts(&bun, text, &asked, Answers::kept_in(dir.join("data")), &quits).unwrap();
        let late = failed("it took too long");
        let nothing = TagContext::default();
        assert_eq!(said, [gave("T-1 Export"), late, failed("no such ticket"), nothing, failed("it gave no text")]);
        // One that never gives the turn back ends with the run.
        let text = "import { tags } from \"taloplex\";\ntags(\"A\", { mark: \"#\", list: () => [], context: () => { for (;;); } });";
        let began = std::time::Instant::now();
        let said = contexts(&bun, text, &[("A".into(), tag("a"))], Answers::kept_in(dir.join("data")), &quits);
        assert!(said.is_err() && began.elapsed() < CONTEXT_TIMEOUT * 2);
    }

    #[test]
    fn what_the_lists_gave_is_read_back_and_goes_with_off() {
        let home = Scratch::dir(&format!("ottospace-config-tags-kept-{}", std::process::id()));
        let lists = vec![("Mine".to_string(), Mark::PartOf, vec![Tag { name: "atlas".into(), ..Tag::default() }])];
        let all = serde_json::json!({ "hash": "a", "lists": lists }).to_string();
        config::write_private(&on_dir(&home), TAGS, all.as_bytes()).unwrap();
        assert_eq!(kept_tags(&home).map(|kept| (kept.hash, kept.lists)), Some(("a".into(), lists)));
        turn_off(&home).unwrap();
        assert!(kept_tags(&home).is_none());
    }

    #[test]
    fn bun_says_what_a_file_registers_or_the_line_it_fails_at() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let import = "import { command } from \"taloplex\";\n";
        let own = |title: &str, key: Option<&str>| Own { title: title.into(), key: key.map(Into::into) };
        let said = |text: &str| run(&bun, text, None, None).map(|all| all.commands);
        let two = "console.log('{}');\ncommand(\"Toggle Dock\", async () => {});\ncommand(\"Two\", () => {});";
        assert_eq!(said(&format!("{import}{two}")), Ok(vec![own("Toggle Dock", None), own("Two", None)]));
        let twice = format!("{import}command(\"A\", () => {{}});\ncommand(\"A\", () => {{}});");
        assert_eq!(said(&twice), Err("line 3: command \"A\" is there twice".into()));
        let keyed = |keys: [&str; 2]| {
            let [a, b] = keys.map(|key| format!("() => {{}}, {{ key: \"{key}\" }}"));
            said(&format!("{import}command(\"A\", {a});\ncommand(\"B\", {b});"))
        };
        let both = Ok(vec![own("A", Some("cmd-ctrl-y")), own("B", Some("cmd-ctrl-shift-y"))]);
        assert_eq!(keyed(["ctrl-cmd-y", "shift-cmd-ctrl-y"]), both);
        assert_eq!(
            keyed(["cmd-ctrl-y", "ctrl-cmd-y"]),
            Err("line 3: command \"B\": cmd-ctrl-y is the key of \"A\"".into())
        );
        assert!(
            keyed(["cmd-y", "cmd-ctrl-y"]).is_err_and(|why| why.starts_with("line 2: command \"A\": its key is not"))
        );
        let odd = said(&format!("{import}command(\"A\", () => {{}}, {{ key: [\"cmd-ctrl-y\"] }});"));
        assert!(odd.is_err_and(|why| why.starts_with("line 2: ")), "no text");
        assert!(said("const a = ;").is_err_and(|why| why.starts_with("line 1: ")));
        // The rest is each bun's own words; the folder it ran in is never among them.
        let missing = said("import x from \"./x\";\nx();").unwrap_err();
        assert!(
            missing.starts_with("Cannot find module './x' ") && !missing.contains("ottospace-config-"),
            "{missing}"
        );
        assert!(said("import x from \"left-pad\";\nx();").is_err_and(|why| why.contains("left-pad")));
        assert_eq!(said("process.exit(0)"), Err("it ended before it was done".into()));
        // A command: run alone, from the home folder, its failure at the line that asked.
        let dir = Scratch::dir(&format!("ottospace-config-ts-call-{}", std::process::id()));
        let file = dir.join("ran").display().to_string();
        let calls = format!(
            "import {{ command, shell }} from \"taloplex\";
command(\"Write\", async () => {{
  const {{ out, code }} = await shell.cmd(\"pwd; exit 3\", {{ ok: [3] }});
  await shell.cmd(`printf '%s' '${{out.trim()}} ${{code}}' > '{file}'`);
}});
command(\"Fail\", async () => {{ await shell.cmd(\"echo no >&2; exit 2\"); }});
command(\"Slow\", async () => {{ await shell.cmd(\"sleep 30\", {{ timeout: 0.2 }}); }});
command(\"Loud\", () => {{ for (let i = 0; i < 40; i++) console.log(\"x\".repeat(100000)); }});
command(\"Left\", () => shell.cmd(\"kill -9 $$\"));
command(\"Alone\", () => {{ shell.cmd(\"exit 4\"); }});
command(\"Codes\", async () => {{
  const code = (line) => shell.cmd(line).catch((failure) => failure.code);
  const late = await shell.cmd(\"sleep 30\", {{ timeout: 0.2 }}).catch((failure) => failure);
  await new Promise((next) => setTimeout(next, 200));
  throw new Error([await code(\"exit 2\"), await code(\"kill -9 $$\"), await code(\"echo \\0\"), late.code].join());
}});"
        );
        let call = |title: &str| {
            let answers = Answers::kept_in(dir.join("data"));
            run(&bun, &calls, Some((title, answers)), Some(&AtomicBool::new(false))).map(drop)
        };
        assert_eq!((said(&calls).map(|all| all.len()), std::fs::exists(&file).unwrap()), (Ok(7), false));
        assert_eq!(call("Write"), Ok(()));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{} 3", config::user_home()));
        assert_eq!(call("Loud"), Ok(()), "more than is read");
        assert_eq!(call("Alone"), Err("line 10: `exit 4` ended with 4".into()), "nothing awaits it");
        assert_eq!(call("Fail"), Err("line 6: `echo no >&2; exit 2` ended with 2: no".into()));
        assert_eq!(call("Slow"), Err("line 7: `sleep 30` took longer than 0.2 seconds".into()));
        assert_eq!(call("Codes"), Err("line 15: failed,failed,failed,timeout".into()));
        // `() => shell.cmd(…)` is a tail call: no line is known.
        assert!(call("Left").is_err_and(|why| why.starts_with("`kill -9 $$` did not run")));
        assert_eq!(call("Other"), Err("config.ts did not register it this time".into()));
    }

    /// A section lists the tasks the main loop gives, as they are at each read; one that does not answer is no wait for good.
    #[test]
    fn a_section_reads_the_tasks_of_the_main_loop_and_gives_up_on_one_that_does_not_answer() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-tasks-{}", std::process::id()));
        let text = "import { section, tasks } from \"taloplex\";\nsection(\"Mine\", { icon: \"list\", rows: async () => (await tasks.list()).map(({ title }) => ({ title })) });";
        let (asks, asked) = channel::<Asked>();
        let read = |most| {
            let mut answers = Answers::kept_in(dir.join("data"));
            answers.model = of_model(asks.clone(), || {}, most);
            rows(&bun, text, ("Mine", &[]), answers, &AtomicBool::new(false))
        };
        let late = read(Duration::from_millis(50));
        assert_eq!(late, Err("line 2: tasks.list: unavailable".into()));
        // The question given up on: its answer goes nowhere.
        let (_, answer, until) = asked.try_recv().unwrap();
        assert!(Instant::now() > until && answer.send(Ok("[]".into())).is_err());
        let main = std::thread::spawn(move || {
            for title in ["One", "Two"] {
                let (ask, answer, _) = asked.recv().unwrap();
                assert_eq!(ask, Ask::Tasks);
                answer.send(Ok(serde_json::json!([{ "title": title }]).to_string())).unwrap();
            }
        });
        for title in ["One", "Two"] {
            let said = read(Duration::from_secs(3)).unwrap();
            assert_eq!(said.iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), [title]);
        }
        main.join().unwrap();
        // The file's top level, which a client may run, gets none.
        let top = "import { tasks } from \"taloplex\";\nawait tasks.list();";
        assert!(run(&bun, top, None, None).is_err_and(|why| why.contains("tasks.list: only in a command")));
    }

    /// In a text at any depth, the token alone: not half an escape of its JSON (a backspace is `\\b`).
    #[test]
    fn a_windows_title_and_a_setting_hide_the_token_too() {
        let dir = Scratch::dir("config-ts-hides");
        let one = Listed {
            id: 7,
            identifier: None,
            app: "Made Up".into(),
            title: "http://mac:7878/made-up-token/ a \"b\"".into(),
            frame: ottospace_core::ax::Frame { x: 0., y: 0., w: 9., h: 9. },
            front: true,
        };
        let answers = Answers {
            windows: Box::new(move || vec![one.clone()]),
            token: Box::new(|| "made-up-token".into()),
            notes: (Some("/notes/made-up-token".into()), Some("made-up-token.md".into())),
            ..Answers::kept_in(dir.to_path_buf())
        };
        let said = answers.answer(Ok(Ask::Windows), false, &|| false)["value"].as_str().expect("a list").to_string();
        let said: serde_json::Value = serde_json::from_str(&said).expect("JSON");
        let title = said[0]["title"].as_str().expect("a title");
        assert!(title.starts_with("http://mac:7878/") && !title.contains("made-up") && title.ends_with("a \"b\""));
        for setting in [Setting::NotesDir, Setting::TodoNote] {
            let said = answers.answer(Ok(Ask::Setting(setting)), false, &|| false).to_string();
            assert!(said.contains("value") && !said.contains("made-up"), "{said}");
        }
    }

    #[test]
    fn a_list_hides_the_token_and_stays_json() {
        let token = format!("b{}", "a".repeat(63));
        let across = format!("\u{8}{}", "a".repeat(63));
        let mut said =
            serde_json::json!([{ "title": across, "card": 7, "questions": [{ "question": format!("/v1/{token}/") }] }]);
        hide(&mut said, &token);
        let hidden = format!("/v1/{}/", crate::pass::HIDDEN);
        assert_eq!(said, serde_json::json!([{ "title": across, "card": 7, "questions": [{ "question": hidden }] }]));
    }

    /// A section's rows as its file gives them, or what is wrong with them. With the bun of this machine.
    #[test]
    fn a_section_gives_rows_or_says_what_is_wrong() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-rows-{}", std::process::id()));
        let file = |rows: &str| {
            format!(
                "import {{ open, section, skills, workspace }} from \"taloplex\";\nsection(\"Mine\", {{ icon: \"book\", rows: async () => {rows} }});"
            )
        };
        let read = |text: &str, title: &str| {
            let mut answers = Answers::kept_in(dir.join("data"));
            (answers.workspace, answers.skills.1) = (Some("flow".into()), Some("/code/flow".into()));
            rows(&bun, text, (title, &[]), answers, &AtomicBool::new(false))
        };
        let all = run(&bun, &file("[]"), None, None).unwrap();
        assert_eq!((all.commands.len(), all.sections.len()), (0, 1), "the check runs no rows");
        assert_eq!(read(&file("[]"), "Other"), Err("config.ts did not register it this time".into()));
        let good = "[{ title: (await workspace.current()).name, rows: (await skills.list()).concat({ title: \"a\", open: \"/a.md\", tone: \"dim\" }) }]";
        let said = read(&file(good), "Mine").unwrap();
        let under = said[0].rows.clone().unwrap();
        assert_eq!((said[0].title.as_str(), under[0].open.as_deref()), ("flow", Some("/a.md")));
        let cut = read(&file("[{ title: \"a🎉\".slice(0, 2), hover: \"🎉\".slice(1) }]"), "Mine").unwrap();
        assert_eq!(cut[0].title, "a\u{fffd}", "half an emoji fails nothing");
        let why = |rows: &str| read(&file(rows), "Mine").unwrap_err();
        assert!(why("3").ends_with("rows: they are not a list"));
        assert!(
            why("[{ title: \"a\", open: \"a.md\" }]")
                .ends_with("row \"a\": its open is neither a full path nor a page")
        );
        assert!(
            why("[Array.from({ length: 9 }).reduce((rows) => ({ title: \"a\", rows: [rows] }), { title: \"b\" })]")
                .contains("more than eight deep")
        );
        assert!(why("Array.from({ length: 3001 }, () => ({ title: \"a\" }))").contains("more than 3,000"));
        let rich = "[{ title: \"a\", icon: { emoji: \"🛰️\" }, facts: [{ icon: \"pin\" }, { text: \"3d late\", tone: \"error\" }], rows: \"later\", count: 4 }, { title: \"b\", check: true, icon: { file: \"b.md\" } }, { task: 7 }]";
        let rich = read(&file(rich), "Mine").unwrap();
        assert_eq!((rich[0].later, rich[0].count, rich[0].rows.as_deref()), (true, Some(4), Some(&[][..])));
        assert_eq!((rich[0].facts.len(), rich[1].check, rich[2].task), (2, Some(true), Some(7)));
        assert!(why("[{ title: \"a\", facts: [{}] }]").ends_with("row \"a\": a fact has no text"));
        assert!(why("[{ title: \"a\", icon: \"book\" }]").contains("its icon is none of link, web, "));
        assert!(why("[{ title: \"a\", check: true, rows: [] }]").ends_with("a heading has no check"));
        assert!(why("{ await open.file(\"/a.md\"); }").ends_with("open.file: unavailable"), "nobody pressed it");
        let wrong = run(&bun, &file("[]").replace("book", "nope"), None, None).unwrap_err();
        assert!(wrong.starts_with("line 2: section \"Mine\": its icon is none of "), "{wrong}");
    }

    /// `forRepo`: its layers say their repository, and nothing after it does. With the bun of this machine.
    #[test]
    fn what_is_for_one_repository_says_so() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-repo-{}", std::process::id()));
        std::fs::create_dir(dir.join("web")).unwrap();
        std::os::unix::fs::symlink(dir.join("web"), dir.join("link")).unwrap();
        let said = |text: &str| {
            let text =
                format!("import {{ cityLayer, command, forRepo }} from \"taloplex\";\nconst pins = () => [];\n{text}");
            run(&bun, &text, None, None)
        };
        let only = |folder: &str| {
            let text =
                format!("forRepo(\"{folder}\", () => cityLayer(\"A\", {{ pins }}));\ncityLayer(\"B\", {{ pins }});");
            let all = said(&text).unwrap().layers;
            assert_eq!((all.len(), &all[1].repo), (2, &None));
            all[0].repo.clone().unwrap()
        };
        let web = dir.join("web").canonicalize().unwrap().to_str().unwrap().to_string();
        assert_eq!(only(dir.join("link").to_str().unwrap()), web);
        assert_eq!(only("~/not/there/"), format!("{}/not/there", std::env::var("HOME").unwrap()));
        // Read for the repository it was picked in, never for the one its link leads to now.
        let text = format!(
            "import {{ cityLayer, forRepo }} from \"taloplex\";\nforRepo(\"{web}\", () => cityLayer(\"A\", {{ pins: () => [] }}));"
        );
        let read = |only: &str| {
            let answers = Answers::kept_in(dir.join("data"));
            pins(&bun, &text, "A", ([&web, "web", only], None), answers, &AtomicBool::new(false)).map(|pins| pins.len())
        };
        assert_eq!(read(&web), Ok(0));
        assert!(read("/code/other").unwrap_err().ends_with("config.ts did not register it this time"));
        let why = |text: &str| said(text).map(|_| ()).unwrap_err();
        assert!(why("forRepo(\"web\", () => {});").ends_with("its folder is not a full path, or one from ~/"));
        assert!(why("forRepo(\"/a\", async () => {});").ends_with("what it adds is async"));
        assert!(why("forRepo(\"/a\", () => forRepo(\"/b\", () => {}));").ends_with("it is in another forRepo"));
        assert!(
            why("forRepo(\"/a\", () => command(\"A\", () => {}));")
                .ends_with("forRepo takes city layers alone for now")
        );
    }

    /// A layer's button runs by its name, whatever the order this run, before the read. With the bun of this machine.
    #[test]
    fn a_layers_button_runs_by_name_and_then_it_is_read() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-act-{}", std::process::id()));
        let read = |actions: &str| {
            let text = format!(
                "import {{ cityLayer }} from \"taloplex\";\nlet said = \"\";\ncityLayer(\"Mine\", {{ actions: {{ {actions} }}, pins: (repo) => [{{ path: repo.name + said }}] }});"
            );
            let answers = Answers::kept_in(dir.join("data"));
            pins(&bun, &text, "Mine", (["/code/flow", "flow", ""], Some("One")), answers, &AtomicBool::new(false))
                .map(|pins| pins[0].path.clone())
        };
        let (one, two) = ("One: (repo) => { said = \"1\"; repo.name = \"other\" }", "Two: () => { said = \"2\" }");
        assert_eq!(read(&format!("{one}, {two}")).as_deref(), Ok("flow1"));
        assert_eq!(read(&format!("{two}, {one}")).as_deref(), Ok("flow1"));
        assert!(read(two).unwrap_err().ends_with("config.ts did not register its action \"One\" this time"));
        assert!(
            read("\"One\": () => 1, \"One \": () => 2").unwrap_err().ends_with("its action \"One\" is there twice")
        );
    }

    /// Taloplex's own Skills, of a made-up home and a workspace with a skill of its own: links, copies alike and not, one unread.
    #[test]
    fn the_built_in_skills_are_by_scope_then_by_who_loads_them_one_row_a_name() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-skills-{}", std::process::id()));
        let (user, app) = (dir.join("user"), dir.join("app"));
        let skill = |folder: PathBuf, text: &str| {
            std::fs::create_dir_all(&folder).unwrap();
            let name = folder.file_name().unwrap().to_string_lossy().into_owned();
            std::fs::write(folder.join("SKILL.md"), format!("---\nname: {name}\ndescription: {text}\n---\n")).unwrap();
        };
        skill(app.join(".claude/skills/ship"), "Ships.");
        // One folder, linked; two copies alike; two that are not; Codex's alone, though in both its folders.
        skill(user.join(".agents/skills/tidy"), "Tidies.");
        std::fs::create_dir_all(user.join(".claude/skills")).unwrap();
        std::os::unix::fs::symlink(user.join(".agents/skills/tidy"), user.join(".claude/skills/tidy")).unwrap();
        for (at, text) in [(".agents", "Same."), (".claude", "Same.")] {
            skill(user.join(at).join("skills/alike"), text);
        }
        for (at, text) in [(".codex", "Old."), (".claude", "New.")] {
            skill(user.join(at).join("skills/voice"), text);
        }
        for at in [".agents", ".codex"] {
            skill(user.join(at).join("skills/tour"), "Tours.");
        }
        // One that does not read, and a copy of `half` that does not.
        skill(user.join(".claude/skills/half"), "Reads.");
        for name in ["broken", "half"] {
            let folder = user.join(".codex/skills").join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("SKILL.md"), [0xff]).unwrap();
        }
        skill(user.join(".codex/skills/Zed"), "Last.");
        let read = |here: Option<PathBuf>| {
            let mut answers = Answers::kept_in(dir.join("data"));
            answers.workspace = here.as_ref().map(|_| "app".into());
            answers.skills = (Some(Globals::of_home(&user)), here);
            rows(&bun, BUILT_INS, ("Skills", &[]), answers, &AtomicBool::new(false)).unwrap()
        };
        let titles = |rows: &[Row]| rows.iter().map(|row| row.title.clone()).collect::<Vec<_>>();
        let all = read(Some(app.clone()));
        assert_eq!((titles(&all), titles(&read(None))), (vec!["app".into(), "Global".into()], vec!["Global".into()]));
        let under = |row: &Row| row.rows.clone().unwrap_or_default();
        assert_eq!(
            (titles(&under(&all[0])), titles(&under(&under(&all[0])[0]))),
            (vec!["Claude Code only".into()], vec!["ship".into()])
        );
        let global = under(&all[1]);
        assert_eq!(titles(&global), ["Common", "Codex only"], "none for a runner with none of its own");
        let common = under(&global[0]);
        assert_eq!(titles(&common), ["alike", "half", "tidy", "voice"]);
        let hover = |row: &Row| row.hover.clone().unwrap_or_default();
        assert!(common.iter().all(|row| row.runners.len() == 2), "{common:?}");
        let (alike, half, tidy, voice) = (&common[0], &common[1], &common[2], &common[3]);
        assert_eq!((half.tone, half.detail.as_deref()), (Some(Tone::Error), Some("can't read")), "said while folded");
        assert!(half.rows.is_some() && hover(half).contains("Can't read: "), "{half:?}");
        assert!(tidy.tone.is_none(), "a link is not dim");
        assert!(alike.rows.is_none() && hover(alike).matches("SKILL.md").count() == 2, "{alike:?}");
        assert!(tidy.open.as_ref().is_some_and(|file| file.ends_with(".agents/skills/tidy/SKILL.md")), "{tidy:?}");
        assert!(
            hover(tidy).starts_with("Tidies.\n")
                && hover(tidy).contains("\nLinked into ")
                && hover(tidy).ends_with("/user/.claude/skills"),
            "{tidy:?}"
        );
        assert_eq!((voice.detail.as_deref(), voice.folded, voice.open.is_none()), (Some("differs"), true, true));
        let copies = under(voice);
        let of: Vec<_> = copies.iter().map(|copy| (copy.runners.join(" "), hover(copy).starts_with("New."))).collect();
        assert_eq!(of, [("claude".to_string(), true), ("codex".into(), false)]);
        assert!(copies.iter().all(|copy| copy.open.is_some()));
        let codex = under(&global[1]);
        assert_eq!(titles(&codex), ["broken", "tour", "Zed"], "case ignored");
        assert_eq!((codex[0].tone, codex[0].detail.as_deref()), (Some(Tone::Error), Some("can't read")));
        assert!(hover(&codex[0]).contains("Can't read: "), "{:?}", codex[0]);
    }

    /// Taloplex's own Projects, of a made-up notes folder, as the Rust one lists it.
    #[test]
    fn the_built_in_projects_lists_the_notes_and_reads_a_folder_once_it_is_open() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-projects-{}", std::process::id()));
        let write = |path: &str, text: &str| {
            let file = dir.join("notes").join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        write(
            "weekly/now.md",
            "- [ ] plain\n# To-dos\n- [x] done\n* [ ] starred\n```\n- [ ] code\n```\n## Backlog ##\n1. [ ] later\n",
        );
        write(
            "projects/atlas/README.md",
            "---\npriority: p1 # soon\ndue: \"2020-01-15\"\nicon: 🛰️\n---\n```\n# no\n```\n# Atlas\n",
        );
        write("projects/atlas/ai/summary.md", "# Summary\n");
        write("projects/atlas/file10.txt", "");
        write("projects/atlas/file9.txt", "");
        write("projects/beacon.md", "---\ndue: soon\n---\nNo heading\n");
        write("projects/old/log.md", "# Not its title\n");
        write("areas/ci.md", "# CI health\n");
        write("resources/guide/a.md", "# A\n");
        write("resources/style.txt", "");
        std::os::unix::fs::symlink("/etc", dir.join("notes/projects/linked")).unwrap();
        // Long quiet: the folder and its one note.
        let past = std::time::SystemTime::now() - Duration::from_secs(40 * 86_400);
        for path in ["notes/projects/old/log.md", "notes/projects/old"] {
            std::fs::File::open(dir.join(path)).unwrap().set_modified(past).unwrap();
        }
        let listed = |unfolded: &[&str], pattern: &str| {
            let mut answers = Answers::kept_in(dir.join("data"));
            answers.notes = (Some(dir.join("notes").display().to_string()), Some(pattern.into()));
            let task = |id, needs_you| ottospace_core::projects::ListedTask { id, needs_you };
            let tasks = vec![task(4, true), task(5, false)];
            answers.projects.0 = vec![Named { name: "CI".into(), listed: true, focused: false, tasks }];
            answers.model = Box::new(|ask| {
                match ask {
                Ask::Tasks => Ok(serde_json::json!([
                    { "id": 4, "group": "needs_you", "repo": "/code/app" }, { "id": 5, "group": "sleeping", "repo": null },
                ])
                .to_string()),
                _ => Err(Refused::Unavailable),
            }
            });
            let unfolded: Vec<String> = unfolded
                .iter()
                .map(|path| {
                    if path.contains('/') {
                        dir.join("notes").join(path).display().to_string()
                    } else {
                        path.to_string()
                    }
                })
                .collect();
            rows(&bun, BUILT_INS, ("Projects (config.ts)", &unfolded), answers, &AtomicBool::new(false))
        };
        let read = |unfolded: &[&str], pattern: &str| {
            listed(unfolded, pattern)
                .map(|all| all.into_iter().map(|row| (row.title, row.rows.unwrap_or_default())).collect::<Vec<_>>())
        };
        let titles = |rows: &[Row]| rows.iter().map(|row| row.title.clone()).collect::<Vec<_>>();
        let all = read(&["Quiet", "Resources"], "weekly/now.md").unwrap();
        let heads: Vec<_> = all.iter().map(|(title, rows)| (title.as_str(), titles(rows).join(" "))).collect();
        let want = [
            ("To do", "plain starred Backlog"),
            ("Active", "Atlas beacon"),
            ("Quiet", "old"),
            ("Areas", "CI health"),
            ("Resources", "guide style.txt"),
        ];
        assert_eq!(heads, want.map(|(title, rows)| (title, rows.to_string())));
        assert!(all[0].1[2].folded && all[0].1[0].check == Some(false), "a backlog starts folded");
        let (atlas, beacon, ci) = (&all[1].1[0], &all[1].1[1], &all[3].1[0]);
        assert!(atlas.later && atlas.facts[1].text.ends_with("d late") && atlas.facts[0].text == "P1", "{atlas:?}");
        assert!(beacon.open.is_some() && beacon.hover.as_ref().is_some_and(|tip| tip.contains("cannot read due")));
        assert_eq!((ci.facts[0].text.as_str(), ci.later), ("1 needs you +1", true), "its tag in any case");
        assert!(ci.hover.as_ref().is_some_and(|tip| tip.starts_with("1 needs you · 1 running · last used")), "{ci:?}");
        let open = read(&["projects/atlas", "projects/atlas/ai", "areas/ci.md"], "weekly/now.md").unwrap();
        let under = |row: &Row| row.rows.clone().unwrap_or_default();
        let atlas = under(&open[1].1[0]);
        assert_eq!(titles(&atlas), ["README.md", "ai", "file9.txt", "file10.txt"]);
        assert_eq!(titles(&under(&atlas[1])), ["summary.md"]);
        let ci = under(&open[3].1[0]);
        assert_eq!((ci[0].title.as_str(), ci[1].task, ci[2].task), ("ci.md", Some(4), Some(5)));
        assert_eq!((ci[1].detail.as_deref(), ci[2].detail.as_deref()), (Some("app"), None), "its repository");
        // A wrong to-do note hides no project.
        let wrong = read(&[], "../out.md").unwrap();
        assert_eq!(titles(&wrong[0].1), ["todo_note is a path inside your notes folder"]);
        assert_eq!(
            (titles(&wrong[1].1), wrong.len(), titles(&wrong[2].1).len()),
            (vec!["Atlas".into(), "beacon".into()], 5, 0)
        );
        std::fs::write(dir.join("notes/weekly/odd.md"), b"- [ ] \xff\n").unwrap();
        assert_eq!(read(&[], "weekly/odd.md").unwrap()[0].1[0].tone, Some(Tone::Error), "no text");
        // Names as `explorer::natural` orders them; headings as the note has them, a bare one ending the last.
        for (name, title) in [("b", "Éclair"), ("c", "Zulu"), ("d", "zulu 10"), ("e", "zulu 2")] {
            write(&format!("areas/{name}.md"), &format!("# {title}\n"));
        }
        write("areas/atlas.md", "# Of a project's name\n");
        write("weekly/heads.md", "## 2027\n- [ ] a\n## 2026\n- [ ] b\n##\n- [ ] c\n");
        let more = read(&[], "weekly/heads.md").unwrap();
        assert_eq!(titles(&more[0].1), ["c", "2027", "2026"]);
        let areas = ["CI health", "Of a project's name", "Zulu", "zulu 2", "zulu 10", "Éclair"];
        assert_eq!(titles(&more[3].1), areas);
        // A press ticks its to-do alone, and what it read before it moved ticks none.
        write("weekly/tick.md", "\u{feff}# To do\r\n- [ ] same\r\n- [ ] one [ ] two\r\n- [ ] same\r\n");
        let text = || std::fs::read_to_string(dir.join("notes/weekly/tick.md")).unwrap();
        let boxes = read(&[], "weekly/tick.md").unwrap().remove(0).1;
        let run = |act: &Act, last: serde_json::Value, pattern: &str, unsaved: bool| {
            let mut answers = Answers::kept_in(dir.join("data"));
            answers.notes = (Some(dir.join("notes").display().to_string()), Some(pattern.into()));
            answers.open = Some(Box::new(|_| ()));
            answers.model = Box::new(move |ask| match ask {
                Ask::Write { file, within, text, was } => {
                    super::write(&file, &within, &text, was.as_deref(), |_| unsaved).map(|()| "null".into())
                }
                _ => Err(Refused::Unavailable),
            });
            let with = [act.with.clone(), vec![last]].concat();
            let pressed = serde_json::json!({ "run": act.run, "with": with }).to_string();
            press(&bun, BUILT_INS, "Projects (config.ts)", &pressed, answers, &AtomicBool::new(false))
        };
        let click =
            |row: &Row, done: bool, unsaved: bool| run(row.press.as_ref().unwrap(), done.into(), "todo.md", unsaved);
        assert_eq!(titles(&boxes), ["same", "one [ ] two", "same"]);
        assert_eq!(click(&boxes[1], true, true), Err("It has unsaved changes: save them first".into()));
        assert_eq!((click(&boxes[2], true, false), click(&boxes[1], true, false)), (Ok(()), Ok(())));
        assert_eq!(text(), "\u{feff}# To do\r\n- [ ] same\r\n- [x] one [ ] two\r\n- [x] same\r\n");
        let after = read(&[], "weekly/tick.md").unwrap().remove(0).1;
        assert_eq!((titles(&after), &after[0].key), (vec!["same".into()], &boxes[0].key));
        assert_eq!(click(&boxes[2], false, false), Ok(()));
        write("weekly/tick.md", "# To do\n- [ ] new\n- [ ] newer\n- [ ] same\n- [ ] one [ ] two\n- [ ] same\n");
        assert!(click(&boxes[0], true, false).unwrap_err().contains("is not where it was"));
        assert_eq!(click(&boxes[1], true, false), Ok(()), "the only one of its words");
        // One of the same words under another heading is another.
        write("weekly/tick.md", "## Client A\n- [ ] Invoice\n");
        let invoice = read(&[], "weekly/tick.md").unwrap().remove(0).1.remove(0).rows.unwrap().remove(0);
        write("weekly/tick.md", "## Client B\n- [ ] Invoice\n");
        assert!(click(&invoice, true, false).unwrap_err().contains("is not where it was"));
        // What is typed for an action of a heading, a row or the section: a to-do after the last of its own, other words
        // for one, and what is made in your notes.
        let act = |actions: &[Offer], title: &str| {
            actions.iter().find(|offer| offer.title == title).and_then(|offer| offer.press.clone()).unwrap()
        };
        let says = |file: &str| std::fs::read_to_string(dir.join("notes").join(file)).unwrap();
        let all = listed(&[], "weekly/add.md").unwrap();
        let (to_do, areas) = (&all[0], all.iter().find(|row| row.title == "Areas").unwrap());
        assert!(to_do.rows.as_ref().unwrap().is_empty(), "there to add to");
        let new = |words: &str| run(&act(&to_do.actions, "New to-do"), words.into(), "weekly/add.md", false);
        assert_eq!(new("first"), Ok(()));
        assert_eq!(says("weekly/add.md"), "# To do\n\n- [ ] first\n");
        for (was, now) in [
            (
                "# Week\r\n\r\n## To-dos\r\n- [x] a\r\n\r\n## Log\r\nb",
                "# Week\r\n\r\n## To-dos\r\n- [x] a\r\n- [ ] new\r\n\r\n## Log\r\nb",
            ),
            ("Words", "Words\n\n## To do\n\n- [ ] new\n"),
            ("# To do\n\nWords\n", "# To do\n\nWords\n\n- [ ] new\n"),
        ] {
            write("weekly/add.md", was);
            assert_eq!((new("new"), says("weekly/add.md")), (Ok(()), now.to_string()));
        }
        write("weekly/add.md", "# To do\n```\n");
        assert!(new("lost").unwrap_err().contains("not closed"));
        write("weekly/add.md", "# To do\r\n1. [ ] call $& Sam  \r\n");
        let row = listed(&[], "weekly/add.md").unwrap().remove(0).rows.unwrap().remove(0);
        assert_eq!(run(&act(&row.actions, "Edit…"), "ring $& Al".into(), "weekly/add.md", false), Ok(()));
        assert_eq!(says("weekly/add.md"), "# To do\r\n1. [ ] ring $& Al  \r\n");
        // An Edit that changes nothing leaves the line as it is; one too long to be typed has none.
        let spaced = "- [ ] two  spaces\n";
        write("weekly/add.md", &format!("{spaced}- [ ] {}\n", "é".repeat(501)));
        let rows = listed(&[], "weekly/add.md").unwrap().remove(0).rows.unwrap();
        assert_eq!(run(&act(&rows[0].actions, "Edit…"), "two spaces".into(), "weekly/add.md", false), Ok(()));
        assert!(says("weekly/add.md").starts_with(spaced));
        assert_eq!(rows[1].actions.iter().map(|offer| offer.title.as_str()).collect::<Vec<_>>(), ["Start a task…"]);
        let whole = serde_json::to_string(&act(&rows[1].actions, "Start a task…").with).unwrap();
        assert!(whole.contains(&"é".repeat(501)), "what to do is not cut");
        // One that would not be read after is not written.
        write("weekly/add.md", &"a\n".repeat(128 * 1024 - 2));
        assert!(new("milk").unwrap_err().contains("over 256 KB"));
        let typed =
            |actions: &[Offer], title: &str, line: &str| run(&act(actions, title), line.into(), "todo.md", false);
        assert_eq!(typed(&areas.actions, "New area…", "On call: Été"), Ok(()));
        assert_eq!(says("areas/on-call-été/README.md"), "# On call: Été\n\n");
        assert!(typed(&areas.actions, "New area…", "Beacon").unwrap_err().contains("of that name"), "a project's");
        assert!(typed(&areas.actions, "New area…", "2027").unwrap_err().contains("with a letter"));
        let atlas = all[1].rows.as_ref().unwrap().iter().find(|row| row.title == "Atlas").unwrap();
        assert_eq!(typed(&atlas.actions, "New note…", "Launch plan"), Ok(()));
        assert_eq!(says("projects/atlas/launch-plan.md"), "# Launch plan\n\n");
        assert!(typed(&atlas.actions, "New note…", "launch plan").is_err(), "there is one");
        assert_eq!(typed(&atlas.actions, "New folder…", "Mock ups"), Ok(()));
        assert!(dir.join("notes/projects/atlas/Mock ups").is_dir());
        assert!(typed(&atlas.actions, "New folder…", "../out").is_err() && !dir.join("notes/projects/out").exists());
        // A note's links come first, each to what is there.
        write(
            "projects/atlas/README.md",
            "---\nlinks:  # code\n  - ../../areas   # ours\n\n  - 'https://example.com/a b'\n  - ~/nowhere-made-up\nicon: 🛰️\n---\n# Atlas\n",
        );
        write(
            "projects/beacon.md",
            "---\nlinks: [\"../areas/ci.md\", https:///x, https://example.com/c#d]\n---\n# Beacon\n",
        );
        let linked = read(&["projects/atlas", "projects/beacon.md"], "todo.md").unwrap();
        let links = |title: &str| {
            let rows = linked.iter().flat_map(|(_, rows)| rows).find(|row| row.title == title).map(under).unwrap();
            let rows = rows.into_iter().filter(|row| row.detail.as_deref() == Some("↗"));
            rows.map(|row| (row.title, row.open.unwrap_or_default())).collect::<Vec<_>>()
        };
        let real = |path: &str| dir.join("notes").join(path).canonicalize().unwrap().display().to_string();
        let want = [
            ("areas".to_string(), format!("{}/", real("areas"))),
            ("example.com/a b".into(), "https://example.com/a b".into()),
            ("~/nowhere-made-up".into(), String::new()),
        ];
        assert_eq!(links("Atlas"), want);
        let want = [
            ("ci.md".to_string(), real("areas/ci.md")),
            ("https:///x".into(), String::new()),
            ("example.com/c#d".into(), "https://example.com/c#d".into()),
        ];
        assert_eq!(links("Beacon"), want);
        let atlas = linked.iter().flat_map(|(_, rows)| rows).find(|row| row.title == "Atlas").map(under).unwrap();
        let gone = atlas.iter().find(|row| row.title == "~/nowhere-made-up").unwrap();
        assert_eq!(click(gone, true, false), Err("Nothing is there: change it in the note".into()));
        // Its week is ISO's, as the Rust one has it.
        let now = crate::local_days(crate::now_ms());
        let week = ottospace_core::todo::note_on("weekly/{year}-w{week} {date}.md", now).unwrap();
        write(&week, "- [ ] this week\n");
        assert_eq!(titles(&read(&[], "weekly/{year}-w{week} {date}.md").unwrap()[0].1), ["this week"]);
    }

    #[test]
    fn a_file_is_written_only_as_it_was_read_and_in_its_folder() {
        let dir = Scratch::dir(&format!("ottospace-config-ts-write-{}", std::process::id()));
        std::os::unix::fs::symlink("/tmp", dir.join("out")).unwrap();
        let within = dir.display().to_string();
        let put = |name: &str, text: &str, was: Option<&str>| {
            write(&format!("{within}/{name}"), &within, text, was, |path| path.ends_with("open.md"))
        };
        assert_eq!(put("a/b/new.md", "one", Some("x")), Err(Refused::Changed));
        assert!(!dir.join("a").exists(), "no folder for a file that was to be there");
        assert_eq!((put("a/b/new.md", "one", None), put("a/b/new.md", "two", None)), (Ok(()), Err(Refused::Changed)));
        assert_eq!(
            (put("a/b/new.md", "two", Some("x")), put("a/b/new.md", "two", Some("one"))),
            (Err(Refused::Changed), Ok(()))
        );
        assert_eq!(std::fs::read_to_string(dir.join("a/b/new.md")).unwrap(), "two");
        for name in ["../x.md", "out/x.md", "a/../../x.md", "out", "a", ""] {
            assert_eq!(put(name, "no", None), Err(Refused::BadInput), "{name}");
        }
        assert_eq!(put("open.md", "no", None), Err(Refused::Unsaved));
        assert_eq!((put("empty.md", "", None), put("empty.md", "", None)), (Ok(()), Err(Refused::Changed)));
        assert!(dir.join("empty.md").exists());
        assert_eq!(write("/etc/x", &within, "no", None, |_| false), Err(Refused::BadInput));
    }

    /// With the bun of this machine; nothing where there is none.
    #[test]
    fn a_command_keeps_json_and_sees_the_windows_only_as_it_runs() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let dir = Scratch::dir(&format!("ottospace-config-ts-asks-{}", std::process::id()));
        let call = |text: &str| {
            let zoom = Listed {
                id: 7,
                identifier: Some("zm.main".into()),
                app: "us.zoom.xos".into(),
                title: "Weekly\n🎡".into(),
                frame: ottospace_core::ax::Frame::new(0., 25., 800., 600.),
                front: true,
            };
            let mut answers = Answers::kept_in(dir.join("data"));
            answers.windows = Box::new(move || vec![zoom.clone()]);
            answers.skills = (Some(Globals::of_home(&dir.join("home"))), Some(dir.join("app")));
            let text = format!(
                "import {{ command, projects, runners, settings, skills, store, windows }} from \"taloplex\";
const is = (a, b) => {{ if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error(JSON.stringify(a)); }};
const code = (ask) => ask.then(() => \"went\", (failure) => failure.code);
command(\"A\", async () => {{
{text}
}});"
            );
            run(&bun, &text, Some(("A", answers)), Some(&AtomicBool::new(false))).map(drop)
        };
        let window = r#"[{ id: 7, identifier: "zm.main", app: "us.zoom.xos", title: "Weekly\n🎡", frame: { x: 0, y: 25, w: 800, h: 600 }, front: true }]"#;
        assert_eq!(call(&format!("is(await windows.list(), {window});")), Ok(()));
        // Not awaited: still kept, then read by another run.
        assert_eq!(
            call("is(await store.get(\"seen\"), null); store.set(\"seen\", JSON.parse('{\"__proto__\":[1,\"界\"]}'));"),
            Ok(())
        );
        assert_eq!(call("is(await store.get(\"seen\"), JSON.parse('{\"__proto__\":[1,\"界\"]}'));"), Ok(()));
        assert_eq!(call("await store.set(\"seen\", undefined); is(await store.get(\"seen\"), null);"), Ok(()));
        let long = "const long = \"x\".repeat(900000); await store.set(\"a\", long);
is((await Promise.all([store.get(\"a\"), store.set(\"b\", long), store.get(\"b\")])).map((said) => said?.length), [900000, null, 900000]);";
        assert_eq!(call(long), Ok(()), "long lines both ways at once");
        let codes = "const own = {}; own.own = own;
is(await Promise.all([store.set(\"own\", own), store.get(\"\"), store.get(\"🎡\"[0]), store.set(\"é\".repeat(101), 1), store.set(\"big\", \"x\".repeat(3 << 20))].map(code)), [\"bad_input\", \"bad_input\", \"bad_input\", \"bad_input\", \"too_big\"]);";
        assert_eq!(call(codes), Ok(()));
        assert_eq!(call("await store.get(\"\");"), Err("line 5: store.get: bad_input".into()));
        // The skills of the workspace, then of the home, with who loads each; and the runners.
        for (at, name) in [("app/.codex/skills/mine", "mine"), ("home/.claude/skills/tidy", "tidy")] {
            std::fs::create_dir_all(dir.join(at)).unwrap();
            std::fs::write(dir.join(at).join("SKILL.md"), format!("---\nname: {name}\ndescription: Does it\n---\n"))
                .unwrap();
        }
        let skills = "is((await skills.list()).map((s) => [s.name, s.description, s.folder, s.scope, s.runners, s.file.endsWith(\"/SKILL.md\"), s.source, s.error]), \
[[\"mine\", \"Does it\", \"codex\", \"workspace\", [\"codex\"], true, null, null], [\"tidy\", \"Does it\", \"claude\", \"global\", [\"claude\"], true, null, null]]);";
        assert_eq!(call(skills), Ok(()));
        let projects = "is([await projects.list(), await settings.get(\"notes_dir\"), await code(settings.get(\"theme\"))], [[], null, \"bad_input\"]);";
        assert_eq!(call(projects), Ok(()));
        let runners = "const all = await runners.list(); is(all.map((r) => [r.name, r.title]), [[\"claude\", \"Claude Code\"], [\"codex\", \"Codex\"]]); \
if (!all.every((r) => r.models.length && r.models[0].efforts.includes(\"high\"))) throw new Error(JSON.stringify(all));";
        assert_eq!(call(runners), Ok(()));
        // What reads stdin finds none, and what a command starts cannot ask.
        let child = "is(await Bun.$`/bin/cat`.text(), \"\");
is(await Bun.$`/bin/sh -c ${\"echo x >&3 && echo asked\"}`.nothrow().quiet().text(), \"\"); is(await windows.list().then((all) => all.length), 1);";
        assert_eq!(call(child), Ok(()));
        // The file's top level asks nothing, in a run of a command or, by a start or `ottospace config check`, of none.
        let early = "}); let early; try { await windows.list(); } catch (failure) { early = failure.code; }\ncommand(\"B\", () => {\n";
        assert_eq!(call(&format!("is(early, \"unavailable\"); {early}")), Ok(()));
        let top = "import { windows } from \"taloplex\";\nawait windows.list();";
        assert_eq!(
            run(&bun, top, None, None),
            Err("line 2: windows.list: only in a command, a section's rows, a status item, a list of tags, its context, a city layer's pins or heat, or a service, as they run".into())
        );
    }
}
