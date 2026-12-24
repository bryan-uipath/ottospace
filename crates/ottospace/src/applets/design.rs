//! Design in the shell (`model::design`): an app's draft, its builder and what its pane shows.
//!
//! The draft's file is alone in `<home>/app-drafts/<id>`, the builder's folder. Its changes are commits
//! of the app's own repository at `DRAFT`, one a comment. git runs by plumbing alone: no hook, no
//! filter, no file of the app's folder written but `index.html`, by Keep.
//!
//! One thread does the disk's and git's work in the order asked (`Bench`); what it says comes back to
//! the main thread, which loads each version in the pane, the last picture up until it drew.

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
use ottospace_core::marks::MarkInput;
use ottospace_core::model::design::{DesignAct, DesignJob, DesignNews};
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
const BAR: [&str; 5] = ["line", "undo", "before", "discard", "keep"];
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
    pane: PaneId,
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
    loading: Option<Loading>,
    loads: u64,
}

impl Designs {
    pub(super) fn new() -> Self {
        let (jobs, asked) = channel::<(u64, u64, DesignJob)>();
        let (tell, told) = channel();
        std::thread::spawn(move || {
            let mut bench: Option<Bench> = None;
            while let Ok((id, turn, job)) = asked.recv() {
                Bench::work(&mut bench, id, turn, job, &tell);
                web::PAINTED.ring();
            }
        });
        Self { jobs, told, shown: None, loading: None, loads: 0 }
    }
}

/// An app's repository and its draft's folder.
struct Files {
    app: PathBuf,
    draft: PathBuf,
}

impl Files {
    fn git(&self) -> Command {
        let mut git = child::git_read(&self.app);
        git.env("GIT_DIR", self.app.join(".git")).env("GIT_WORK_TREE", &self.app);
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
        let said = child::run_with(git, input.into(), Duration::from_secs(20), web::MAX_PAGE + 1)?;
        if said.ok { Ok(said.out) } else { Err(ottospace_core::repos::git_said(&said.err)) }
    }

    /// The commit `name` is at, if it is there.
    fn commit_at(&self, name: &str) -> Option<String> {
        self.ask(&["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")], "").ok()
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

    fn blob(&self, bytes: &[u8]) -> Said<String> {
        self.ask(&["hash-object", "-w", "--stdin"], &String::from_utf8_lossy(bytes))
    }

    /// A commit of `files` over `parent`'s own, on `parent`.
    fn commit(&self, parent: Option<&str>, files: &[(&str, &[u8])], words: &str) -> Said<String> {
        // An index of its own: what the user staged stays.
        let index = self.draft.with_extension("index");
        let _ = std::fs::remove_file(&index);
        let own = |args: &[&str]| {
            let mut git = self.git();
            git.env("GIT_INDEX_FILE", &index);
            self.run(git, args, "").map(|out| out.trim().to_string())
        };
        own(&["read-tree", parent.unwrap_or("--empty")])?;
        for (name, bytes) in files {
            let entry = format!("100644,{},{name}", self.blob(bytes)?);
            own(&["update-index", "--add", "--cacheinfo", &entry])?;
        }
        let tree = own(&["write-tree"])?;
        let _ = std::fs::remove_file(&index);
        self.commit_tree(&tree, parent, words)
    }

    fn commit_tree(&self, tree: &str, parent: Option<&str>, words: &str) -> Said<String> {
        let mut args = vec!["commit-tree", tree];
        args.extend(parent.iter().flat_map(|parent| ["-p", parent]));
        self.ask(&args, words)
    }

    /// The app's branch goes from `old` to `new`, which changed `files`; the user's index follows.
    fn advance(&self, new: &str, old: Option<&str>, files: &[(&str, &[u8])]) -> Said<()> {
        // `""`: no commit yet.
        self.ask(&["update-ref", "-m", "ottospace: Design", "HEAD", new, old.unwrap_or("")], "")?;
        for (name, bytes) in files {
            let entry = format!("100644,{},{name}", self.blob(bytes)?);
            self.ask(&["update-index", "--add", "--cacheinfo", &entry], "")?;
        }
        Ok(())
    }

    /// The draft ready to change: the app's repository made if it has none, what changed outside Design
    /// committed first (the draft starts from the app as it runs), the draft of last time found.
    fn open(&self) -> Said<(Vec<u8>, Vec<u8>, usize)> {
        let kept = Self::read(&self.app)?;
        // First: `commit`'s index is beside its folder.
        Self::write(&self.draft, &kept)?;
        if !self.app.join(".git").exists() {
            let mut git = child::git_read(&self.app);
            git.args(["init", "-q", "--template="]);
            let said = child::run(git, Duration::from_secs(20), 1024)?;
            if !said.ok {
                return Err(ottospace_core::repos::git_said(&said.err));
            }
        }
        let head = match self.commit_at("HEAD") {
            Some(head) if self.file_at(&head).is_ok_and(|bytes| bytes == kept) => head,
            before => {
                let about = crate::collect::read_plain(&self.app.join("app.json"), 1 << 20).unwrap_or_default();
                let mut files = vec![(FILE, &kept[..])];
                if before.is_none() {
                    files.push(("app.json", &about[..]));
                }
                let head = self.commit(before.as_deref(), &files, "Before Design")?;
                self.advance(&head, before.as_deref(), &files)?;
                head
            }
        };
        let steps = self.steps(&head);
        let draft = if steps > 0 { self.file_at(DRAFT)? } else { kept.clone() };
        if steps == 0 {
            self.forget()?;
        }
        Self::write(&self.draft, &draft)?;
        Ok((kept, draft, steps))
    }

    /// The changes in the draft over the app's commit `head`.
    fn steps(&self, head: &str) -> usize {
        let count = self.ask(&["rev-list", "--count", DRAFT, &format!("^{head}")], "");
        count.ok().and_then(|n| n.parse().ok()).unwrap_or(0)
    }

    /// The draft's changes go.
    fn forget(&self) -> Said<()> {
        self.ask(&["update-ref", "-d", DRAFT], "").map(drop)
    }

    /// The draft's file as one more change.
    fn change(&self, words: &str) -> Said<()> {
        let bytes = Self::read(&self.draft)?;
        let parent = self.commit_at(DRAFT).or_else(|| self.commit_at("HEAD"));
        let new = self.commit(parent.as_deref(), &[(FILE, &bytes)], words)?;
        self.ask(&["update-ref", DRAFT, &new], "").map(drop)
    }

    /// The last change goes.
    fn undo(&self) -> Said<()> {
        let before = self.commit_at(&format!("{DRAFT}~1")).ok_or("the draft has no change to take back")?;
        self.ask(&["update-ref", DRAFT, &before], "").map(drop)
    }

    /// The draft's file as its last change left it.
    fn back(&self) -> Said<Vec<u8>> {
        let at = if self.commit_at(DRAFT).is_some() { DRAFT } else { "HEAD" };
        let bytes = self.file_at(at)?;
        Self::write(&self.draft, &bytes).map(|()| bytes)
    }

    /// The draft becomes the app, one commit named by its comments. Refused if the app changed since.
    fn keep(&self) -> Said<()> {
        let head = self.commit_at("HEAD").ok_or("the app has no version yet")?;
        let own = self.ask(&["merge-base", "--is-ancestor", &head, DRAFT], "").is_ok();
        if !own || Self::read(&self.app)? != self.file_at(&head)? {
            return Err("The app changed outside Design since: discard the draft, or put the app back".into());
        }
        let said = self.ask(&["log", "--reverse", "--format=%s", DRAFT, &format!("^{head}")], "")?;
        let words = match said.lines().count() {
            1 => said,
            n => format!("{n} changes\n\n{}", said.lines().map(|line| format!("- {line}\n")).collect::<String>()),
        };
        let bytes = self.file_at(DRAFT)?;
        let new = self.commit_tree(&format!("{DRAFT}^{{tree}}"), Some(&head), &words)?;
        // The file first: stopped here, the next Design finds it changed and commits it.
        Self::write(&self.app, &bytes)?;
        self.advance(&new, Some(&head), &[(FILE, &bytes)])?;
        self.forget()
    }
}

/// The draft's builder: its process, and whether its output ended.
struct Builder {
    process: Lined,
    gone: Arc<AtomicBool>,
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
        let gone = Arc::new(AtomicBool::new(false));
        let (ends, tell, draft) = (gone.clone(), tell.clone(), draft.to_path_buf());
        std::thread::spawn(move || {
            let told = |heard| {
                let _ = tell.send((id, Told::Built { turn, heard }));
                web::PAINTED.ring();
            };
            for line in lines {
                match build::heard(&line) {
                    // Read now, between two tools: never a file half written.
                    Some(Heard::Worked) => drop(Files::read(&draft).map(|bytes| told(Ok(bytes)))),
                    Some(Heard::Ended(said)) => told(Err(said)),
                    None => {}
                }
            }
            told(Err(Err("it ended".into())));
            ends.store(true, SeqCst);
        });
        Ok(Self { process, gone })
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
            let files = Files { app, draft };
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
            let steps = at.files.commit_at("HEAD").map_or(0, |head| at.files.steps(&head));
            told(Told::News(DesignNews::Failed { steps, why }))
        };
        let back = |at: &Bench| at.files.back().map(|bytes| told(Told::Back(bytes)));
        let done = match job {
            DesignJob::Open { .. } | DesignJob::Show { .. } => Ok(()),
            DesignJob::Ask { words } => {
                if at.builder.as_ref().is_none_or(|builder| builder.gone.load(SeqCst)) {
                    match Builder::start(&at.files.draft, id, turn, tell) {
                        Ok(builder) => at.builder = Some(builder),
                        Err(why) => return told(Told::Built { turn, heard: Err(Err(why)) }),
                    }
                }
                // Its writer gone: its output ended too, and says so.
                let _ = at.builder.as_ref().map(|b| b.process.asks.send(ottospace_agents::say::turn(&words)));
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
            DesignJob::Undo => at.files.undo().and_then(|()| back(at)),
            DesignJob::Discard => at.files.forget().and_then(|()| back(at)).map(|()| {
                told(Told::News(DesignNews::Opened { steps: 0 }));
            }),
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
                    self.design_load(shown.pane, bytes, false, window, cx);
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
                    self.design_load(shown.pane, shown.kept, false, window, cx);
                }
            }
            _ => {}
        }
        let turn = self.applets.designs.shown.as_ref().map_or(0, |shown| shown.turn);
        let _ = self.applets.designs.jobs.send((id, turn, job.clone()));
    }

    /// Version `bytes` in pane `pane`, the picture there now up until it drew; `tried`: a draft, which may not.
    fn design_load(&mut self, pane: PaneId, bytes: Vec<u8>, tried: bool, window: &Window, cx: &mut Context<Self>) {
        let designs = &mut self.applets.designs;
        designs.loads += 1;
        let n = designs.loads;
        designs.loading = Some(Loading { n, pane, tried: tried.then(|| bytes.clone()) });
        self.applet_reopened(pane);
        self.web.applet_show(pane, bytes, n);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(DRAWS).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let late = format!("it did not call otto.ready() in {} seconds", DRAWS.as_secs());
                this.design_loaded(n, Some(late), window, cx);
            });
        })
        .detach();
    }

    /// Load `n` drew, or `broke`. A broken draft is never shown: the last good one is loaded over it.
    pub(super) fn design_loaded(&mut self, n: u64, broke: Option<String>, window: &Window, cx: &mut Context<Self>) {
        let Some(loading) = self.applets.designs.loading.take_if(|loading| loading.n == n) else { return };
        let Some(tried) = loading.tried else { return self.web.applet_shown(loading.pane) };
        let Some(shown) = self.applets.designs.shown.as_mut().filter(|shown| shown.pane == loading.pane) else {
            return self.web.applet_shown(loading.pane);
        };
        let id = shown.id;
        if broke.is_none() {
            shown.draft = tried;
            self.web.applet_shown(loading.pane);
        } else {
            let good = shown.draft.clone();
            self.design_load(loading.pane, good, false, window, cx);
        }
        let news = DesignNews::Tried { n, broke };
        self.dispatch(Action::DesignSaid { id, news }, Origin::System, window, cx);
    }

    /// What the thread said since the last look.
    pub(super) fn design_heard(&mut self, window: &Window, cx: &mut Context<Self>) {
        while let Ok((id, told)) = self.applets.designs.told.try_recv() {
            let Some(shown) = self.applets.designs.shown.as_mut().filter(|shown| shown.id == id) else { continue };
            let pane = shown.pane;
            let news = match told {
                Told::Open { kept, draft, steps } => {
                    let load = (draft != kept).then(|| draft.clone());
                    (shown.kept, shown.tried, shown.draft) = (kept, draft.clone(), draft);
                    if let Some(draft) = load {
                        self.design_load(pane, draft, false, window, cx);
                    }
                    DesignNews::Opened { steps }
                }
                Told::Built { turn, .. } if turn != shown.turn => continue,
                Told::Built { heard: Ok(bytes), .. } => {
                    if shown.tried == bytes {
                        continue;
                    }
                    shown.tried = bytes.clone();
                    self.design_load(pane, bytes, true, window, cx);
                    DesignNews::Trying { n: self.applets.designs.loads }
                }
                Told::Built { heard: Err(said), .. } => DesignNews::Ended { said },
                Told::Back(bytes) => {
                    (shown.draft, shown.tried) = (bytes.clone(), bytes.clone());
                    self.design_load(pane, bytes, false, window, cx);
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
            "waiting": design.waits(), "before": design.before, "loading": self.applets.designs.loading.is_some(),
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
        let files = Files { app: temp.0.join("app"), draft: temp.0.join("drafts/app") };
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
        let (_temp, files) = made("keep");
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
        let (_temp, files) = made("undo");
        files.open().unwrap();
        change(&files, "two", "Bigger");
        change(&files, "three", "Red");
        files.undo().unwrap();
        assert_eq!(files.back().unwrap(), b"two");
        assert_eq!(std::fs::read(files.draft.join(FILE)).unwrap(), b"two");
        files.undo().unwrap();
        assert_eq!((files.back().unwrap(), files.open().unwrap().2), (b"one\r\n".to_vec(), 0));
        change(&files, "two", "Bigger");
        files.forget().unwrap();
        assert_eq!(files.back().unwrap(), b"one\r\n");
    }

    #[test]
    fn an_app_changed_outside_is_committed_first_and_never_kept_over() {
        let (_temp, files) = made("outside");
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
    }

    #[test]
    fn git_runs_no_hook_or_filter_of_the_apps() {
        let (temp, files) = made("hooks");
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
        change(&files, "two", "Bigger");
        files.keep().unwrap();
        assert!(!ran.exists());
    }
}
