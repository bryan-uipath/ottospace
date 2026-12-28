//! What a language server says of the code in the editor (`language`): which servers run, for which
//! repositories, and the hover on show. A server runs as the user and reads their code, so it starts only
//! in a repository the user turned on. The shell runs them (`language_wanted`) and asks
//! (`Effect::LanguageAsk`). Design: `docs/ai/language-support/plan.md`.

use std::collections::{BTreeMap, BTreeSet};

use super::{Effect, Model, Origin, PaneId};
use crate::features::Feature;
use crate::viewer::{Lang, Viewer, lang_of};

pub(crate) const USERS_ALONE: &str = "only the user asks a language server, or turns one on";
pub(crate) const SHELLS_ALONE: &str = "only ottospace says what a language server said";
/// The most servers at once: each may hold gigabytes. The least lately used goes.
const MOST: usize = 2;
/// How long one runs on with no file of its repository open.
const IDLE_MS: u64 = 5 * 60 * 1000;

/// One action (`Action::Language`).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// ⌘Y, vim's `K`: what the word at the caret is. Again: closed.
    Hover,
    /// Starts the server in the repository the hover asks about, from now on.
    TurnOn,
    Close,
    /// Where `file` is, as `Effect::LanguagePlace` asked; none: in no repository.
    Placed {
        file: String,
        place: Option<Place>,
    },
    /// `repo`'s server ended, or did not start, and why.
    Ended {
        repo: String,
        why: String,
    },
    /// The answer to `Effect::LanguageAsk`: markdown, none when it knows nothing there, or why it failed.
    Answer {
        ask: u64,
        said: Result<Option<String>, String>,
    },
}

impl Step {
    pub(super) fn users(&self) -> bool {
        matches!(self, Step::Hover | Step::TurnOn | Step::Close)
    }
}

/// A file's repository (its main checkout: what is turned on) and the checkout it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub repo: String,
    pub checkout: String,
}

/// A server that runs, or ran.
#[derive(Clone, Debug, PartialEq)]
struct Server {
    repo: String,
    /// Why it ended: it starts again at the next hover, never by itself.
    ended: Option<String>,
    /// Since when no file of its is open.
    idle: Option<u64>,
}

/// The hover on show: of the place it was asked at, gone once the caret or the text is elsewhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    pub pane: PaneId,
    pub shows: Shows,
    /// Its question's number, once asked.
    pub ask: u64,
    file: String,
    at: At,
}

/// The text's version, the caret and the view's top.
type At = (u64, usize, u32);

#[derive(Clone, Debug, PartialEq)]
pub enum Shows {
    /// No server reads such a file.
    Unread,
    /// The settings name no server for it.
    Setup,
    /// Its repository is being looked for.
    Placing,
    NoRepo,
    /// Turn the server on in this repository?
    Trust {
        repo: String,
    },
    Waiting,
    Text(String),
    Nothing,
    Failed(String),
}

/// A server to run, as the shell is to have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub repo: String,
    pub program: String,
    /// The checkouts with a file open.
    pub folders: BTreeSet<String>,
    /// The files open, each with its text's version.
    pub files: BTreeMap<String, u64>,
}

#[derive(Debug, Default)]
pub(crate) struct Language {
    /// `editor.language_servers.typescript`.
    typescript: Option<String>,
    /// `language_repos`: those the user turned on.
    repos: BTreeSet<String>,
    /// The open files placed so far; `None`: asked, not answered.
    places: BTreeMap<String, Option<Option<Place>>>,
    /// The one used last first.
    servers: Vec<Server>,
    hover: Option<Hover>,
    asks: u64,
}

impl Language {
    pub(super) fn read_as(&mut self, settings: &crate::settings::Settings) {
        self.typescript = settings.editor.language_servers.typescript.clone().filter(|path| !path.is_empty());
        self.repos = settings.language_repos.iter().cloned().collect();
    }

    fn place(&self, file: &str) -> Option<&Place> {
        self.places.get(file)?.as_ref()?.as_ref()
    }

    /// `file`'s repository, if the user turned it on.
    fn on(&self, file: &str) -> Option<&Place> {
        self.place(file).filter(|place| self.repos.contains(&place.repo))
    }
}

/// TypeScript's server reads `file`.
fn typescript(file: &str) -> bool {
    matches!(lang_of(file), Some(Lang::TypeScript | Lang::Tsx | Lang::JavaScript))
}

/// The file viewer `view` types into, if a server reads it.
fn read(view: &Viewer) -> Option<&str> {
    view.file.as_deref().filter(|file| view.types() && typescript(file))
}

impl Model {
    pub(super) fn language_refusal(step: &Step, origin: Origin) -> Option<&'static str> {
        match step.users() {
            true => (origin != Origin::User).then_some(USERS_ALONE),
            false => (origin != Origin::System).then_some(SHELLS_ALONE),
        }
    }

    pub fn language_hover(&self) -> Option<&Hover> {
        self.language.hover.as_ref()
    }

    /// What `key` in the focused editor asks of a server, or of the hover on show.
    pub(super) fn language_key(&self, key: &str) -> Option<Step> {
        if !self.features.on(Feature::Language) || self.keyboard_editor()? == super::editor::DRAFT {
            return None;
        }
        match (key, &self.language.hover) {
            ("cmd-y", _) => Some(Step::Hover),
            ("escape", Some(_)) => Some(Step::Close),
            ("enter", Some(Hover { shows: Shows::Trust { .. }, .. })) => Some(Step::TurnOn),
            _ => None,
        }
    }

    pub(super) fn language_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match step {
            Step::Hover if self.language.hover.is_some() => self.language.hover = None,
            Step::Hover => self.hover_ask(),
            Step::TurnOn => {
                let Some(Hover { shows: Shows::Trust { repo }, .. }) = &self.language.hover else { return };
                effects.push(Effect::SaveLanguageRepo { repo: repo.clone() });
                self.language.repos.insert(repo.clone());
            }
            Step::Close => self.language.hover = None,
            Step::Placed { file, place } => {
                self.language.places.entry(file).and_modify(|known| *known = Some(place));
            }
            Step::Ended { repo, why } => {
                let Some(server) = self.language.servers.iter_mut().find(|server| server.repo == repo) else { return };
                server.ended = Some(why.clone());
                let of = |hover: &Hover| self.language.place(&hover.file).is_some_and(|place| place.repo == repo);
                if self.language.hover.as_ref().is_some_and(|hover| hover.shows == Shows::Waiting && of(hover)) {
                    self.hover_shows(Shows::Failed(why));
                }
            }
            Step::Answer { ask, said } => {
                let asked = |hover: &Hover| hover.ask == ask && hover.shows == Shows::Waiting;
                if self.language.hover.as_ref().is_some_and(asked) {
                    self.hover_shows(match said {
                        Ok(Some(text)) => Shows::Text(text),
                        Ok(None) => Shows::Nothing,
                        Err(why) => Shows::Failed(why),
                    });
                }
            }
        }
    }

    fn hover_shows(&mut self, shows: Shows) {
        if let Some(hover) = &mut self.language.hover {
            hover.shows = shows;
        }
    }

    /// Where viewer `pane` is.
    fn hover_at(&self, pane: PaneId) -> Option<At> {
        let view = self.viewer(pane)?;
        Some((self.viewer_buffer(pane)?.version(), view.caret.as_ref()?.head, view.top))
    }

    /// Asks what the word at the caret is: `settle_language` takes it on from here.
    fn hover_ask(&mut self) {
        let Some(pane) = self.keyboard_editor() else { return };
        let Some((at, file)) = self.hover_at(pane).zip(self.viewer(pane).and_then(|view| view.file.clone())) else {
            return;
        };
        let shows = match &self.language.typescript {
            _ if !typescript(&file) => Shows::Unread,
            None => Shows::Setup,
            Some(_) => Shows::Placing,
        };
        self.language.hover = Some(Hover { pane, shows, ask: 0, file, at });
    }

    /// After every step: each open file is placed, the servers are those the open files need, and the
    /// hover goes on to what it waits for, or goes with its place.
    pub(super) fn settle_language(&mut self, effects: &mut Vec<Effect>) {
        if !self.features.on(Feature::Language) {
            let Language { places, servers, hover, .. } = &mut self.language;
            (places.clear(), servers.clear(), *hover = None);
            return;
        }
        let keyboard = self.keyboard_viewer();
        let moved = |hover: &Hover| keyboard != Some(hover.pane) || self.hover_at(hover.pane) != Some(hover.at);
        if self.language.hover.as_ref().is_some_and(moved) {
            self.language.hover = None;
        }
        // With no server to run nothing is looked up.
        let named = self.language.typescript.is_some();
        let open: BTreeSet<String> =
            self.viewers.values().filter(|_| named).filter_map(read).map(str::to_string).collect();
        self.language.places.retain(|file, _| open.contains(file));
        for file in &open {
            if !self.language.places.contains_key(file) {
                self.language.places.insert(file.clone(), None);
                effects.push(Effect::LanguagePlace { file: file.clone() });
            }
        }
        self.settle_servers(&open, keyboard.and_then(|id| self.viewer(id)?.file.clone()));
        self.settle_hover(effects);
    }

    fn settle_servers(&mut self, open: &BTreeSet<String>, front: Option<String>) {
        let now = self.now;
        let language = &mut self.language;
        let needed: BTreeSet<String> =
            open.iter().filter_map(|file| language.on(file)).map(|place| place.repo.clone()).collect();
        let front = front.and_then(|file| Some(language.on(&file)?.repo.clone()));
        let (repos, servers) = (&language.repos, &mut language.servers);
        servers.retain_mut(|server| {
            server.idle = (!needed.contains(&server.repo)).then(|| server.idle.unwrap_or(now));
            repos.contains(&server.repo) && server.idle.is_none_or(|since| now.saturating_sub(since) < IDLE_MS)
        });
        let new = |repo: &String| Server { repo: repo.clone(), ended: None, idle: None };
        // The one the user is in first; the others only while there is room.
        if let Some(repo) = &front {
            match servers.iter().position(|server| server.repo == *repo) {
                Some(at) => servers[..=at].rotate_right(1),
                None => servers.insert(0, new(repo)),
            }
        }
        servers.truncate(MOST);
        for repo in &needed {
            if servers.len() < MOST && !servers.iter().any(|server| server.repo == *repo) {
                servers.push(new(repo));
            }
        }
    }

    /// The hover, from its place looked for to its question asked.
    fn settle_hover(&mut self, effects: &mut Vec<Effect>) {
        let Some(hover) = &mut self.language.hover else { return };
        if !matches!(hover.shows, Shows::Placing | Shows::Trust { .. }) {
            return;
        }
        let Some(Some(place)) = self.language.places.get(&hover.file) else { return };
        let Some(Place { repo, .. }) = place else { return hover.shows = Shows::NoRepo };
        if !self.language.repos.contains(repo) {
            return hover.shows = Shows::Trust { repo: repo.clone() };
        }
        self.language.asks += 1;
        (hover.ask, hover.shows) = (self.language.asks, Shows::Waiting);
        // One that ended starts again: the user asks.
        if let Some(server) = self.language.servers.iter_mut().find(|server| server.repo == *repo) {
            server.ended = None;
        }
        let (repo, file, byte) = (repo.clone(), hover.file.clone(), hover.at.1);
        effects.push(Effect::LanguageAsk { ask: hover.ask, repo, file, byte });
    }

    #[cfg(test)]
    pub(super) fn language_on(&self, repo: &str) -> bool {
        self.language.repos.contains(repo)
    }

    /// The servers to run now, each with what it is to have open.
    pub fn language_wanted(&self) -> Vec<Wanted> {
        let Some(program) = &self.language.typescript else { return Vec::new() };
        let running = self.language.servers.iter().filter(|server| server.ended.is_none());
        let wanted = running.map(|server| {
            let (mut folders, mut files) = (BTreeSet::new(), BTreeMap::new());
            for (file, doc) in &self.buffers {
                if let Some(place) = self.language.on(file).filter(|place| place.repo == server.repo) {
                    folders.insert(place.checkout.clone());
                    files.insert(file.clone(), doc.buffer.version());
                }
            }
            Wanted { repo: server.repo.clone(), program: program.clone(), folders, files }
        });
        wanted.collect()
    }

    /// An open file's text, saved or not.
    pub fn language_text(&self, file: &str) -> Option<&str> {
        self.buffers.get(file).map(|doc| doc.buffer.text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Axis;
    use crate::model::Action;
    use crate::viewer::Read;

    const APP: &str = "/code/app";

    /// The settings name a server, and `repos` are turned on.
    fn with(repos: &[&str]) -> Model {
        let mut m = Model::default();
        let set = serde_json::json!({
            "editor": { "language_servers": { "typescript": "/ts7/tsc" } },
            "language_repos": repos,
        });
        m.update(Action::SettingsRead { text: set.to_string(), written: false }.sent_by(Origin::System));
        m
    }

    /// `file` open, read, with the caret at its start; what its last step asked.
    fn open(m: &mut Model, file: &str) -> (PaneId, Vec<Effect>) {
        let (path, axis) = (file.to_string(), Axis::Right);
        m.update(Action::OpenFile { path, axis, beside: None, reuse: false, at: None, owner: None, tab: false });
        let pane = m.focused.unwrap();
        let read = Read::Shown { lines: 2 };
        m.update(Action::ViewerRead { pane, path: file.into(), read }.sent_by(Origin::System));
        let (path, text) = (file.to_string(), "let a\nlet b\n".into());
        let read = Action::ViewerText { pane, path, file: file.into(), text, stamp: Some([1, 2, 3]) };
        (pane, m.update(read.sent_by(Origin::System)))
    }

    fn step(m: &mut Model, step: Step, origin: Origin) -> Vec<Effect> {
        m.update(Action::Language(step).sent_by(origin))
    }

    fn placed(m: &mut Model, file: &str, repo: &str, checkout: &str) -> Vec<Effect> {
        let place = Some(Place { repo: repo.into(), checkout: checkout.into() });
        step(m, Step::Placed { file: file.into(), place }, Origin::System)
    }

    fn key(m: &mut Model, key: &str, origin: Origin) -> Vec<Effect> {
        m.update(Action::ViewerKey { key: key.into() }.sent_by(origin))
    }

    fn shows(m: &Model) -> Option<&Shows> {
        m.language_hover().map(|hover| &hover.shows)
    }

    fn repos(m: &Model) -> Vec<String> {
        m.language_wanted().into_iter().map(|wanted| wanted.repo).collect()
    }

    #[test]
    fn a_server_starts_only_where_the_user_turned_it_on() {
        let mut m = with(&[]);
        let file = "/code/app/a.ts";
        let (_, asked) = open(&mut m, file);
        assert!(asked.contains(&Effect::LanguagePlace { file: file.into() }));
        placed(&mut m, file, APP, APP);
        assert_eq!(repos(&m), [""; 0]);
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Trust { repo: APP.into() }));
        // Nobody else's word or key turns it on.
        for origin in [Origin::Socket, Origin::System] {
            for effects in [step(&mut m, Step::TurnOn, origin), key(&mut m, "enter", origin)] {
                assert!(effects.is_empty(), "{origin:?}: {effects:?}");
            }
            assert_eq!((repos(&m).len(), shows(&m)), (0, Some(&Shows::Trust { repo: APP.into() })), "{origin:?}");
        }
        let effects = key(&mut m, "enter", Origin::User);
        assert!(effects.contains(&Effect::SaveLanguageRepo { repo: APP.into() }));
        let ask = Effect::LanguageAsk { ask: 1, repo: APP.into(), file: file.into(), byte: 0 };
        assert!(effects.contains(&ask), "{effects:?}");
        assert_eq!((shows(&m), repos(&m)), (Some(&Shows::Waiting), vec![APP.to_string()]));
        // Taken out of the settings, it ends.
        let set = r#"{"editor": {"language_servers": {"typescript": "/ts7/tsc"}}}"#;
        m.update(Action::SettingsRead { text: set.into(), written: false }.sent_by(Origin::System));
        assert_eq!(repos(&m), [""; 0]);
    }

    #[test]
    fn an_answer_shows_until_the_caret_or_the_text_is_elsewhere() {
        let mut m = with(&[APP]);
        let file = "/code/app/a.ts";
        open(&mut m, file);
        placed(&mut m, file, APP, APP);
        let answer = |m: &mut Model, ask| {
            step(m, Step::Answer { ask, said: Ok(Some("let a: any".into())) }, Origin::System);
        };
        key(&mut m, "cmd-y", Origin::User);
        answer(&mut m, 9);
        assert_eq!(shows(&m), Some(&Shows::Waiting), "another question's");
        answer(&mut m, 1);
        assert_eq!(shows(&m), Some(&Shows::Text("let a: any".into())));
        key(&mut m, "escape", Origin::User);
        assert_eq!(shows(&m), None);
        for leaves in ["right", "backspace"] {
            key(&mut m, "cmd-y", Origin::User);
            assert_eq!(shows(&m), Some(&Shows::Waiting));
            key(&mut m, leaves, Origin::User);
            assert_eq!(shows(&m), None, "{leaves}");
        }
        answer(&mut m, 3);
        assert_eq!(shows(&m), None, "too late");
    }

    #[test]
    fn what_stands_in_the_way_is_said() {
        let mut m = Model::default();
        open(&mut m, "/code/app/a.ts");
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Setup));
        let mut m = with(&[APP]);
        open(&mut m, "/code/app/a.py");
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Unread));
        let file = "/tmp/a.ts";
        open(&mut m, file);
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!(shows(&m), Some(&Shows::Placing));
        step(&mut m, Step::Placed { file: file.into(), place: None }, Origin::System);
        assert_eq!(shows(&m), Some(&Shows::NoRepo));
    }

    #[test]
    fn one_that_ended_starts_again_only_when_asked() {
        let mut m = with(&[APP]);
        let file = "/code/app/a.ts";
        open(&mut m, file);
        placed(&mut m, file, APP, APP);
        key(&mut m, "cmd-y", Origin::User);
        step(&mut m, Step::Ended { repo: APP.into(), why: "no such file".into() }, Origin::System);
        assert_eq!((shows(&m), repos(&m).len()), (Some(&Shows::Failed("no such file".into())), 0));
        key(&mut m, "escape", Origin::User);
        assert_eq!(repos(&m).len(), 0);
        key(&mut m, "cmd-y", Origin::User);
        assert_eq!((shows(&m), repos(&m).len()), (Some(&Shows::Waiting), 1));
    }

    #[test]
    fn one_server_reads_a_repositorys_worktrees_and_two_run_at_most() {
        let mut m = with(&[APP, "/code/b", "/code/c"]);
        let mut panes = Vec::new();
        for (file, repo, checkout) in
            [("/code/app/a.ts", APP, APP), ("/trees/x/a.ts", APP, "/trees/x"), ("/code/b/b.ts", "/code/b", "/code/b")]
        {
            panes.push(open(&mut m, file).0);
            placed(&mut m, file, repo, checkout);
        }
        assert_eq!(repos(&m), ["/code/b", APP], "the one in use first");
        assert_eq!(m.language_wanted()[1].folders, BTreeSet::from([APP.into(), "/trees/x".into()]));
        assert_eq!(m.language_wanted()[1].files.len(), 2);
        panes.push(open(&mut m, "/code/c/c.ts").0);
        placed(&mut m, "/code/c/c.ts", "/code/c", "/code/c");
        assert_eq!(repos(&m), ["/code/c", "/code/b"]);
        // No file of its open: it runs on a while.
        m.update(Action::Close { pane: Some(panes[3]) });
        let tick = |m: &mut Model, now| drop(m.update(Action::Tick { now }.sent_by(Origin::System)));
        m.update(Action::Focus { pane: panes[2] });
        assert_eq!(repos(&m), ["/code/b", "/code/c"]);
        tick(&mut m, IDLE_MS - 1);
        assert_eq!(repos(&m), ["/code/b", "/code/c"]);
        tick(&mut m, IDLE_MS);
        assert_eq!(repos(&m), ["/code/b", APP], "and room for the other");
    }

    #[test]
    fn vims_k_asks_too_and_the_flag_off_ends_all() {
        let mut m = Model::default();
        let set = r#"{"editor": {"vim": true, "language_servers": {"typescript": "/ts7/tsc"}}, "language_repos": ["/code/app"]}"#;
        m.update(Action::SettingsRead { text: set.into(), written: false }.sent_by(Origin::System));
        open(&mut m, "/code/app/a.ts");
        placed(&mut m, "/code/app/a.ts", APP, APP);
        key(&mut m, "K", Origin::User);
        assert_eq!((shows(&m), repos(&m).len()), (Some(&Shows::Waiting), 1));
        let features = crate::features::Features::all().with(Feature::Language, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert_eq!((shows(&m), repos(&m).len()), (None, 0));
    }
}
