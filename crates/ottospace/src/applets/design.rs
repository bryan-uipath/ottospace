//! Design in the shell (`model::design`): an app's draft, its builder and what its pane shows.
//!
//! The draft's two files are alone in `<home>/app-drafts/<id>`, the builder's folder. Its changes are commits
//! of the app's own repository at `DRAFT`, one a comment; an app of a repository has its own apart from it
//! (`config::applet_history`): Keep writes them in the checkout and commits nothing there. git runs by plumbing alone: no hook, no
//! filter, no file of the app's folder written but `index.html` and `app.json`, by Keep.
//!
//! One thread does the disk's and git's work in the order asked (`Bench`); what it says comes back to
//! the main thread, which loads each version in the pane, the last picture up until it drew.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use gpui::{
    AnyElement, Context, IntoElement, MouseButton, ParentElement, Pixels, Point, Styled, Window, div, prelude::*, px,
};
use ottospace_agents::build::{self, Heard};
use ottospace_core::inline_input::InlineInput;
use ottospace_core::model::design::{DesignAct, DesignJob, DesignNews};
use ottospace_core::{Action, Origin, PaneId, theme};

use super::{Listed, Place};
use crate::child::{self, Lined};
use crate::look::rgb;
use crate::{Workspace, config, ui, web};

/// The app's page.
const FILE: &str = "index.html";
/// Its name, and what it asks to use.
const ABOUT: &str = "app.json";
/// Where the draft's changes are, in the app's repository: no branch of the user's.
const DRAFT: &str = "refs/ottospace/draft";
/// The bar's controls, each `design-<name>:<pane>`.
const BAR: [&str; 7] = ["comment", "whole", "line", "undo", "before", "discard", "keep"];
/// How long one git command may take.
const WITHIN: Duration = Duration::from_secs(20);
/// How long a version may take to draw (`taloplex.ready`).
const DRAWS: Duration = Duration::from_secs(2);

type Said<T> = Result<T, String>;

/// A version's two files: its page, and its `app.json` where it has one.
#[derive(Clone, Debug, Default, PartialEq)]
struct Both {
    page: Vec<u8>,
    about: Option<Vec<u8>>,
}

impl Both {
    fn files(&self) -> Vec<(&str, &[u8])> {
        let about = self.about.as_ref().map(|about| (ABOUT, &about[..]));
        [(FILE, &self.page[..])].into_iter().chain(about).collect()
    }

    /// Why its `app.json` is none.
    fn wrong(&self) -> Option<String> {
        ottospace_routines::applets::wrong(self.about.as_ref()?)
    }
}

/// What the thread says of Design `id`.
enum Told {
    Open {
        kept: Both,
        draft: Both,
        steps: usize,
        /// The draft is on the app as it is, not on another branch's.
        based: bool,
    },
    /// The file as the builder's last tool left it, or what its turn said; the builder's `turn`.
    Built {
        turn: u64,
        heard: Result<Both, Said<String>>,
    },
    /// The draft went back to this.
    Back(Both),
    /// The draft is the app. A repository's: its folder's stamp before, and after.
    Kept(Option<[String; 3]>),
    News(DesignNews),
}

/// A version loading in its pane, its last picture still up.
struct Loading {
    n: u64,
    /// A draft being tried: its bytes. None: one that drew before.
    tried: Option<Both>,
}

/// The app in Design, as its pane shows it.
struct Shown {
    id: u64,
    pane: PaneId,
    /// A repository's app.
    repo: bool,
    /// None: not said yet.
    kept: Option<Both>,
    /// The app's page as the user last saw it kept: a repository's may be pulled meanwhile (`network::Call::look`).
    seen: Option<Arc<[u8]>>,
    based: bool,
    /// The last draft that drew.
    draft: Both,
    /// The last one tried: the same again is not.
    tried: Both,
    /// What its pane was given last: the kept version, under Before.
    up: Both,
    /// Stops so far: a builder of before says nothing now.
    turn: u64,
}

impl Shown {
    /// Whether `next` needs a page opened anew: a repository's `app.json` says whose data its page has (`Bound`), and
    /// Chromium's stores would hand it on.
    fn anew(&self, next: &Both) -> bool {
        self.repo && self.up.about != next.about
    }
}

/// What the thread is given, in order: Design's job, or something once those before it are done.
enum Asked {
    Job(u64, u64, DesignJob, Option<Files>),
    Then(Box<dyn FnOnce() + Send>),
}

pub(crate) struct Designs {
    jobs: Sender<Asked>,
    told: Receiver<(u64, Told)>,
    shown: Option<Shown>,
    /// By pane: one left may still load as another opens.
    loading: HashMap<PaneId, Loading>,
    loads: u64,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Designs {
    pub(super) fn new() -> Self {
        let (jobs, asked) = channel::<Asked>();
        let (tell, told) = channel();
        let thread = std::thread::spawn(move || {
            let mut bench: Option<Bench> = None;
            while let Ok(asked) = asked.recv() {
                match asked {
                    Asked::Job(id, turn, job, files) => {
                        Bench::work(&mut bench, id, turn, job, files, &tell);
                        web::PAINTED.ring();
                    }
                    Asked::Then(then) => then(),
                }
            }
        });
        Self { jobs, told, shown: None, loading: HashMap::new(), loads: 0, thread: Some(thread) }
    }

    /// `then` once the jobs given so far are done: a builder closed has ended.
    pub(super) fn after(&self, then: impl FnOnce() + Send + 'static) {
        let _ = self.jobs.send(Asked::Then(Box::new(then)));
    }
}

/// An app's folder, the one whose `.git` has its versions (itself, but a repository's) and its draft's.
pub(super) struct Files {
    app: PathBuf,
    repo: PathBuf,
    draft: PathBuf,
    /// The hooks its git config names (git 2.54), kept off.
    hooks: Vec<String>,
    /// As it was opened, the app was the version its draft is on.
    based: bool,
}

impl Files {
    pub(super) fn of(id: &str, place: &Place) -> Option<Self> {
        let (app, repo) = (place.dir.clone(), place.versions.clone());
        Some(Self { app, repo, draft: config::applet_draft(id)?, hooks: Vec::new(), based: false })
    }

    /// Whether the draft has changes not kept. The files first: git is asked only if they differ, as they also do
    /// once a kept app is edited outside Design.
    pub(super) fn unkept(&self) -> bool {
        let differ = Self::read(&self.draft).is_ok_and(|draft| self.kept().is_ok_and(|kept| kept != draft));
        differ && self.steps().is_ok_and(|steps| steps > 0)
    }

    fn git(&self) -> Command {
        let mut git = child::git_read(&self.app);
        git.env("GIT_DIR", self.repo.join(".git")).env("GIT_WORK_TREE", &self.app);
        // A missing object is an error, never fetched by a program the repository's config names.
        git.env("GIT_NO_LAZY_FETCH", "1").args(["-c", "protocol.allow=never"]);
        child::hooks_off(&mut git, &self.hooks);
        for who in ["AUTHOR", "COMMITTER"] {
            git.env(format!("GIT_{who}_NAME"), "Taloplex").env(format!("GIT_{who}_EMAIL"), "ottospace@localhost");
        }
        git
    }

    /// git's answer to `args`, `input` on its stdin; trimmed.
    fn ask(&self, args: &[&str], input: &str) -> Said<String> {
        self.run(self.git(), args, input).map(|out| out.trim().to_string())
    }

    fn run(&self, mut git: Command, args: &[&str], input: &str) -> Said<String> {
        git.args(args);
        let said = child::run_with(git, input.into(), WITHIN, web::MAX_PAGE + 1)?;
        if said.ok { Ok(said.out) } else { Err(ottospace_core::repos::git_said(&said.err)) }
    }

    /// The object `name` is, if it is there.
    fn at(&self, name: &str) -> Option<String> {
        self.ask(&["rev-parse", "-q", "--verify", name], "").ok()
    }

    /// The two files in commit `at`.
    fn both_at(&self, at: &str) -> Said<Both> {
        let file = |name: &str| self.run(self.git(), &["cat-file", "blob", &format!("{at}:{name}")], "");
        let about = self.at(&format!("{at}:{ABOUT}")).map(|_| file(ABOUT)).transpose()?;
        Ok(Both { page: file(FILE)?.into_bytes(), about: about.map(String::into_bytes) })
    }

    fn read(dir: &Path) -> Said<Both> {
        let read = |name: &str| {
            let bytes = crate::collect::read_plain(&dir.join(name), web::MAX_PAGE)
                .ok_or_else(|| format!("its {name} can't be read"))?;
            // git's answers are read as text: any other would not come back the same.
            String::from_utf8(bytes).map(String::into_bytes).map_err(|_| format!("its {name} is not UTF-8 text"))
        };
        let about = dir.join(ABOUT).symlink_metadata().is_ok().then(|| read(ABOUT)).transpose()?;
        Ok(Both { page: read(FILE)?, about })
    }

    /// The app as it is. A repository's only in its checkout: a branch may have made its folders links.
    fn kept(&self) -> Said<Both> {
        if self.repo != self.app && !ottospace_routines::itself(&self.app, 3) {
            return Err("its folder is not in the repository now".into());
        }
        Self::read(&self.app)
    }

    /// `new` in `dir`, over `old`: only what differs.
    fn write(dir: &Path, new: &Both, old: Option<&Both>) -> Said<()> {
        let had = old.map(Both::files).unwrap_or_default();
        for (name, bytes) in new.files().into_iter().filter(|file| !had.contains(file)) {
            config::write_private(dir, name, bytes).map_err(|why| format!("{name} was not written: {why}"))?;
        }
        if new.about.is_none() {
            let _ = std::fs::remove_file(dir.join(ABOUT));
        }
        Ok(())
    }

    /// A commit of `files` over `parent`'s own, on `parent`. No index: what the user staged stays.
    fn commit(&self, parent: Option<&str>, files: &[(&str, &[u8])], words: &str) -> Said<String> {
        let tree = parent.map(|parent| self.ask(&["ls-tree", parent], "")).transpose()?.unwrap_or_default();
        let others = |line: &&str| !files.iter().any(|(name, _)| line.ends_with(&format!("\t{name}")));
        let mut tree: Vec<String> = tree.lines().filter(others).map(String::from).collect();
        for (name, bytes) in files {
            let blob = self.ask(&["hash-object", "-w", "--stdin"], &String::from_utf8_lossy(bytes))?;
            tree.push(format!("100644 blob {blob}\t{name}"));
        }
        let tree = self.ask(&["mktree", "--missing"], &(tree.join("\n") + "\n"))?;
        let mut args = vec!["commit-tree", &tree];
        args.extend(parent.iter().flat_map(|parent| ["-p", parent]));
        self.ask(&args, words)
    }

    /// The app's branch goes from `old` to `new`, if it is still at `old`.
    fn advance(&self, new: &str, old: Option<&str>) -> Said<()> {
        // `""`: no commit yet.
        self.ask(&["update-ref", "-m", "Taloplex: Design", "HEAD", new, old.unwrap_or("")], "").map(drop)
    }

    /// The user's index follows from `old` to `new` in `names`, but for what they staged. It may be
    /// locked: then git shows the file as changed, no more.
    fn follow(&self, new: &str, old: Option<&str>, names: &[&str]) {
        for name in names {
            let was = old.and_then(|old| self.at(&format!("{old}:{name}")));
            let staged = self.at(&format!(":{name}"));
            if let Some(blob) = self.at(&format!("{new}:{name}")).filter(|_| staged == was) {
                let _ = self.ask(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{name}")], "");
            }
        }
    }

    /// The draft ready to change: the app's repository made if it has none, the draft of last time found.
    /// With none, what changed outside Design is committed first: the draft starts from the app as it runs. One that
    /// waits keeps the version it is on: it can be kept once the app is back at it (another branch, say).
    fn open(&mut self) -> Said<(Both, Both, usize)> {
        let kept = self.kept()?;
        if !self.repo.join(".git").exists() {
            std::fs::create_dir_all(&self.repo).map_err(|why| format!("its versions have no folder: {why}"))?;
            self.run(child::git_read(&self.repo), &["init", "-q", "--template="], "")?;
        }
        self.hooks = child::config_hooks(&self.repo, WITHIN)?;
        let (head, steps) = (self.at("HEAD^{commit}"), self.steps()?);
        let there = head.as_ref().is_some_and(|head| self.both_at(head).is_ok_and(|both| both == kept));
        self.based = steps == 0 || there;
        if steps == 0 && !there {
            let files = kept.files();
            let new = self.commit(head.as_deref(), &files, "Before Design")?;
            self.advance(&new, head.as_deref())?;
            self.follow(&new, head.as_deref(), &files.iter().map(|(name, _)| *name).collect::<Vec<_>>());
        }
        if steps == 0 {
            self.forget()?;
        }
        Ok((kept, self.back()?, steps))
    }

    /// The changes in the draft over the app's commit.
    fn steps(&self) -> Said<usize> {
        // An error is no draft gone: only a ref that is not there is.
        if self.ask(&["for-each-ref", "--format=%(objectname)", DRAFT], "")?.is_empty() {
            return Ok(0);
        }
        let count = self.ask(&["rev-list", "--count", DRAFT, "^HEAD"], "")?;
        count.parse().map_err(|_| "git gave no count".into())
    }

    /// The draft's changes go: it is at the app's commit, which its next change is on.
    fn forget(&self) -> Said<()> {
        self.ask(&["update-ref", DRAFT, "HEAD"], "").map(drop)
    }

    /// The draft's files as one more change.
    fn change(&self, words: &str) -> Said<()> {
        let both = Self::read(&self.draft)?;
        let parent = self.at(DRAFT).ok_or("the draft is gone: open Design again")?;
        let new = self.commit(Some(&parent), &both.files(), words)?;
        self.ask(&["update-ref", DRAFT, &new, &parent], "").map(drop)
    }

    /// The last change goes, `left` staying.
    fn undo(&self, left: usize) -> Said<()> {
        if self.steps()? <= left {
            return Ok(());
        }
        self.ask(&["update-ref", DRAFT, &format!("{DRAFT}~1")], "").map(drop)
    }

    /// The draft's files as its last change left them.
    fn back(&self) -> Said<Both> {
        let both = self.both_at(DRAFT)?;
        Self::write(&self.draft, &both, None).map(|()| both)
    }

    /// The draft becomes the app, one commit named by its comments. Refused if the app changed since. A repository's
    /// says which it is (`repository`), and its stamp before and after: this Keep ends none of the user's answers to it.
    fn keep(&self) -> Said<Option<[String; 3]>> {
        let changed = || "The app changed outside Design since: discard the draft, or put the app back".to_string();
        let head = self.at("HEAD^{commit}").ok_or("the app has no version yet")?;
        let was = self.both_at(&head)?;
        if self.ask(&["merge-base", "--is-ancestor", &head, DRAFT], "").is_err() || self.kept()? != was {
            return Err(changed());
        }
        let log = ["log", "--reverse", "--no-show-signature", "--format=%s", DRAFT, &format!("^{head}")];
        let said = self.ask(&log, "")?;
        let words = match said.lines().count() {
            1 => said,
            n => format!("{n} changes\n\n{}", said.lines().map(|line| format!("- {line}\n")).collect::<String>()),
        };
        let both = self.both_at(DRAFT)?;
        let new = self.commit(Some(&head), &both.files(), &words)?;
        // The branch first, which moves only from `head`; the file only if it is still as looked at.
        self.advance(&new, Some(&head))?;
        let now = self.kept().and_then(|now| if now == was { Ok(()) } else { Err(changed()) });
        // What the folder is to be, said before it is: a pull meanwhile is then no part of what is allowed.
        let stamp = || ottospace_routines::applets::contents(&self.app);
        let stamps = (self.repo != self.app).then(|| {
            let (before, after) = (stamp()?, ottospace_routines::applets::contents_with(&self.app, &both.files())?);
            (stamp()? == before).then_some([super::repository(&self.app)?, before, after])
        });
        let written = now.and_then(|()| {
            // One of the two may be written before it fails: both as they were.
            Self::write(&self.app, &both, Some(&was)).inspect_err(|_| drop(Self::write(&self.app, &was, Some(&both))))
        });
        if let Err(why) = written {
            self.advance(&head, Some(&new))?;
            return Err(why);
        }
        self.follow(&new, Some(&head), &[FILE, ABOUT]);
        self.forget()?;
        Ok(stamps.flatten())
    }
}

/// The draft's builder: its process, whether its output ended, and whether it owes an answer.
struct Builder {
    process: Lined,
    gone: Arc<AtomicBool>,
    owes: Arc<AtomicBool>,
}

impl Builder {
    /// Started in the draft's folder; what it does is told as Design `id`'s builder of `turn`.
    fn start(draft: &Path, model: &str, id: u64, turn: u64, tell: &Sender<(u64, Told)>) -> Said<Self> {
        let argv = build::claude(model).ok_or("the builder's model is no model")?;
        let command = if std::env::var_os("OTTOSPACE_E2E").is_some() {
            let mut stand_in =
                Command::new(std::env::var("OTTOSPACE_BUILDER").map_err(|_| "no builder in a test run")?);
            stand_in.args(&argv.args).current_dir(draft);
            stand_in
        } else {
            crate::dictate_card::in_folder(&argv, "ottospace-design", draft)?
        };
        let mut process = Lined::start(command).map_err(|why| format!("it did not start: {why}"))?;
        let lines = std::mem::replace(&mut process.lines, channel().1);
        let (gone, owes) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (ends, owed, tell, draft) = (gone.clone(), owes.clone(), tell.clone(), draft.to_path_buf());
        std::thread::spawn(move || {
            let told = |heard| {
                let _ = tell.send((id, Told::Built { turn, heard }));
                web::PAINTED.ring();
            };
            for line in lines {
                match build::heard(&line) {
                    // Read now, between two tools: never a file half written.
                    Some(Heard::Worked) => drop(Files::read(&draft).map(|both| told(Ok(both)))),
                    Some(Heard::Ended(said)) => {
                        owed.store(false, SeqCst);
                        told(Err(said));
                    }
                    None => {}
                }
            }
            ends.store(true, SeqCst);
            // After its answer it may end: the next comment starts another.
            if owed.swap(false, SeqCst) {
                told(Err(Err("it ended".into())));
            }
        });
        Ok(Self { process, gone, owes })
    }

    /// It is asked `words`. `false`: it ended first, and nobody else says so.
    fn ask(&self, words: &str) -> bool {
        self.owes.store(true, SeqCst);
        let _ = self.process.asks.send(ottospace_agents::say::turn(words));
        !(self.gone.load(SeqCst) && self.owes.swap(false, SeqCst))
    }
}

/// The app in Design on the thread's side.
struct Bench {
    id: u64,
    files: Files,
    model: String,
    builder: Option<Builder>,
}

impl Bench {
    fn work(
        bench: &mut Option<Bench>,
        id: u64,
        turn: u64,
        job: DesignJob,
        files: Option<Files>,
        tell: &Sender<(u64, Told)>,
    ) {
        let told = |told| drop(tell.send((id, told)));
        if let DesignJob::Open { model, .. } = &job {
            *bench = None;
            let Some(mut files) = files else {
                return told(Told::News(DesignNews::Shut { why: "there is no home".into() }));
            };
            return match files.open() {
                Ok((kept, draft, steps)) => {
                    // Started now: the first comment does not wait for it.
                    let builder = Builder::start(&files.draft, model, id, turn, tell).ok();
                    let based = files.based;
                    *bench = Some(Bench { id, files, model: model.clone(), builder });
                    told(Told::Open { kept, draft, steps, based })
                }
                Err(why) => told(Told::News(DesignNews::Shut { why })),
            };
        }
        let Some(at) = bench.as_mut().filter(|bench| bench.id == id) else { return };
        // A step that failed says so, with the changes there are.
        let failed = |at: &Bench, why| {
            let steps = at.files.steps().unwrap_or(0);
            told(Told::News(DesignNews::Failed { steps, why }))
        };
        // No change left: from the app as it is now, whatever was done to it meanwhile.
        let anew = |at: &mut Bench| {
            let (kept, draft, steps) = at.files.open()?;
            told(Told::Open { kept, draft, steps, based: at.files.based });
            Ok(())
        };
        let back = |at: &Bench| at.files.back().map(|both| told(Told::Back(both)));
        let done = match job {
            DesignJob::Open { .. } | DesignJob::Show { .. } => Ok(()),
            DesignJob::Ask { words } => {
                if at.builder.as_ref().is_none_or(|builder| builder.gone.load(SeqCst)) {
                    match Builder::start(&at.files.draft, &at.model, id, turn, tell) {
                        Ok(builder) => at.builder = Some(builder),
                        Err(why) => return told(Told::Built { turn, heard: Err(Err(why)) }),
                    }
                }
                if at.builder.as_ref().is_some_and(|builder| !builder.ask(&words)) {
                    told(Told::Built { turn, heard: Err(Err("it ended".into())) });
                }
                Ok(())
            }
            DesignJob::Stop => {
                // Ended before the file is put back: it writes nothing after.
                at.builder = None;
                let done = back(at);
                at.builder = Builder::start(&at.files.draft, &at.model, id, turn, tell).ok();
                done
            }
            DesignJob::Commit { words } => at.files.change(&words),
            DesignJob::Undo { left: 0 } => at.files.undo(0).and_then(|()| anew(at)),
            DesignJob::Undo { left } => at.files.undo(left).and_then(|()| back(at)),
            DesignJob::Discard => at.files.forget().and_then(|()| anew(at)),
            DesignJob::Keep => at.files.keep().map(|stamps| told(Told::Kept(stamps))),
            DesignJob::Close => {
                *bench = None;
                return;
            }
        };
        if let Err(why) = done {
            failed(at, why);
        }
    }
}

impl Workspace {
    /// `Effect::Design`: the thread's part to it, the pane's here.
    pub(crate) fn design_job(&mut self, id: u64, job: &DesignJob, window: &Window, cx: &mut Context<Self>) {
        match job {
            DesignJob::Open { app, pane, .. } => {
                let repo = self.applet_place(app).is_some_and(|place| place.in_a_repo());
                let (draft, tried, up) = Default::default();
                let (seen, based) = (self.web.served(*pane), false);
                self.applets.designs.shown =
                    Some(Shown { id, pane: *pane, repo, kept: None, seen, based, draft, tried, up, turn: 0 });
            }
            DesignJob::Show { kept } => {
                if let Some(shown) = &self.applets.designs.shown {
                    let both = if *kept { shown.kept.clone().unwrap_or_default() } else { shown.draft.clone() };
                    self.design_load(shown.pane, both, false, false, window, cx);
                }
            }
            DesignJob::Stop => {
                if let Some(shown) = &mut self.applets.designs.shown {
                    shown.turn += 1;
                }
            }
            DesignJob::Close => {
                // A click in the draft opens nothing by the app it became.
                self.web.applets_turn();
                let shown = self.applets.designs.shown.take_if(|shown| shown.id == id);
                // The pane may be gone, or never have shown a draft.
                if let Some(shown) = shown
                    && let Some(kept) = shown.kept.clone().filter(|kept| shown.draft != *kept || shown.tried != *kept)
                {
                    let anew = shown.anew(&kept);
                    self.design_load(shown.pane, kept, false, anew, window, cx);
                }
            }
            _ => {}
        }
        let turn = self.applets.designs.shown.as_ref().map_or(0, |shown| shown.turn);
        let files = match job {
            DesignJob::Open { app, .. } => self.applet_place(app).and_then(|place| Files::of(app, &place)),
            _ => None,
        };
        let _ = self.applets.designs.jobs.send(Asked::Job(id, turn, job.clone(), files));
    }

    /// Version `both` in pane `pane`, the picture there now up until it drew; `tried`: a draft, which may not.
    /// `anew`: in a page opened anew, the one there crashed or hangs.
    fn design_load(
        &mut self,
        pane: PaneId,
        both: Both,
        tried: bool,
        mut anew: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let designs = &mut self.applets.designs;
        designs.loads += 1;
        let n = designs.loads;
        if let Some(shown) = designs.shown.as_mut().filter(|shown| shown.pane == pane) {
            anew |= shown.anew(&both);
            shown.up = both.clone();
        }
        designs.loading.insert(pane, Loading { n, tried: tried.then(|| both.clone()) });
        self.applet_reopened(pane, w, cx);
        self.web.applet_show(pane, both.page, n, anew);
        self.design_due(pane, n, w, cx);
    }

    /// Load `n` has its time to draw, while its pane is on show: hidden, a page draws no frame.
    fn design_due(&self, pane: PaneId, n: u64, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(DRAWS).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.applets.designs.loading.get(&pane).is_some_and(|loading| loading.n == n) {
                    return;
                }
                // Nor while it waits for the user to answer its card.
                let asks = this.model.applets.cards.iter().any(|card| card.pane == pane);
                if this.model.pane(pane).is_some() && (asks || !this.model.drawn_panes().contains(&pane)) {
                    return this.design_due(pane, n, window, cx);
                }
                this.applet_late(pane, DRAWS.as_millis() as u64);
                let late = format!("it did not call taloplex.ready() in {} seconds", DRAWS.as_secs());
                this.design_loaded(pane, n, Some((late, true)), window, cx);
            });
        })
        .detach();
    }

    /// Pane `pane` says load `n` drew, or why it broke and whether its page is lost with it. A broken draft
    /// is never shown: the last good one is loaded over it.
    pub(super) fn design_loaded(
        &mut self,
        pane: PaneId,
        n: u64,
        broke: Option<(String, bool)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let designs = &mut self.applets.designs;
        if !designs.loading.get(&pane).is_some_and(|loading| loading.n == n) {
            return;
        }
        let tried = designs.loading.remove(&pane).and_then(|loading| loading.tried);
        let (Some(tried), Some(shown)) = (tried, designs.shown.as_mut().filter(|shown| shown.pane == pane)) else {
            return self.web.applet_shown(pane);
        };
        let id = shown.id;
        if let Some((_, lost)) = &broke {
            let good = shown.draft.clone();
            self.design_load(pane, good, false, *lost, window, cx);
        } else {
            shown.draft = tried;
            self.web.applet_shown(pane);
        }
        let news = DesignNews::Tried { n, broke: broke.map(|(why, _)| why) };
        self.dispatch(Action::DesignSaid { id, news }, Origin::System, window, cx);
    }

    /// Whether `pane`'s document is a draft's: any while the pane is in Design. The one Design leaves there is the kept
    /// app's, and what the draft's before it still says is not heard (`Web::applet_doc`).
    pub(super) fn applet_draft_in(&self, pane: PaneId) -> bool {
        self.applets.designs.shown.as_ref().is_some_and(|shown| shown.pane == pane)
    }

    /// The `app.json` of what `pane` shows of Design. None: it is not in Design.
    pub(super) fn applet_listed(&self, pane: PaneId) -> Option<Listed> {
        let shown = self.applets.designs.shown.as_ref().filter(|shown| shown.pane == pane)?;
        Some(Listed(shown.up.about.clone()))
    }

    /// The page the app in Design was as the user saw it. None for a draft on another version: it is other code.
    pub(super) fn applet_seen(&self) -> Option<Arc<[u8]>> {
        self.applets.designs.shown.as_ref().filter(|shown| shown.based)?.seen.clone()
    }

    /// The app quits: its builder ends first, or it would write on.
    pub(crate) fn design_quit(&mut self) {
        let designs = &mut self.applets.designs;
        // No more jobs: the thread ends, its builder with it.
        designs.jobs = channel().0;
        let until = std::time::Instant::now() + Duration::from_secs(1);
        while designs.thread.as_ref().is_some_and(|thread| !thread.is_finished()) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// What the thread said since the last look.
    pub(super) fn design_heard(&mut self, window: &Window, cx: &mut Context<Self>) {
        let crashed = |(pane, loading): (&PaneId, &Loading)| {
            (loading.tried.is_some() && self.web.stopped(*pane).is_some()).then_some((*pane, loading.n))
        };
        let crashed: Vec<_> = self.applets.designs.loading.iter().filter_map(crashed).collect();
        for (pane, n) in crashed {
            self.design_loaded(pane, n, Some(("its page crashed".into(), true)), window, cx);
        }
        while let Ok((id, told)) = self.applets.designs.told.try_recv() {
            let Some(shown) = self.applets.designs.shown.as_mut().filter(|shown| shown.id == id) else { continue };
            let pane = shown.pane;
            let news = match told {
                Told::Open { kept, draft, steps, based } => {
                    // First opened, the pane shows the kept version already.
                    let first = shown.kept.is_none();
                    let load = (!first || draft != kept).then(|| draft.clone());
                    if first {
                        shown.up = kept.clone();
                    } else if steps == 0 {
                        // Loaded now: the user sees it.
                        shown.seen = Some(Arc::from(&kept.page[..]));
                    }
                    (shown.kept, shown.tried, shown.draft, shown.based) = (Some(kept), draft.clone(), draft, based);
                    if let Some(draft) = load {
                        self.design_load(pane, draft, false, false, window, cx);
                    }
                    DesignNews::Opened { steps }
                }
                Told::Built { turn, .. } if turn != shown.turn => continue,
                Told::Built { heard: Ok(both), .. } => {
                    if shown.tried == both {
                        continue;
                    }
                    let gone = both.about.is_none() && shown.draft.about.is_some();
                    let wrong = both.wrong().or_else(|| gone.then(|| "its app.json is gone".into()));
                    shown.tried = both.clone();
                    self.design_load(pane, both, true, false, window, cx);
                    let n = self.applets.designs.loads;
                    self.dispatch(
                        Action::DesignSaid { id, news: DesignNews::Trying { n } },
                        Origin::System,
                        window,
                        cx,
                    );
                    // What it asks for can't be read: as broken as a page that is.
                    if let Some(why) = wrong {
                        self.design_loaded(pane, n, Some((why, false)), window, cx);
                    }
                    continue;
                }
                Told::Built { heard: Err(said), .. } => DesignNews::Ended { said },
                Told::Back(both) => {
                    // A broken draft taken back is loaded over already: twice, what is typed there may be lost.
                    let trying = self.applets.designs.loading.get(&pane).is_some_and(|loading| loading.tried.is_some());
                    let there = shown.up == both && !trying;
                    (shown.draft, shown.tried) = (both.clone(), both.clone());
                    // Before pressed meanwhile: the kept version stays.
                    if !there && !self.model.design.as_ref().is_some_and(|design| design.before) {
                        self.design_load(pane, both, false, false, window, cx);
                    }
                    continue;
                }
                Told::Kept(stamps) => {
                    shown.kept = Some(shown.draft.clone());
                    (shown.seen, shown.based) = (Some(Arc::from(&shown.draft.page[..])), true);
                    if let Some([repository, was, now]) = stamps {
                        self.dispatch(Action::AppletKept { repository, was, now }, Origin::System, window, cx);
                    }
                    // Its title may be another: the app's name, where `app.json` gives none.
                    self.applets_read();
                    DesignNews::Kept
                }
                Told::News(news) => news,
            };
            self.dispatch(Action::DesignSaid { id, news }, Origin::System, window, cx);
        }
    }

    /// ⌘↵ (Keep) or ⌘Z (Undo) in Design's line. `false`: it is not Design's; ⌘Z over typed words is the field's.
    pub(crate) fn design_key(&mut self, act: DesignAct, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(InlineInput::Design { pane, text }) = &self.model.inline_input else { return false };
        let pane = *pane;
        if act == DesignAct::Undo && !text.text().is_empty() {
            return false;
        }
        self.dispatch(Action::Design { pane, design: act }, self.input, window, cx);
        cx.notify();
        true
    }

    /// A press while Design's line has the keyboard: its bar's leaves it there, any other gives it to
    /// the app, Design still on. `false`: another line has it.
    pub(crate) fn design_press(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(InlineInput::Design { pane, .. }) = self.model.inline_input else { return false };
        let on = |name: &&str| self.controls.bounds(&format!("design-{name}:{pane}")).is_some_and(|b| b.contains(&at));
        if !BAR.iter().any(on) {
            self.dispatch(Action::Focus { pane }, self.input, window, cx);
        }
        true
    }

    /// Design's bar at the foot of its pane: how it goes, the line, and the draft's buttons.
    pub(crate) fn design_bar(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let design = self.model.design.as_ref().filter(|design| design.pane == pane)?;
        let send = move |act: DesignAct| {
            move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                drop(this.dispatch(Action::Design { pane, design: act }, this.input, window, cx));
                cx.notify();
            }
        };
        // As a composer's: what the comment is about, taken off by a click.
        let about = design.spot.as_ref().map(|spot| {
            let tip = "What the comment is about · click: the whole app again";
            let chip = ui::chip(spot.label.clone(), None).id(("design-whole", pane));
            let drop = send(DesignAct::Whole);
            chip.child(self.controls.mark(format!("design-whole:{pane}")))
                .child(div().px(px(theme::SPACE_1)).text_color(rgb(theme::MUTED)).child("×"))
                .cursor_pointer()
                .tooltip(move |_, cx| cx.new(|_| crate::Tooltip(tip.into())).into())
                .on_click(cx.listener(move |this, _, window, cx| drop(this, window, cx)))
        });
        let comment = self.icon_word(
            format!("design-comment:{pane}"),
            ("icons/comment.svg", "Comment on a part of the app"),
            send(DesignAct::Comment),
            cx,
        );
        let typing = self.model.open_field().is_some_and(|(of, _)| of == "design");
        let typed = send(DesignAct::Type);
        let line = div()
            .id(("design-line", pane))
            .relative()
            .flex()
            .flex_1()
            .min_w(px(120.))
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(if typing { theme::PRIMARY } else { theme::BORDER }))
            .bg(rgb(theme::BACKGROUND))
            .child(self.controls.mark(format!("design-line:{pane}")))
            .map(|d| match typing {
                true => d.child(self.render_field_of("design", "Say what to change", cx)),
                false => d
                    .text_color(rgb(theme::MUTED))
                    .child("Say what to change")
                    .on_click(cx.listener(move |this, _, window, cx| typed(this, window, cx))),
            });
        let word = |name: &str, label: &'static str, tip: &'static str, act: DesignAct| {
            let word = self.word(format!("design-{name}:{pane}"), (label, tip), send(act), cx);
            word.flex_none().when(!design.may(act), |d| d.text_color(rgb(theme::MUTED)).opacity(0.5))
        };
        let sure = if design.discards { "Discard?" } else { "Discard" };
        let said = div().text_xs().text_color(rgb(theme::MUTED)).child(crate::cut_text(design.line()));
        let buttons = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(comment.flex_none())
            .children(about)
            .child(line)
            .child(word("undo", "Undo", "Take back the last comment · ⌘Z", DesignAct::Undo))
            .child(word(
                "before",
                if design.before { "Draft" } else { "Before" },
                "The kept version, or the draft",
                DesignAct::Before,
            ))
            .child(word("discard", sure, "Drop every change in the draft", DesignAct::Discard))
            .child(word("keep", "Keep", "The draft becomes the app · ⌘↵", DesignAct::Keep));
        let bar = div()
            .id(("design-bar", pane))
            // Not the pane's press, which takes the keyboard from the line.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::RAISED))
            .child(said)
            .child(buttons);
        Some(bar.into_any_element())
    }

    /// Design as the state gives it (`apps_bar.design`): counts, never a word of it.
    pub(super) fn design_json(&self) -> Option<serde_json::Value> {
        let design = self.model.design.as_ref()?;
        // Test runs only: where its buttons are drawn; sneak mode, which else says, waits while its line has the keys.
        let rects = std::env::var_os("OTTOSPACE_E2E").map(|_| {
            let at = |name: &&str| self.controls.bounds(&format!("design-{name}:{}", design.pane));
            BAR.iter()
                .filter_map(|name| Some((*name, crate::rect(at(name)?))))
                .collect::<std::collections::BTreeMap<_, _>>()
        });
        Some(serde_json::json!({
            "rects": rects, "loads": rects.as_ref().map(|_| self.applets.designs.loads),
            "pane": design.pane, "open": design.open, "steps": design.steps, "making": design.is_making(),
            "waiting": design.waits(), "before": design.before, "about": design.spot.is_some(), "loading": self.applets.designs.loading.contains_key(&design.pane),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn made(name: &str) -> (Temp, Files) {
        let temp = Temp(std::env::temp_dir().join(format!("ottospace-design-{name}-{}", std::process::id())));
        let app = temp.0.join("app");
        let files = Files { repo: app.clone(), app, draft: temp.0.join("drafts/app"), hooks: Vec::new(), based: false };
        std::fs::create_dir_all(&files.app).unwrap();
        std::fs::write(files.app.join("app.json"), r#"{"name":"Made up"}"#).unwrap();
        std::fs::write(files.app.join(FILE), "one\r\n").unwrap();
        (temp, files)
    }

    fn change(files: &Files, text: &str, words: &str) {
        let about = Files::read(&files.draft).unwrap().about;
        Files::write(&files.draft, &Both { page: text.into(), about }, None).unwrap();
        files.change(words).unwrap();
    }

    /// `Files::open`: the page kept, the draft's, its changes.
    fn opened(files: &mut Files) -> (String, String, usize) {
        let (kept, draft, steps) = files.open().unwrap();
        (String::from_utf8(kept.page).unwrap(), String::from_utf8(draft.page).unwrap(), steps)
    }

    fn app(files: &Files) -> String {
        std::fs::read_to_string(files.app.join(FILE)).unwrap()
    }

    #[test]
    fn a_draft_is_kept_as_one_version_named_by_its_comments_and_the_folder_stays_clean() {
        let (_temp, mut files) = made("keep");
        assert_eq!(opened(&mut files), ("one\r\n".into(), "one\r\n".into(), 0));
        change(&files, "two", "Bigger");
        change(&files, "three", "Red\nand bold");
        assert_eq!(app(&files), "one\r\n", "the app is as it was");
        assert!(files.unkept());
        // Opened again: the draft of last time.
        std::fs::write(files.draft.join(FILE), "half a cha").unwrap();
        assert_eq!(opened(&mut files), ("one\r\n".into(), "three".into(), 2));
        files.keep().unwrap();
        assert_eq!(app(&files), "three");
        assert_eq!(
            files.ask(&["log", "--format=%an: %B"], "").unwrap(),
            "Taloplex: 2 changes\n\n- Bigger\n- Red and bold\n\nTaloplex: Before Design"
        );
        assert_eq!(files.ask(&["status", "--porcelain"], "").unwrap(), "");
        assert_eq!(files.ask(&["ls-tree", "--name-only", "HEAD"], "").unwrap(), "app.json\nindex.html");
        assert_eq!(opened(&mut files), ("three".into(), "three".into(), 0));
        std::fs::write(files.app.join(FILE), "mine").unwrap();
        assert!(!files.unkept(), "edited outside Design, no change of a draft waits");
    }

    #[test]
    fn an_app_of_a_repository_is_kept_in_its_checkout_with_no_commit_there() {
        let (temp, mut files) = made("repo");
        (files.repo, files.draft) = (temp.0.join("history/app"), temp.0.join("drafts/app"));
        files.run(child::git_read(&temp.0), &["init", "-q", "--template="], "").unwrap();
        assert_eq!(files.open().unwrap().2, 0);
        change(&files, "two", "Bigger");
        files.keep().unwrap();
        assert_eq!((app(&files).as_str(), files.open().unwrap().2), ("two", 0));
        assert_eq!(files.ask(&["log", "--format=%s"], "").unwrap(), "Bigger\nBefore Design");
        assert!(!files.app.join(".git").exists());
        let commits = files.run(child::git_read(&temp.0), &["rev-list", "--all", "--count"], "").unwrap();
        assert_eq!(commits.trim(), "0");
        // On a branch where its folder is a link, nothing is read or written through it.
        change(&files, "three", "Red");
        let away = temp.0.join("away");
        std::fs::rename(&files.app, &away).unwrap();
        std::os::unix::fs::symlink(&away, &files.app).unwrap();
        assert!(files.open().is_err() && files.keep().is_err());
        assert_eq!(std::fs::read(away.join(FILE)).unwrap(), b"two");
    }

    /// What an app asks to use changes with its page: a comment's draft, kept or undone with it.
    #[test]
    fn a_draft_holds_its_app_json_too_and_a_repositorys_keep_says_the_folder_it_makes() {
        let (temp, mut files) = made("about");
        let about = |files: &Files| std::fs::read_to_string(files.app.join(ABOUT)).unwrap();
        let asks = r#"{"name":"Made up","uses":{"network":{"api.example.com":{"access":"read"}}}}"#;
        (files.repo, files.draft) = (temp.0.join("history/app"), temp.0.join("drafts/app"));
        files.open().unwrap();
        std::fs::write(files.draft.join(ABOUT), asks).unwrap();
        files.change("Read it").unwrap();
        assert!(files.unkept(), "its app.json alone is a change");
        assert_ne!(about(&files), asks);
        files.undo(0).unwrap();
        files.open().unwrap();
        assert_eq!(std::fs::read_to_string(files.draft.join(ABOUT)).unwrap(), about(&files), "undone with the rest");
        std::fs::write(files.draft.join(ABOUT), asks).unwrap();
        files.change("Read it").unwrap();
        let was = ottospace_routines::applets::contents(&files.app).unwrap();
        let stamps = files.keep().unwrap();
        let now = ottospace_routines::applets::contents(&files.app).unwrap();
        let repository = super::super::repository(&files.app).unwrap();
        assert_eq!((about(&files).as_str(), stamps), (asks, Some([repository, was, now])));
        // Changed outside meanwhile: never kept over.
        change(&files, "two", "Bigger");
        std::fs::write(files.app.join(ABOUT), "{}").unwrap();
        assert!(files.keep().unwrap_err().contains("changed outside Design"));
        assert_eq!((about(&files).as_str(), app(&files).as_str()), ("{}", "one\r\n"));
        let wrong = |about: &str| Both { page: Vec::new(), about: Some(about.into()) }.wrong();
        assert_eq!(wrong(asks), None);
        assert!(wrong(r#"{"uses":{"files":true}}"#).unwrap().starts_with("app.json: uses: "));
        assert!(wrong(r#"{"name":42}"#).is_some(), "as the list reads it");
    }

    #[test]
    fn undo_goes_back_a_change_at_a_time_and_a_forgotten_draft_is_the_app() {
        let (_temp, mut files) = made("undo");
        files.open().unwrap();
        change(&files, "two", "Bigger");
        change(&files, "three", "Red");
        files.undo(1).unwrap();
        files.undo(1).unwrap();
        assert_eq!(files.back().unwrap().page, b"two", "one that was not written takes no other with it");
        assert_eq!(std::fs::read(files.draft.join(FILE)).unwrap(), b"two");
        files.undo(0).unwrap();
        assert_eq!((files.back().unwrap().page, files.open().unwrap().2), (b"one\r\n".to_vec(), 0));
        change(&files, "two", "Bigger");
        files.forget().unwrap();
        assert_eq!(files.back().unwrap().page, b"one\r\n");
    }

    #[test]
    fn an_app_changed_outside_is_committed_first_and_never_kept_over() {
        let (_temp, mut files) = made("outside");
        files.open().unwrap();
        change(&files, "two", "Bigger");
        std::fs::write(files.app.join(FILE), "mine").unwrap();
        assert!(files.keep().unwrap_err().contains("changed outside Design"));
        assert_eq!(app(&files), "mine");
        // Opened again the draft waits, still not kept over it, but once the app is back it can be.
        assert_eq!(opened(&mut files), ("mine".into(), "two".into(), 1));
        assert!(files.keep().is_err() && !files.based, "nor what is allowed the one there now");
        std::fs::write(files.app.join(FILE), "one\r\n").unwrap();
        files.open().unwrap();
        assert!(files.based);
        files.keep().unwrap();
        assert_eq!(app(&files), "two");
        change(&files, "three", "Red");
        std::fs::write(files.app.join(FILE), "mine").unwrap();
        files.forget().unwrap();
        assert_eq!(opened(&mut files), ("mine".into(), "mine".into(), 0));

        // Committed outside with no change in the draft yet: the change is on what it was made from.
        let head = files.at("HEAD").unwrap();
        let theirs = files.commit(Some(&head), &[(FILE, b"theirs")], "Theirs").unwrap();
        files.advance(&theirs, Some(&head)).unwrap();
        std::fs::write(files.app.join(FILE), "theirs").unwrap();
        change(&files, "two", "Bigger");
        assert!(files.keep().unwrap_err().contains("changed outside Design"));
        assert_eq!((app(&files), files.at("HEAD").unwrap()), ("theirs".into(), theirs));
        // Undone: the next change starts from theirs.
        files.undo(0).unwrap();
        assert_eq!(files.open().unwrap().1.page, b"theirs");
    }

    #[test]
    fn what_the_user_staged_stays_and_a_locked_index_stops_nothing() {
        let (_temp, mut files) = made("staged");
        files.open().unwrap();
        let staged = files.ask(&["hash-object", "-w", "--stdin"], "staged").unwrap();
        files.ask(&["update-index", "--cacheinfo", &format!("100644,{staged},{FILE}")], "").unwrap();
        change(&files, "two", "Bigger");
        files.keep().unwrap();
        assert_eq!(files.at(&format!(":{FILE}")).unwrap(), staged);
        let lock = files.app.join(".git/index.lock");
        std::fs::write(&lock, "").unwrap();
        change(&files, "three", "Red");
        files.keep().unwrap();
        assert_eq!((app(&files).as_str(), files.steps().unwrap()), ("three", 0));
    }

    #[test]
    fn git_runs_no_hook_or_filter_of_the_apps() {
        let (temp, mut files) = made("hooks");
        files.open().unwrap();
        let ran = temp.0.join("ran");
        let hook = files.app.join(".git/hooks/reference-transaction");
        config::write_mode(
            hook.parent().unwrap(),
            "reference-transaction",
            format!("#!/bin/sh\ntouch '{}'\n", ran.display()).as_bytes(),
            Some(0o755),
        )
        .unwrap();
        files.ask(&["config", "filter.x.clean", &format!("touch '{}'; cat", ran.display())], "").unwrap();
        std::fs::write(files.app.join(".gitattributes"), "* filter=x\n").unwrap();
        // Nor what checks a signature, nor what would fetch an object that is missing.
        let program = temp.0.join("program");
        config::write_mode(
            &temp.0,
            "program",
            format!("#!/bin/sh\ntouch '{}'\n", ran.display()).as_bytes(),
            Some(0o755),
        )
        .unwrap();
        let named = program.to_str().unwrap();
        for (key, value) in [
            ("hook.made=up.event", "reference-transaction"),
            ("hook.made=up.command", named),
            ("log.showSignature", "true"),
            ("gpg.program", named),
            ("core.sshCommand", named),
            ("remote.origin.url", "ssh://made.up/app"),
            ("remote.origin.promisor", "true"),
            ("extensions.partialClone", "origin"),
            ("core.repositoryFormatVersion", "1"),
        ] {
            files.ask(&["config", key, value], "").unwrap();
        }
        files.open().unwrap();
        change(&files, "two", "Bigger");
        // Signed, as far as git can tell.
        let commit = files.ask(&["cat-file", "commit", DRAFT], "").unwrap();
        let signed = commit.replacen(
            "\n\n",
            "\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n made up\n -----END PGP SIGNATURE-----\n\n",
            1,
        );
        let signed = files.ask(&["hash-object", "-t", "commit", "-w", "--stdin"], &signed).unwrap();
        files.ask(&["update-ref", DRAFT, &signed], "").unwrap();
        files.keep().unwrap();
        assert!(files.both_at(&"1".repeat(40)).is_err());
        assert!(!ran.exists());
    }
}
