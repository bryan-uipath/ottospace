//! The audit on disk (`ottospace_core::audit`): `<home>/audit/<task>-<its start>/`, private: `steps.jsonl`, a step a
//! line, and each picture once, named by its hash. Kept 7 days, or until the user clears the task.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gpui::{Context, Window};
use ottospace_core::agent_mode::{self, AppUse};
use ottospace_core::audit::{Behind, Control, NOT_YET, Step, kept, shown};
use ottospace_core::model::web::Page;
use ottospace_core::model::{Action, Kind, Origin, PaneId};
use ottospace_core::talk::Subject;
use ottospace_core::tasks::TaskId;
use ottospace_core::transcript::{Entry, Notice};
use sha2::Digest;

use crate::{Workspace, now_ms};

const STEPS: &str = "steps.jsonl";
/// One writer at a time: a sweep writes a task's steps again. In it, when each deleted audit was: a step from
/// before, its picture just made, does not bring it back.
static WRITING: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

/// A picture made, or why there is none.
pub(crate) type Shot = Result<Vec<u8>, String>;

/// Adds `step` to the audit in `dir` (a task's), its pictures (`before` an act; `picture` after it, or a read's)
/// kept unless one that shows the same is there. The step as written, also if a picture could not be kept.
fn add(dir: &Path, mut step: Step, before: Option<Shot>, picture: Option<Shot>) -> std::io::Result<Step> {
    let deleted = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if deleted.get(dir).is_some_and(|when| step.at <= *when) {
        return Err(std::io::Error::other("the user deleted its record"));
    }
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let keep = |made: Shot| {
        let png = made?;
        let hash: String = sha2::Sha256::digest(&png).iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("{hash}.png");
        if !dir.join(&name).exists() {
            crate::config::write_private(dir, &name, &png).map_err(|why| format!("not kept: {why}"))?;
        }
        Ok::<_, String>(name)
    };
    let told = |kept: Result<String, String>| (kept.as_ref().ok().cloned(), kept.err());
    if let Some(made) = before {
        (step.before, step.no_before) = told(keep(made));
    }
    if let Some(made) = picture {
        (step.picture, step.no_picture) = told(keep(made));
    }
    let mut file = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(dir.join(STEPS))?;
    // A line of its own, also after one a full disk cut short.
    file.write_all(format!("\n{}\n", serde_json::to_string(&step)?).as_bytes())?;
    Ok(step)
}

/// Deletes the audit in `dir` at `when`, for good: no step from before it is added again.
fn remove(dir: &Path, when: u64) -> std::io::Result<()> {
    let mut deleted = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    deleted.insert(dir.to_path_buf(), when);
    std::fs::remove_dir_all(dir)
}

/// How long an act's window, in a pane or none, has to show what came of it before its picture after.
pub(crate) const SETTLES: std::time::Duration = std::time::Duration::from_millis(400);

/// Why an act the user cannot see (`Model::looks_behind`) is not done: `why` there is no picture for them.
fn unseen_refusal(why: &str) -> String {
    format!(
        "the user cannot see that window now, and no picture of it was kept for them ({why}): nothing was done. Tell the user, or ask them to bring the window up"
    )
}

/// Carries out `act` on a window between two pictures of it (`shot`). Its step is written before it is done, so
/// a quit in between loses none. `unseen`: the user cannot see it now, so no act without the picture before. How it
/// went, at once, and what is left to run: the second picture, `taken` asked around it: why there is none (the user
/// is in there). It gives that picture.
pub(crate) fn around(
    audit: Option<(PathBuf, Step)>,
    unseen: bool,
    shot: impl Fn() -> Shot,
    act: impl FnOnce() -> Result<(), &'static str>,
    taken: impl Fn() -> Option<String>,
) -> (Result<(), String>, impl FnOnce() -> Option<Vec<u8>>) {
    let tell = |why: std::io::Error| eprintln!("audit: a step was not kept: {why}");
    let audit = audit.map(|(dir, step)| {
        let step = add(&dir, step.clone(), Some(shot()), None).map_err(tell).unwrap_or(step);
        (dir, step)
    });
    let pictured = audit.as_ref().is_some_and(|(_, step)| step.before.is_some());
    let (done, audit) = if unseen && !pictured {
        let why = audit.as_ref().and_then(|(_, step)| step.no_before.as_deref());
        let refused = unseen_refusal(why.unwrap_or("its audit could not be written"));
        if let Some((dir, step)) = audit {
            // No control: never tried, so let go with the refusals (`kept`).
            let none = Step { refused: Some(refused.clone()), control: None, typed: None, no_picture: None, ..step };
            let _ = add(&dir, none, None, None).map_err(tell);
        }
        (Err(refused), None)
    } else {
        (act().map_err(str::to_string), audit)
    };
    let failed = done.as_ref().err().cloned();
    let rest = move || {
        let (dir, step) = audit?;
        std::thread::sleep(SETTLES);
        let after = taken().map_or_else(&shot, Err);
        let after = taken().map_or(after, Err);
        let step = Step { refused: failed, ..step };
        let _ = add(&dir, step, None, Some(after.clone())).map_err(tell);
        after.ok()
    };
    (done, rest)
}

/// The steps' pages open (`Page::Steps`).
#[derive(Default)]
pub(crate) struct Pages {
    /// The reads of their steps asked for, and the last one each was given.
    asked: u64,
    told: HashMap<PaneId, u64>,
    /// The step each is to show, by its time, until its page says it did (`steps_show`).
    goes: HashMap<PaneId, u64>,
    /// How many audits were deleted: a sweep from before one does not say it is there.
    deleted: u64,
    /// Where each drew its controls: sneak labels and tests' clicks find them.
    pub(crate) rects: HashMap<PaneId, Vec<(String, [f32; 4])>>,
}

/// What a steps' page says to the app.
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Said {
    Ready,
    /// Where it drew its controls, in points from its top-left.
    Controls(Vec<(String, [f32; 4])>),
    /// It showed the step it was told to (`window.__go`).
    Went,
    /// *Delete record…*, clicked.
    Delete,
}

/// The most of a `steps.jsonl` its page is made from: more than the most steps kept, each with the longest text.
const MOST_READ: u64 = 128 << 20;

/// The bytes of `file`, a `steps.jsonl`.
pub(crate) fn read_steps(file: &Path) -> Option<Vec<u8>> {
    crate::collect::read_plain(file, MOST_READ)
}

/// The script that gives the steps' page (`assets/steps/page.html`) those of `lines`, a `steps.jsonl`.
pub(crate) fn script(lines: &[u8]) -> String {
    let text = String::from_utf8_lossy(lines);
    let steps = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    // In a `<script>` too: no `</script>` in a name ends it.
    let json = serde_json::to_string(&shown(kept(steps, now_ms()))).unwrap_or_default().replace('<', "\\u003c");
    format!("window.__steps({json})")
}

/// Lets go what is over in `root`: the audits named in `over` whole, and each other's old steps and the
/// pictures no step names. The audits left.
fn sweep(root: &Path, over: &BTreeSet<String>, now: u64) -> BTreeSet<String> {
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut there = BTreeSet::new();
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        // Only an audit's own folder, never through a link.
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let dir = entry.path();
        if entry.file_name().to_str().is_some_and(|name| over.contains(name)) {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        let text = match std::fs::read_to_string(dir.join(STEPS)) {
            Ok(text) => text,
            // A picture whose step was never written.
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => String::new(),
            // Not read: left as it is, never taken for empty.
            Err(_) => {
                there.extend(entry.file_name().to_str().map(str::to_string));
                continue;
            }
        };
        let lines: Vec<Step> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        let left = kept(lines.clone(), now);
        if left.is_empty() {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        there.extend(entry.file_name().to_str().map(str::to_string));
        if left != lines {
            let text: String = left.iter().filter_map(|s| Some(serde_json::to_string(s).ok()? + "\n")).collect();
            if crate::config::write_private(&dir, STEPS, text.as_bytes()).is_err() {
                continue;
            }
        }
        let named: BTreeSet<&str> =
            left.iter().flat_map(|s| [&s.before, &s.picture]).flatten().map(String::as_str).collect();
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = file.file_name();
            if name.to_str().is_some_and(|name| name != STEPS && !named.contains(name)) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
    there
}

impl Workspace {
    /// `task`'s use of a window of `app` as it ended at `at`, for the user to go over: written off this thread. A
    /// served one is told again, at the same `at`, once its `picture` is made.
    pub(crate) fn audit(
        &self,
        task: TaskId,
        (window, what, at, behind): (u32, AppUse, u64, Option<Behind>),
        app: Option<String>,
        refused: Option<String>,
        picture: Option<Shot>,
        cx: &mut Context<Self>,
    ) {
        let Some((dir, step)) = self.audit_step(task, (window, what, at, behind), app) else { return };
        let no_picture = step.no_picture.filter(|_| refused.is_none());
        let step = Step { refused, no_picture, ..step };
        let kept = cx.background_executor().spawn(async move {
            if let Err(why) = add(&dir, step, None, picture) {
                eprintln!("audit: a step was not kept: {why}");
            }
        });
        cx.spawn(async move |this, cx| {
            kept.await;
            this.update(cx, |this, cx| this.steps_tell(task, cx))
        })
        .detach();
    }

    /// `task`'s steps on disk.
    pub(crate) fn steps_file(&self, task: TaskId) -> Option<PathBuf> {
        Some(crate::config::audit_dir()?.join(self.model.audit_name(task)).join(STEPS))
    }

    /// `task`'s steps changed, or their page loaded: it has them as they are now.
    pub(crate) fn steps_tell(&mut self, task: TaskId, cx: &mut Context<Self>) {
        let Some(pane) = self.model.page_pane(&Page::Steps { task }) else { return };
        let Some(file) = self.steps_file(task) else { return };
        // A pane opened before the first step was on disk has no page yet: it is drawn again.
        cx.notify();
        self.steps.asked += 1;
        let asked = self.steps.asked;
        let read = cx.background_executor().spawn(async move { Some(script(&read_steps(&file)?)) });
        cx.spawn(async move |this, cx| {
            let Some(script) = read.await else { return Ok(()) };
            this.update(cx, |this, _| {
                // Read before a later one, it may end after it.
                let told = this.steps.told.entry(pane).or_default();
                if *told < asked {
                    *told = asked;
                    this.web.steps_run(pane, &script);
                    if let Some(at) = this.steps.goes.get(&pane) {
                        this.web.steps_run(pane, &format!("window.__go({at})"));
                    }
                }
            })
        })
        .detach();
    }

    /// Use `id` of `subject`'s conversation, as its row says it: its task's steps beside, at that one.
    pub(crate) fn steps_show(&mut self, subject: &Subject, id: u64, window: &Window, cx: &mut Context<Self>) {
        let Some(task) = subject.task() else { return };
        let item = self.model.kept_transcript(subject).and_then(|t| t.items().find(|item| item.id == id));
        let Some(Entry::Notice(Notice::AppUsed { at, .. })) = item.map(|item| &item.entry) else { return };
        let to = *at;
        self.dispatch(Action::PageOpen { page: Page::Steps { task } }, self.input, window, cx);
        if let Some(pane) = self.model.page_pane(&Page::Steps { task }) {
            self.steps.goes.insert(pane, to);
            self.steps_tell(task, cx);
        }
    }

    /// A label typed on control `id` of the steps in `pane`, as its click.
    pub(crate) fn steps_press(&mut self, pane: PaneId, id: &str, window: &Window, cx: &mut Context<Self>) {
        match self.model.pane(pane).map(|p| &p.kind) {
            Some(Kind::Page { page: Page::Steps { task } }) if id == "delete" => {
                self.dispatch(Action::AuditDelete { task: *task }, self.input, window, cx);
            }
            _ => self.web.steps_run(pane, &format!("window.__press({})", serde_json::json!(id))),
        }
    }

    /// Deletes `task`'s audit, the folder `name`: the user's yes.
    pub(crate) fn audit_delete(&mut self, task: TaskId, name: &str, cx: &mut Context<Self>) {
        let Some(root) = crate::config::audit_dir() else { return };
        let (dir, when) = (root.join(name), self.looks.used_at());
        self.steps.deleted += 1;
        let gone = cx.background_executor().spawn(async move { remove(&dir, when) });
        cx.spawn(async move |this, cx| {
            let gone = gone.await;
            this.update(cx, |this, cx| {
                // The next sweep offers what is left again.
                if gone.is_err_and(|why| why.kind() != std::io::ErrorKind::NotFound) {
                    this.broke("Couldn't delete the record".into());
                }
                this.steps_tell(task, cx);
            })
        })
        .detach();
    }

    /// What the steps' pages said since the last look (`assets/steps/page.html`).
    pub(crate) fn steps_heard(&mut self, window: &Window, cx: &mut Context<Self>) {
        for (pane, line) in self.web.steps_take() {
            let Some(Kind::Page { page: Page::Steps { task } }) = self.model.pane(pane).map(|p| &p.kind) else {
                continue;
            };
            let task = *task;
            match serde_json::from_str(&line) {
                // What came while it loaded went nowhere; the theme may have changed too.
                Ok(Said::Ready) => {
                    self.web.steps_run(pane, &crate::web::theme_script());
                    self.steps_tell(task, cx);
                }
                Ok(Said::Controls(rects)) => {
                    let named = rects.into_iter().map(|(id, at)| (format!("steps:{pane}:{id}"), at));
                    self.steps.rects.insert(pane, named.collect());
                    cx.notify();
                }
                Ok(Said::Went) => drop(self.steps.goes.remove(&pane)),
                Ok(Said::Delete) => drop(self.dispatch(Action::AuditDelete { task }, Origin::User, window, cx)),
                Err(_) => {}
            }
        }
        let model = &self.model;
        self.steps.rects.retain(|pane, _| model.pane(*pane).is_some());
        self.steps.told.retain(|pane, _| model.pane(*pane).is_some());
        self.steps.goes.retain(|pane, _| model.pane(*pane).is_some());
    }

    /// `task`'s use of a window of `app` at `at` as a step not pictured yet, and its audit's folder. None: a
    /// test run that keeps none.
    fn audit_step(
        &self,
        task: TaskId,
        (window, what, at, behind): (u32, AppUse, u64, Option<Behind>),
        app: Option<String>,
    ) -> Option<(PathBuf, Step)> {
        let dir = crate::config::audit_dir()?.join(self.model.audit_name(task));
        let app = app.filter(|app| !app.is_empty()).unwrap_or_else(|| agent_mode::NO_NAME.into());
        let what = serde_json::to_value(what).ok().and_then(|v| Some(v.as_str()?.to_string())).unwrap_or_default();
        Some((dir, Step { at, window, app, what, behind, no_picture: Some(NOT_YET.into()), ..Step::default() }))
    }

    /// The step of `task`'s act on `target`, a control of window `id`, about to be done (`around`).
    pub(crate) fn audit_act(
        &mut self,
        task: TaskId,
        (id, what): (u32, AppUse),
        target: &agent_mode::AppTarget,
        typed: Option<String>,
        window: &Window,
    ) -> Option<(PathBuf, Step)> {
        let at = self.looks.used_at();
        let behind = self.window_behind(id, Some(target.at), window);
        let listed = self.model.desktop().windows().iter().find(|w| w.id == id);
        let of = listed.map_or([0.; 2], |w| [w.frame.w, w.frame.h]);
        let (dir, step) = self.audit_step(task, (id, what, at, behind), listed.map(|w| w.name.clone()))?;
        let control = Control { role: target.role.clone(), name: target.name.clone(), at: target.at, of };
        Some((dir, Step { control: Some(control), typed, ..step }))
    }

    /// Once a minute: what is over goes. A task's audit once two of these in a row found it cleared: until then
    /// an Undo has it back whole.
    pub(crate) fn sweep_audits(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = crate::config::audit_dir() else { return };
        let over = self.model.audits_over();
        let goes = over.intersection(&self.audits_over).cloned().collect();
        self.audits_over = over;
        let deleted = self.steps.deleted;
        let swept = cx.background_executor().spawn(async move { sweep(&root, &goes, now_ms()) });
        cx.spawn_in(window, async move |this, cx| {
            let there = swept.await;
            this.update_in(cx, |this, window, cx| {
                if this.steps.deleted == deleted {
                    this.dispatch(Action::AuditsRead { there }, Origin::System, window, cx);
                }
                // What went goes from the pages open too.
                let open = this.model.panes.iter().filter_map(|pane| match &pane.kind {
                    Kind::Page { page: Page::Steps { task } } => Some(*task),
                    _ => None,
                });
                for task in open.collect::<Vec<_>>() {
                    this.steps_tell(task, cx);
                }
            })
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ottospace_core::audit::KEEP_MS;

    /// A picture made as its audit was deleted does not bring the step back; a step after it is kept.
    #[test]
    fn a_deleted_record_stays_deleted() {
        let root = crate::scratch::Scratch::path(&format!("ottospace-audit-deleted-{}", std::process::id()));
        let dir = root.join("1-0");
        let step = |at| Step { at, typed: Some("Lisbon".into()), ..Step::default() };
        add(&dir, step(5), None, None).unwrap();
        remove(&dir, 6).unwrap();
        assert!(add(&dir, step(5), None, Some(Ok(b"late".to_vec()))).is_err() && !dir.exists());
        add(&dir, step(7), None, None).unwrap();
        assert!(dir.join(STEPS).exists());
    }

    #[test]
    fn a_picture_is_kept_once_and_goes_with_its_last_step_or_its_task() {
        let root = crate::scratch::Scratch::path(&format!("ottospace-audit-{}", std::process::id()));
        let step = |at| Step {
            at,
            window: 1,
            app: "Notes".into(),
            what: "read".into(),
            no_picture: Some(NOT_YET.into()),
            ..Step::default()
        };
        let files = |task: &str| {
            let dir = std::fs::read_dir(root.join(task)).into_iter().flatten().flatten();
            dir.filter(|f| f.path().extension().is_some_and(|e| e == "png")).count()
        };
        let one = root.join("1-70");
        add(&one, step(0), None, Some(Ok(b"old".to_vec()))).unwrap();
        // Written at once, its picture after: one step.
        add(&one, step(5), None, None).unwrap();
        add(&one, step(5), None, Some(Ok(b"new".to_vec()))).unwrap();
        add(&one, step(6), None, Some(Ok(b"new".to_vec()))).unwrap();
        // Cut short by a full disk: the next is whole.
        std::fs::OpenOptions::new().append(true).open(one.join(STEPS)).unwrap().write_all(b"{\"at\":6,").unwrap();
        add(&one, step(7), None, Some(Err("no Screen Recording".into()))).unwrap();
        add(&root.join("2-70"), step(6), None, Some(Ok(b"new".to_vec()))).unwrap();
        assert_eq!((files("1-70"), files("2-70")), (2, 1), "the same picture once");
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&one), mode(&one.join(STEPS))), (0o700, 0o600));
        // The first step is 7 days old: its picture goes with it. Task 2 is cleared: all of it; not another 2.
        add(&root.join("2-90"), step(6), None, None).unwrap();
        sweep(&root, &BTreeSet::from(["2-70".to_string()]), KEEP_MS + 1);
        assert_eq!(files("1-70"), 1);
        assert!(!root.join("2-70").exists() && root.join("2-90").exists());
        let left = std::fs::read_to_string(one.join(STEPS)).unwrap();
        let left: Vec<Step> = left.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(
            left.iter().map(|s| (s.at, s.picture.is_some())).collect::<Vec<_>>(),
            [(5, true), (6, true), (7, false)]
        );
        assert_eq!(left[2].no_picture.as_deref(), Some("no Screen Recording"));
        // A picture with no step at all goes too.
        std::fs::remove_file(one.join(STEPS)).unwrap();
        sweep(&root, &BTreeSet::new(), 10);
        assert!(!one.exists());
        sweep(&root, &BTreeSet::new(), KEEP_MS * 2);
        assert!(!root.join("2-90").exists(), "nothing left: no folder");
    }

    #[test]
    fn a_steps_words_end_no_script() {
        let name = "</script><script>alert(1)</script>".to_string();
        let control = Some(Control { role: "AXButton".into(), name, at: Default::default(), of: [0.; 2] });
        let step =
            Step { at: now_ms(), window: 1, app: "Notes".into(), what: "press".into(), control, ..Step::default() };
        let said = script(format!("{}\nnot a step\n", serde_json::to_string(&step).unwrap()).as_bytes());
        assert!(!said.contains('<') && said.contains("Pressed \\u003c/script>"), "{said}");
    }

    /// Its picture cannot be kept: the step says so.
    #[test]
    fn a_step_is_kept_without_its_picture() {
        let root = crate::scratch::Scratch::path(&format!("ottospace-audit-full-{}", std::process::id()));
        let dir = root.join("1-70");
        // A folder where its draft goes: the write fails.
        let hash: String = sha2::Sha256::digest(b"x").iter().map(|b| format!("{b:02x}")).collect();
        std::fs::create_dir_all(dir.join(format!(".{hash}.png.{}.tmp", std::process::id()))).unwrap();
        let step = Step { at: 1, window: 1, app: "Notes".into(), what: "read".into(), ..Step::default() };
        add(&dir, step, None, Some(Ok(b"x".to_vec()))).unwrap();
        let text = std::fs::read_to_string(dir.join(STEPS)).unwrap();
        assert!(text.contains("not kept"), "{text}");
    }

    /// Written before it is done, then as it ended: pictured before and after, never once the user took the window.
    #[test]
    fn an_act_is_between_two_pictures() {
        type Done = Result<(), String>;
        fn run<R: FnOnce() -> Option<Vec<u8>>>((done, rest): (Done, R)) -> (Done, Option<Vec<u8>>) {
            (done, rest())
        }
        let root = crate::scratch::Scratch::path(&format!("ottospace-audit-act-{}", std::process::id()));
        let dir = root.join("1-70");
        let last = || {
            let text = std::fs::read_to_string(dir.join(STEPS)).unwrap();
            let lines = text.lines().filter_map(|line| serde_json::from_str::<Step>(line).ok());
            kept(lines.collect(), 9).pop().unwrap()
        };
        let act = |at| Some((dir.clone(), Step { at, what: "press".into(), ..Step::default() }));
        let shows = std::cell::Cell::new(b"off");
        let shot = || Ok(shows.get().to_vec());
        let press = || {
            let step = last();
            assert!(step.before.is_some() && step.picture.is_none(), "written first");
            shows.set(b"on.");
            Ok(())
        };
        assert_eq!(run(around(act(1), true, shot, press, || None)), (Ok(()), Some(b"on.".to_vec())));
        let step = last();
        assert!(step.before.is_some() && step.picture.is_some() && step.before != step.picture, "{step:?}");
        let moved = around(act(2), false, shot, || Err("it moved"), || Some("the user took it".into()));
        assert_eq!(run(moved), (Err("it moved".into()), None));
        let step = last();
        assert_eq!((step.refused.as_deref(), step.before.is_some(), step.picture), (Some("it moved"), true, None));
        assert!(step.no_picture.is_some_and(|why| why.contains("the user took")));
        // Taken while it was pictured: that picture goes.
        let asked = std::cell::Cell::new(0);
        let taken = || (asked.replace(asked.get() + 1) > 0).then(|| "the user took it".to_string());
        assert_eq!(run(around(act(3), false, shot, || Ok(()), taken)), (Ok(()), None));
        assert_eq!((last().picture, asked.get()), (None, 2));
        // No picture before: done only where the user can see it.
        let (done, none) = (std::cell::Cell::new(0), || Err("no Screen Recording".to_string()));
        let press = || Ok(done.set(done.get() + 1));
        let refused = run(around(act(5), true, none, press, || None)).0.unwrap_err();
        assert!(refused.contains("(no Screen Recording)"), "{refused}");
        assert_eq!((done.get(), last().refused), (0, Some(refused)));
        assert!(run(around(None, true, shot, press, || None)).0.is_err());
        assert_eq!((run(around(act(4), false, none, press, || None)), done.get()), ((Ok(()), None), 1));
        // Both pictures of a step stay with it.
        sweep(&root, &BTreeSet::new(), 9);
        let pictures = std::fs::read_dir(&dir).unwrap().flatten();
        assert_eq!(pictures.filter(|f| f.path().extension().is_some_and(|e| e == "png")).count(), 2);
    }
}
