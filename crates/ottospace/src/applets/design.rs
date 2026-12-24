//! Design in the shell (`model::design`): an app's draft, its builder and what its pane shows.
//!
//! The draft's file is alone in `<home>/app-drafts/<id>`, the builder's folder. Its changes are commits
//! of the app's own repository at `DRAFT`, one a comment. git runs by plumbing alone: no hook, no
//! filter, no file of the app's folder written but `index.html`, by Keep.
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
use ottospace_core::applets::Spot;
use ottospace_core::marks::MarkInput;
use ottospace_core::model::design::{DesignAct, DesignJob, DesignNews, PointTo};
use ottospace_core::model::web::Page;
use ottospace_core::{Action, Kind, Origin, PaneId, theme};

use crate::child::{self, Lined};
use crate::look::rgb;
use crate::{Workspace, config, web};

/// The app's one file.
const FILE: &str = "index.html";
/// Where the draft's changes are, in the app's repository: no branch of the user's.
const DRAFT: &str = "refs/ottospace/draft";
/// The builder's model: the fastest of those tried that got each change right (`docs/ai/apps/plan.md`).
const MODEL: &str = "sonnet";
/// The bar's controls, each `design-<name>:<pane>`.
const BAR: [&str; 7] = ["point", "unpoint", "line", "undo", "before", "discard", "keep"];
/// How long one git command may take.
const WITHIN: Duration = Duration::from_secs(20);
/// How long a version may take to draw (`otto.ready`).
const DRAWS: Duration = Duration::from_secs(2);

type Said<T> = Result<T, String>;

/// What the thread says of Design `id`.
enum Told {
    Open {
        kept: Vec<u8>,
        draft: Vec<u8>,
        steps: usize,
    },
    /// The file as the builder's last tool left it, or what its turn said; the builder's `turn`.
    Built {
        turn: u64,
        heard: Result<Vec<u8>, Said<String>>,
    },
    /// The draft went back to this.
    Back(Vec<u8>),
    News(DesignNews),
}

/// A version loading in its pane, its last picture still up.
struct Loading {
    n: u64,
    /// A draft being tried: its bytes. None: one that drew before.
    tried: Option<Vec<u8>>,
}

/// The app in Design, as its pane shows it.
struct Shown {
    id: u64,
    pane: PaneId,
    kept: Vec<u8>,
    /// The last draft that drew.
    draft: Vec<u8>,
    /// The last one tried: the same again is not.
    tried: Vec<u8>,
    /// Stops so far: a builder of before says nothing now.
    turn: u64,
}

pub(crate) struct Designs {
    jobs: Sender<(u64, u64, DesignJob)>,
    told: Receiver<(u64, Told)>,
    shown: Option<Shown>,
    /// By pane: one left may still load as another opens.
    loading: HashMap<PaneId, Loading>,
    loads: u64,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Designs {
    pub(super) fn new() -> Self {
        let (jobs, asked) = channel::<(u64, u64, DesignJob)>();
        let (tell, told) = channel();
        let thread = std::thread::spawn(move || {
            let mut bench: Option<Bench> = None;
            while let Ok((id, turn, job)) = asked.recv() {
                Bench::work(&mut bench, id, turn, job, &tell);
                web::PAINTED.ring();
            }
        });
        Self { jobs, told, shown: None, loading: HashMap::new(), loads: 0, thread: Some(thread) }
    }
}

/// An app's repository and its draft's folder.
struct Files {
    app: PathBuf,
    draft: PathBuf,
    /// The hooks its git config names (git 2.54), kept off.
    hooks: Vec<String>,
}

impl Files {
    fn git(&self) -> Command {
        let mut git = child::git_read(&self.app);
        git.env("GIT_DIR", self.app.join(".git")).env("GIT_WORK_TREE", &self.app);
        // A missing object is an error, never fetched by a program the repository's config names.
        git.env("GIT_NO_LAZY_FETCH", "1").args(["-c", "protocol.allow=never"]);
        // By the environment: a hook's name may hold a `=`.
        git.env("GIT_CONFIG_COUNT", self.hooks.len().to_string());
        for (n, hook) in self.hooks.iter().enumerate() {
            git.env(format!("GIT_CONFIG_KEY_{n}"), format!("{hook}.enabled"));
            git.env(format!("GIT_CONFIG_VALUE_{n}"), "false");
        }
        for who in ["AUTHOR", "COMMITTER"] {
            git.env(format!("GIT_{who}_NAME"), "ottospace").env(format!("GIT_{who}_EMAIL"), "ottospace@localhost");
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

    /// `index.html` in commit `at`.
    fn file_at(&self, at: &str) -> Said<Vec<u8>> {
        self.run(self.git(), &["cat-file", "blob", &format!("{at}:{FILE}")], "").map(String::into_bytes)
    }

    fn read(dir: &Path) -> Said<Vec<u8>> {
        let bytes = crate::collect::read_plain(&dir.join(FILE), web::MAX_PAGE).ok_or("its index.html can't be read")?;
        // git's answers are read as text: any other would not come back the same.
        String::from_utf8(bytes).map(String::into_bytes).map_err(|_| "its index.html is not UTF-8 text".into())
    }

    fn write(dir: &Path, bytes: &[u8]) -> Said<()> {
        config::write_private(dir, FILE, bytes).map_err(|why| format!("index.html was not written: {why}"))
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
        self.ask(&["update-ref", "-m", "ottospace: Design", "HEAD", new, old.unwrap_or("")], "").map(drop)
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

    /// The draft ready to change: the app's repository made if it has none, what changed outside Design
    /// committed first (the draft starts from the app as it runs), the draft of last time found.
    fn open(&mut self) -> Said<(Vec<u8>, Vec<u8>, usize)> {
        let kept = Self::read(&self.app)?;
        if !self.app.join(".git").exists() {
            self.run(child::git_read(&self.app), &["init", "-q", "--template="], "")?;
        }
        self.hooks = ottospace_moves::git::programs(&self.app, WITHIN)?;
        self.hooks.retain(|name| name.starts_with("hook."));
        let head = self.at("HEAD^{commit}");
        if !head.as_ref().is_some_and(|head| self.file_at(head).is_ok_and(|bytes| bytes == kept)) {
            let about = crate::collect::read_plain(&self.app.join("app.json"), 1 << 20).unwrap_or_default();
            let mut files = vec![(FILE, &kept[..])];
            if head.is_none() {
                files.push(("app.json", &about[..]));
            }
            let new = self.commit(head.as_deref(), &files, "Before Design")?;
            self.advance(&new, head.as_deref())?;
            self.follow(&new, head.as_deref(), &files.iter().map(|(name, _)| *name).collect::<Vec<_>>());
        }
        let steps = self.steps()?;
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

    /// The draft's file as one more change.
    fn change(&self, words: &str) -> Said<()> {
        let bytes = Self::read(&self.draft)?;
        let parent = self.at(DRAFT).ok_or("the draft is gone: open Design again")?;
        let new = self.commit(Some(&parent), &[(FILE, &bytes)], words)?;
        self.ask(&["update-ref", DRAFT, &new, &parent], "").map(drop)
    }

    /// The last change goes, `left` staying.
    fn undo(&self, left: usize) -> Said<()> {
        if self.steps()? <= left {
            return Ok(());
        }
        self.ask(&["update-ref", DRAFT, &format!("{DRAFT}~1")], "").map(drop)
    }

    /// The draft's file as its last change left it.
    fn back(&self) -> Said<Vec<u8>> {
        let bytes = self.file_at(DRAFT)?;
        Self::write(&self.draft, &bytes).map(|()| bytes)
    }

    /// The draft becomes the app, one commit named by its comments. Refused if the app changed since.
    fn keep(&self) -> Said<()> {
        let changed = || "The app changed outside Design since: discard the draft, or put the app back".to_string();
        let head = self.at("HEAD^{commit}").ok_or("the app has no version yet")?;
        let was = self.file_at(&head)?;
        if self.ask(&["merge-base", "--is-ancestor", &head, DRAFT], "").is_err() || Self::read(&self.app)? != was {
            return Err(changed());
        }
        let log = ["log", "--reverse", "--no-show-signature", "--format=%s", DRAFT, &format!("^{head}")];
        let said = self.ask(&log, "")?;
        let words = match said.lines().count() {
            1 => said,
            n => format!("{n} changes\n\n{}", said.lines().map(|line| format!("- {line}\n")).collect::<String>()),
        };
        let bytes = self.file_at(DRAFT)?;
        let new = self.commit(Some(&head), &[(FILE, &bytes)], &words)?;
        // The branch first, which moves only from `head`; the file only if it is still as looked at.
        self.advance(&new, Some(&head))?;
        let now = Self::read(&self.app).and_then(|now| if now == was { Ok(()) } else { Err(changed()) });
        if let Err(why) = now.and_then(|()| Self::write(&self.app, &bytes)) {
            self.advance(&head, Some(&new))?;
            return Err(why);
        }
        self.follow(&new, Some(&head), &[FILE]);
        self.forget()
    }
}

/// Has an app's page (`otto.js`) outline what is pointed at, or stop.
fn point_script(to: PointTo) -> &'static str {
    match to {
        PointTo::On => "window.__ottoPoint?.('on')",
        PointTo::Off => "window.__ottoPoint?.('off')",
        PointTo::Wider => "window.__ottoPoint?.('wider')",
        PointTo::Narrower => "window.__ottoPoint?.('narrower')",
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
    fn start(draft: &Path, id: u64, turn: u64, tell: &Sender<(u64, Told)>) -> Said<Self> {
        let command = if std::env::var_os("OTTOSPACE_E2E").is_some() {
            let mut stand_in =
                Command::new(std::env::var("OTTOSPACE_BUILDER").map_err(|_| "no builder in a test run")?);
            stand_in.current_dir(draft);
            stand_in
        } else {
            let argv = build::claude(MODEL).ok_or("the builder's model is no model")?;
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
                    Some(Heard::Worked) => drop(Files::read(&draft).map(|bytes| told(Ok(bytes)))),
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
    builder: Option<Builder>,
}

impl Bench {
    fn work(bench: &mut Option<Bench>, id: u64, turn: u64, job: DesignJob, tell: &Sender<(u64, Told)>) {
        let told = |told| drop(tell.send((id, told)));
        if let DesignJob::Open { app, .. } = &job {
            *bench = None;
            let Some((app, draft)) =
                config::applets_dir().zip(config::applet_draft(app)).map(|(all, d)| (all.join(app), d))
            else {
                return told(Told::News(DesignNews::Shut { why: "there is no home".into() }));
            };
            let mut files = Files { app, draft, hooks: Vec::new() };
            return match files.open() {
                Ok((kept, draft, steps)) => {
                    // Started now: the first comment does not wait for it.
                    let builder = Builder::start(&files.draft, id, turn, tell).ok();
                    *bench = Some(Bench { id, files, builder });
                    told(Told::Open { kept, draft, steps })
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
        let anew = |at: &mut Bench| at.files.open().map(|(kept, draft, steps)| told(Told::Open { kept, draft, steps }));
        let back = |at: &Bench| at.files.back().map(|bytes| told(Told::Back(bytes)));
        let done = match job {
            DesignJob::Open { .. } | DesignJob::Show { .. } | DesignJob::Point { .. } => Ok(()),
            DesignJob::Ask { words } => {
                if at.builder.as_ref().is_none_or(|builder| builder.gone.load(SeqCst)) {
                    match Builder::start(&at.files.draft, id, turn, tell) {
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
                at.builder = Builder::start(&at.files.draft, id, turn, tell).ok();
                done
            }
            DesignJob::Commit { words } => at.files.change(&words),
            DesignJob::Undo { left: 0 } => at.files.undo(0).and_then(|()| anew(at)),
            DesignJob::Undo { left } => at.files.undo(left).and_then(|()| back(at)),
            DesignJob::Discard => at.files.forget().and_then(|()| anew(at)),
            DesignJob::Keep => at.files.keep().map(|()| told(Told::News(DesignNews::Kept))),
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
            DesignJob::Open { pane, .. } => {
                let (kept, draft, tried) = Default::default();
                self.applets.designs.shown = Some(Shown { id, pane: *pane, kept, draft, tried, turn: 0 });
            }
            DesignJob::Show { kept } => {
                if let Some(shown) = &self.applets.designs.shown {
                    let bytes = if *kept { shown.kept.clone() } else { shown.draft.clone() };
                    self.design_load(shown.pane, bytes, false, false, window, cx);
                }
            }
            DesignJob::Point { to } => {
                if let Some(shown) = &self.applets.designs.shown {
                    self.web.applet_run(shown.pane, point_script(*to));
                }
            }
            DesignJob::Stop => {
                if let Some(shown) = &mut self.applets.designs.shown {
                    shown.turn += 1;
                }
            }
            DesignJob::Close => {
                let shown = self.applets.designs.shown.take_if(|shown| shown.id == id);
                // The pane may be gone, or never have shown a draft.
                if let Some(shown) = shown.filter(|s| !s.kept.is_empty() && (s.draft != s.kept || s.tried != s.kept)) {
                    self.design_load(shown.pane, shown.kept, false, false, window, cx);
                }
            }
            _ => {}
        }
        let turn = self.applets.designs.shown.as_ref().map_or(0, |shown| shown.turn);
        let _ = self.applets.designs.jobs.send((id, turn, job.clone()));
    }

    /// Version `bytes` in pane `pane`, the picture there now up until it drew; `tried`: a draft, which may not.
    /// `anew`: in a page opened anew, the one there crashed or hangs.
    fn design_load(
        &mut self,
        pane: PaneId,
        bytes: Vec<u8>,
        tried: bool,
        anew: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let designs = &mut self.applets.designs;
        designs.loads += 1;
        let n = designs.loads;
        designs.loading.insert(pane, Loading { n, tried: tried.then(|| bytes.clone()) });
        self.applet_reopened(pane);
        self.web.applet_show(pane, bytes, n, anew);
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
                if this.model.pane(pane).is_some() && !this.model.shown_panes().contains(&pane) {
                    return this.design_due(pane, n, window, cx);
                }
                let late = format!("it did not call otto.ready() in {} seconds", DRAWS.as_secs());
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
                Told::Open { kept, draft, steps } => {
                    // First opened, the pane shows the kept version already.
                    let load = (!shown.kept.is_empty() || draft != kept).then(|| draft.clone());
                    (shown.kept, shown.tried, shown.draft) = (kept, draft.clone(), draft);
                    if let Some(draft) = load {
                        self.design_load(pane, draft, false, false, window, cx);
                    }
                    DesignNews::Opened { steps }
                }
                Told::Built { turn, .. } if turn != shown.turn => continue,
                Told::Built { heard: Ok(bytes), .. } => {
                    if shown.tried == bytes {
                        continue;
                    }
                    shown.tried = bytes.clone();
                    self.design_load(pane, bytes, true, false, window, cx);
                    DesignNews::Trying { n: self.applets.designs.loads }
                }
                Told::Built { heard: Err(said), .. } => DesignNews::Ended { said },
                Told::Back(bytes) => {
                    (shown.draft, shown.tried) = (bytes.clone(), bytes.clone());
                    // Before pressed meanwhile: the kept version stays.
                    if !self.model.design.as_ref().is_some_and(|design| design.before) {
                        self.design_load(pane, bytes, false, false, window, cx);
                    }
                    continue;
                }
                Told::News(news) => {
                    if news == DesignNews::Kept {
                        shown.kept = shown.draft.clone();
                    }
                    news
                }
            };
            self.dispatch(Action::DesignSaid { id, news }, Origin::System, window, cx);
        }
    }

    /// Pane `pane`'s page drew: one loaded while the user points outlines too.
    pub(super) fn design_drew(&self, pane: PaneId) {
        if self.model.design.as_ref().is_some_and(|design| design.pane == pane && design.pointing) {
            self.web.applet_run(pane, point_script(PointTo::On));
        }
    }

    /// Pane `pane`'s page says the user pointed at `spot`.
    pub(super) fn design_picked(&mut self, pane: PaneId, spot: Spot, window: &Window, cx: &mut Context<Self>) {
        if let Some(id) = self.model.design.as_ref().filter(|design| design.pane == pane).map(|design| design.id) {
            self.dispatch(Action::DesignSaid { id, news: DesignNews::Picked { spot } }, Origin::System, window, cx);
        }
    }

    /// ⌘↵ (Keep) or ⌘Z (Undo) in Design's line. `false`: it is not Design's; ⌘Z over typed words is the field's.
    pub(crate) fn design_key(&mut self, act: DesignAct, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(MarkInput::Design { pane, text }) = &self.model.mark_input else { return false };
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
        let Some(MarkInput::Design { pane, .. }) = self.model.mark_input else { return false };
        let on = |name: &&str| self.controls.bounds(&format!("design-{name}:{pane}")).is_some_and(|b| b.contains(&at));
        if !BAR.iter().any(on) {
            self.dispatch(Action::Focus { pane }, self.input, window, cx);
        }
        true
    }

    /// 💬 in an app's header: Design, on or off.
    pub(crate) fn design_header(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let app = matches!(self.model.pane(pane).map(|p| &p.kind), Some(Kind::Page { page: Page::App { .. } }));
        let on = self.model.design.as_ref().is_some_and(|design| design.pane == pane);
        let button = app.then(|| {
            let tip = "Design: change this app here";
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                drop(this.dispatch(Action::Design { pane, design: DesignAct::Toggle }, this.input, window, cx));
            };
            self.quiet_icon_word(format!("design:{pane}"), ("icons/comment.svg", tip), ("pane-header", on), click, cx)
        })?;
        // The press must not reach the header: an unsteady click would start a drag.
        Some(button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).into_any_element())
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
        let hint = match (&design.spot, design.pointing) {
            (Some(_), _) => "Say what to change about it",
            (None, true) => "Say what to change about what you click",
            (None, false) => "Say what to change",
        };
        // What the comment is about, taken off by a click.
        let about = design.spot.as_ref().map(|spot| {
            let tip = "What the comment is about · ↑ ↓ wider or narrower · click: the whole app again";
            let chip = self.word(format!("design-unpoint:{pane}"), ("", tip), send(DesignAct::Unpoint), cx);
            let label = div().min_w_0().truncate().child(spot.label.clone());
            chip.flex().flex_none().gap_1().max_w(px(220.)).bg(rgb(theme::SELECTED)).child(label).child("×")
        });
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
                true => d.child(self.render_field_of("design", hint, cx)),
                false => d
                    .text_color(rgb(theme::MUTED))
                    .child(hint)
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
            .child(
                word("point", "Point", "Point at the part to change · ⇥", DesignAct::Point)
                    .when(design.pointing, |d| d.text_color(rgb(theme::PRIMARY)).bg(rgb(theme::SELECTED))),
            )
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
            "rects": rects,
            "pane": design.pane, "open": design.open, "steps": design.steps, "making": design.is_making(),
            "waiting": design.waits(), "before": design.before, "pointing": design.pointing, "pointed": design.spot.is_some(), "loading": self.applets.designs.loading.contains_key(&design.pane),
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
        let files = Files { app: temp.0.join("app"), draft: temp.0.join("drafts/app"), hooks: Vec::new() };
        std::fs::create_dir_all(&files.app).unwrap();
        std::fs::write(files.app.join("app.json"), r#"{"name":"Made up"}"#).unwrap();
        std::fs::write(files.app.join(FILE), "one\r\n").unwrap();
        (temp, files)
    }

    fn change(files: &Files, text: &str, words: &str) {
        Files::write(&files.draft, text.as_bytes()).unwrap();
        files.change(words).unwrap();
    }

    fn app(files: &Files) -> String {
        std::fs::read_to_string(files.app.join(FILE)).unwrap()
    }

    #[test]
    fn a_draft_is_kept_as_one_version_named_by_its_comments_and_the_folder_stays_clean() {
        let (_temp, mut files) = made("keep");
        assert_eq!(files.open().unwrap(), (b"one\r\n".to_vec(), b"one\r\n".to_vec(), 0));
        change(&files, "two", "Bigger");
        change(&files, "three", "Red\nand bold");
        assert_eq!(app(&files), "one\r\n", "the app is as it was");
        // Opened again: the draft of last time.
        std::fs::write(files.draft.join(FILE), "half a cha").unwrap();
        assert_eq!(files.open().unwrap(), (b"one\r\n".to_vec(), b"three".to_vec(), 2));
        files.keep().unwrap();
        assert_eq!(app(&files), "three");
        assert_eq!(
            files.ask(&["log", "--format=%an: %B"], "").unwrap(),
            "ottospace: 2 changes\n\n- Bigger\n- Red and bold\n\nottospace: Before Design"
        );
        assert_eq!(files.ask(&["status", "--porcelain"], "").unwrap(), "");
        assert_eq!(files.ask(&["ls-tree", "--name-only", "HEAD"], "").unwrap(), "app.json\nindex.html");
        assert_eq!(files.open().unwrap(), (b"three".to_vec(), b"three".to_vec(), 0));
    }

    #[test]
    fn undo_goes_back_a_change_at_a_time_and_a_forgotten_draft_is_the_app() {
        let (_temp, mut files) = made("undo");
        files.open().unwrap();
        change(&files, "two", "Bigger");
        change(&files, "three", "Red");
        files.undo(1).unwrap();
        files.undo(1).unwrap();
        assert_eq!(files.back().unwrap(), b"two", "one that was not written takes no other with it");
        assert_eq!(std::fs::read(files.draft.join(FILE)).unwrap(), b"two");
        files.undo(0).unwrap();
        assert_eq!((files.back().unwrap(), files.open().unwrap().2), (b"one\r\n".to_vec(), 0));
        change(&files, "two", "Bigger");
        files.forget().unwrap();
        assert_eq!(files.back().unwrap(), b"one\r\n");
    }

    #[test]
    fn an_app_changed_outside_is_committed_first_and_never_kept_over() {
        let (_temp, mut files) = made("outside");
        files.open().unwrap();
        change(&files, "two", "Bigger");
        std::fs::write(files.app.join(FILE), "mine").unwrap();
        assert!(files.keep().unwrap_err().contains("changed outside Design"));
        assert_eq!(app(&files), "mine");
        // Opened again it is a version of the app; the draft is still not kept over it.
        assert_eq!(files.open().unwrap().0, b"mine");
        assert!(files.keep().is_err());
        files.forget().unwrap();
        assert_eq!(files.open().unwrap(), (b"mine".to_vec(), b"mine".to_vec(), 0));

        // Committed outside with no change in the draft yet: the change is on what it was made from.
        let head = files.at("HEAD").unwrap();
        let theirs = files.commit(Some(&head), &[(FILE, b"theirs")], "Theirs").unwrap();
        files.advance(&theirs, Some(&head)).unwrap();
        Files::write(&files.app, b"theirs").unwrap();
        change(&files, "two", "Bigger");
        assert!(files.keep().unwrap_err().contains("changed outside Design"));
        assert_eq!((app(&files), files.at("HEAD").unwrap()), ("theirs".into(), theirs));
        // Undone: the next change starts from theirs.
        files.undo(0).unwrap();
        assert_eq!(files.open().unwrap().1, b"theirs");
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
        assert!(files.file_at(&"1".repeat(40)).is_err());
        assert!(!ran.exists());
    }
}
