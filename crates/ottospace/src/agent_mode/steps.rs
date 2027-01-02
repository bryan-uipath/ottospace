//! `web_steps`: a task's list of steps on its web page, one after another in one call
//! (`ottospace_core::web_steps`), each through its single tool's path.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};
use ottospace_core::agent_mode::{self, AppUse};
use ottospace_core::ax::{Limits, Node, Truncated, cut};
use ottospace_core::tasks::{Caller, TaskId};
use ottospace_core::web_steps::{FAILED_NODES, NAMED_MOST, READ_NODES, Step, TIME_MOST_MS, TIME_MS, Target, find, one};
use ottospace_core::{Action, Origin, PaneId};
use serde_json::{Value, json};

use super::{NO_PAGE, STEPPING, Tells, WebAct, ghost, keep_ghost, picture_page, web_act, web_read};
use crate::pass::Pass;
use crate::{Workspace, control, now_ms};

/// Between two looks for a step's target, and after an act, for the page to answer it.
const LOOK_EVERY: Duration = Duration::from_millis(200);
const SETTLE: Duration = Duration::from_millis(100);
/// How long the page's tree is read for at a failure.
const FAILED_READ: Duration = Duration::from_secs(3);
/// A page read whole, to find a target anywhere in it; what is given back is cut (`READ_NODES`).
const WHOLE: Limits = Limits { depth: 200, nodes: 20_000, millis: None };

/// Who runs the list, on which pane; `stops`: how often the user had stopped its agent as it began;
/// `status`: what the agent says it is doing, on its ghost cursor.
#[derive(Clone)]
struct Run {
    pane: PaneId,
    task: TaskId,
    pass: Option<Pass>,
    stops: u64,
    status: Option<String>,
}

/// The page as a step looks at it.
struct Page {
    root: Node,
    truncated: Truncated,
    url: Option<String>,
    /// Why its last step elsewhere was stopped (`app_read`'s `stopped`).
    stopped: Option<&'static str>,
}

/// A read of the page that ended past its step's time.
const LATE: &str = "the page was not read in time";

/// The user's pointer wins: it ended a list's hover.
const HOVER_LOST: &str = "the user's pointer moved over the page and ended the hover";

/// Why a step is not done; `again`: it may be yet. `matches`: the nodes its target fits, if many.
/// `options`: a `<select>`'s, when none or several fit.
struct Miss {
    why: String,
    again: bool,
    matches: Vec<Value>,
    options: Option<Vec<String>>,
}

impl Miss {
    fn again(why: impl Into<String>) -> Self {
        Self { why: why.into(), again: true, matches: Vec::new(), options: None }
    }

    fn never(why: impl Into<String>) -> Self {
        Self { again: false, ..Self::again(why) }
    }
}

/// Whether a list's one picture may be this step's: a snapshot has its own.
fn pictured(step: &Step) -> bool {
    step.used().pictured() && step.used() != AppUse::Look
}

/// A node as a step's result names it, by the keys `app_read` uses.
fn named(node: &Node) -> Value {
    json!({ "ref": node.reference, "role": node.role, "title": node.title })
}

fn tree(node: &Node, truncated: Truncated, nodes: usize) -> Value {
    let tree = cut(node.clone(), Limits { nodes, ..Limits::default() }, truncated);
    json!({ "count": tree.count, "truncated": tree.truncated, "tree": tree.root })
}

impl Workspace {
    /// `web_steps`: refused whole before the first step if any may not run; then each in order until
    /// one fails, the time is up, the grant goes or the user stops the agent's turn.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn serve_web_steps(
        &mut self,
        pane: PaneId,
        steps: Vec<Step>,
        timeout_ms: Option<u64>,
        status: Option<String>,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let caller = self.caller(pass.as_ref());
        let access = self.model.steps_access(pane, caller, &steps).and_then(|task| {
            let free = STEPPING.with_borrow_mut(|stepping| stepping.insert(pane));
            free.then_some(task).ok_or_else(|| "steps already run in this page: try again once they end".into())
        });
        let task = match access {
            Ok(task) => task,
            Err(why) => {
                if let Caller::Task(task) = caller {
                    let what = steps.first().map_or(AppUse::Wait, Step::used);
                    let used = Action::AppUsed { task, pane, what, refused: Some(why.clone()), at: now_ms() };
                    self.dispatch(used, Origin::System, window, cx);
                }
                return drop(reply.send(control::error(&why)));
            }
        };
        let limit = timeout_ms.unwrap_or(TIME_MS).min(TIME_MOST_MS);
        let run = Run { pane, task, pass, stops: self.model.stops(task), status };
        cx.spawn_in(window, async move |this, cx| {
            let until = Instant::now() + Duration::from_millis(limit);
            // An earlier list's hover is not this one's.
            let _ = this.update(cx, |this, _| this.web.hover(pane, false));
            let answer = run.all(&this, cx, &steps, (until, limit)).await;
            STEPPING.with_borrow_mut(|stepping| stepping.remove(&pane));
            let _ = reply.send(answer);
        })
        .detach();
    }

    /// Whether the list may go on with `what`: the grant, the pass, the flag, and no stop since it began.
    fn step_may(&self, run: &Run, what: AppUse) -> Result<(), String> {
        if self.model.stops(run.task) != run.stops {
            return Err("the user stopped your turn".into());
        }
        self.model.app_may(run.pane, self.caller(run.pass.as_ref()), what).map(drop)
    }
}

impl Run {
    /// Every step until one fails, and the reply.
    async fn all(
        &self,
        this: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
        steps: &[Step],
        (until, limit): (Instant, u64),
    ) -> String {
        let (mut done, mut left, mut failed) = (Vec::new(), READ_NODES, None);
        let mut last = None;
        for (n, step) in steps.iter().enumerate() {
            let started = Instant::now();
            let at = this.update(cx, |this, _| this.looks.used_at()).unwrap_or_default();
            let ran = match started < until {
                true => self.step(this, cx, (step, at), until, &mut left).await,
                false => Err(Miss::never(format!("the list's {limit} ms were up before it"))),
            };
            match ran {
                Ok(mut said) => {
                    said["do"] = step.word().into();
                    said["ms"] = (started.elapsed().as_millis() as u64).into();
                    done.push(said);
                    if pictured(step) {
                        last = Some((at, step.used() != AppUse::Read));
                        // The list's last: now, before a wait after it lets the page change.
                        if !steps[n + 1..].iter().any(pictured) {
                            self.picture_last(this, cx, last.take());
                        }
                    }
                }
                Err(mut miss) => {
                    // What it looked for may have shown only under the pointer.
                    if miss.why != HOVER_LOST && self.hover_lost(this, cx) {
                        miss.why = format!("{}; {HOVER_LOST}", miss.why);
                    }
                    failed = Some((step, miss));
                    break;
                }
            }
        }
        // It ended before another: the last one done.
        self.picture_last(this, cx, last);
        // What the page looks like now, for the step that failed.
        let page = match failed {
            Some(_) => self.look(this, cx, Instant::now() + FAILED_READ).await.ok(),
            None => None,
        };
        let ran = done.len();
        // Asked again of every step before anything read is given: gone meanwhile, none of it is.
        let may = this.update(cx, |this, _| steps.iter().try_for_each(|step| this.step_may(self, step.used())));
        if let Err(why) = may.unwrap_or_else(|_| Err("Taloplex is closing".into())) {
            return control::error(&format!("stopped after {ran} of {} steps: {why}", steps.len()));
        }
        let mut captured = json!({ "untrusted": true, "warning": ottospace_core::capture::WARNING, "steps": done });
        let mut answer = json!({ "ok": true, "pane": self.pane, "task": self.task });
        if let Some((step, miss)) = failed {
            answer["failed"] = json!({ "step": ran + 1, "do": step.word(), "why": miss.why });
            if !miss.matches.is_empty() {
                captured["matches"] = miss.matches.into();
            }
            if let Some(options) = miss.options {
                captured["options"] = options.into();
            }
            if let Some(page) = page {
                // The part its target is in, if it names one there; else the page.
                let within = step.target().and_then(|target| target.within.as_deref());
                let part = within.and_then(|within| one(&page.root, within).ok()).unwrap_or(&page.root);
                let part = tree(part, page.truncated, FAILED_NODES);
                (captured["count"], captured["truncated"], captured["tree"]) =
                    (part["count"].clone(), part["truncated"].clone(), part["tree"].clone());
                if let Some(url) = page.url {
                    captured["url"] = url.into();
                }
                if let Some(why) = page.stopped {
                    captured["stopped"] = why.into();
                }
            }
        }
        answer["captured"] = captured;
        answer.to_string()
    }

    fn hover_lost(&self, this: &WeakEntity<Workspace>, cx: &mut AsyncWindowContext) -> bool {
        this.read_with(cx, |this, _| this.web.hover_lost(self.pane)).unwrap_or(false)
    }

    /// The one picture a list leaves the user, on its last read's or act's row (its time, and whether an act).
    fn picture_last(&self, this: &WeakEntity<Workspace>, cx: &mut AsyncWindowContext, last: Option<(u64, bool)>) {
        let Some((at, acted)) = last else { return };
        let (of, row) = (this.clone(), (self.task, self.pane, at));
        cx.spawn(async move |cx| picture_page(&of, cx, row, acted).await).detach();
    }

    /// One step: its row in the task's conversation, then it, tried until it is done or its time is up.
    /// `at`: that row's time. `left`: the nodes the list's reads may still give.
    async fn step(
        &self,
        this: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
        (step, at): (&Step, u64),
        until: Instant,
        left: &mut usize,
    ) -> Result<Value, Miss> {
        let what = step.used();
        let begun = this.update_in(cx, |this, window, cx| {
            let may = this.step_may(self, what);
            let refused = may.as_ref().err().cloned();
            let used = Action::AppUsed { task: self.task, pane: self.pane, what, refused, at };
            this.dispatch(used, Origin::System, window, cx);
            may?;
            this.page_used(self.pane, self.task, window, cx);
            // A click's own act says the status; a use of the whole page has none.
            if what.whole() && self.status.is_some() {
                let kept = Action::ActKept { pane: self.pane, task: self.task, status: self.status.clone(), at };
                this.dispatch(kept, Origin::System, window, cx);
            }
            Ok::<_, String>(())
        });
        closing(begun)?.map_err(Miss::never)?;
        match step {
            Step::Key { key } => {
                self.act(this, cx, what, WebAct::Key(key.clone()), until).await?;
                return Ok(json!({}));
            }
            Step::Snapshot => return self.picture(this, cx, at).await,
            Step::Requests { pattern } => {
                let listed =
                    this.update(cx, |this, _| this.listed_requests(self.pane, pattern.as_deref(), None, false));
                let (requests, total) = closing(listed)?.ok_or_else(|| Miss::never(NO_PAGE))?;
                let mut listed = json!({ "total": total, "requests": requests });
                if let Some(why) = closing(this.read_with(cx, |this, _| this.crashed(self.pane)))? {
                    listed["crashed"] = why.into();
                }
                return Ok(listed);
            }
            Step::Click { .. }
            | Step::Hover { .. }
            | Step::Drag { .. }
            | Step::Type { .. }
            | Step::Select { .. }
            | Step::Wait { .. }
            | Step::Read { .. } => {}
        }
        let started = Instant::now();
        let until = until.min(started + Duration::from_millis(step.waits_ms()));
        let mut seen: Option<Miss> = None;
        loop {
            let miss = match self.look(this, cx, until).await {
                Ok(page) => match self.on(this, cx, step, &page, until, left).await {
                    Ok(said) => return Ok(said),
                    Err(miss) => miss,
                },
                // Its last read cut off by the clock: what the reads before it found is the reason.
                Err(why) if why == LATE => seen.take().unwrap_or_else(|| Miss::again(why)),
                Err(why) => Miss::again(why),
            };
            if !miss.again {
                return Err(miss);
            }
            if Instant::now() + LOOK_EVERY >= until {
                let why = format!("{} (after {} ms)", miss.why, started.elapsed().as_millis());
                return Err(Miss { why, ..miss });
            }
            seen = Some(miss);
            keep_ghost(this, cx, self.pane, self.task);
            cx.background_executor().timer(LOOK_EVERY).await;
            closing(this.update(cx, |this, _| this.step_may(self, what)))?.map_err(Miss::never)?;
        }
    }

    /// A step with a target, tried once on the page as just read.
    async fn on(
        &self,
        this: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
        step: &Step,
        page: &Page,
        until: Instant,
        left: &mut usize,
    ) -> Result<Value, Miss> {
        // A tree cut short may hold the node past its cut: a miss there proves nothing.
        let cut_short = page.truncated.nodes || page.truncated.depth;
        let past = if cut_short { " (the page is larger than a read: its tree was cut)" } else { "" };
        let the_one = |target: &Target| {
            one(&page.root, target).map_err(|why| {
                let fits = find(&page.root, target);
                let matches =
                    if fits.len() > 1 { fits.iter().take(NAMED_MOST).map(|n| named(n)).collect() } else { vec![] };
                Miss { matches, ..Miss::again(format!("{why}{past}")) }
            })
        };
        let act = |node: &Node, onto: Option<&Node>| match step {
            Step::Type { text, replace, .. } => {
                Some(WebAct::Type { node: node.reference?, text: text.clone(), replace: *replace, shown: true })
            }
            Step::Click { button, .. } => Some(WebAct::Click(node.reference?, *button)),
            Step::Hover { .. } => Some(WebAct::Hover(node.reference?)),
            Step::Drag { by, .. } => {
                let to = onto.map_or(Some(None), |onto| onto.reference.map(Some))?;
                Some(WebAct::Drag { node: node.reference?, to, by: by.unwrap_or_default() })
            }
            Step::Select { option, .. } => Some(WebAct::Select(node.reference?, option.clone())),
            _ => None,
        };
        match step {
            Step::Wait { target, gone: true, .. } => match find(&page.root, target).is_empty() {
                true if !cut_short => Ok(json!({ "gone": true })),
                true => Err(Miss::again(format!("not known to be gone{past}"))),
                false => Err(Miss::again("a node still fits its target")),
            },
            // Any one shows: nothing is done to it.
            Step::Wait { target, .. } => match find(&page.root, target).first() {
                Some(node) => Ok(named(node)),
                None => Err(Miss::again(format!("no node fits its target{past}"))),
            },
            Step::Read { target, .. } => {
                let node = target.as_ref().map_or(Ok(&page.root), the_one)?;
                if *left == 0 {
                    let truncated = Truncated { nodes: true, ..page.truncated };
                    return Ok(json!({ "count": 0, "truncated": truncated, "tree": null }));
                }
                let read = tree(node, page.truncated, *left);
                *left = left.saturating_sub(read["count"].as_u64().unwrap_or_default() as usize);
                Ok(read)
            }
            Step::Click { target, .. }
            | Step::Hover { target, .. }
            | Step::Drag { target, .. }
            | Step::Type { target, .. }
            | Step::Select { target, .. } => {
                // Past the cut there may be another: only a ref is sure to be the one.
                let sure = |target: &Target| match cut_short && target.reference.is_none() {
                    true => Err(Miss::again(format!("not known to be the only one{past}: name it by ref"))),
                    false => the_one(target),
                };
                let node = sure(target)?;
                let onto = match step {
                    Step::Drag { to: Some(to), .. } => {
                        Some(sure(to).map_err(|miss| Miss { why: format!("to: {}", miss.why), ..miss })?)
                    }
                    _ => None,
                };
                // A disabled one still shows its tooltip.
                if node.enabled == Some(false) && step.used() != AppUse::Hover {
                    return Err(Miss::again("its target is disabled"));
                }
                let act = act(node, onto).ok_or_else(|| Miss::again("its target has no ref"))?;
                let note = self.act(this, cx, step.used(), act, until).await?;
                let mut said = named(node);
                if let Some(note) = note {
                    said["note"] = note.into();
                }
                Ok(said)
            }
            Step::Key { .. } | Step::Snapshot | Step::Requests { .. } => Err(Miss::never("no target")),
        }
    }

    /// An act, as its single tool does it, then a moment for the page. Asked again just before its first
    /// event: a stop, or `until` past, and nothing is sent.
    async fn act(
        &self,
        this: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
        what: AppUse,
        act: WebAct,
        until: Instant,
    ) -> Result<Option<&'static str>, Miss> {
        let mut sent = None;
        let tells = Tells { what, right: act.right(), typed: act.text(), status: self.status.clone() };
        let may = |this: &Workspace| {
            this.step_may(self, what)?;
            (Instant::now() < until).then_some(()).ok_or_else(|| "its time was up before it was sent".to_string())
        };
        let acted = web_act(this, cx, self.pane, (self.task, self.pass.as_ref()), act, &may, &mut sent).await;
        // Beside the list, never in its way: the next step may be on a menu soon gone.
        let (run, of, ok) = (self.clone(), this.clone(), acted.is_ok());
        cx.spawn(async move |cx| {
            ghost(&of, cx, run.pane, (run.task, run.pass.as_ref()), tells, sent, ok).await;
        })
        .detach();
        let note =
            acted.map_err(|undone| Miss { again: undone.early, options: undone.options, ..Miss::again(undone.why) })?;
        cx.background_executor().timer(SETTLE).await;
        if what == AppUse::Hover && self.hover_lost(this, cx) {
            return Err(Miss::never(HOVER_LOST));
        }
        Ok(note)
    }

    /// The page's picture, kept as `app_look`'s (`at`: its row).
    async fn picture(&self, this: &WeakEntity<Workspace>, cx: &mut AsyncWindowContext, at: u64) -> Result<Value, Miss> {
        let (send, answer) = std::sync::mpsc::channel();
        let asked = this.update_in(cx, |this, window, cx| {
            this.serve_web_look(self.pane, (self.task, self.pass.clone()), at, send, window, cx);
        });
        closing(asked)?;
        let answer = cx.background_executor().spawn(async move { answer.recv() }).await;
        let answer: Value = answer.ok().and_then(|line| serde_json::from_str(&line).ok()).unwrap_or_default();
        match answer["captured"]["path"].as_str() {
            Some(path) => Ok(json!({ "path": path })),
            None => Err(Miss::never(answer["error"].as_str().unwrap_or("no picture came"))),
        }
    }

    /// The page read whole, as a task may see it.
    async fn look(
        &self,
        this: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
        until: Instant,
    ) -> Result<Page, String> {
        let who = (self.task, self.pass.as_ref());
        let (tree, (url, stopped)) = web_read(this, cx, self.pane, who, WHOLE, Some(until)).await?;
        // Late, each field was taken for a credential's: values and what is under them are missing.
        if Instant::now() >= until {
            return Err(LATE.into());
        }
        Ok(Page { root: agent_mode::seen(tree.root), truncated: tree.truncated, url, stopped })
    }
}

fn closing<T>(asked: gpui::Result<T>) -> Result<T, Miss> {
    asked.map_err(|_| Miss::never("Taloplex is closing"))
}
