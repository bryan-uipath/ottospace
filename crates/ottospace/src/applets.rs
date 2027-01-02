//! The Apps section in the shell (`apps` flag): `<home>/apps` read on a thread of its own while the
//! section is open, its rows, and what an app's page asks (`otto.js`), answered from its own data
//! folder. The rules are the core's (`applets`). `apps.rs` is the Mac's installed apps.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};
use ottospace_core::applets::log::{FILE, Failure, Said, Who};
use ottospace_core::applets::{self, About, App, Ask, Call, MAX_STORE, Make, Refused, Start, Store};
use ottospace_core::calendar::fetch::size;
use ottospace_core::features::Feature;
use ottospace_core::inline_input::InlineInput;
use ottospace_core::list::{ListGroup, ListRow};
use ottospace_core::model::web::Page;
use ottospace_core::row_menu::MenuOf;
use ottospace_core::viewer::Lines;
use ottospace_core::{Action, Axis, Origin, PaneId, Section, projects, settings, theme};

use crate::look::rgb;
use crate::{Mark, Workspace, config, cut_text, now_ms, progress, rect, row_meta, sidebar_row, ui, web, well};

mod design;
mod log;
mod network;
pub(crate) use network::Frame;

/// What an app keeps, in its data folder.
const STORE: &str = "store.json";
/// A new app's page, until its first change drew.
const STARTER: &str = include_str!("../assets/applet/starter.html");

/// The folders read: the user's apps, and the workspace's checkout with its repository's name.
#[derive(Clone, PartialEq)]
struct Of {
    apps: PathBuf,
    repo: Option<(PathBuf, String)>,
}

/// Where an app is: its folder, its data's, and the one whose `.git` has its versions: itself, but a repository's.
#[derive(Clone)]
pub(crate) struct Place {
    dir: PathBuf,
    data: PathBuf,
    versions: PathBuf,
    /// What all of a repository's checkouts keep, and what this one keeps alone (`apart`). One for the user's own.
    shared: PathBuf,
    alone: PathBuf,
    /// The repository it is of, by name.
    repo: Option<String>,
}

impl Place {
    /// App `id` of the user's.
    fn own(id: &str) -> Option<Self> {
        let dir = config::applets_dir()?.join(id);
        let data = config::applet_data(id)?;
        Some(Self { versions: dir.clone(), dir, shared: data.clone(), alone: data.clone(), data, repo: None })
    }

    /// App `id` in `dir`, a folder of a checkout of repository `name`, at `main`.
    fn in_repo(id: &str, dir: PathBuf, main: &Path, name: &str) -> Option<Self> {
        let data = config::applet_data(&ottospace_routines::applets::id_in(main, dir.file_name()?.to_str()?))?;
        // A name no app has: in the main checkout, its id is the shared one.
        let (versions, alone) = (config::applet_history(id)?, config::applet_data(&format!("{id}.alone"))?);
        Some(Self { dir, shared: data.clone(), alone, data, versions, repo: Some(name.into()) })
    }

    fn in_a_repo(&self) -> bool {
        self.repo.is_some()
    }

    /// For a repository's: which it is (`repository`). None: it can't be told, and nothing is asked or allowed.
    fn repository(&self) -> Option<String> {
        repository(&self.dir).filter(|_| self.in_a_repo())
    }

    /// A repository's app that lists anything in `uses` (`asks`) keeps its data by checkout: a branch the user
    /// allowed nothing would read what another read with their leave.
    fn apart(&self, asks: bool) -> &Path {
        if asks && self.in_a_repo() { &self.alone } else { &self.shared }
    }

    /// The newest errors file of its versions, each by whether it lists anything (`asks`): a page's is beside what
    /// that version keeps (`Bound`), so a draft that adds or drops a host has its own.
    fn newest_errors(&self, asks: impl IntoIterator<Item = bool>) -> Option<PathBuf> {
        let files = asks.into_iter().map(|asks| self.apart(asks).join(FILE));
        files.filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file))).max().map(|at| at.1)
    }

    /// App `id`'s errors file as its files are now: the kept app's or its draft's not kept. One that can't be read
    /// may ask for anything, as in `Bound`.
    fn errors(&self, id: &str) -> Option<PathBuf> {
        let asks = |dir: &Path| ottospace_routines::applets::uses(dir) != Ok(Vec::new());
        let unkept = design::Files::of(id, self).is_some_and(|files| files.unkept());
        let draft = config::applet_draft(id).filter(|_| unkept).map(|dir| asks(&dir));
        self.newest_errors([asks(&self.dir)].into_iter().chain(draft))
    }

    /// An app that was here left data, for all checkouts or this one: a new one by its name would have it.
    fn keeps(&self) -> bool {
        there(&self.shared) || there(&self.alone)
    }

    /// Reached through a link: a repository's may be one since it was listed (another branch), to anywhere.
    fn linked(&self) -> bool {
        self.in_a_repo() && self.dir.ancestors().take(3).any(Path::is_symlink)
    }

    fn page(&self) -> PathBuf {
        self.dir.join("index.html")
    }
}

/// The app in `dir`, `<checkout>/.ottospace/apps/<folder>`, as all worktrees of that repository have it, by the
/// checkout's git folder now (`grants::Use.repository`).
fn repository(dir: &Path) -> Option<String> {
    crate::repos::app_in(dir.ancestors().nth(3)?, dir.file_name()?.to_str()?)
}

/// What the thread that answers pages does, in order: an ask, or something once those before it are answered.
enum Work {
    /// Its place, and in Design the `app.json` of the version loaded. Whose it is: the log hears of one that fails.
    Ask(PaneId, Who, Place, Option<Listed>, Ask),
    /// An app's files as it opens, or its page asks for something; the `app.json` as above.
    Look(Box<Look>, Option<Listed>),
    /// A page's error, of its document (`doc`), into the errors file beside what that document keeps. `bool`: a draft's.
    Erred(PaneId, String, Place, Option<Listed>, Box<Failure>, bool),
    Then(Box<dyn FnOnce() + Send>),
}

/// Whose files are looked at: app `app`'s, for its document `doc` in `pane`.
struct Look {
    app: String,
    pane: PaneId,
    doc: String,
    /// None: it opened.
    call: Option<Box<network::Call>>,
    place: Place,
    /// The page itself.
    served: Option<Arc<[u8]>>,
}

/// In Design: the `app.json` loaded with the page, which the draft's folder may be past. None: the app's own, as
/// Design opens.
#[derive(Clone)]
struct Listed(Option<Vec<u8>>);

/// What the document of the app at `place` lists.
fn uses(place: &Place, design: Option<&Listed>) -> Result<Vec<applets::grants::Line>, String> {
    match design {
        Some(Listed(Some(text))) => applets::grants::uses(&String::from_utf8_lossy(text)),
        _ => ottospace_routines::applets::uses(&place.dir),
    }
}

/// Where the document in a pane keeps its data: by what its app listed as it first asked for anything, so that none
/// reads what all checkouts keep and then sends it off.
struct Bound {
    doc: String,
    data: PathBuf,
    /// It is all checkouts': no network for this document, nor for the next in its page, which may be handed it by
    /// Chromium's stores. That one keeps to it too: its own data would take it past the page.
    shared: bool,
}

impl Bound {
    /// `pane`'s, for its document `doc` of the app at `place`; `design`: as in `Work`.
    fn of<'a>(
        all: &'a mut HashMap<PaneId, Self>,
        pane: PaneId,
        doc: &str,
        place: &Place,
        design: Option<&Listed>,
    ) -> &'a Self {
        let before = all.remove(&pane);
        // The same opening (`web::Bytes.doc`).
        let handed = before.as_ref().is_some_and(|before| before.shared && before.doc.get(..16) == doc.get(..16));
        let bound = before.filter(|bound| bound.doc == doc).unwrap_or_else(|| {
            // One that can't be read may ask for anything.
            let asks = uses(place, design) != Ok(Vec::new()) && !handed;
            let data = place.apart(asks).to_path_buf();
            Self { doc: doc.into(), shared: place.in_a_repo() && !asks, data }
        });
        all.entry(pane).or_insert(bound)
    }
}

/// The reader thread, the one that answers pages, and which pages said they drew.
pub struct Reader {
    asks: Sender<Of>,
    reads: Receiver<(Of, Vec<(App, Place)>)>,
    of: Option<Of>,
    /// Each app listed so far: a repository's stays open as the workspace changes.
    places: HashMap<String, Place>,
    last: Option<u64>,
    open: bool,
    calls: Sender<Work>,
    answers: Receiver<(PaneId, String, Option<(Who, Said)>)>,
    ready: BTreeSet<PaneId>,
    designs: design::Designs,
    looked: Receiver<network::Looked>,
    network: network::Network,
    fetched: (Sender<Fetched>, Receiver<Fetched>),
    /// An errors file was written: the apps are read again, for their ⋯.
    erred: Arc<AtomicBool>,
    log: log::Told,
    /// The app whose hover `i` shows, in list mode, and where its row was (`applet_about`).
    about: Option<(String, gpui::Bounds<gpui::Pixels>)>,
}

/// A request's number, and what came of it.
type Fetched = (u64, network::Came);

impl Reader {
    pub fn new() -> Self {
        let (asks, inbox) = channel::<Of>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            while let Ok(mut of) = inbox.recv() {
                // Only the latest ask: a slow folder is not read once per tick behind.
                while let Ok(newer) = inbox.try_recv() {
                    of = newer;
                }
                let own = ottospace_routines::applets::read(&of.apps).into_iter();
                let own = own.filter(|app| !applets::is_repo_id(&app.id));
                let mut read: Vec<_> = own.filter_map(|app| Some((Place::own(&app.id)?, app))).collect();
                // The user's own are listed once.
                let once = |(checkout, _): &&(PathBuf, String)| !is_home(checkout, &of.apps);
                if let Some((checkout, name)) = of.repo.as_ref().filter(once) {
                    // By git, not by what is listed: a worktree may be, and its main repository not yet.
                    let main = checkout.canonicalize().ok().and_then(|dir| crate::repos::repository_of(&dir));
                    let main = main.unwrap_or_else(|| checkout.clone());
                    let theirs = ottospace_routines::applets::read_repo(checkout, name).into_iter();
                    read.extend(
                        theirs.filter_map(|(dir, app)| Some((Place::in_repo(&app.id, dir, &main, name)?, app))),
                    );
                }
                let read = read.into_iter().map(|(place, app)| about(place, app)).collect();
                if done.send((of, read)).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        let (calls, called) = channel::<Work>();
        let erred = Arc::new(AtomicBool::new(false));
        let wrote = erred.clone();
        let (answer, answers) = channel();
        let (look, looked) = channel();
        // One at a time, in the order asked: a get after a set reads it.
        std::thread::spawn(move || {
            let mut bound = HashMap::new();
            while let Ok(work) = called.recv() {
                let (pane, who, dir, ask) = match work {
                    Work::Ask(pane, who, place, design, ask) => {
                        let dir = Bound::of(&mut bound, pane, &ask.doc, &place, design.as_ref()).data.clone();
                        (pane, who, dir, ask)
                    }
                    Work::Look(of, design) => {
                        let bound = Bound::of(&mut bound, of.pane, &of.doc, &of.place, design.as_ref());
                        if let Some(looked) = network::look(*of, design.as_ref(), bound) {
                            let _ = look.send(looked);
                            web::PAINTED.ring();
                        }
                        continue;
                    }
                    Work::Erred(pane, doc, place, design, failure, draft) => {
                        let dir = &Bound::of(&mut bound, pane, &doc, &place, design.as_ref()).data;
                        if log::kept(dir, &failure, draft) {
                            wrote.store(true, SeqCst);
                        }
                        continue;
                    }
                    Work::Then(then) => {
                        then();
                        continue;
                    }
                };
                let came = ask.call.clone().and_then(|call| answered(&dir, call));
                let failed =
                    came.as_ref().err().zip(ask.op).and_then(|(why, op)| Some((who, Said::refused(op, *why)?)));
                if answer.send((pane, script(&ask, came), failed)).is_err() {
                    return;
                }
                web::PAINTED.ring();
            }
        });
        Self {
            asks,
            reads,
            of: None,
            places: HashMap::new(),
            last: None,
            open: false,
            calls,
            answers,
            ready: BTreeSet::new(),
            designs: design::Designs::new(),
            looked,
            network: Default::default(),
            fetched: channel(),
            erred,
            log: Default::default(),
            about: None,
        }
    }
}

/// What an answer for the app at `place` is for: which folder the user's own is, or a repository's files as they are,
/// read only if it `asks`.
fn stamp(place: &Place, asks: bool) -> Option<String> {
    if !place.in_a_repo() {
        return ottospace_routines::applets::which(&place.dir);
    }
    asks.then(|| ottospace_routines::applets::contents(&place.dir)).flatten()
}

/// The rest of what `app`'s hover says: what it keeps, and whether a draft waits.
fn about(mut place: Place, mut app: App) -> (App, Place) {
    app.about.draft = design::Files::of(&app.id, &place).is_some_and(|files| files.unkept());
    let drafts = || config::applet_draft(&app.id).and_then(|dir| ottospace_routines::applets::uses(&dir).ok());
    let asks = !app.about.uses.is_empty() || app.about.draft && drafts().is_some_and(|uses| !uses.is_empty());
    place.data = place.apart(asks).into();
    app.about.repository = place.repository();
    app.about.stamp = stamp(&place, asks).filter(|_| !place.in_a_repo() || app.about.repository.is_some());
    app.about.errors = place.errors(&app.id).is_some();
    app.about.data = place.data.join(STORE).symlink_metadata().map_or(0, |meta| meta.len());
    (app, place)
}

/// An app's hover: whose it is, its file, when it changed, how big it is, what it keeps, a draft not kept, and each
/// line it lists with the user's answer.
#[derive(Clone)]
struct Card {
    app: App,
    file: String,
    may: Vec<(applets::grants::Line, Option<bool>)>,
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Self { app, file, may } = self;
        let about = &app.about;
        let (color, state) = match (&app.why, about.draft) {
            (Some(why), _) => (theme::ERROR, format!("Can't open: {why}")),
            (None, true) => (theme::WARNING, "A draft you have not kept".into()),
            (None, false) => {
                let whose = about.repo.clone().unwrap_or_else(|| "Global".into());
                (theme::BORDER_STRONG, whose)
            }
        };
        let may = may.iter().map(|(line, answer)| {
            // A repository's answers end as its files change.
            let said = match (answer, &about.repo) {
                (Some(true), None) => "Allowed",
                (Some(true), Some(_)) => "Allowed until its files change",
                (Some(false), _) => "Blocked",
                (None, _) => "Not asked yet",
            };
            let said = div().flex_none().text_color(rgb(theme::MUTED)).child(said);
            div().flex().justify_between().gap_2().child(div().min_w_0().child(line.label())).child(said)
        });
        let may: Vec<_> = may.collect();
        let may = (!may.is_empty()).then(|| {
            let title = div().text_color(rgb(theme::MUTED)).child("What it asks to do");
            div().pt_1().flex().flex_col().gap_1().text_xs().child(title).children(may)
        });
        progress::frame_with(app.name.clone(), Some(file.clone()), color, state)
            .children(about.changed.map(|at| progress::fact("Changed", ottospace_core::activity::ago(at, now_ms()))))
            .children((about.page > 0).then(|| progress::fact("Size", size(about.page))))
            .child(progress::fact("Keeps", if about.data > 0 { size(about.data) } else { "nothing yet".into() }))
            .children(may)
    }
}

/// `call` carried out in data folder `dir`: its value as JSON text. A set is on disk before it is answered.
pub(crate) fn answered(dir: &Path, call: Call) -> Result<String, Refused> {
    match call {
        Call::Ready | Call::Broke { .. } | Call::Error(_) | Call::Log(_) | Call::Unsent(_) | Call::Parts { .. } => {
            Ok("null".into())
        }
        // Made apart (`network`): never here.
        Call::Fetch(_) | Call::Open { .. } => Err(Refused::Unavailable),
        Call::Get { key } => Ok(kept(dir)?.get(&key).to_string()),
        Call::Set { key, value } => {
            if let Some(store) = kept(dir)?.with(key, value)? {
                config::write_private(dir, STORE, store.text().as_bytes()).map_err(|_| Refused::Unavailable)?;
            }
            Ok("null".into())
        }
    }
}

/// What is kept in `dir`: nothing with no file. One that does not read is never written over.
fn kept(dir: &Path) -> Result<Store, Refused> {
    let file = dir.join(STORE);
    match file.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store::default()),
        _ => {}
    }
    let bytes = crate::collect::read_plain(&file, MAX_STORE as u64).ok_or(Refused::Unavailable)?;
    Store::read(std::str::from_utf8(&bytes).map_err(|_| Refused::Unavailable)?)
}

/// The script that answers `ask`. Its value goes as a string the page parses: a `__proto__` key in
/// an object literal would set a prototype.
fn script(ask: &Ask, answer: Result<String, Refused>) -> String {
    let (value, code) = match answer {
        Ok(value) => (Some(value), None),
        Err(refused) => (None, Some(refused.code())),
    };
    format!(
        "window.__otto({}, {}, {}, {})",
        serde_json::json!(ask.token),
        ask.id,
        serde_json::json!(value),
        serde_json::json!(code)
    )
}

/// A folder of its own in `apps` for the new app `make` says, its page in it. The user's file is copied, never
/// changed. `taken`: whether an id is an app's of before, whose data or draft is still there.
fn make(apps: &Path, make: &Make, taken: impl Fn(&str) -> bool) -> Result<App, String> {
    let (page, called) = match &make.start {
        Start::Words { words } => (applets::starter(STARTER, make.name.as_ref().unwrap_or(words)), words.clone()),
        Start::File { path } => {
            let path = settings::expand_home(path, &config::user_home());
            let path = Path::new(&path);
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm")) {
                return Err("only an HTML file can be one".into());
            }
            let real = path.canonicalize().map_err(|_| "the file is not there")?;
            let bytes = crate::collect::read_plain(&real, web::MAX_PAGE).ok_or("the file can't be read")?;
            let page = String::from_utf8(bytes).map_err(|_| "the file is not UTF-8 text")?;
            (page, path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_string())
        }
    };
    let title = applets::title(&page);
    // Not named, with a title: that is it, also once it is another.
    let kept = make.name.clone().or_else(|| title.is_none().then(|| called.clone()));
    let about = serde_json::json!({ "name": &kept, "model": &make.model }).to_string();
    let name = kept.or(title).unwrap_or(called);
    let base = applets::id_for(&name);
    let failed = |why: std::io::Error| format!("its folder was not made: {why}");
    std::fs::create_dir_all(apps).map_err(failed)?;
    for n in 1..1000 {
        let id = if n == 1 { base.clone() } else { format!("{base}-{n}") };
        let dir = apps.join(&id);
        if taken(&id) {
            continue;
        }
        match std::fs::create_dir(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            made => made.map_err(failed)?,
        }
        // `app.json` last: until then the folder is no app.
        let written = config::write_private(&dir, "index.html", page.as_bytes())
            .and_then(|()| config::write_private(&dir, "app.json", about.as_bytes()));
        if let Err(why) = written {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(failed(why));
        }
        return Ok(App { id, name, why: None, about: About { model: make.model.clone(), ..Default::default() } });
    }
    Err("there are too many of that name".into())
}

/// `checkout`'s apps are `apps`, the user's, there yet or not: the home folder may be a repository.
fn is_home(checkout: &Path, apps: &Path) -> bool {
    let same = |a: &Path, b: &Path| a.canonicalize().is_ok_and(|a| b.canonicalize().is_ok_and(|b| a == b));
    let own = checkout.join(applets::IN_REPO);
    same(&own, apps) || own.parent().zip(apps.parent()).is_some_and(|(own, home)| same(own, home))
}

/// A link counts, wherever it goes: its volume may be away.
fn there(dir: &Path) -> bool {
    !dir.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// The new app `make` says, and where it is: in the user's `apps`, or a checkout's own.
fn made(apps: PathBuf, make: &Make) -> Result<(App, Place), String> {
    let there = |dir: Option<PathBuf>| dir.is_some_and(|dir| there(&dir));
    let taken = |id: &str| there(config::applet_data(id)) || there(config::applet_draft(id));
    let repo = make.repo.as_ref().filter(|(checkout, _)| !is_home(Path::new(checkout), &apps));
    let Some((checkout, name)) = repo else {
        let app = self::make(&apps, make, taken)?;
        let place = Place::own(&app.id).ok_or("there is no home")?;
        return Ok((app, place));
    };
    let checkout = Path::new(checkout);
    let main = checkout.canonicalize().map_err(|_| "the repository is not there")?;
    let main = crate::repos::repository_of(&main).unwrap_or_else(|| checkout.to_path_buf());
    let dir = checkout.join(applets::IN_REPO);
    // As a read of it: never through a link, to anywhere.
    if dir.ancestors().take(2).any(Path::is_symlink) {
        return Err(format!("the repository's {} is a link", applets::IN_REPO));
    }
    let id = |checkout: &Path, folder: &str| ottospace_routines::applets::id_in(checkout, folder);
    // Its data is one for all checkouts, or each one's once it lists a host (`Place::apart`); its draft each one's.
    let taken = |folder: &str| {
        let own = id(checkout, folder);
        let place = Place::in_repo(&own, dir.join(folder), &main, name);
        place.is_some_and(|place| place.keeps()) || there(config::applet_draft(&own))
    };
    let mut app = self::make(&dir, make, taken)?;
    let folder = dir.join(&app.id);
    (app.id, app.about.repo) = (id(checkout, &app.id), Some(name.clone()));
    let place = Place::in_repo(&app.id, folder, &main, name).ok_or("there is no home")?;
    Ok((app, place))
}

impl Workspace {
    /// `Effect::AppletMake`: off the main thread, a disk may be slow.
    pub(crate) fn applet_make(&mut self, make: Make, window: &gpui::Window, cx: &mut Context<Self>) {
        let Some(apps) = config::applets_dir() else { return };
        let made = cx.background_executor().spawn(async move { (made(apps, &make), make) });
        cx.spawn_in(window, async move |this, cx| {
            let (made, make) = made.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match made {
                    Ok((app, place)) => {
                        this.applets.places.insert(app.id.clone(), place);
                        this.dispatch(Action::AppletMade { app: Some(app), make }, Origin::System, window, cx);
                        // A read begun before it was there may answer after.
                        this.applets_read();
                    }
                    Err(why) => {
                        this.dispatch(Action::AppletMade { app: None, make }, Origin::System, window, cx);
                        this.broke(format!("No app was made: {why}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `Effect::AppletTrash`: what it keeps, its draft, then its folder, to the Trash: one that stays leaves it listed,
    /// to try again. After what Design's thread and then the pages' were given before: a save would make its folder again.
    pub(crate) fn applet_trash(&mut self, id: &str, window: &gpui::Window, cx: &mut Context<Self>) {
        let Some(place) = Place::own(id) else { return };
        let there = |dir: &PathBuf| dir.symlink_metadata().is_ok();
        let dirs = [Some(place.data), config::applet_draft(id), Some(place.dir)];
        let (done, moved) = channel();
        let trash = move || {
            let moved = dirs.into_iter().flatten().filter(there).try_for_each(|dir| crate::projects::trash(&dir));
            let _ = done.send(moved.is_ok());
        };
        let calls = self.applets.calls.clone();
        self.applets.designs.after(move || drop(calls.send(Work::Then(Box::new(trash)))));
        let moved = cx.background_executor().spawn(async move { moved.recv().unwrap_or(false) });
        cx.spawn_in(window, async move |this, cx| {
            let moved = moved.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if !moved {
                    // No path in the toast: its words reach socket replies.
                    this.broke("Couldn't move the app to the Trash".into());
                }
                this.applets_read();
                cx.notify();
            });
        })
        .detach();
    }

    /// The apps folders are read again now.
    fn applets_read(&self) {
        if let Some(of) = &self.applets.of {
            let _ = self.applets.asks.send(of.clone());
        }
    }

    /// Where app `id` is: one of a repository's listed so far, else the user's.
    fn applet_place(&self, id: &str) -> Option<Place> {
        self.applets.places.get(id).cloned().or_else(|| Place::own(id))
    }

    /// App `id`'s page as the user reads it: `~/.ottospace/apps/wheel/index.html`.
    pub(crate) fn applet_file(&self, id: &str) -> String {
        let file = self.applet_place(id).map(|place| place.page()).unwrap_or_default();
        crate::routines::short(&file.to_string_lossy(), &config::user_home())
    }

    /// Discuss on app `id`'s row: where its files are.
    pub(crate) fn applet_discuss(&self, id: &str) -> Option<Action> {
        let text = |path: PathBuf| path.to_str().map(str::to_string);
        let place = self.applet_place(id).filter(|place| !place.linked())?;
        let (page, data) = (text(place.page())?, text(place.data.join(STORE))?);
        Some(Action::AppletDiscuss { id: id.into(), dir: text(place.dir)?, page, data })
    }

    /// Show errors in app `id`'s ⋯, its row's or its `pane`'s: its file of them, in a viewer beside that pane. At the
    /// newest, the first line: a viewer of it there already is shown, as a routine's.
    pub(crate) fn applet_errors(&self, id: &str, pane: Option<PaneId>) -> Option<Action> {
        let path = self.applet_place(id)?.errors(id)?.to_str()?.to_string();
        let at = Lines::new(1, 1);
        Some(Action::OpenFile { path, axis: Axis::Right, beside: pane, reuse: false, at, owner: None, tab: false })
    }

    /// The apps folders to the core, read as the workspace changes, and while the section is open: on its
    /// opening, then every 10 s (`projects::due`).
    pub(crate) fn tick_applets(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        self.applets_logged(false);
        let apps = config::applets_dir().filter(|_| self.model.features.on(Feature::Apps));
        let of = apps.map(|apps| {
            let repo = self.model.workspace_repo();
            Of { apps, repo: repo.map(|(dir, repo)| (PathBuf::from(dir), repo.name.clone())) }
        });
        if of.is_some() != self.model.applets.on {
            self.dispatch(Action::SetApplets { on: of.is_some(), listed: Vec::new() }, Origin::System, window, cx);
        }
        let moved = self.applets.of != of;
        // Another workspace: the last one's repository's go now, not once the read is done.
        if moved && self.model.applets.listed.iter().any(|app| app.about.repo.is_some()) {
            let mut listed = self.model.applets.listed.clone();
            listed.retain(|app| app.about.repo.is_none());
            self.dispatch(Action::SetApplets { on: true, listed }, Origin::System, window, cx);
        }
        self.applets.of = of.clone();
        let open = self.model.sidebar() == Some(Section::Apps);
        let opened = open && !self.applets.open;
        self.applets.open = open;
        let now = now_ms();
        let erred = self.applets.erred.swap(false, SeqCst);
        if moved || erred || projects::due(open, opened, self.applets.last, now) {
            self.applets.last = Some(now);
            self.applets_read();
        }
        // Read for another workspace, or before the flag went off: dropped.
        if let Some((_, read)) = self.applets.reads.try_iter().last().filter(|(read, _)| Some(read) == of.as_ref()) {
            let listed = read.into_iter().map(|(app, place)| {
                self.applets.places.insert(app.id.clone(), place);
                app
            });
            let listed = listed.collect();
            self.dispatch(Action::SetApplets { on: true, listed }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// What apps' pages asked since the last look, to the thread that answers, and its answers back.
    pub(crate) fn applets_heard(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        // First: what an app lists is asked before its page's first call is.
        self.applets_opened(window, cx);
        let mut loaded = Vec::new();
        for (pane, line, at) in self.web.applet_take() {
            let Some((ask, id)) = applets::ask(&line).zip(self.applet_in(pane)) else { continue };
            // Said by the page before this one (Design gave the pane another): it is nobody's, whatever it says it is.
            let Some(load) = self.web.applet_doc(pane, &ask.doc) else { continue };
            if ask.call == Ok(Call::Ready) {
                self.applets.ready.insert(pane);
                // The theme may have changed as it loaded.
                self.web.applet_run(pane, &web::theme_script());
            }
            // A version loaded in Design: it drew, or why not.
            match (&ask.call, load) {
                (Ok(Call::Ready), Some(n)) => loaded.push((pane, n, None)),
                (Ok(Call::Broke { why }), Some(n)) => loaded.push((pane, n, Some((why.clone(), false)))),
                (Ok(Call::Parts { parts }), _) => self.comment_parts(pane, parts, window, cx),
                _ => {}
            }
            let who = self.applet_who(&id, Some(pane));
            match &ask.call {
                Ok(Call::Error(failure)) => {
                    // Each text once an hour, a few of them.
                    let keep = self.applet_said(&who, &Said::Error(failure.clone()));
                    if let Some(place) = self.applet_place(&id).filter(|_| keep) {
                        let (design, failure) = (self.applet_listed(pane), Box::new(failure.clone()));
                        let erred = Work::Erred(pane, ask.doc.clone(), place, design, failure, who.draft);
                        let _ = self.applets.calls.send(erred);
                    }
                }
                Ok(Call::Unsent(said)) => _ = self.applet_said(&who, said),
                Ok(Call::Log(entry)) => _ = self.applet_said(&who, &Said::Entry(entry.clone())),
                _ => {}
            }
            let mut ask = ask;
            let call = match &ask.call {
                Ok(Call::Fetch(request)) => Some(network::Call::fetch(who.clone(), pane, ask.clone(), request.clone())),
                Ok(Call::Open { url }) => {
                    let click = self.web.applet_clicked(pane, &ask.doc, at);
                    let clicked = click.is_some();
                    let call = network::Call::open(who.clone(), pane, ask.clone(), url, click);
                    if clicked && call.is_err() {
                        let text = "Taloplex can't open that link's address".to_string();
                        (self.error, self.refused) = (Some(text.clone()), Some(text));
                    }
                    Some(call)
                }
                _ => None,
            };
            match call {
                Some(Ok(call)) => {
                    self.applet_call(&id, call);
                    continue;
                }
                Some(Err(why)) => ask.call = Err(why),
                None => {}
            }
            if let Some(place) = self.applet_place(&id) {
                let _ = self.applets.calls.send(Work::Ask(pane, who, place, self.applet_listed(pane), ask));
            }
        }
        // After all the page there said: a save of its is no other version's to lose.
        for (pane, n, broke) in loaded {
            self.design_loaded(pane, n, broke, window, cx);
        }
        self.design_heard(window, cx);
        while let Ok(looked) = self.applets.looked.try_recv() {
            self.applet_looked(looked, window, cx);
        }
        self.applets_fetched();
        while let Ok((pane, script, failed)) = self.applets.answers.try_recv() {
            self.web.applet_run(pane, &script);
            if let Some((who, said)) = failed {
                self.applet_said(&who, &said);
            }
        }
    }

    /// Pane `pane`'s page is opened anew: what it said is another document's.
    pub(crate) fn applet_reopened(&mut self, pane: PaneId, window: &gpui::Window, cx: &mut Context<Self>) {
        self.applets.ready.remove(&pane);
        self.applets.log.waits.remove(&pane);
        self.dispatch(Action::AppletGone { pane }, Origin::System, window, cx);
    }

    /// Whether app `id` is reached through a link now.
    pub(crate) fn applet_linked(&self, id: &str) -> bool {
        self.applet_place(id).is_some_and(|place| place.linked())
    }

    /// App `id`'s page, if it is there.
    pub(crate) fn applet_page(&self, id: &str) -> Option<PathBuf> {
        let place = self.applet_place(id).filter(|place| !place.linked())?;
        Some(place.page()).filter(|file| file.is_file())
    }

    fn applet_hover(&self, app: &App) -> Card {
        let may = self.model.applets.may(app).into_iter().map(|(line, answer)| (line.clone(), answer)).collect();
        Card { app: app.clone(), file: self.applet_file(&app.id), may }
    }

    /// `i` in list mode: the selected app's hover, beside its row, until the next key.
    pub(crate) fn applet_about(&mut self, was: Option<String>, cx: &mut Context<Self>) {
        let id = self.model.selected_applet().filter(|id| was.as_ref() != Some(id));
        let row = |id: &String| {
            let at = self.model.applets.listed.iter().position(|app| app.id == *id)?;
            self.marks.borrow().get(&Mark::Applet(at)).copied()
        };
        self.applets.about = id.and_then(|id| Some((id.clone(), row(&id)?)));
        cx.notify();
    }

    /// What `i` shows, gone: whose it was.
    pub(crate) fn applet_about_end(&mut self) -> Option<String> {
        self.applets.about.take().map(|(id, _)| id)
    }

    pub(crate) fn render_applet_about(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (id, row) = self.applets.about.as_ref()?;
        let app = self.model.applets.listed.iter().find(|app| app.id == *id)?;
        let card = self.applet_hover(app);
        self.model.selected_applet().filter(|of| of == id)?;
        let card = div().occlude().child(cx.new(|_| card));
        let beside = gpui::anchored().position(row.bottom_left()).snap_to_window_with_margin(px(8.));
        Some(gpui::deferred(beside.child(card)))
    }

    /// The Apps section: the workspace's repository's under its name, then Global, each a heading that folds over a row each in a well, its hover its file and state (a broken one's, why), Discuss in its ⋯.
    pub(crate) fn render_applets_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let home = config::user_home();
        let apps = &self.model.applets.listed;
        let empty = apps.is_empty().then(|| self.empty_add(0, "applets-empty:add".into(), "New app", None, cx));
        // `at`: its place among the apps (controls, marks); `listed`: among the list's rows.
        let row = |at: usize, listed: usize, cx: &mut Context<Self>| {
            self.virtual_row(Some(listed), Some(Mark::Applet(at)), crate::ROW, cx, move |this, cx| {
                let app = &this.model.applets.listed[at];
                let name = cut_text(app.name.clone()).flex_1();
                let card = this.applet_hover(app);
                // ⋯ on hover (always while sneak labels, or its menu open): Discuss.
                let row_of = ListRow::Applet(app.id.clone());
                let menu = MenuOf::Row(row_of.clone());
                let menu_open = this.model.row_menu_of() == Some(&menu);
                let dots = this.row_dots(("applet-menu", at), format!("applet-menu:{at}"), menu, cx);
                let dots = crate::words::words("applet-row", this.model.sneak.is_some() || menu_open)
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .px_1()
                    .child(dots);
                let page = Page::App { id: app.id.clone() };
                sidebar_row(("applet", at), this.model.list == Some(listed))
                    .group("applet-row")
                    .child(if app.why.is_some() { name.text_color(rgb(theme::ERROR)) } else { name })
                    .children(app.why.as_ref().map(|_| row_meta("can't open")))
                    .child(dots)
                    .child(this.controls.mark(format!("applet-row:{at}")))
                    .on_mouse_down(gpui::MouseButton::Right, Self::right_click_menu(row_of, cx))
                    // None while its menu is open: it would cover the menu.
                    .when(!menu_open, |row| row.tooltip(move |_, cx| AnyView::from(cx.new(|_| card.clone()))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.dispatch(Action::PageOpen { page: page.clone() }, this.input, window, cx);
                    }))
            })
        };
        // Each group's heading, then its rows in a well unless it is folded.
        let (mut groups, mut from, mut listed) = (Vec::new(), 0, 0);
        for of in apps.chunk_by(|a, b| a.about.repo == b.about.repo) {
            let repo = of[0].about.repo.clone();
            let name = repo.clone().unwrap_or_else(|| "Global".into());
            let group = self.model.apps_group(repo.as_deref());
            let (control, tip) = match &group {
                ListGroup::Apps(Some(folder)) => {
                    let tip = crate::routines::short(&format!("{folder}/{}", applets::IN_REPO), &home);
                    (format!("applet-group:{folder}"), tip)
                }
                _ => ("applet-group:".into(), "~/.ottospace/apps".into()),
            };
            let open = !self.model.is_folded(&group);
            let fold = Action::GroupFold { group };
            let heading = self.group_heading(control, (open, listed), (name, of.len()), Some(tip), fold, cx);
            groups.push(heading.into_any_element());
            listed += 1;
            if open {
                groups.extend(well((0..of.len()).map(|n| row(from + n, listed + n, cx)).collect(), 0.));
                listed += of.len();
            }
            from += of.len();
        }
        let list = div().id("applets").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list
            .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::SELECTED)))
            .on_drop(cx.listener(|this, dropped, window, cx| this.applet_dropped(dropped, window, cx)));
        let list = list.track_scroll(&self.list_scroll).children(empty).children(groups);
        self.bars.tracked("applets", list, &self.list_scroll, theme::RAISED)
    }

    /// A file dropped on the section: brought in as an app.
    fn applet_dropped(&mut self, dropped: &gpui::ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = dropped.paths().first().and_then(|path| path.to_str()) {
            self.dispatch(Action::AppletBring { path: path.into() }, self.input, window, cx);
            cx.notify();
        }
    }

    /// What the new app, routine or agent in the box is called, while it is typed: over the box, at its picker.
    pub(crate) fn render_box_name(&self, right: bool, cx: &mut Context<Self>) -> Option<gpui::Deferred> {
        self.model.inline_input.as_ref().filter(|input| matches!(input, InlineInput::Name { .. }))?;
        let field = self.render_field_of("name", "Named from what it does", cx);
        let field = ui::dialog::text_box(true).w(px(crate::new_task::PICKER_WIDTH)).child(field);
        let field = div().absolute().occlude().text_color(rgb(theme::TEXT)).child(field);
        Some(self.over_box(field.rounded(px(theme::SPACE_1_5)).shadow(crate::dialog::shadow()), right))
    }

    /// The section as the state gives it: never a name, only whether each row is broken and where it
    /// was drawn, and the panes whose app said it drew (`taloplex.ready`).
    pub(crate) fn apps_bar(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let row = |(at, app): (usize, &App)| {
            let row = marks.get(&Mark::Applet(at)).copied().map(rect);
            serde_json::json!({ "broken": app.why.is_some(), "row": row })
        };
        let rows: Vec<serde_json::Value> = self.model.applets.listed.iter().enumerate().map(row).collect();
        let ready: Vec<PaneId> =
            self.applets.ready.iter().copied().filter(|pane| self.model.pane(*pane).is_some()).collect();
        serde_json::json!({
            "on": self.model.applets.on, "rows": rows, "ready": ready, "design": self.design_json(),
            "about": self.applets.about.is_some(),
            "cards": std::env::var_os("OTTOSPACE_E2E").map(|_| self.applet_cards_json())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own, removed on drop.
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_set_is_kept_on_disk_and_a_file_not_ours_is_never_written_over() {
        let temp = Temp(std::env::temp_dir().join(format!("ottospace-applets-{}", std::process::id())));
        let set = |value: &str| answered(&temp.0, Call::Set { key: "names".into(), value: value.into() });
        let get = || answered(&temp.0, Call::Get { key: "names".into() });
        assert_eq!(get(), Ok("null".into()));
        assert_eq!(set(r#"["Ana"]"#), Ok("null".into()));
        assert_eq!(get(), Ok(r#"["Ana"]"#.into()));
        std::fs::write(temp.0.join(STORE), "not ours").unwrap();
        assert_eq!((get(), set("1")), (Err(Refused::Unavailable), Err(Refused::Unavailable)));
        assert_eq!(std::fs::read_to_string(temp.0.join(STORE)).unwrap(), "not ours");
    }

    /// A repository's app that lists nothing keeps its errors for all checkouts; its draft that adds a host, apart.
    #[test]
    fn show_errors_is_the_newer_of_the_kept_apps_and_its_drafts() {
        let temp = Temp(std::env::temp_dir().join(format!("ottospace-applets-errors-{}", std::process::id())));
        let at = |name: &str| temp.0.join(name);
        let (shared, alone) = (at("shared"), at("alone"));
        let repo = Place {
            dir: at("app"),
            data: shared.clone(),
            versions: at("history"),
            shared: shared.clone(),
            alone: alone.clone(),
            repo: Some("wheel".into()),
        };
        let wrote = |dir: &Path, secs: u64| {
            std::fs::create_dir_all(dir).unwrap();
            let file = std::fs::File::create(dir.join(FILE)).unwrap();
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)).unwrap();
        };
        assert_eq!(repo.newest_errors([false, true]), None);
        wrote(&shared, 10);
        assert_eq!(repo.newest_errors([false, true]), Some(shared.join(FILE)), "the kept app's, though a draft asks");
        assert_eq!(repo.newest_errors([true, true]), None, "what other checkouts keep is not this one's");
        wrote(&alone, 20);
        assert_eq!(repo.newest_errors([false, true]), Some(alone.join(FILE)));
        assert_eq!(repo.newest_errors([false]), Some(shared.join(FILE)), "no draft");
        assert_eq!(repo.newest_errors([true, false]), Some(alone.join(FILE)), "a draft that drops the host");
        wrote(&shared, 30);
        assert_eq!(repo.newest_errors([false, true]), Some(shared.join(FILE)));
    }

    /// A repository's page that lists nothing reads what all checkouts keep; one that lists a host after is another
    /// document, with its own, and the first can't use what it did not list as it was opened.
    #[test]
    fn a_documents_data_is_settled_by_what_its_app_listed_as_it_opened() {
        let temp = Temp(std::env::temp_dir().join(format!("ottospace-applets-bound-{}", std::process::id())));
        let at = |name: &str| temp.0.join(name);
        let (dir, shared, alone) = (at("app"), at("shared"), at("alone"));
        let repo = Place {
            dir: dir.clone(),
            data: shared.clone(),
            versions: at("history"),
            shared: shared.clone(),
            alone: alone.clone(),
            repo: Some("wheel".into()),
        };
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "a").unwrap();
        let lists = |text: &str| std::fs::write(dir.join("app.json"), text).unwrap();
        let asks = r#"{"uses":{"network":{"a.example.com":{"access":"read"}}}}"#;
        let mut all = HashMap::new();
        let mut of = |doc: &str| {
            let bound = Bound::of(&mut all, 1, doc, &repo, None);
            (bound.data.clone(), bound.shared)
        };
        lists("{}");
        assert_eq!(of("one"), (shared.clone(), true));
        lists(asks);
        assert_eq!(of("one"), (shared.clone(), true), "the same page, whatever its files say since");
        assert_eq!(of("00000000000000002"), (alone.clone(), false));
        lists("{");
        assert_eq!(of("00000000000000003"), (alone.clone(), false), "one that can't be read may ask for anything");
        // The network's own look at it: none for the first.
        lists(asks);
        let found = |shared: bool| {
            let bound = Bound { doc: "d".into(), data: alone.clone(), shared };
            network::tests::looked(&repo, None, Some(b"a"), &bound)
        };
        assert_eq!((found(true), found(false)), (false, true));
        // What the page before it read may be in this one's hands: none, until it is opened anew.
        let after = Bound::of(&mut all, 1, "0123456789abcdef4", &repo, None);
        assert!(network::tests::looked(&repo, None, Some(b"a"), after));
        lists("{}");
        assert!(Bound::of(&mut all, 1, "0123456789abcdef5", &repo, None).shared);
        lists(asks);
        assert_eq!(Bound::of(&mut all, 1, "0123456789abcdef5a", &repo, None).data, shared, "nor may it keep it apart");
        for (doc, found) in [("0123456789abcdef6", false), ("0123456789abcdef7", false), ("fedcba98765432108", true)] {
            let after = Bound::of(&mut all, 1, doc, &repo, None);
            assert_eq!(network::tests::looked(&repo, None, Some(b"a"), after), found, "{doc}");
        }
        let after = Bound::of(&mut all, 1, "fedcba98765432108", &repo, None);
        // Another page than the user saw, by a pull, has no part in what is allowed: nor by a draft's card.
        for design in [None, Some(Listed(Some(asks.into())))] {
            assert!(!network::tests::looked(&repo, design, Some(b"other"), after));
        }
        // In Design by the version loaded, whatever the files say.
        lists("{}");
        let design = |text: &str| Some(Listed(Some(text.into())));
        assert!(!Bound::of(&mut HashMap::new(), 1, "one", &repo, design(asks).as_ref()).shared);
        lists(asks);
        assert!(Bound::of(&mut HashMap::new(), 1, "one", &repo, design("{}").as_ref()).shared);
        let own = Place { versions: dir.clone(), alone: shared.clone(), repo: None, ..repo.clone() };
        assert_eq!(Bound::of(&mut HashMap::new(), 1, "one", &own, None).data, shared);
        assert!(!Bound::of(&mut HashMap::new(), 1, "one", &own, None).shared, "the user's own has one");
    }

    /// The main checkout's too, whose id is the one all share by.
    #[test]
    fn what_an_app_that_lists_a_host_keeps_is_no_other_checkouts() {
        use ottospace_routines::applets::id_in;
        let main = Path::new("/code/app");
        let at = |checkout: &str| {
            let checkout = Path::new(checkout);
            let dir = checkout.join(applets::IN_REPO).join("dash");
            Place::in_repo(&id_in(checkout, "dash"), dir, main, "app").unwrap()
        };
        let (one, other) = (at("/code/app"), at("/code/app-2"));
        assert_eq!(one.apart(false), other.apart(false));
        assert_ne!(one.apart(true), one.apart(false));
        assert_ne!(one.apart(true), other.apart(true));
        assert_ne!(other.apart(true), other.apart(false));
    }

    #[test]
    fn a_new_app_takes_no_name_whose_data_is_there_for_all_checkouts_or_this_one() {
        let temp = Temp(std::env::temp_dir().join(format!("ottospace-applets-keeps-{}", std::process::id())));
        let (apps, data) = (temp.0.join("apps"), temp.0.join("app-data"));
        std::fs::create_dir_all(&data).unwrap();
        // Laid out as `Place::in_repo`, but not in the user's home.
        let place = |folder: &str| Place {
            dir: apps.join(folder),
            data: data.join(folder),
            versions: temp.0.join("app-history").join(folder),
            shared: data.join(folder),
            alone: data.join(format!("{folder}.alone")),
            repo: Some("canvas".into()),
        };
        let words: Make = Start::Words { words: "a tea timer".into() }.into();
        let made = || make(&apps, &words, |folder| place(folder).keeps()).unwrap().id;
        std::fs::create_dir(place("tea-timer").alone).unwrap();
        assert_eq!(made(), "tea-timer-2", "what one kept for this checkout");
        std::fs::create_dir(place("tea-timer-3").shared).unwrap();
        std::os::unix::fs::symlink(temp.0.join("away"), place("tea-timer-4").alone).unwrap();
        assert_eq!(made(), "tea-timer-5", "for all of them, or by a link to nowhere");
    }

    #[test]
    fn a_new_app_has_a_folder_of_its_own_and_a_brought_file_stays_as_it_was() {
        let temp = Temp(std::env::temp_dir().join(format!("ottospace-applets-new-{}", std::process::id())));
        let apps = temp.0.join("apps");
        let make = |start: &Start| make(&apps, &start.clone().into(), |id| id == "tea-timer-2");
        let words = Start::Words { words: "a tea timer".into() };
        assert_eq!(
            make(&words).unwrap(),
            App { id: "tea-timer".into(), name: "a tea timer".into(), why: None, about: Default::default() }
        );
        assert_eq!(make(&words).unwrap().id, "tea-timer-3", "one is there, the next one's data is another's");
        let file = temp.0.join("My wheel.html");
        std::fs::write(&file, "<p>hi").unwrap();
        let bring = |file: &Path| make(&Start::File { path: file.to_str().unwrap().into() });
        assert_eq!(
            bring(&file).unwrap(),
            App { id: "my-wheel".into(), name: "My wheel".into(), why: None, about: Default::default() }
        );
        assert_eq!(std::fs::read_to_string(apps.join("my-wheel/index.html")).unwrap(), "<p>hi");
        let listed = ottospace_routines::applets::read(&apps);
        let names: Vec<_> = listed.iter().map(|app| (app.name.as_str(), app.why.is_none())).collect();
        assert_eq!(names, [("My wheel", true), ("a tea timer", true), ("a tea timer", true)]);
        std::fs::write(temp.0.join("notes.txt"), "hi").unwrap();
        assert!(bring(&temp.0.join("notes.txt")).is_err() && bring(&temp.0.join("none.html")).is_err());
        assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 3);
    }

    #[test]
    fn a_named_app_keeps_its_name_and_model_and_one_in_a_repository_is_in_its_checkout() {
        let temp = Temp(std::env::temp_dir().join(format!("ottospace-applets-repo-{}", std::process::id())));
        let checkout = temp.0.join("canvas");
        std::fs::create_dir_all(checkout.join(".git")).unwrap();
        let mut make = Make::from(Start::Words { words: "a timer for tea".into() });
        (make.name, make.model) = (Some("Tea & cake".into()), Some("claude-opus-5-5".into()));
        make.repo = Some((checkout.to_str().unwrap().into(), "canvas".into()));
        let (app, place) = made(temp.0.join("apps"), &make).unwrap();
        assert_eq!((app.name.as_str(), app.about.repo.as_deref()), ("Tea & cake", Some("canvas")));
        assert!(place.dir.ends_with("canvas/.ottospace/apps/tea-cake") && !temp.0.join("apps").exists());
        // Listed as it was made.
        let (_, read) = ottospace_routines::applets::read_repo(&checkout, "canvas").pop().unwrap();
        assert_eq!((read.id, read.name, read.about.model), (app.id, app.name, make.model.clone()));
        std::fs::remove_dir_all(checkout.join(".ottospace")).unwrap();
        std::os::unix::fs::symlink(temp.0.join("away"), checkout.join(".ottospace")).unwrap();
        assert!(made(temp.0.join("apps"), &make).is_err_and(|why| why.contains("a link")));
    }

    #[test]
    fn an_answer_is_a_string_the_page_parses() {
        let ask = Ask { token: "0123456789abcdef".into(), id: 7, doc: String::new(), op: None, call: Ok(Call::Ready) };
        let value = r#"{"__proto__":"a"}"#;
        assert_eq!(
            script(&ask, Ok(value.into())),
            r#"window.__otto("0123456789abcdef", 7, "{\"__proto__\":\"a\"}", null)"#
        );
        assert_eq!(script(&ask, Err(Refused::TooBig)), r#"window.__otto("0123456789abcdef", 7, null, "too_big")"#);
    }
}
