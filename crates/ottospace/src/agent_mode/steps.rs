//! `web_steps`: a task's list of steps on its web page, one after another in one call
//! (`ottospace_core::web_steps`), each through its single tool's path.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, WeakEntity, Window};
use ottospace_core::agent_mode::{self, AppUse};
use ottospace_core::ax::{Limits, Node, Truncated, cut};
use ottospace_core::tasks::{Caller, TaskId};
use ottospace_core::web_steps::{FAILED_NODES, NAMED_MOST, READ_NODES, Step, TIME_MOST_MS, TIME_MS, find, one};
use ottospace_core::{Action, Origin, PaneId};
use serde_json::{Value, json};

use super::{NO_PAGE, STEPPING, WebAct, ghost, web_act, web_read};
use crate::pass::Pass;
use crate::{Workspace, control, now_ms};

/// Between two looks for a step's target, and after an act, for the page to answer it.
const LOOK_EVERY: Duration = Duration::from_millis(200);
const SETTLE: Duration = Duration::from_millis(100);
/// How long the page's tree is read for at a failure.
const FAILED_READ: Duration = Duration::from_secs(3);
/// A page read whole, to find a target anywhere in it; what is given back is cut (`READ_NODES`).
const WHOLE: Limits = Limits { depth: 200, nodes: 20_000, millis: None };

/// Who runs the list, on which pane, in which turn of its agent (none: no turn seen).
struct Run {
    pane: PaneId,
    task: TaskId,
    pass: Option<Pass>,
    turn: Option<u64>,
}

/// The page as a step looks at it.
struct Page {
    root: Node,
    truncated: Truncated,
    url: Option<String>,
}

/// Why a step is not done; `again`: it may be yet. `matches`: the nodes its target fits, if many.
struct Miss {
    why: String,
    again: bool,
    matches: Vec<Value>,
}

impl Miss {
    fn again(why: impl Into<String>) -> Self {
        Self { why: why.into(), again: true, matches: Vec::new() }
    }

    fn never(why: impl Into<String>) -> Self {
        Self { again: false, ..Self::again(why) }
    }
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
        let run = Run { pane, task, pass, turn: self.model.turn_of(task) };
        cx.spawn_in(window, async move |this, cx| {
            let until = Instant::now() + Duration::from_millis(limit);
            let answer = run.all(&this, cx, &steps, (until, limit)).await;
            STEPPING.with_borrow_mut(|stepping| stepping.remove(&pane));
            let _ = reply.send(answer);
        })
        .detach();
    }

    /// Whether the list may go on with `what`: the grant, the pass, the flag, and the turn it began in.
    fn step_may(&self, run: &Run, what: AppUse) -> Result<(), String> {
        if run.turn.is_some() && self.model.turn_of(run.task) != run.turn {
            return Err("your turn was stopped".into());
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
        for step in steps {
            let started = Instant::now();
            let ran = match started < until {
                true => self.step(this, cx, step, until, &mut left).await,
                false => Err(Miss::never(format!("the list's {limit} ms were up before it"))),
            };
            match ran {
                Ok(mut said) => {
                    said["do"] = step.word().into();
                    said["ms"] = (started.elapsed().as_millis() as u64).into();
                    done.push(said);
                }
                Err(miss) => {
                    failed = Some((step, miss));
                    break;
                }
            }
        }
        // What the page looks like now, for the step that failed.
        let page = match failed {
            Some(_) => self.look(this, cx, Instant::now() + FAILED_READ).await.ok(),
            None => None,
        };
        let ran = done.len();
        // Asked again of every step before anything read is given: gone meanwhile, none of it is.
        let may = this.update(cx, |this, _| steps.iter().try_for_each(|step| this.step_may(self, step.used())));
        if let Err(why) = may.unwrap_or_else(|_| Err("ottospace is closing".into())) {
            return control::error(&format!("stopped after {ran} of {} steps: {why}", steps.len()));
        }
        let mut captured = json!({ "untrusted": true, "warning": ottospace_core::capture::WARNING, "steps": done });
        let mut answer = json!({ "ok": true, "pane": self.pane, "task": self.task });
        if let Some((step, miss)) = failed {
            answer["failed"] = json!({ "step": ran + 1, "do": step.word(), "why": miss.why });
            if !miss.matches.is_empty() {
                captured["matches"] = miss.matches.into();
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
            }
        }
        answer["captured"] = captured;
        answer.to_string()
    }

    /// One step: its row in the task's conversation, then it, tried until it is done or its time is up.
    /// `left`: the nodes the list's reads may still give.
    async fn step(
        &self,
        this: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
        step: &Step,
        until: Instant,
        left: &mut usize,
    ) -> Result<Value, Miss> {
        let (what, at) = (step.used(), now_ms());
        let begun = this.update_in(cx, |this, window, cx| {
            let may = this.step_may(self, what);
            let refused = may.as_ref().err().cloned();
            let used = Action::AppUsed { task: self.task, pane: self.pane, what, refused, at };
            this.dispatch(used, Origin::System, window, cx);
            may?;
            this.page_used(self.pane, self.task, window, cx);
            Ok::<_, String>(())
        });
        closing(begun)?.map_err(Miss::never)?;
        match step {
            Step::Key { key } => {
                self.act(this, cx, what, WebAct::Key(key.clone())).await?;
                return Ok(json!({}));
            }
            Step::Snapshot => return self.picture(this, cx, at).await,
            Step::Requests { pattern } => {
                let listed = this.update(cx, |this, _| this.listed_requests(self.pane, pattern.as_deref(), None));
                let (requests, total) = closing(listed)?.ok_or_else(|| Miss::never(NO_PAGE))?;
                return Ok(json!({ "total": total, "requests": requests }));
            }
            Step::Click { .. } | Step::Type { .. } | Step::Wait { .. } | Step::Read { .. } => {}
        }
        let started = Instant::now();
        let until = until.min(started + Duration::from_millis(step.waits_ms()));
        loop {
            let miss = match self.look(this, cx, until).await {
                Ok(page) => match self.on(this, cx, step, &page, left).await {
                    Ok(said) => return Ok(said),
                    Err(miss) => miss,
                },
                Err(why) => Miss::again(why),
            };
            if !miss.again {
                return Err(miss);
            }
            if Instant::now() + LOOK_EVERY >= until {
                let why = format!("{} (after {} ms)", miss.why, started.elapsed().as_millis());
                return Err(Miss { why, ..miss });
            }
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
        left: &mut usize,
    ) -> Result<Value, Miss> {
        // A tree cut short may hold the node past its cut: a miss there proves nothing.
        let cut_short = page.truncated.nodes || page.truncated.depth;
        let past = if cut_short { " (the page is larger than a read: its tree was cut)" } else { "" };
        let the_one = |target| {
            one(&page.root, target).map_err(|why| {
                let fits = find(&page.root, target);
                let matches =
                    if fits.len() > 1 { fits.iter().take(NAMED_MOST).map(|n| named(n)).collect() } else { vec![] };
                Miss { matches, ..Miss::again(format!("{why}{past}")) }
            })
        };
        let act = |node: &Node| match step {
            Step::Type { text, replace, .. } => Some(WebAct::Type(node.reference?, text.clone(), *replace)),
            _ => Some(WebAct::Click(node.reference?)),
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
                let read = tree(node, page.truncated, *left);
                *left = left.saturating_sub(read["count"].as_u64().unwrap_or_default() as usize);
                Ok(read)
            }
            Step::Click { target, .. } | Step::Type { target, .. } => {
                let node = the_one(target)?;
                if node.enabled == Some(false) {
                    return Err(Miss::again("its target is disabled"));
                }
                let act = act(node).ok_or_else(|| Miss::again("its target has no ref"))?;
                self.act(this, cx, step.used(), act).await?;
                Ok(named(node))
            }
            Step::Key { .. } | Step::Snapshot | Step::Requests { .. } => Err(Miss::never("no target")),
        }
    }

    /// An act, as its single tool does it, then a moment for the page.
    async fn act(
        &self,
        this: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
        what: AppUse,
        act: WebAct,
    ) -> Result<(), Miss> {
        let mut sent = None;
        let acted = web_act(this, cx, self.pane, (self.task, self.pass.as_ref()), act, &mut sent).await;
        ghost(this, cx, self.pane, (self.task, self.pass.as_ref()), what, sent, (acted.is_ok(), now_ms())).await;
        acted.map_err(|undone| Miss { again: undone.early, ..Miss::again(undone.why) })?;
        cx.background_executor().timer(SETTLE).await;
        Ok(())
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
        let (tree, (url, _)) = web_read(this, cx, self.pane, who, WHOLE, Some(until)).await?;
        Ok(Page { root: agent_mode::seen(tree.root), truncated: tree.truncated, url })
    }
}

fn closing<T>(asked: gpui::Result<T>) -> Result<T, Miss> {
    asked.map_err(|_| Miss::never("ottospace is closing"))
}
