//! Agent mode in the shell (`ottospace_core::agent_mode`): the robot dropdown in an app pane's
//! header and its menu, ⌘⌃V, the palette's commands, and `app_read`, `app_look`, `ax_tree`,
//! `app_press` and `app_set` served to any task whose pass asks. What a level grants is the core's.

mod steps;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use gpui::{AnyElement, AnyView, Context, MouseDownEvent, Window, actions, div, prelude::*, px, svg};
use ottospace_core::agent_mode::{self, AppUse, Level, ReadOf, Turn, WebReach, menu_key};
use ottospace_core::ax::{Frame, Limits, Pick, Tree};
use ottospace_core::model::desktop::{self, UseStep};
use ottospace_core::tasks::{Caller, Pasted, TaskId};
use ottospace_core::web_steps::Button;
use ottospace_core::{Action, Origin, PaneId, theme};

use crate::look::rgb;
use crate::pass::Pass;
use crate::{Tooltip, Workspace, control, dialog, now_ms, rect};

// ⌘⌃V opens the focused app pane's menu; the palette sets a level on it.
actions!(ottospace, [AgentMenuKey, AgentOff, AgentSee, AgentAct]);

/// The menu's width, and an item's height, in points.
const WIDTH: f32 = 250.;
const ITEM: f32 = 30.;
/// The longest side of a look's picture, in pixels.
const LOOK_MOST: usize = 1600;
/// What a task does on its web page, at See and act (`web_click`, `web_type`, …).
pub(crate) enum WebAct {
    /// A click in the middle of a node of the page's tree, by its `ref`.
    Click(u64, Button),
    /// The pointer onto the middle of a node, by its `ref`, and left there.
    Hover(u64),
    /// A node, by its `ref`, carried to another's middle (none: its own), or this far from it.
    Drag { node: u64, to: Option<u64>, by: (f64, f64) },
    /// Text typed into a field, by its `ref`. `replace`: in place of what it holds. `shown`: only one
    /// that has the keys already or has nothing drawn over it (a loading page's cover).
    Type { node: u64, text: String, replace: bool, shown: bool },
    /// An option of a native `<select>`, by its `ref`, by its label.
    Select(u64, String),
    /// A named key (`ax_web::key`).
    Key(String),
    /// Scrolled, in points, down positive.
    Scroll(i32),
    /// Sent to an address.
    Go(String),
}

/// The farthest a task scrolls a page at once, in points.
const SCROLL_MOST: i32 = 5000;

impl WebAct {
    fn used(&self) -> AppUse {
        match self {
            WebAct::Click(..) => AppUse::Click,
            WebAct::Hover(_) => AppUse::Hover,
            WebAct::Drag { .. } => AppUse::Drag,
            WebAct::Type { .. } => AppUse::Type,
            WebAct::Select(..) => AppUse::Select,
            WebAct::Key(_) => AppUse::Key,
            WebAct::Scroll(_) => AppUse::Scroll,
            WebAct::Go(_) => AppUse::Go,
        }
    }

    fn right(&self) -> bool {
        matches!(self, WebAct::Click(_, Button::Right))
    }

    /// What it types, for its ghost cursor's tag.
    fn text(&self) -> Option<String> {
        match self {
            WebAct::Type { text, .. } => Some(text.clone()),
            _ => None,
        }
    }

    /// What its reply says it did.
    fn done(&self) -> &'static str {
        match self {
            WebAct::Click(..) => "click",
            WebAct::Hover(_) => "hover",
            WebAct::Drag { .. } => "drag",
            WebAct::Type { .. } => "type",
            WebAct::Select(..) => "select",
            WebAct::Key(_) => "key",
            WebAct::Scroll(_) => "scroll",
            WebAct::Go(_) => "go",
        }
    }

    /// What is wrong with it before any page is asked: an unknown key, too long a text, an address
    /// that is not a web page's, too far a scroll.
    fn check(&self, reach: WebReach) -> Result<(), String> {
        match self {
            WebAct::Type { text, .. } => ottospace_core::ax_web::typed(text),
            WebAct::Key(name) if ottospace_core::ax_web::key(name).is_none() => {
                Err(ottospace_core::ax_web::no_key(name))
            }
            WebAct::Scroll(dy) if !(-SCROLL_MOST..=SCROLL_MOST).contains(dy) => {
                Err(format!("at most {SCROLL_MOST} points at once"))
            }
            WebAct::Go(url) => ottospace_core::ax_web::agent_address(url, reach).map(drop).map_err(str::to_string),
            _ => Ok(()),
        }
    }
}

impl Workspace {
    /// How far a task may send a page of `profile` (none: `default`): its `reach` (`web_profiles`).
    fn web_reach(&self, profile: Option<&str>) -> WebReach {
        self.model.web_reach(profile.unwrap_or(agent_mode::DEFAULT_PROFILE))
    }

    /// How far a task may send web pane `pane`'s page: its profile's reach.
    fn pane_reach(&self, pane: PaneId) -> WebReach {
        self.web_reach(self.model.profile_of(pane).as_deref())
    }
}

/// Why an act was not done. `early`: nothing had reached the page, and it may pass by itself (the
/// node gone, covered, not drawn yet): a list of steps tries again. `options`: the page's own words,
/// so apart from `why`.
struct Undone {
    why: String,
    early: bool,
    options: Option<Vec<String>>,
}

impl Undone {
    fn early(why: String) -> Self {
        Self { why, early: true, options: None }
    }
}

impl<T: Into<String>> From<T> for Undone {
    fn from(why: T) -> Self {
        Self { why: why.into(), early: false, options: None }
    }
}

/// How a DevTools step the page did not do starts its error.
const PAGE_FAILED: &str = "the page did not do";
/// And what one on a page whose renderer ended says (`Workspace::crashed`).
const CRASHED: &str = "the page crashed";
/// The user's hand wins over a task's drag.
const CARRY_LOST: &str = "the user pressed, scrolled or hit Esc in the page: the drag was cancelled";
const INSPECTED: &str = "this page's DevTools is open: run it in their Console";
/// A right-click the page did not take, and how long Chromium's ask for a menu is waited for.
const NO_MENU: &str = "the page showed no menu of its own; the browser's menu is never opened for an agent";
/// Between two moves of a drag, and where it ends, for the page to say whether it takes the drop.
const DRAG_EVERY: std::time::Duration = std::time::Duration::from_millis(16);
const DRAG_WAIT: std::time::Duration = std::time::Duration::from_millis(100);
/// A `<select>` already at the option asked for.
const CHOSEN: &str = "it was chosen already: the page heard nothing";
/// The most options named when none or several fit, and of each label.
const OPTIONS_MOST: usize = 50;
const LABEL_MOST: usize = 100;
const MENU_WAIT: std::time::Duration = std::time::Duration::from_millis(300);
const NO_PAGE: &str = "no page open in this pane: it opens once on show";
const GONE: &str = "agent mode is no longer See and act on this pane";
/// How long a web page's DevTools answer is waited for.
const WEB_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// `web_wait`'s longest wait, and how often it reads the page again: as often as `app_read` may.
const WAIT_MOST_MS: u64 = 60_000;

/// What `web_wait` waits for: a node to show (`gone`: to go), or the page's requests to go quiet.
pub(crate) enum Until {
    Node { pick: Pick, gone: bool },
    Quiet { quiet_ms: Option<u64>, requests: Option<String> },
}
const WAIT_EVERY: std::time::Duration = std::time::Duration::from_millis(agent_mode::EVERY_MS);

thread_local! {
    /// The tasks whose `web_open` is on its way (a name looked up): one at a time each.
    static OPENING: std::cell::RefCell<std::collections::HashSet<TaskId>> = Default::default();
    /// The panes a `web_wait` reads now: one at a time each.
    static WAITING: std::cell::RefCell<std::collections::HashSet<PaneId>> = Default::default();
    /// The panes a `web_eval` runs in now: one at a time each.
    static RUNNING: std::cell::RefCell<std::collections::HashSet<PaneId>> = Default::default();
    /// The panes a `web_steps` runs in now: one at a time each.
    static STEPPING: std::cell::RefCell<std::collections::HashSet<PaneId>> = Default::default();
}
/// The pictures a pane's folder keeps: the oldest goes when another comes.
const LOOKS_KEPT: u32 = 10;

/// At start: the look folders of a run that is gone (it quit or crashed: `agent-<pid>-…`), or of
/// this one's pid, go. Only folders, never through a link.
pub(crate) fn sweep_looks() {
    let Some(entries) = crate::config::materials_dir().and_then(|dir| std::fs::read_dir(dir).ok()) else { return };
    let me = std::process::id() as i32;
    for path in entries.flatten().map(|entry| entry.path()) {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let pid = name.strip_prefix("agent-").and_then(|rest| rest.split('-').next()).and_then(|pid| pid.parse().ok());
        let gone = pid.is_some_and(|pid: i32| pid == me || ottospace_mac::process::parent(pid).is_none());
        if gone && std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// A look's folder: `<materials>/agent-<pid>-<task>-<word>/`, made for one pane or desktop window
/// and task, removed when it is no longer at See or more, and at the next start.
/// Also where the open menu's robot was last painted: a frame's render comes before its paint.
/// Each folder counts its own pictures.
/// And each task's last read of each app pane: the window read (pid, id) and the controls its
/// `ref`s name (`app_press`, `app_set`); the next ref; and each pane's act in flight.
pub(crate) struct Looks {
    folders: HashMap<(LookOf, TaskId), (PathBuf, u32)>,
    robot: Option<[f32; 4]>,
    refs: HashMap<(PaneId, TaskId), ((i32, u32), Vec<agent_mode::AppTarget>)>,
    next_ref: u64,
    acting: HashMap<PaneId, Acting>,
    /// The same of each desktop window in no pane (`window_read`, `window_press`): its process and controls.
    window_refs: HashMap<(u32, TaskId), (i32, Vec<agent_mode::AppTarget>)>,
    /// Each window an act runs on: whether it may still go on, and whether the user could not see it as it began.
    pub(crate) window_acting: HashMap<u32, (Arc<AtomicBool>, bool)>,
    /// The reads and looks that wait their turn, each with its ticket, in the order asked.
    line: Vec<(PaneId, AppUse, u64)>,
    next_ticket: u64,
    /// When an app was last used: no two rows share a time (`used_at`), so a picture finds its own.
    used: u64,
    /// The last picture shown of each window or page to each task's user, hashed.
    pictured: HashMap<(ReadOf, TaskId), (u64, Pasted)>,
}

/// What a look's folder is of: a pane, or a desktop window in none, of `app`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum LookOf {
    Pane(PaneId),
    Window { id: u32, app: String },
}

/// An act in flight on a pane: on that window, while `gate` is open. Closed once the user takes
/// the pane, the grant goes below Act or the window changes (`gate_app_acts`).
struct Acting {
    host: (i32, u32),
    gate: Arc<AtomicBool>,
}

impl Default for Looks {
    fn default() -> Self {
        let (folders, refs, acting) = (HashMap::new(), HashMap::new(), HashMap::new());
        let (window_refs, window_acting) = (HashMap::new(), HashMap::new());
        let (line, next_ticket) = (Vec::new(), 0);
        Self {
            folders,
            robot: None,
            refs,
            next_ref: 1,
            acting,
            window_refs,
            window_acting,
            line,
            next_ticket,
            used: 0,
            pictured: HashMap::new(),
        }
    }
}

impl Looks {
    /// Now, or just after the last use: a row's time, its own. The clock set back: now, which nobody waits out.
    pub(crate) fn used_at(&mut self) -> u64 {
        let now = now_ms();
        self.used = if self.used > now + 1_000 { now } else { now.max(self.used + 1) };
        self.used
    }

    /// Each control of window `id` (of `pid`) that `task` may act on gets a new `ref`, kept as its last read.
    pub(crate) fn window_read(&mut self, id: u32, task: TaskId, pid: i32, frame: Frame, tree: &mut Tree) {
        let refs = agent_mode::app_refs(&mut tree.root, frame, self.next_ref);
        self.next_ref += refs.len() as u64;
        self.window_refs.insert((id, task), (pid, refs));
    }

    /// The process of window `id` and the control `reference` names in `task`'s last read of it.
    pub(crate) fn window_target(
        &self,
        (id, task): (u32, TaskId),
        reference: u64,
        what: AppUse,
        value: Option<&str>,
    ) -> Result<(i32, agent_mode::AppTarget), String> {
        let last = self.window_refs.get(&(id, task));
        let refs = last.map(|(_, refs)| refs.as_slice());
        let target = agent_mode::app_target(refs, ReadOf::Window(id), reference, what, value)?;
        Ok((last.map_or(0, |(pid, _)| *pid), target.clone()))
    }
}

/// The control id of the robot of `pane`, and of an item of the open menu.
pub(crate) fn robot_control(pane: PaneId) -> String {
    format!("agent:{pane}")
}

fn item_control(index: usize) -> String {
    format!("agent-item:{index}")
}

/// What the robot says on hover, at a level.
fn tip(level: Level, terminal: bool, picked: bool) -> String {
    match level {
        Level::Act if terminal && !picked => {
            format!("Tasks of this workspace can read this terminal. {}", agent_mode::ACT_OPENER)
        }
        Level::Off if terminal => "Off: no agent reads this terminal".into(),
        Level::See if terminal => "Tasks of this workspace can read this terminal".into(),
        Level::Act if terminal => {
            format!("Tasks of this workspace can read this terminal. {}", agent_mode::ACT_TERMINAL)
        }
        Level::Off => "Agent mode off: no task can see this window".into(),
        Level::See => "Every task can see this window".into(),
        Level::Act => format!("Every task can see this window. {}", agent_mode::ACT_APP),
    }
}

/// `app_read`'s reply: the window, the read's time and its tree, quoted as untrusted. No `task`: a test's canary.
/// A read's reply; a web page's also gives its address (`url`: `web_url` checked it, no query or
/// fragment), to its task only.
fn read_answer(
    pane: PaneId,
    task: Option<TaskId>,
    read: (Frame, f64, Tree),
    page: (Option<String>, Option<&'static str>),
    pick: Option<(Pick, Limits)>,
) -> String {
    let answer = answered(serde_json::json!({ "ok": true, "pane": pane }), task, read, page, pick);
    answer.unwrap_or_else(|why| control::error(&why))
}

/// What was read, in `answer`: no password's value, quoted as untrusted. Err: nothing the pick asks for.
pub(crate) fn answered(
    mut answer: serde_json::Value,
    task: Option<TaskId>,
    (window, millis, tree): (Frame, f64, Tree),
    (url, refused): (Option<String>, Option<&'static str>),
    pick: Option<(Pick, Limits)>,
) -> Result<String, String> {
    // Seen first: a pick never reaches under a secure field.
    let tree = Tree { root: agent_mode::seen(tree.root), ..tree };
    let tree = match pick {
        None => tree,
        Some((pick, limits)) => ottospace_core::ax::pick(tree, &pick, limits)?,
    };
    let mut captured = serde_json::json!({
        "untrusted": true, "warning": ottospace_core::capture::WARNING,
        "count": tree.count, "truncated": tree.truncated, "tree": tree.root,
    });
    if let Some(url) = url {
        captured["url"] = url.into();
    }
    // A step of its page stopped (`web::Guard`): why, so the task can ask the user for its reach.
    if let Some(why) = refused {
        captured["stopped"] = why.into();
    }
    answer["task"] = serde_json::json!(task);
    answer["window"] = serde_json::json!(window);
    answer["millis"] = millis.into();
    answer["captured"] = captured;
    Ok(answer.to_string())
}

/// A read with a pick reads all it may, and the pick keeps the asked limits from its node.
pub(crate) fn picked(
    pick: Pick,
    (depth, nodes): (Option<usize>, Option<usize>),
) -> (Option<(Pick, Limits)>, (Option<usize>, Option<usize>)) {
    if pick.is_none() {
        return (None, (depth, nodes));
    }
    let most = Limits::default();
    let limits = Limits {
        depth: depth.map_or(most.depth, |d| d.min(most.depth)),
        nodes: nodes.map_or(most.nodes, |n| n.min(most.nodes)),
        ..most
    };
    (Some((pick, limits)), (None, None))
}

fn colour(level: Level) -> theme::Token {
    match level {
        Level::Off => theme::MUTED,
        Level::See => theme::AGENT_SEE,
        Level::Act => theme::AGENT_ACT,
    }
}

impl Workspace {
    /// The robot in an app, web or terminal pane's header: the glyph, the level's word and a caret, in
    /// the level's colour; on a terminal at its default See, the glyph alone, dimmed. None on any other pane.
    pub(crate) fn agent_header(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let grant = self.model.agent.panes.get(&pane).copied()?;
        let quiet = grant.level == Level::See && self.agent_header_line(pane).is_none();
        let (shown, colour) = (grant.level, if quiet { theme::MUTED } else { colour(grant.level) });
        let open = self.model.agent.menu.is_some_and(|menu| menu.pane == pane);
        let picked = self.model.agent.chosen.contains_key(&pane);
        let tip = tip(shown, self.terminals.contains_key(&pane), picked);
        let robot = div()
            .id(("agent", pane as usize))
            .relative()
            // Never less than its glyph and padding.
            .min_w(px(13. + 8.))
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .text_color(rgb(colour))
            .when(open, |d| d.bg(rgb(theme::BORDER_STRONG)))
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(svg().path("icons/robot.svg").size(px(13.)).flex_none().text_color(rgb(colour)))
            // The word and ▾ give way first, cut where the header is short and gone where it is narrow:
            // the glyph, its colour, the tooltip and the click stay.
            .when(!quiet && !self.header_narrow(pane), |d| {
                d.child(
                    div().flex().gap_1().min_w_0().overflow_hidden().whitespace_nowrap().child(shown.word()).child("▾"),
                )
            })
            .child(self.controls.mark(robot_control(pane)))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            // The press must not reach the header: an unsteady click would start a drag.
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.agent_open(Some(pane), false, window, cx)));
        Some(robot.into_any_element())
    }

    /// The colour of the pane's header line where a task may use it: See's blue, See and act's
    /// amber. None at Off, nor on a terminal at its default See.
    pub(crate) fn agent_header_line(&self, pane: PaneId) -> Option<theme::Token> {
        let grant = self.model.agent.panes.get(&pane)?;
        let default = self.terminals.contains_key(&pane)
            && grant.level == Level::See
            && !self.model.agent.chosen.contains_key(&pane);
        (grant.level != Level::Off && !default).then(|| colour(grant.level))
    }

    /// Opens (or shuts) the menu of `pane`, default the focused one. `keys`: by a key or a label.
    pub(crate) fn agent_open(&mut self, pane: Option<PaneId>, keys: bool, window: &Window, cx: &mut Context<Self>) {
        // Read first: from a moved pane's window the menu is still to open.
        let robot = pane.or(self.model.focused).and_then(|pane| self.controls.bounds(&robot_control(pane)));
        self.agent_send(Action::AgentMenu { pane, keys }, window, cx);
        self.looks.robot = robot.map(rect);
    }

    /// The palette's level, on the focused app pane.
    pub(crate) fn agent_level(&mut self, level: Level, window: &Window, cx: &mut Context<Self>) {
        self.agent_send(Action::AgentLevel { pane: None, level }, window, cx);
    }

    /// Sends an agent mode action as whoever is acting; refused, the status bar says why.
    fn agent_send(&mut self, action: Action, window: &Window, cx: &mut Context<Self>) {
        if let Some(why) = self.model.refusal(&action, self.input) {
            self.error = Some(why.into());
            return cx.notify();
        }
        self.dispatch(action, self.input, window, cx);
        cx.notify();
    }

    /// A key of the user's while the menu is open: the menu's. `false`: none is open, or the key
    /// is a client's, which goes where it went before.
    pub(crate) fn agent_menu_key(&mut self, key: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.input != Origin::User || self.model.agent.menu.is_none() {
            return false;
        }
        self.agent_send(menu_key(key), window, cx);
        true
    }

    /// A press of the user's while the menu is open: on an item or the robot, theirs; anywhere
    /// else it shuts the menu and is no press on what is under it (`true`).
    pub(crate) fn agent_menu_press(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.model.agent.menu.filter(|_| self.input == Origin::User) else { return false };
        let own = (0..Level::ALL.len()).map(item_control).chain([robot_control(menu.pane)]);
        let inside = |control: String| self.controls.bounds(&control).is_some_and(|b| b.contains(&event.position));
        if own.into_iter().any(inside) {
            return false;
        }
        self.agent_send(Action::AgentMenuClose, window, cx);
        true
    }

    /// A sneak label (or a click) on the robot (`agent:<pane>`) or a menu item (`agent-item:<n>`).
    /// False: not one of these.
    pub(crate) fn click_agent(&mut self, kind: &str, name: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        match (kind, name.parse::<usize>()) {
            ("agent", Ok(pane)) => self.agent_open(Some(pane as PaneId), true, window, cx),
            ("agent-item", Ok(index)) => self.agent_send(Action::AgentMenuChoose { index: Some(index) }, window, cx),
            _ => return false,
        }
        true
    }

    /// The open menu, under the robot that opened it: Off, See, See and act, the level on show
    /// ticked.
    pub(crate) fn render_agent_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let menu = self.model.agent.menu?;
        let grant = self.model.agent.panes.get(&menu.pane).copied()?;
        let [x, y, _, h] = self.looks.robot?;
        let view = window.viewport_size();
        let left = (x as f32).min(f32::from(view.width) - WIDTH - 4.).max(4.);
        let list =
            dialog::floating(WIDTH).absolute().left(px(left)).top(px((y + h) as f32 + 2.)).p_1().text_sm().occlude();
        let shown = grant.level;
        let terminal = self.terminals.contains_key(&menu.pane);
        let opener = terminal && shown == Level::Act && !self.model.agent.chosen.contains_key(&menu.pane);
        let (act, head) = match terminal {
            true if opener => (agent_mode::ACT_OPENER_MENU, "What tasks here may do"),
            true => (agent_mode::ACT_TERMINAL, "What tasks here may do"),
            false => (agent_mode::ACT_APP, "What every task may do here"),
        };
        let rows = Level::ALL.into_iter().enumerate().map(|(index, level)| {
            let ticked = level == shown;
            let later = (level == Level::Act).then(|| div().text_xs().text_color(rgb(theme::MUTED)).child(act));
            div()
                .id(("agent-item", index))
                .relative()
                .min_h(px(ITEM))
                .px_2()
                .py_1()
                .flex()
                .flex_col()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .when(menu.selected == Some(index), |d| d.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().w(px(12.)).text_color(rgb(colour(level))).child(if ticked { "✓" } else { "" }))
                        .child(level.label()),
                )
                .children(later)
                .child(self.controls.mark(item_control(index)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.agent_send(Action::AgentMenuChoose { index: Some(index) }, window, cx);
                }))
        });
        let head = div().px_2().py_1().text_xs().text_color(rgb(theme::MUTED)).child(head);
        Some(list.child(head).children(rows))
    }

    /// `app_read`, `app_look` and `ax_tree`: answered to any task's pass while the pane is at See
    /// or more (`Model::app_turn`). Each one served or refused for a task is a row in its
    /// conversation. A level gone below See while it is read: the answer is dropped. Too soon after
    /// the last, it waits its turn (`Model::app_turn`): `ticket`, its place in line once it does.
    pub(crate) fn serve_app(
        &mut self,
        pane: PaneId,
        what: AppUse,
        pass: Option<Pass>,
        limits: (Option<usize>, Option<usize>),
        pick: Pick,
        reply: Sender<String>,
        ticket: Option<u64>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.looks.used_at();
        let caller = self.caller(pass.as_ref());
        let line = self.looks.line.iter().filter(|(of, kind, _)| (*of, *kind) == (pane, what));
        let ahead = line.take_while(|(.., of)| Some(*of) != ticket).count();
        let access = match self.model.app_turn(pane, caller, what, ahead, at) {
            Ok(Turn::Wait(left)) => {
                // A pick that cannot be answered takes no turn.
                if let Err(why) = pick.check() {
                    return drop(reply.send(control::error(&why)));
                }
                let ticket = ticket.unwrap_or_else(|| {
                    self.looks.next_ticket += 1;
                    self.looks.line.push((pane, what, self.looks.next_ticket));
                    self.looks.next_ticket
                });
                // Asked again after a timer: the main thread never waits.
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(left)).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.serve_app(pane, what, pass, limits, pick, reply, Some(ticket), window, cx);
                    });
                })
                .detach();
                return;
            }
            Ok(Turn::Now(task)) => Ok(task),
            Err(why) => Err(why),
        };
        self.looks.line.retain(|(.., of)| Some(*of) != ticket);
        if let Caller::Task(task) = caller {
            let refused = access.as_ref().err().cloned();
            self.dispatch(Action::AppUsed { task, pane, what, refused, at }, Origin::System, window, cx);
        }
        let task = match access {
            Ok(task) => task,
            // A task's page left for a blank one (`web::came`): the refusal says why.
            Err(why) => {
                let left = self
                    .web
                    .left(pane)
                    .filter(|_| matches!(caller, Caller::Task(_)) && self.model.shows_no_web_page(pane));
                let why = match left {
                    Some(stop) => format!("{why}; its page was left: {stop}"),
                    None => why,
                };
                return drop(reply.send(control::error(&why)));
            }
        };
        // A pick that cannot be answered: refused before the read.
        if let Err(why) = pick.check() {
            return drop(reply.send(control::error(&why)));
        }
        self.page_used(pane, task, window, cx);
        let web = matches!(self.model.pane(pane).map(|pane| &pane.kind), Some(ottospace_core::Kind::Web { .. }));
        match (what, web) {
            (AppUse::Read, false) => self.serve_read(pane, (task, pass), (limits, pick), at, reply, window, cx),
            (AppUse::Look, false) => self.serve_look(pane, (task, pass), at, reply, window, cx),
            (AppUse::Read, true) => self.serve_web_read(pane, (task, pass), (limits, pick), at, reply, window, cx),
            (AppUse::Look, true) => self.serve_web_look(pane, (task, pass), at, reply, window, cx),
            // An act comes by `serve_web_act`.
            _ => drop(reply.send(control::error("not a read"))),
        }
    }

    /// `ax_tree` in an app-window test run (`OTTOSPACE_HOST_ONLY`: it hosts only the canary, and
    /// no user is there to grant a level): `app_read`'s reply, with no task.
    pub(crate) fn serve_canary_tree(
        &mut self,
        pane: PaneId,
        (depth, nodes): (Option<usize>, Option<usize>),
        reply: Sender<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.ax_source(Some(pane)) else {
            return drop(reply.send(control::error("not an app pane")));
        };
        let read = cx.background_executor().spawn(async move { crate::ax_debug::read_hosted(source, depth, nodes) });
        cx.background_executor()
            .spawn(async move {
                let answer = match read.await {
                    Err(why) => control::error(&why),
                    Ok(read) => read_answer(pane, None, read, (None, None), None),
                };
                let _ = reply.send(answer);
            })
            .detach();
    }

    /// `task`'s agent is about to use `pane`'s page: live from now, off show too (`Model::web_paints`).
    /// None open there: nothing to keep live.
    pub(crate) fn page_used(&mut self, pane: PaneId, task: TaskId, window: &Window, cx: &mut Context<Self>) {
        if self.web.is_open(pane) {
            self.dispatch(Action::PageUsed { task, pane, at: now_ms() }, Origin::System, window, cx);
        }
    }

    /// How `pane`'s page is seen now, as its browser is told.
    pub(crate) fn web_seen(&self, pane: PaneId) -> crate::web::Seen {
        crate::web::Seen {
            shown: self.model.seen(pane),
            drawn: self.model.web_drawn(pane),
            live: self.model.web_paints(pane),
        }
    }

    /// Still at See or more: an answer read before an Off is dropped.
    fn still_sees(&self, pane: PaneId) -> bool {
        // A local file the user opened meanwhile: none of it reaches a task. An address none (a
        // page not loaded yet, an error) lets a call in flight end: it began on a web page.
        let file = self.model.shows_no_web_page(pane)
            && matches!(self.model.pane(pane).map(|p| &p.kind), Some(ottospace_core::Kind::Web { url, .. }) if !url.is_empty());
        self.model.agent.panes.get(&pane).is_some_and(|grant| grant.level >= Level::See) && !file
    }

    /// At See and act on a web pane, for the task whose pass asks: a click, typing, a key, a scroll
    /// or an address (`WebAct`), through the page's DevTools. Each is a row in the task's
    /// conversation; the grant is checked again before each step reaches the page.
    pub(crate) fn serve_web_act(
        &mut self,
        pane: PaneId,
        act: WebAct,
        status: Option<String>,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.looks.used_at();
        let caller = self.caller(pass.as_ref());
        let reach = self.pane_reach(pane);
        let access =
            self.model.app_access(pane, caller, act.used(), at).and_then(|task| act.check(reach).map(|_| task));
        if let Caller::Task(task) = caller {
            let refused = access.as_ref().err().cloned();
            self.dispatch(Action::AppUsed { task, pane, what: act.used(), refused, at }, Origin::System, window, cx);
        }
        let task = match access {
            Ok(task) => task,
            Err(why) => return drop(reply.send(control::error(&why))),
        };
        self.page_used(pane, task, window, cx);
        let done = act.done();
        let tells = Tells { what: act.used(), right: act.right(), typed: act.text(), status };
        cx.spawn_in(window, async move |this, cx| {
            let mut sent = None;
            let acted = web_act(&this, cx, pane, (task, pass.as_ref()), act, &|_| Ok(()), &mut sent).await;
            let ok = acted.is_ok();
            let answer = match acted {
                Ok(note) => {
                    let mut answer = serde_json::json!({ "ok": true, "pane": pane, "task": task, "done": done });
                    if let Some(note) = note {
                        answer["note"] = note.into();
                    }
                    answer.to_string()
                }
                Err(undone) => control::error(&undone.why),
            };
            let _ = reply.send(answer);
            if ok && tells.what.pictured() {
                // Beside the ghost cursor, which the page may keep waiting: a later act's result is not this one's.
                let of = this.clone();
                cx.spawn(async move |cx| picture_page(&of, cx, (task, pane, at), true).await).detach();
            }
            // After the reply: a box asked for its ghost cursor delays no act.
            ghost(&this, cx, pane, (task, pass.as_ref()), tells, sent, ok).await;
        })
        .detach();
    }

    /// At See and act on an app pane, for the task whose pass asks: `app_press` (`value` none) or
    /// `app_set` on a control of its last read of this window, found again and checked off the UI
    /// thread; one act a pane at a time. A row in the task's conversation once it is done.
    pub(crate) fn serve_app_act(
        &mut self,
        pane: PaneId,
        reference: u64,
        value: Option<String>,
        status: Option<String>,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.looks.used_at();
        let what = if value.is_some() { AppUse::Set } else { AppUse::Press };
        let caller = self.caller(pass.as_ref());
        let host = self.hosted.get(&pane).map(|hosted| (hosted.pid, hosted.window_id));
        let access = self.model.app_access(pane, caller, what, at).and_then(|task| {
            if self.looks.acting.contains_key(&pane) {
                return Err(format!("an act on pane {pane} is still running: try again in a moment"));
            }
            let last = self.looks.refs.get(&(pane, task));
            let refs = last.map(|(_, refs)| refs.as_slice());
            let target = agent_mode::app_target(refs, ReadOf::Pane(pane), reference, what, value.as_deref())?;
            let host = host.ok_or_else(|| "no window in this pane yet".to_string())?;
            if last.is_some_and(|(read, _)| *read != host) {
                return Err(format!("the window in pane {pane} changed since your read: app_read it again"));
            }
            Ok((task, target.clone(), host))
        });
        let (task, target, host) = match access {
            Ok(got) => got,
            Err(why) => {
                if let Caller::Task(task) = caller {
                    let refused = Some(why.clone());
                    self.dispatch(Action::AppUsed { task, pane, what, refused, at }, Origin::System, window, cx);
                }
                return drop(reply.send(control::error(&why)));
            }
        };
        let gate = Arc::new(AtomicBool::new(true));
        self.looks.acting.insert(pane, Acting { host, gate: gate.clone() });
        let (aim, tells) = (target.at, Tells { what, right: false, typed: value.clone(), status });
        let acted = cx.background_executor().spawn(async move {
            let act = value.as_deref().map_or(ottospace_mac::ax_press::Act::Press, ottospace_mac::ax_press::Act::Set);
            let (role, at) = (target.role.as_str(), target.at);
            ottospace_mac::ax_press::act(host.0, host.1, &target.path, (role, at), act, |_| gate.load(Ordering::SeqCst))
        });
        cx.spawn_in(window, async move |this, cx| {
            let acted = acted.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.looks.acting.remove(&pane);
                let refused = acted.err().map(str::to_string);
                this.dispatch(
                    Action::AppUsed { task, pane, what, refused: refused.clone(), at },
                    Origin::System,
                    window,
                    cx,
                );
                // Its window is drawn unscaled from the pane's top left, less the title bar cropped off it.
                // Past what shows of it: the header, never a mark no one sees.
                let aim = this.hosted.get(&pane).and_then(|hosted| {
                    let page = Frame::new(0., 0., hosted.shown.width, hosted.shown.height);
                    let window = Frame { h: page.h + hosted.crop, ..page };
                    let at = ottospace_core::ax::on_pane(aim, window, hosted.crop, page)?;
                    let [x, y, w, h] = [at.x, at.y, at.w, at.h].map(|v| v as f32);
                    Some(ottospace_core::Rect { x, y, w, h })
                });
                let act = this.ghosts.next_act();
                this.ghost_act(pane, (task, act), tells, aim, refused.is_none(), window, cx);
                let done = if what == AppUse::Set { "set" } else { "press" };
                if refused.is_none() {
                    this.picture_use((pane, host.1), (task, at), true, window, cx);
                }
                let answer = match refused {
                    None => serde_json::json!({ "ok": true, "pane": pane, "task": task, "done": done }).to_string(),
                    Some(why) => control::error(&why),
                };
                let _ = reply.send(answer);
            });
        })
        .detach();
    }

    /// The ghost cursor of `task`'s act number `act` on `pane`, over by now: it glides
    /// from now, not from a send long past.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ghost_act(
        &mut self,
        pane: PaneId,
        (task, act): (TaskId, u64),
        Tells { what, right, typed, status }: Tells,
        target: Option<ottospace_core::Rect>,
        ok: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let at = now_ms();
        let started = Action::ActStarted { pane, act, task, what, right, target, typed, status, at };
        self.dispatch(started, Origin::System, window, cx);
        self.dispatch(Action::ActEnded { pane, act, ok, at }, Origin::System, window, cx);
    }

    /// At See and act on a web pane, for the task whose pass asks: the page's console errors and
    /// warnings. Chromium keeps what a page logged; enabling its `Runtime` and `Log` sends them again,
    /// before its answer, and disabling them after leaves nothing on.
    pub(crate) fn serve_web_console(
        &mut self,
        pane: PaneId,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let at = now_ms();
        let caller = self.caller(pass.as_ref());
        let access = self.model.app_access(pane, caller, AppUse::Console, at);
        if let Caller::Task(task) = caller {
            let refused = access.as_ref().err().cloned();
            self.dispatch(
                Action::AppUsed { task, pane, what: AppUse::Console, refused, at },
                Origin::System,
                window,
                cx,
            );
        }
        let task = match access {
            Ok(task) => task,
            Err(why) => return drop(reply.send(control::error(&why))),
        };
        self.page_used(pane, task, window, cx);
        // One DevTools session: enabling, then disabling, the console would cut the user's DevTools off.
        if self.web.inspected(pane) {
            return drop(reply.send(control::error("this page's DevTools is open: its Console is there")));
        }
        let browser = match self.web.listen(pane, crate::web::Hear::Console) {
            Ok(browser) => browser,
            Err(why) => return drop(reply.send(control::error(why))),
        };
        cx.spawn(async move |this, cx| {
            let who = (task, pass.as_ref(), Level::Act);
            let mut enabled = Ok(());
            for method in ["Runtime.enable", "Log.enable"] {
                if let Err(why) = ask(&this, cx, pane, who, method, serde_json::json!({})).await {
                    enabled = Err(why);
                    break;
                }
            }
            let answer = this
                .update(cx, |this, _| {
                    let heard = this.web.heard(browser);
                    // Off again whatever the grant now, unless the user's DevTools came meanwhile: theirs then.
                    if !this.web.inspected(pane) {
                        for method in ["Runtime.disable", "Log.disable"] {
                            drop(this.web.devtools(pane, method, serde_json::json!({})));
                        }
                    }
                    // Still granted, to the same task, flag on: else what was heard goes nowhere.
                    let granted = this.model.agent.panes.get(&pane).is_some_and(|grant| grant.level >= Level::Act);
                    let on = this.model.features.on(ottospace_core::features::Feature::WebDevtools);
                    match enabled {
                        Err(why) => control::error(&why),
                        Ok(()) if !(granted && on && this.still_answers(pane, (task, pass.as_ref()))) => {
                            control::error("agent mode is no longer See and act on this pane")
                        }
                        Ok(()) => {
                            let captured = serde_json::json!({
                                "untrusted": true, "warning": ottospace_core::capture::WARNING,
                                "lines": ottospace_core::ax_web::console(&heard),
                            });
                            serde_json::json!({ "ok": true, "pane": pane, "task": task, "captured": captured })
                                .to_string()
                        }
                    }
                })
                .unwrap_or_else(|_| control::error("Taloplex is closing"));
            let _ = reply.send(answer);
        })
        .detach();
    }

    /// At See and act on a web pane, for the task whose pass asks: the requests its page made while
    /// a task held it (`web::Pages::records`), by address part.
    pub(crate) fn serve_web_network(
        &mut self,
        pane: PaneId,
        (pattern, limit): (Option<String>, Option<usize>),
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let at = now_ms();
        let caller = self.caller(pass.as_ref());
        let access = self.model.app_access(pane, caller, AppUse::Network, at);
        if let Caller::Task(task) = caller {
            let refused = access.as_ref().err().cloned();
            self.dispatch(
                Action::AppUsed { task, pane, what: AppUse::Network, refused, at },
                Origin::System,
                window,
                cx,
            );
        }
        if let Ok(task) = access {
            self.page_used(pane, task, window, cx);
        }
        let answer = match access.map(|task| (task, self.listed_requests(pane, pattern.as_deref(), limit, true))) {
            Err(why) => control::error(&why),
            Ok((_, None)) => control::error(NO_PAGE),
            Ok((task, Some((requests, total)))) => {
                let captured = serde_json::json!({
                    "untrusted": true, "warning": ottospace_core::capture::WARNING,
                    "total": total, "requests": requests,
                });
                let mut listed = serde_json::json!({ "ok": true, "pane": pane, "task": task, "captured": captured });
                // They are from before it: what led there.
                if let Some(why) = self.crashed(pane) {
                    listed["crashed"] = why.into();
                }
                listed.to_string()
            }
        };
        let _ = reply.send(answer);
    }

    /// `pane`'s page's requests as `web_network` lists them, and how many match; none: no page open.
    /// `bodies`: given at once, so what they sent may be; held a while (`web_steps`), never: a
    /// navigation or a change of Develop meanwhile would have forgotten them.
    fn listed_requests(
        &self,
        pane: PaneId,
        pattern: Option<&str>,
        limit: Option<usize>,
        bodies: bool,
    ) -> Option<(Vec<ottospace_core::ax_web::NetRow>, usize)> {
        let mut net = self.web.requests(pane)?;
        // Bodies only while the page on show is itself under Develop, by the rule as it is now
        // (`records` hears of a change at the next frame).
        net.develop(self.model.develops_now(pane).ok().filter(|()| bodies).and(self.model.web_bodies(pane)));
        Some(net.list(pattern, limit))
    }

    /// `web_eval`, under Develop: `expression` run once in the page's main world (`Runtime.evaluate`,
    /// by value, promises awaited). Develop is checked at the model's address (`app_access`), then at
    /// the main frame's script context's own origin as the script is sent, in that context alone
    /// (`uniqueContextId`): a document that came meanwhile has another, so it never runs there. Checked
    /// again before the result is given. One DevTools session: refused while the user's DevTools inspect the page.
    pub(crate) fn serve_web_eval(
        &mut self,
        pane: PaneId,
        expression: String,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        use ottospace_core::ax_web::EVAL_MOST;
        let at = now_ms();
        let caller = self.caller(pass.as_ref());
        let access = self.model.app_access(pane, caller, AppUse::Eval, at).and_then(|task| match expression.len() {
            0 => Err("name an expression to run".to_string()),
            n if n > EVAL_MOST => Err(format!("the expression is over {} KB", EVAL_MOST / 1024)),
            // Enabling, then disabling, `Runtime` would cut the user's DevTools off.
            _ if self.web.inspected(pane) => Err(INSPECTED.to_string()),
            _ if RUNNING.with_borrow(|running| running.contains(&pane)) => {
                Err("a script still runs in this page: wait for its result".to_string())
            }
            // Its script contexts heard, as the console's events are (`Pages::listen`).
            _ => Ok((task, self.web.listen(pane, crate::web::Hear::Contexts)?)),
        });
        let (task, browser) = match access {
            Ok(access) => access,
            Err(why) => {
                if let Caller::Task(task) = caller {
                    let refused = Some(why.clone());
                    let used = Action::AppUsed { task, pane, what: AppUse::Eval, refused, at };
                    self.dispatch(used, Origin::System, window, cx);
                }
                return drop(reply.send(control::error(&why)));
            }
        };
        RUNNING.with_borrow_mut(|running| running.insert(pane));
        self.page_used(pane, task, window, cx);
        // Its ghost cursor from the start, however long the script runs.
        let act = self.ghosts.next_act();
        let (what, now) = (AppUse::Eval, crate::now_ms());
        let started = Action::ActStarted {
            pane,
            act,
            task,
            what,
            right: false,
            target: None,
            typed: None,
            status: None,
            at: now,
        };
        self.dispatch(started, Origin::System, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let ran = web_eval(&this, cx, (pane, browser), (task, pass.as_ref()), expression).await;
            RUNNING.with_borrow_mut(|running| running.remove(&pane));
            let answer = this.update_in(cx, |this, window, cx| {
                // Its record, once known whether it ran: a script that never did is a refusal.
                let refused = ran.as_ref().err().cloned();
                let ended = Action::ActEnded { pane, act, ok: refused.is_none(), at: crate::now_ms() };
                this.dispatch(ended, Origin::System, window, cx);
                this.dispatch(
                    Action::AppUsed { task, pane, what: AppUse::Eval, refused, at },
                    Origin::System,
                    window,
                    cx,
                );
                // Still granted, to the same task, at the document that ran it: else its result goes nowhere.
                let captured = ran.and_then(|(origin, captured)| {
                    let still = this.still_answers(pane, (task, pass.as_ref()));
                    this.model.develops(pane, &origin).and(still.then_some(()).ok_or(GONE.to_string()))?;
                    captured
                });
                match captured {
                    Err(why) => control::error(&why),
                    Ok(mut captured) => {
                        captured["untrusted"] = true.into();
                        captured["warning"] = ottospace_core::capture::WARNING.into();
                        serde_json::json!({ "ok": true, "pane": pane, "task": task, "captured": captured }).to_string()
                    }
                }
            });
            let _ = reply.send(answer.unwrap_or_else(|_| control::error("Taloplex is closing")));
        })
        .detach();
    }

    /// `terminal_open`: a task's agent's terminal in its workspace, its pane id the reply.
    pub(crate) fn terminal_open(
        &mut self,
        caller: Caller,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let task = ottospace_core::Model::terminal_caller(caller)?;
        self.model.terminal_open_check(task)?;
        let action = Action::TerminalOpen { task };
        if let Some(why) = self.model.refusal(&action, Origin::Socket) {
            return Err(why.into());
        }
        let before = self.model.agent.terminals.clone();
        self.dispatch(action, Origin::Socket, window, cx);
        let opened = self.model.agent.terminals.keys().find(|pane| !before.contains_key(pane)).copied();
        let pane = opened.ok_or("no terminal opened: its workspace is gone")?;
        if !self.terminals.contains_key(&pane) {
            // A pane with no shell: closed, or it would count as one of the task's.
            let own = self.served.clone().flatten().map(|own| own.text);
            let why = own.unwrap_or("the shell did not start".into());
            self.dispatch(Action::Close { pane: Some(pane) }, Origin::Socket, window, cx);
            return Err(why);
        }
        let cwd = self.model.pane(pane).and_then(|pane| pane.cwd.clone());
        Ok(serde_json::json!({ "ok": true, "pane": pane, "task": task, "cwd": cwd }).to_string())
    }

    /// `terminal_type`: `text` into a terminal the task's agent opened. A newline is Return, as a key sends it.
    pub(crate) fn terminal_type(&self, pane: PaneId, text: &str, caller: Caller) -> Result<String, String> {
        let task = self.model.terminal_type_access(pane, caller)?;
        let most = agent_mode::TYPED_MOST;
        if text.chars().count() > most {
            return Err(format!("text: at most {most} characters"));
        }
        let terminal = self.terminals.get(&pane).ok_or("that terminal has ended")?;
        terminal.write(text.replace("\r\n", "\r").replace('\n', "\r").into_bytes());
        Ok(serde_json::json!({ "ok": true, "pane": pane, "task": task }).to_string())
    }

    /// `web_open`: a task's agent's page in its workspace (`Model::web_open_check`), its address as
    /// `web_go`'s (a name looked up: none on the local network). The reply names the new pane.
    pub(crate) fn serve_web_open(
        &mut self,
        url: String,
        profile: Option<String>,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let task = match self.caller(pass.as_ref()) {
            Caller::Task(task) => task,
            Caller::Unknown => return drop(reply.send(control::error("this pass is no running agent's"))),
            Caller::Anyone => return drop(reply.send(control::error(agent_mode::NO_PASS))),
        };
        // No Chromium (it failed to start): no page would load.
        if !self.web.running() {
            return drop(reply.send(control::error("no web pages: Chromium is not running")));
        }
        // One open a task at a time: its name lookup holds a worker until it answers.
        if !OPENING.with_borrow_mut(|opening| opening.insert(task)) {
            return drop(reply.send(control::error("your task's last web_open is still on its way: try again")));
        }
        // As far as the profile's reach lets (`web_profiles`).
        let checked = self.model.web_open_check(task, profile.as_deref()).and_then(|named| {
            let reach = self.web_reach(named.as_deref());
            let checked = ottospace_core::ax_web::agent_address(&url, reach).map_err(str::to_string)?;
            Ok((checked, reach, named))
        });
        let ((url, lookup), reach, named) = match checked {
            Ok(checked) => checked,
            Err(why) => {
                OPENING.with_borrow_mut(|opening| opening.remove(&task));
                return drop(reply.send(control::error(&why)));
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let reply = |answer: String| {
                OPENING.with_borrow_mut(|opening| opening.remove(&task));
                drop(reply.send(answer));
            };
            // A name is looked up first, as for `web_go`: one rebinding to `10.x` is refused.
            let found = match lookup {
                Some(host) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            use std::net::ToSocketAddrs;
                            (host.as_str(), 0).to_socket_addrs().map(|found| found.map(|a| a.ip()).collect::<Vec<_>>())
                        })
                        .await
                        .unwrap_or_default(),
                ),
                None => None,
            };
            if let Some(Err(why)) = found.as_ref().map(|found| ottospace_core::ax_web::agent_resolved(found, reach)) {
                return reply(control::error(why));
            }
            let answer = this.update_in(cx, |this, window, cx| {
                // The pass may have ended during the lookup.
                if this.caller(pass.as_ref()) != Caller::Task(task) {
                    return control::error("your task's agent ended meanwhile: nothing opened");
                }
                // The profile's reach (or `web_go_loopback`) may have changed during the lookup: the
                // address and its answers again, at the reach that holds now.
                let now = this.web_reach(named.as_deref());
                let again = ottospace_core::ax_web::agent_address(&url, now).map(drop).and_then(|()| {
                    found.as_ref().map_or(Ok(()), |found| ottospace_core::ax_web::agent_resolved(found, now))
                });
                if let Err(why) = again {
                    return control::error(why);
                }
                let before: Vec<PaneId> = this.model.agent.opened.keys().copied().collect();
                let action = Action::WebOpen { task, url, profile };
                this.dispatch(action, Origin::Socket, window, cx);
                let opened = this.model.agent.opened.iter().find(|(pane, by)| **by == task && !before.contains(pane));
                match opened.map(|(pane, _)| *pane) {
                    Some(pane) => {
                        let at = now_ms();
                        let used = Action::AppUsed { task, pane, what: AppUse::Open, refused: None, at };
                        this.dispatch(used, Origin::System, window, cx);
                        // Its page opens at the next frame: live as it loads.
                        this.dispatch(Action::PageUsed { task, pane, at }, Origin::System, window, cx);
                        serde_json::json!({ "ok": true, "pane": pane, "task": task }).to_string()
                    }
                    None => control::error("no page opened: its workspace is gone, or a rule changed"),
                }
            });
            reply(answer.unwrap_or_else(|_| control::error("Taloplex is closing")));
        })
        .detach();
    }

    /// After every step: an act in flight goes no further once the user is in its pane, their
    /// sneak labels it, its grant is below Act or its window changed.
    pub(crate) fn gate_app_acts(&self) {
        for (pane, acting) in &self.looks.acting {
            let host = self.hosted.get(pane).map(|hosted| (hosted.pid, hosted.window_id));
            let sneak = self.model.sneak.as_ref().and_then(|sneak| sneak.app).is_some_and(|app| app.pane == *pane);
            let open = self.model.agent.level(*pane) >= Level::Act
                && self.model.live != Some(*pane)
                && !sneak
                && host == Some(acting.host);
            if !open {
                acting.gate.store(false, Ordering::SeqCst);
            }
        }
        for (id, (gate, unseen)) in &self.looks.window_acting {
            if self.model.window_act_stops(*id, *unseen) {
                gate.store(false, Ordering::SeqCst);
            }
        }
    }

    /// `web_wait`: the page's tree read again until the pick finds a node (`gone`: none), each read
    /// as `app_read`'s, checked again; then `app_read`'s reply of that node. Or its requests looked
    /// at until quiet (`Until::Quiet`).
    pub(crate) fn serve_web_wait(
        &mut self,
        pane: PaneId,
        until: Until,
        timeout_ms: Option<u64>,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let at = now_ms();
        let caller = self.caller(pass.as_ref());
        // One wait a pane: each reads the whole page every second.
        let access = self.model.app_access(pane, caller, AppUse::Wait, at).and_then(|task| {
            let waits = WAITING.with_borrow(|waiting| waiting.contains(&pane));
            (!waits).then_some(task).ok_or_else(|| ALREADY_WAITED.to_string())
        });
        if let Caller::Task(task) = caller {
            let refused = access.as_ref().err().cloned();
            self.dispatch(Action::AppUsed { task, pane, what: AppUse::Wait, refused, at }, Origin::System, window, cx);
        }
        let task = match access {
            Ok(task) => task,
            Err(why) => return drop(reply.send(control::error(&why))),
        };
        self.page_used(pane, task, window, cx);
        let (pick, gone) = match until {
            Until::Node { pick, gone } => (pick, gone),
            // On the page's requests, `web_network`'s: at See and act.
            Until::Quiet { .. }
                if !self.model.agent.panes.get(&pane).is_some_and(|grant| grant.level >= Level::Act) =>
            {
                return drop(reply.send(control::error("`quiet` waits on the page's requests: at See and act only")));
            }
            Until::Quiet { quiet_ms, requests } => {
                return self.wait_quiet(pane, (task, pass), (quiet_ms, requests), timeout_ms, reply, window, cx);
            }
        };
        if pick.is_none() {
            return drop(reply.send(control::error("name a root or a query to wait for")));
        }
        if let Err(why) = pick.check() {
            return drop(reply.send(control::error(&why)));
        }
        WAITING.with_borrow_mut(|waiting| waiting.insert(pane));
        let limit = std::time::Duration::from_millis(timeout_ms.unwrap_or(10_000).min(WAIT_MOST_MS));
        let limits = Limits::default();
        let area = self.cells.get(&pane).map(|cell| rect(cell.get())).unwrap_or_default();
        let area = Frame::new(area[0].into(), area[1].into(), area[2].into(), area[3].into());
        cx.spawn_in(window, async move |this, cx| {
            let started = std::time::Instant::now();
            let until = started + limit;
            let answer = loop {
                // Asked again before each read and after it: the level, the flag, the agent.
                let seeing = |this: &mut Workspace| {
                    this.still_answers(pane, (task, pass.as_ref()))
                        && this.model.features.on(ottospace_core::features::Feature::WebDevtools)
                };
                if !this.update(cx, |this, _| seeing(this)).unwrap_or(false) {
                    break control::error("agent mode went off on this pane while it was waited on");
                }
                let read = web_read(&this, cx, pane, (task, pass.as_ref()), limits, Some(until)).await;
                let (tree, url) = match read {
                    _ if !this.update(cx, |this, _| seeing(this)).unwrap_or(false) => {
                        break control::error("agent mode went off on this pane while it was waited on");
                    }
                    Err(why) => break control::error(&why),
                    Ok(read) => read,
                };
                let millis = started.elapsed().as_secs_f64() * 1000.;
                // A tree cut short may hold the node past its cut: a miss there proves nothing.
                let cut = tree.truncated.nodes || tree.truncated.depth;
                let seen = Tree { root: agent_mode::seen(tree.root), ..tree };
                match (ottospace_core::ax::pick(seen, &pick, limits), gone) {
                    (Ok(node), false) => break read_answer(pane, Some(task), (area, millis, node), url, None),
                    (Err(_), true) if !cut => {
                        break serde_json::json!({ "ok": true, "pane": pane, "task": task, "gone": true }).to_string();
                    }
                    _ => {}
                }
                if std::time::Instant::now() + WAIT_EVERY >= until {
                    let what = if gone { "still shows" } else { "has not shown" };
                    let why = if cut { " (the page is larger than a read: its tree was cut)" } else { "" };
                    break control::error(&format!("the node {what} after {} ms{why}", limit.as_millis()));
                }
                keep_ghost(&this, cx, pane, task);
                cx.background_executor().timer(WAIT_EVERY).await;
            };
            WAITING.with_borrow_mut(|waiting| waiting.remove(&pane));
            let _ = reply.send(answer);
        })
        .detach();
    }

    /// `web_wait`'s `quiet`, at See and act: the page's requests looked at every 100 ms until none counted has been
    /// in flight for `quiet_ms` (`ax_web::Quiet`); past the timeout, an error counting those in flight.
    fn wait_quiet(
        &mut self,
        pane: PaneId,
        (task, pass): (TaskId, Option<Pass>),
        (quiet_ms, requests): (Option<u64>, Option<String>),
        timeout_ms: Option<u64>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        WAITING.with_borrow_mut(|waiting| waiting.insert(pane));
        let limit = timeout_ms.unwrap_or(10_000).min(WAIT_MOST_MS);
        let quiet_ms = quiet_ms.unwrap_or(500).min(limit);
        cx.spawn_in(window, async move |this, cx| {
            let started = std::time::Instant::now();
            let mut quiet = ottospace_core::ax_web::Quiet::default();
            let answer = loop {
                let looked = this.update(cx, |this, _| {
                    let granted = this.model.agent.panes.get(&pane).is_some_and(|grant| grant.level >= Level::Act);
                    let seeing = granted
                        && this.still_answers(pane, (task, pass.as_ref()))
                        && this.model.features.on(ottospace_core::features::Feature::WebDevtools);
                    seeing.then(|| this.crashed(pane).map_or_else(|| Ok(this.web.requests(pane)), Err))
                });
                let looked = match looked.ok().flatten() {
                    Some(Err(why)) => break control::error(&why),
                    Some(Ok(net)) => Some(net),
                    None => None,
                };
                let net = match looked {
                    None => break control::error("agent mode is no longer See and act on this pane"),
                    Some(None) => break control::error("no page open in this pane: it opens once on show"),
                    Some(Some(net)) => net,
                };
                let now = started.elapsed().as_millis() as u64;
                let pending = match quiet.look(&net, requests.as_deref(), now, quiet_ms) {
                    Ok(()) => {
                        let reply = serde_json::json!({ "ok": true, "pane": pane, "task": task, "quiet": true, "waited_ms": now });
                        break reply.to_string();
                    }
                    Err(pending) => pending,
                };
                // How many, never which: their addresses are the page's (`web_network` lists them).
                if now >= limit {
                    let still = match pending.len() {
                        0 => String::new(),
                        n => format!(": {n} still in flight (`web_network` lists them; `requests` waits on some alone)"),
                    };
                    break control::error(&format!("the page's network was not quiet after {limit} ms{still}"));
                }
                // The last look at the limit itself.
                let next = (limit - now).min(100);
                keep_ghost(&this, cx, pane, task);
                cx.background_executor().timer(std::time::Duration::from_millis(next)).await;
            };
            WAITING.with_borrow_mut(|waiting| waiting.remove(&pane));
            let _ = reply.send(answer);
        })
        .detach();
    }

    /// As `may_look`, and the asker's pass still `task`'s: an agent stopped while it waits gets nothing.
    fn still_answers(&self, pane: PaneId, (task, pass): (TaskId, Option<&Pass>)) -> bool {
        self.may_look(&LookOf::Pane(pane), task) && self.caller(pass) == Caller::Task(task)
    }

    fn serve_read(
        &mut self,
        pane: PaneId,
        (task, pass): (TaskId, Option<Pass>),
        (limits, pick): ((Option<usize>, Option<usize>), Pick),
        at: u64,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.ax_source(Some(pane)) else {
            return drop(reply.send(control::error("no window in this pane yet")));
        };
        let Some(host) = self.hosted.get(&pane).map(|hosted| (hosted.pid, hosted.window_id)) else {
            return drop(reply.send(control::error("no window in this pane yet")));
        };
        let (pick, (depth, nodes)) = picked(pick, limits);
        let read = cx.background_executor().spawn(async move { crate::ax_debug::read_hosted(source, depth, nodes) });
        cx.spawn_in(window, async move |this, cx| {
            let mut read = read.await;
            let seeing = this
                .update(cx, |this, _| {
                    let seeing = this.still_answers(pane, (task, pass.as_ref()));
                    // Each control the task may act on gets a `ref`, new for this read, kept as this
                    // task's last read of this window.
                    if let (true, Ok((window, _, tree))) = (seeing, read.as_mut()) {
                        let refs = agent_mode::app_refs(&mut tree.root, *window, this.looks.next_ref);
                        this.looks.next_ref += refs.len() as u64;
                        this.looks.refs.insert((pane, task), (host, refs));
                    }
                    seeing
                })
                .unwrap_or(false);
            let answer = match read {
                _ if !seeing => Err("agent mode went off on this pane while it was read".to_string()),
                Err(why) => Err(why),
                Ok(read) => {
                    let head = serde_json::json!({ "ok": true, "pane": pane });
                    answered(head, Some(task), read, (None, None), pick)
                }
            };
            let served = answer.is_ok();
            let _ = reply.send(answer.unwrap_or_else(|why| control::error(&why)));
            if served {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.picture_use((pane, host.1), (task, at), false, window, cx);
                });
            }
        })
        .detach();
    }

    /// The pane's last frame as a PNG, at most 1600 px on its long side, written 0600 in the
    /// look folder of this pane and task. The reply gives its path.
    fn serve_look(
        &mut self,
        pane: PaneId,
        (task, pass): (TaskId, Option<Pass>),
        at: u64,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // Live: the stream is stopped, and the frame held is from before.
        if self.hosted.get(&pane).is_some_and(|hosted| hosted.paused.is_some()) {
            return drop(reply.send(control::error("the pane is live: no picture until it is parked")));
        }
        let Some(frame) = self.hosted.get(&pane).and_then(|hosted| hosted.frame()) else {
            return drop(reply.send(control::error("no picture of this pane yet")));
        };
        let frame = crate::Frame(frame);
        let make = move || crate::collect::frame_png(&frame, Some(LOOK_MOST)).ok_or("the picture could not be made");
        self.keep_look(pane, (task, pass), Some(at), make, reply, window, cx);
    }

    /// `pane_snapshot`: a picture of a pane in the asking task's workspace. A terminal's rows drawn as it
    /// draws them, every live pass hidden, on show or not; an app or web pane is `app_look`.
    pub(crate) fn serve_pane_snapshot(
        &mut self,
        pane: Option<PaneId>,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = pane.or(self.model.focused) else {
            return drop(reply.send(control::error("no pane to snapshot")));
        };
        // Its own workspace's panes only, also an app's or a page's (`app_look` lets any task look).
        let caller = self.caller(pass.as_ref());
        let task = self.model.pane_reads(pane, caller).and_then(|()| match caller {
            Caller::Task(task) => Ok(task),
            _ => Err("pane_snapshot is for a task's agent: its pass says whose panes it may picture".to_string()),
        });
        let task = match task {
            Ok(task) => task,
            Err(why) => return drop(reply.send(control::error(&why))),
        };
        let Some(terminal) = self.terminals.get(&pane) else {
            return self.serve_app(pane, AppUse::Look, pass, (None, None), Pick::default(), reply, None, window, cx);
        };
        // From the grid, not the window: nothing drawn over the pane is in it.
        let screen = terminal.screen_hiding();
        let (size, cell, scale) = self.grid_sizes(terminal.grid_size(), LOOK_MOST as f64, window);
        let make = move || screen.picture(size, cell, scale).ok_or("the picture could not be made");
        self.keep_look(pane, (task, pass), None, make, reply, window, cx);
    }

    /// A terminal's picture's sizes: its grid and a cell in points, and pixels a point, its longer
    /// side `most` pixels at most.
    pub(crate) fn grid_sizes(
        &self,
        (cols, rows): (usize, usize),
        most: f64,
        window: &Window,
    ) -> ([f64; 2], [f64; 2], f64) {
        let cell = [f64::from(f32::from(self.cell.width)), f64::from(f32::from(self.cell.height))];
        let size = [cols as f64 * cell[0], rows as f64 * cell[1]];
        (size, cell, f64::from(window.scale_factor()).min(most / size[0].max(size[1]).max(1.)))
    }

    /// What a look folder is of may still be pictured for `task`: a terminal of its workspace, else at See or more.
    fn may_look(&self, of: &LookOf, task: TaskId) -> bool {
        let pane = match of {
            LookOf::Pane(pane) => *pane,
            LookOf::Window { app, .. } => return self.model.window_picture_stays(app),
        };
        match self.terminals.contains_key(&pane) {
            true => self.model.pane_reads(pane, Caller::Task(task)).is_ok(),
            false => self.still_sees(pane),
        }
    }

    /// A web pane's page: its accessibility tree, as Chromium's DevTools give it, made into an app's
    /// (`ax_web::tree`), within the same limits.
    fn serve_web_read(
        &mut self,
        pane: PaneId,
        (task, pass): (TaskId, Option<Pass>),
        (limits, pick): ((Option<usize>, Option<usize>), Pick),
        at: u64,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (pick, (depth, nodes)) = picked(pick, limits);
        let defaults = ottospace_core::ax::Limits::default();
        let limits = ottospace_core::ax::Limits {
            depth: depth.map_or(defaults.depth, |d| d.min(defaults.depth)),
            nodes: nodes.map_or(defaults.nodes, |n| n.min(defaults.nodes)),
            ..defaults
        };
        // The page's place in ottospace's window, as an app read gives its window's.
        let area = self.cells.get(&pane).map(|cell| rect(cell.get())).unwrap_or_default();
        let area = Frame::new(area[0].into(), area[1].into(), area[2].into(), area[3].into());
        cx.spawn_in(window, async move |this, cx| {
            let started = std::time::Instant::now();
            let read = web_read(&this, cx, pane, (task, pass.as_ref()), limits, None).await;
            let millis = started.elapsed().as_secs_f64() * 1000.;
            let seeing = this.update(cx, |this, _| this.still_answers(pane, (task, pass.as_ref()))).unwrap_or(false);
            let answer = match read {
                _ if !seeing => Err("agent mode went off on this pane while it was read".to_string()),
                Err(why) => Err(why),
                Ok((tree, url)) => {
                    let head = serde_json::json!({ "ok": true, "pane": pane });
                    answered(head, Some(task), (area, millis, tree), url, pick)
                }
            };
            let served = answer.is_ok();
            let _ = reply.send(answer.unwrap_or_else(|why| control::error(&why)));
            if served {
                picture_page(&this, cx, (task, pane, at), false).await;
            }
        })
        .detach();
    }

    /// What a task's tool says of pane `pane`'s page once its renderer ended: why, and the way on.
    fn crashed(&self, pane: PaneId) -> Option<String> {
        let stop = self.web.stopped(pane)?;
        Some(format!("{CRASHED} ({}): web_go loads it again", stop.detail()))
    }

    /// Why no task's tool reads or acts on pane `pane`'s page: a local file still shows, whatever its address says.
    fn on_file(&self, pane: PaneId) -> Option<String> {
        self.web.on_file(pane).then(|| format!("pane {pane} still shows a local file: no task reads or acts on it"))
    }

    /// Each pane of `workspace`'s reply whose page crashed says why (`crashed`).
    pub(crate) fn mark_crashed(&self, view: &mut serde_json::Value) {
        let mark = |pane: &mut serde_json::Value| {
            if let Some(stop) = pane["id"].as_u64().and_then(|id| self.web.stopped(id.try_into().ok()?)) {
                pane["crashed"] = stop.detail().into();
            }
        };
        let panes = |list: &mut serde_json::Value| list.as_array_mut().into_iter().flatten().for_each(mark);
        view["tabs"].as_array_mut().into_iter().flatten().for_each(|tab| panes(&mut tab["panes"]));
        panes(&mut view["elsewhere"]);
    }

    /// A web pane's page as Chromium paints it (DevTools' screenshot), at most 1600 px on its long side.
    fn serve_web_look(
        &mut self,
        pane: PaneId,
        (task, pass): (TaskId, Option<Pass>),
        at: u64,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(why) = self.crashed(pane).or_else(|| self.on_file(pane)) {
            return drop(reply.send(control::error(&why)));
        }
        let Some(make) = self.page_shot(pane) else {
            return drop(reply.send(control::error("no page open in this pane: it opens once on show")));
        };
        self.keep_look(pane, (task, pass), Some(at), make, reply, window, cx);
    }

    /// Pane `pane`'s page asked for its picture; what waits for it, off this thread. None: no page open
    /// there, or a local file still shows.
    fn page_shot(&mut self, pane: PaneId) -> Option<impl FnOnce() -> Result<Vec<u8>, &'static str> + Send + use<>> {
        if self.web.on_file(pane) {
            return None;
        }
        let params = serde_json::json!({ "format": "png" });
        let answer = self.web.devtools(pane, "Page.captureScreenshot", params)?;
        Some(move || {
            #[derive(serde::Deserialize)]
            struct Shot {
                data: String,
            }
            use base64::Engine;
            let json = answer.recv_timeout(WEB_WAIT).ok().and_then(Result::ok).ok_or("the page did not answer")?;
            let shot: Shot = serde_json::from_slice(&json).map_err(|_| "the picture could not be read")?;
            let png = base64::engine::general_purpose::STANDARD
                .decode(shot.data)
                .map_err(|_| "the picture could not be read")?;
            let picture = image::load_from_memory(&png).map_err(|_| "the picture could not be read")?;
            let (w, h) = (picture.width() as usize, picture.height() as usize);
            if w.max(h) <= LOOK_MOST {
                return Ok(png);
            }
            let scale = LOOK_MOST as f64 / w.max(h) as f64;
            let (w, h) = ((w as f64 * scale) as u32, (h as f64 * scale) as u32);
            let small = picture.resize(w.max(1), h.max(1), image::imageops::FilterType::Triangle);
            let mut out = std::io::Cursor::new(Vec::new());
            small.write_to(&mut out, image::ImageFormat::Png).map_err(|_| "the picture could not be made")?;
            Ok(out.into_inner())
        })
    }

    /// A look's picture, made by `make` off the UI thread, written 0600 in the look folder of this
    /// pane and task. The reply gives its path. `at`: the look recorded then (`AppUsed`) shows a
    /// copy in the task's conversation, for the user; none, no row is there to show it.
    #[allow(clippy::too_many_arguments)]
    fn keep_look(
        &mut self,
        pane: PaneId,
        (task, pass): (TaskId, Option<Pass>),
        at: Option<u64>,
        make: impl FnOnce() -> Result<Vec<u8>, &'static str> + Send + 'static,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some((dir, count)) = self.look_dir(LookOf::Pane(pane), task) else {
            return drop(reply.send(control::error("no folder to keep the picture in")));
        };
        let name = format!("look-{count}.png");
        let folder = dir.clone();
        let work = cx.background_executor().spawn(async move {
            let png = make()?;
            crate::config::write_private(&dir, &name, &png).map_err(|_| "the picture could not be kept")?;
            Ok::<_, &str>((dir.join(name), png))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (written, png) = match work.await {
                Ok((path, png)) => (Ok(path), png),
                Err(why) => (Err(why), Vec::new()),
            };
            // The folder still this pane's for `task`: one swept while it was written (an Off and
            // See again) is no longer tracked, so it goes, picture and all.
            let seeing = this
                .update(cx, |this, _| {
                    this.look_tracked((LookOf::Pane(pane), task), &folder) && this.still_answers(pane, (task, pass.as_ref()))
                })
                .unwrap_or(false);
            let at = at.filter(|_| seeing && written.is_ok());
            let answer = match written {
                Ok(path) if seeing => {
                    let path = path.to_string_lossy().into_owned();
                    let captured = serde_json::json!({ "untrusted": true, "warning": ottospace_core::capture::WARNING, "path": path });
                    serde_json::json!({ "ok": true, "pane": pane, "task": task, "captured": captured }).to_string()
                }
                Ok(path) => {
                    let _ = std::fs::remove_file(path);
                    control::error("the pane left your reach while it was pictured (agent mode off, or moved)")
                }
                // Its page may have crashed as it was asked.
                Err(why) => control::error(crashed(&this, cx, pane).as_deref().unwrap_or(why)),
            };
            let _ = reply.send(answer);
            // After the reply: the agent does not wait for the user's copy.
            let Some(at) = at else { return };
            let hosted = this.read_with(cx, |this, _| this.hosted.get(&pane).map(|hosted| hosted.window_id));
            let of = hosted.ok().flatten().map_or(ReadOf::Pane(pane), ReadOf::Window);
            show_look(&this, cx, (task, pane, at), (of, true), png).await;
        })
        .detach();
    }

    /// `window_look`: a picture of desktop window `id` alone, on `window_read`'s terms, as it starts and as it
    /// ends. Taken off this thread; nothing moves or takes the keyboard.
    pub(crate) fn serve_window_look(
        &mut self,
        id: u32,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (at, caller) = (now_ms(), self.caller(pass.as_ref()));
        let of = (id, AppUse::Look);
        let seen = self.seen(id, false, Some(window));
        let listed = self.model.desktop().windows().iter().find(|w| w.id == id);
        let name = listed.map(|w| w.name.clone());
        let listed = listed.map(|w| (w.pid, w.app.clone()));
        let may = self.model.window_turn(caller, of, seen.as_ref(), at).and_then(|task| {
            let (Some(seen), Some((pid, app))) = (seen, listed) else { return Err(desktop::NO_WINDOW.into()) };
            let (dir, count) = self
                .look_dir(LookOf::Window { id, app: app.clone() }, task)
                .ok_or("no folder to keep the picture in")?;
            Ok((task, seen.frame, pid, app, dir, count))
        });
        let (task, frame, pid, app, dir, count) = match may {
            Ok(may) => may,
            Err(why) => {
                if let Caller::Task(task) = caller {
                    self.window_used(task, of, UseStep::Refused(why.clone()), window, cx);
                }
                return drop(reply.send(control::error(&why)));
            }
        };
        self.window_used(task, of, UseStep::Started, window, cx);
        // A test run pictures no app of the user's, only its canary: a made-up window's is blank.
        let real = crate::desktop::movable(self.host_only).is_some_and(|only| only.is_none_or(|only| only == pid));
        let (folder, path) = (dir.clone(), dir.join(format!("look-{count}.png")));
        let work = cx.background_executor().spawn(async move { window_png(id, frame, real) });
        cx.spawn_in(window, async move |this, cx| {
            let may = |this: &Self, window: &Window| {
                this.model.window_may(this.caller(pass.as_ref()), id, this.seen(id, false, Some(window)).as_ref())
            };
            let mut made = work.await;
            // In the agent's folder only once the window is still in view: it may guess the file's name.
            if made.is_ok() && this.update_in(cx, |this, window, _| may(this, window).is_ok()).unwrap_or(false) {
                let keep = cx.background_executor().spawn(async move {
                    let png = made?;
                    let kept = crate::config::write_private(&dir, &format!("look-{count}.png"), &png);
                    kept.map(|_| png).map_err(|_| "the picture could not be kept".to_string())
                });
                made = keep.await;
            }
            let shown = this.update_in(cx, |this, window, cx| {
                let tracked = this.look_tracked((LookOf::Window { id, app }, task), &folder);
                let off = "agents' reach of that app changed while it was pictured: ask again";
                let answer = may(this, window).and_then(|_| tracked.then_some(()).ok_or(off.into())).and(made);
                if answer.is_err() {
                    let _ = std::fs::remove_file(&path);
                }
                let step = answer.as_ref().err().map_or(UseStep::Served, |why| UseStep::Refused(why.clone()));
                let at = this.window_used(task, of, step, window, cx);
                if let Ok(png) = &answer {
                    let behind = this.window_behind(id, None, window);
                    this.audit(task, (id, AppUse::Look, at, behind), name, None, Some(Ok(png.clone())), cx);
                }
                let text = match &answer {
                    Ok(_) => {
                        let warning = ottospace_core::capture::WARNING;
                        let captured = serde_json::json!({ "untrusted": true, "warning": warning, "path": path });
                        serde_json::json!({ "ok": true, "pane": null, "id": id, "task": task, "captured": captured })
                            .to_string()
                    }
                    Err(why) => control::error(why),
                };
                let _ = reply.send(text);
                answer.ok().map(|png| (at, png))
            });
            if let Ok(Some((at, png))) = shown {
                show_look(&this, cx, (task, agent_mode::NO_PANE, at), (ReadOf::Window(id), true), png).await;
            }
        })
        .detach();
    }

    /// What a read or an act (`acted`: once its app has had a moment to answer it) of a task left in window `id` of
    /// app pane `pane`, pictured for the user alone, on its row (`task`, `at`) in the conversation. The agent waits
    /// for none of it, and is told of none. A desktop window's comes from the user's audit (`show_use`).
    fn picture_use(
        &self,
        (pane, id): (PaneId, u32),
        (task, at): (TaskId, u64),
        acted: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.pictures_for(task) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            if acted {
                cx.background_executor().timer(crate::audit::SETTLES).await;
            }
            let frame = this.read_with(cx, |this, _| this.use_frame(pane, id)).ok().flatten();
            let Some(frame) = frame else { return };
            let make = async move { crate::collect::frame_png(&frame, Some(LOOK_MOST)) };
            let Some(png) = cx.background_executor().spawn(make).await else { return };
            // Its app turned off, or the user in it, while it was pictured: none.
            if this.read_with(cx, |this, _| this.use_frame(pane, id).is_some()).unwrap_or(false) {
                show_use(&this, cx, (task, pane, at), ReadOf::Window(id), png).await;
            }
        })
        .detach();
    }

    /// Whether `task`'s uses are pictured: it has a conversation to show them, and pictures are kept.
    fn pictures_for(&self, task: TaskId) -> bool {
        let chat = self.model.chat(&ottospace_core::talk::Subject::Task(task));
        chat.is_some() && crate::config::live().capture.keep_images
    }

    /// Whether a picture of a use of `of`, in `pane` or none, may still be shown: its app at See or more.
    fn use_stays(&self, pane: PaneId, of: ReadOf) -> bool {
        match of {
            ReadOf::Window(id) if pane == agent_mode::NO_PANE => {
                let window = self.model.desktop().windows().iter().find(|w| w.id == id);
                window.is_some_and(|w| self.model.window_picture_stays(&w.app))
            }
            _ => self.still_sees(pane),
        }
    }

    /// Whether the picture hashed `hash` is the last of `of` in `task`'s conversation, and still there.
    fn shows(&self, of: ReadOf, task: TaskId, hash: u64) -> bool {
        let last = self.looks.pictured.get(&(of, task));
        last.is_some_and(|(last, image)| *last == hash && self.model.holds_image(image))
    }

    /// What window `id` of app pane `pane` shows now; none while it may not be pictured.
    fn use_frame(&self, pane: PaneId, id: u32) -> Option<crate::Frame> {
        // Still the window used, and parked: a live one is the user's, and the frame held is from before.
        let hosted = self.hosted.get(&pane).filter(|hosted| hosted.window_id == id && hosted.paused.is_none())?;
        // The stream says nothing while its window is not drawn (another Space): the frame held may be old.
        let quiet = now_ms().saturating_sub(hosted.latest.seen.load(Ordering::Relaxed)) > crate::collect::STALE_MS;
        let old = quiet || hosted.latest.old.load(Ordering::Relaxed);
        if old || self.model.live == Some(pane) || !self.still_sees(pane) {
            return None;
        }
        Some(crate::Frame(hosted.frame()?))
    }

    /// Whether look folder `folder` is still `key`'s: then at most `LOOKS_KEPT` stay in it (one finished late
    /// goes too), else it goes, pictures and all.
    fn look_tracked(&self, key: (LookOf, TaskId), folder: &std::path::Path) -> bool {
        let latest = self.looks.folders.get(&key).filter(|(at, _)| at == folder).map(|(_, n)| *n);
        match latest {
            None => drop(std::fs::remove_dir_all(folder)),
            Some(latest) => evict_looks(folder, latest),
        }
        latest.is_some()
    }

    /// The folder of looks at `of` for `task`, under the materials folder: one a pane and
    /// task (every task may look at a pane), a word nobody can guess in its name; and the next
    /// picture's number in it. The first picture written makes it, 0700.
    fn look_dir(&mut self, of: LookOf, task: TaskId) -> Option<(PathBuf, u32)> {
        let key = (of, task);
        if let Some((dir, count)) = self.looks.folders.get_mut(&key) {
            *count += 1;
            return Some((dir.clone(), *count));
        }
        let word = crate::collect::new_word()?;
        let dir = crate::config::materials_dir()?.join(format!("agent-{}-{task}-{word}", std::process::id()));
        self.looks.folders.insert(key, (dir.clone(), 1));
        Some((dir, 1))
    }

    /// Each tick: where the open menu's robot is; a look folder whose pane is no longer seen goes,
    /// pictures and all.
    pub(crate) fn sync_agent_looks(&mut self) {
        let robot = self.model.agent.menu.and_then(|menu| self.controls.bounds(&robot_control(menu.pane)));
        if let Some(robot) = robot {
            self.looks.robot = Some(rect(robot));
        }
        let acts = |pane: &PaneId| self.model.agent.panes.get(pane).is_some_and(|grant| grant.level >= Level::Act);
        self.looks.refs.retain(|(pane, _), _| acts(pane));
        let desktop = self.model.desktop().windows();
        let acts = |id: u32| desktop.iter().any(|w| w.id == id && self.model.desktop_level(&w.app) >= Level::Act);
        self.looks.window_refs.retain(|(id, _), _| acts(*id));
        self.gate_app_acts();
        let gone: Vec<(LookOf, TaskId)> =
            self.looks.folders.keys().filter(|(of, task)| !self.may_look(of, *task)).cloned().collect();
        for key in gone {
            if let Some((dir, _)) = self.looks.folders.remove(&key) {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

/// A picture of desktop window `id` alone, at `frame`'s shape, as a PNG. Not `real` (a test run's made-up window): blank.
pub(crate) fn window_png(id: u32, frame: Frame, real: bool) -> Result<Vec<u8>, String> {
    let scale = (LOOK_MOST as f64 / frame.w.max(frame.h)).min(2.);
    let [w, h] = [frame.w, frame.h].map(|side| ((side * scale) as usize).max(1));
    let rgba = match real {
        true => ottospace_mac::capture::window_rgba(id, w, h)
            .map_err(|why| format!("no picture of that window (Screen Recording?): {why}"))?,
        false => vec![255; w * h * 4],
    };
    ottospace_mac::image::png_from_rgba(w, h, &rgba).ok_or("the picture could not be made".to_string())
}

fn hashed(png: &[u8]) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    BuildHasherDefault::<DefaultHasher>::default().hash_one(png)
}

/// As `show_look`, a picture of what a use of `of` left there: none if it is the same as the last one shown.
pub(crate) async fn show_use(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncWindowContext,
    row: (TaskId, PaneId, u64),
    of: ReadOf,
    png: Vec<u8>,
) {
    let (hash, png) = cx.background_executor().spawn(async move { (hashed(&png), png) }).await;
    let new = this.read_with(cx, |this, _| this.pictures_for(row.0) && !this.shows(of, row.0, hash));
    if new.unwrap_or(false) {
        show_look(this, cx, row, (of, false), png).await;
    }
}

/// The user's copy of a picture of `task`'s use of `pane` at `at`: on that use's row in its conversation. `of`:
/// the window or page it is of, whose next picture may be the same (`Workspace::shows`). `asked`: a
/// look, always shown; any other use's only if it may still be, and is new.
async fn show_look(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncWindowContext,
    (task, pane, at): (TaskId, PaneId, u64),
    (of, asked): (ReadOf, bool),
    png: Vec<u8>,
) {
    // A task in Terminal view has no conversation to show it: no copy.
    let subject = ottospace_core::talk::Subject::Task(task);
    if !this.read_with(cx, |this, _| this.model.chat(&subject).is_some()).unwrap_or(false) {
        return;
    }
    let kept = async move { crate::conversation::keep_image(&png).map(|image| (hashed(&png), image)) };
    let Some((hash, image)) = cx.background_executor().spawn(kept).await else { return };
    let (id, kind) = (image.id().to_string(), image.kind().to_string());
    let _ = this.update_in(cx, |this, window, cx| {
        // Pictures turned off, the app too, or the same shown by another use, while the file was written: none.
        if !asked && (!this.use_stays(pane, of) || !this.pictures_for(task) || this.shows(of, task, hash)) {
            return;
        }
        this.dispatch(Action::AppPictured { task, pane, at, id, kind }, Origin::System, window, cx);
        if this.model.holds_image(&image) {
            this.looks.pictured.insert((of, task), (hash, image.clone()));
        }
    });
    // Not taken (refused, its row gone, the window closed): its file goes.
    let _ = this.update(cx, |this, cx| this.drop_images(&[image], cx));
}

/// `Workspace::picture_use` of a web pane's page: what a task's read, click, typing or key left there.
async fn picture_page(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncWindowContext,
    (task, pane, at): (TaskId, PaneId, u64),
    acted: bool,
) {
    if !this.read_with(cx, |this, _| this.pictures_for(task)).unwrap_or(false) {
        return;
    }
    if acted {
        cx.background_executor().timer(crate::audit::SETTLES).await;
    }
    let make = this.update(cx, |this, _| {
        let may = this.still_sees(pane) && this.pictures_for(task);
        may.then(|| this.page_shot(pane)).flatten()
    });
    let Some(make) = make.ok().flatten() else { return };
    let Ok(png) = cx.background_executor().spawn(async move { make() }).await else { return };
    // Turned off, or gone to a local file, while it was pictured: none.
    if this.read_with(cx, |this, _| this.still_sees(pane) && !this.web.on_file(pane)).unwrap_or(false) {
        show_use(this, cx, (task, pane, at), ReadOf::Pane(pane), png).await;
    }
}

/// Removes the pictures in `folder` numbered `LOOKS_KEPT` or more before `latest`.
fn evict_looks(folder: &std::path::Path, latest: u32) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for path in entries.flatten().map(|entry| entry.path()) {
        let n =
            path.file_name().and_then(|n| n.to_str()?.strip_prefix("look-")?.strip_suffix(".png")?.parse::<u32>().ok());
        if n.is_some_and(|n| n + LOOKS_KEPT <= latest) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A task's script run once in its page: the origin of the document it ran in, and its result (or
/// why it has none, though it may have run). Err: it never ran.
async fn web_eval(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    (pane, browser): (PaneId, i32),
    (task, pass): (TaskId, Option<&Pass>),
    expression: String,
) -> Result<(String, Result<serde_json::Value, String>), String> {
    use ottospace_core::ax_web::{EVAL_MOST, eval_failed, eval_over, evaled};
    let who = (task, pass, Level::Act);
    let closing = |_| "Taloplex is closing".to_string();
    // `Runtime.enable` names each live context before it answers; off again at once, and
    // what was heard always taken, so the next read of this page is not refused.
    let enabled = ask(this, cx, pane, who, "Runtime.enable", serde_json::json!({})).await;
    let heard = this.update(cx, |this, _| {
        let heard = this.web.heard(browser);
        if !this.web.inspected(pane) {
            drop(this.web.devtools(pane, "Runtime.disable", serde_json::json!({})));
        }
        heard
    });
    enabled?;
    let tree = ask(this, cx, pane, who, "Page.getFrameTree", serde_json::json!({})).await?;
    let main = tree["frameTree"]["frame"]["id"].as_str().unwrap_or_default();
    let heard = heard.map_err(closing)?;
    // The main frame's own world, the newest.
    let context = heard.iter().rev().map(|(_, event)| &event["context"]).find(|context| {
        context["auxData"]["isDefault"] == true && context["auxData"]["frameId"].as_str() == Some(main)
    });
    let named = context.and_then(|context| Some((context["uniqueId"].as_str()?, context["origin"].as_str()?)));
    let Some((unique, origin)) = named else {
        return Err("the page has no script context yet: try again once it loads".to_string());
    };
    let params = serde_json::json!({
        "expression": expression, "uniqueContextId": unique, "returnByValue": true,
        "awaitPromise": true, "userGesture": false, "silent": true,
        "timeout": WEB_WAIT.as_millis() as u64,
        // Top-level `await`, as the console takes it.
        "replMode": true,
    });
    // Checked and sent in one turn: nothing changes between.
    let answer = this
        .update(cx, |this, _| {
            if !this.still_answers(pane, (task, pass)) {
                return Err(GONE.to_string());
            }
            this.model.develops(pane, origin)?;
            if this.web.inspected(pane) {
                return Err(INSPECTED.to_string());
            }
            this.web.scripted(pane, true);
            let asked = this.web.devtools(pane, "Runtime.evaluate", params);
            asked.ok_or_else(|| "no page open in this pane: it opens once on show".to_string())
        })
        .map_err(closing)??;
    let answer = cx.background_executor().spawn(async move { answer.recv_timeout(WEB_WAIT) }).await;
    // Its last word may have been a navigation, on its way now, whatever it answered.
    let _ = this.update(cx, |this, _| this.web.scripted(pane, false));
    let result = match answer {
        // Far over, however it is escaped: not read on this thread.
        Ok(Ok(json)) if json.len() > 8 * EVAL_MOST => Err(eval_over()),
        Ok(Ok(json)) => match serde_json::from_slice(&json) {
            Ok(ran) => evaled(&ran),
            Err(_) => Err("the script ran, but its result could not be read".to_string()),
        },
        failed => {
            let error = failed.ok().and_then(Result::err);
            let error = error.and_then(|json| serde_json::from_slice::<serde_json::Value>(&json).ok());
            let error = error.as_ref().map(|error| error["message"].as_str().unwrap_or_default());
            match eval_failed(error) {
                (false, why) => return Err(why.to_string()),
                (true, _) if let Some(why) = crashed(this, cx, pane) => {
                    Err(format!("{why}; the script may have run, check the page before running it again"))
                }
                (true, why) => Err(why.to_string()),
            }
        }
    };
    Ok((origin.to_string(), result))
}

/// `Workspace::crashed`, of a step that got no answer.
fn crashed(this: &gpui::WeakEntity<Workspace>, cx: &gpui::AsyncApp, pane: PaneId) -> Option<String> {
    this.read_with(cx, |this, _| this.crashed(pane)).ok().flatten()
}

/// Why `step` was not done: the page's crash, if it did.
fn undone(this: &gpui::WeakEntity<Workspace>, cx: &gpui::AsyncApp, pane: PaneId, step: &str) -> String {
    let why = crashed(this, cx, pane).map(|why| format!(": {why}")).unwrap_or_default();
    format!("{PAGE_FAILED} {step}{why}")
}

/// One DevTools method on pane `pane`'s page for `task`: sent only while the pane is still granted
/// to it at `level` or more; its result.
async fn ask(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    (task, pass, level): (TaskId, Option<&Pass>, Level),
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let answer = this
        .update(cx, |this, _| {
            let granted = this.model.agent.panes.get(&pane).is_some_and(|grant| grant.level >= level);
            if !granted || !this.still_answers(pane, (task, pass)) {
                return Err(format!("agent mode is no longer {} on this pane", level.label()));
            }
            // Nothing but a load brings it back; asked anything else it answers only by the timeout.
            if let Some(why) = this.crashed(pane).or_else(|| this.on_file(pane)).filter(|_| method != "Page.navigate") {
                return Err(why);
            }
            this.web
                .devtools(pane, method, params)
                .ok_or_else(|| "no page open in this pane: it opens once on show".to_string())
        })
        .map_err(|_| "Taloplex is closing".to_string())??;
    let json =
        cx.background_executor().spawn(async move { answer.recv_timeout(WEB_WAIT).ok().and_then(Result::ok) }).await;
    let json = json.ok_or_else(|| undone(this, cx, pane, method))?;
    if method == "Page.navigate" {
        let came = serde_json::from_slice::<serde_json::Value>(&json).is_ok_and(|went| went["errorText"].is_null());
        // The document is there before Chromium says so (`on_document_available_in_main_frame`).
        if came {
            let _ = this.update(cx, |this, _| this.web.revived(pane));
        }
    }
    serde_json::from_slice(&json).map_err(|_| format!("the page's answer to {method} could not be read"))
}

/// Why a second wait on a page is refused.
const ALREADY_WAITED: &str = "this page is already waited on: try again when that wait ends";

/// Where the ghost cursor aims an act, in the page's CSS pixels (one to a point from the pane's
/// top left: no page zoom): a node's box after the act (gone or moved
/// since: the middle of the one it had when sent, if known, else the header); what has the keys
/// after it (else the page); or nothing (the header).
enum Aim {
    After(u64, Option<[f64; 4]>),
    Focused,
    Nothing,
}

/// An act that reached the page: its number (a later one replaces it), and its aim.
struct Sent {
    act: u64,
    aim: Aim,
    /// The option it chose, as the page names it: what was asked for may be a part.
    chose: Option<String>,
}

/// The box around a content quad (`DOM.getContentQuads`: four corners, x then y).
fn quad_box(quad: &[f64]) -> Option<[f64; 4]> {
    let (xs, ys) = (quad.iter().step_by(2), quad.iter().skip(1).step_by(2));
    let (left, right) = xs.fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
    let (top, bottom) = ys.fold((f64::MAX, f64::MIN), |(lo, hi), y| (lo.min(*y), hi.max(*y)));
    (quad.len() == 8).then_some([left, top, right - left, bottom - top])
}

/// A content quad's middle.
fn middle(quad: &[f64]) -> (f64, f64) {
    ((quad[0] + quad[2] + quad[4] + quad[6]) / 4., (quad[1] + quad[3] + quad[5] + quad[7]) / 4.)
}

/// `node`'s first content quad (`DOM.getContentQuads`): eight numbers, or none when not drawn.
async fn node_quad(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    who: (TaskId, Option<&Pass>, Level),
    node: u64,
) -> Result<Vec<f64>, String> {
    let quads = ask(this, cx, pane, who, "DOM.getContentQuads", serde_json::json!({ "backendNodeId": node })).await?;
    Ok(quads["quads"][0].as_array().map(|q| q.iter().filter_map(|v| v.as_f64()).collect()).unwrap_or_default())
}

/// Whether an ask reached the page: done, or sent and not done. Refused before (the grant gone,
/// no page), nothing was sent.
fn reached<T>(asked: &Result<T, String>) -> bool {
    asked.as_ref().err().is_none_or(|why| why.starts_with(PAGE_FAILED) || why.ends_with("could not be read"))
}

/// The act's number, taken just before its first event: two acts on a pane are numbered
/// in the order they were sent, whichever answer comes back first. `may` refused: it is not sent.
fn stamp(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    may: &dyn Fn(&Workspace) -> Result<(), String>,
) -> Result<Option<u64>, String> {
    this.update(cx, |this, _| may(this).map(|()| Some(this.ghosts.next_act()))).unwrap_or(Ok(None))
}

/// The act's number, once its first event `asked` reached the page.
fn mark_sent<T>(asked: &Result<T, String>, act: Option<u64>, aim: Aim) -> Option<Sent> {
    let act = act?;
    reached(asked).then_some(Sent { act, aim, chose: None })
}

/// What an act's ghost cursor says: the act, what it typed or set, and its agent's status.
pub(crate) struct Tells {
    pub(crate) what: AppUse,
    /// A click of the right button.
    pub(crate) right: bool,
    pub(crate) typed: Option<String>,
    pub(crate) status: Option<String>,
}

/// The ghost cursor of an act that reached the page, done (`ok`) or not.
async fn ghost(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncWindowContext,
    pane: PaneId,
    (task, pass): (TaskId, Option<&Pass>),
    mut tells: Tells,
    sent: Option<Sent>,
    ok: bool,
) {
    let Some(sent) = sent else { return };
    tells.typed = sent.chose.or(tells.typed);
    let target = aimed(this, cx, pane, (task, pass, Level::Act), sent.aim).await;
    let _ = this.update_in(cx, |this, window, cx| {
        this.ghost_act(pane, (task, sent.act), tells, target, ok, window, cx);
    });
}

/// `task` still waits on `pane`: its ghost cursor stays, said once a second.
fn keep_ghost(this: &gpui::WeakEntity<Workspace>, cx: &mut gpui::AsyncWindowContext, pane: PaneId, task: TaskId) {
    let _ = this.update_in(cx, |this, window, cx| {
        let at = now_ms();
        if this.model.acts.get(&pane).is_some_and(|act| act.task == task && act.used + 1_000 <= at) {
            this.dispatch(Action::ActKept { pane, task, status: None, at }, Origin::System, window, cx);
        }
    });
}

/// Where `aim` is now, in the pane's points: none for the header.
async fn aimed(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    who: (TaskId, Option<&Pass>, Level),
    aim: Aim,
) -> Option<ottospace_core::Rect> {
    let css = match aim {
        Aim::After(node, before) => {
            let now = node_quad(this, cx, pane, who, node).await.ok().and_then(|quad| quad_box(&quad));
            let stayed = |now: &[f64; 4]| before.is_none_or(|b| b.iter().zip(now).all(|(a, b)| (a - b).abs() <= 2.));
            // The click itself took it away (a menu's item, a link): the cursor stays where it
            // clicked, as a point, never a ring round what is there now.
            now.filter(stayed).or(before.map(|[x, y, w, h]| [x + w / 2., y + h / 2., 0., 0.]))
        }
        Aim::Focused => match focused(this, cx, pane, who).await {
            Ok((Some(node), name, _)) if !matches!(name.as_str(), "BODY" | "HTML") => {
                node_quad(this, cx, pane, who, node).await.ok().and_then(|quad| quad_box(&quad))
            }
            _ => None,
        }
        .or_else(|| page_box(this, cx, pane)),
        Aim::Nothing => None,
    };
    // Off the page (a field moved out of sight): the header, never a mark no one sees.
    let shown = |[x, y, w, h]: &[f64; 4]| {
        page_box(this, cx, pane).is_none_or(|[_, _, pw, ph]| x + w > 0. && y + h > 0. && *x < pw && *y < ph)
    };
    let css = css.filter(shown);
    css.map(|[x, y, w, h]| ottospace_core::Rect { x: x as f32, y: y as f32, w: w as f32, h: h as f32 })
}

/// The whole page, as last laid out.
fn page_box(this: &gpui::WeakEntity<Workspace>, cx: &mut gpui::AsyncApp, pane: PaneId) -> Option<[f64; 4]> {
    let size = this.update(cx, |this, _| this.cells.get(&pane).map(|cell| cell.get().size)).ok()??;
    Some([0., 0., f32::from(size.width).into(), f32::from(size.height).into()])
}

/// A node the page could not do a step for: it is gone. Any other refusal, a crash too, stands as it is.
fn gone(node: u64) -> impl Fn(String) -> Undone {
    move |why: String| match why.starts_with(PAGE_FAILED) && !why.contains(CRASHED) {
        true => Undone::early(format!("no node {node} on the page now: app_read it again")),
        false => Undone::from(why),
    }
}

/// `node` scrolled into view, drawn and with nothing over it: its quad and its middle.
async fn reachable(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    who: (TaskId, Option<&Pass>, Level),
    node: u64,
) -> Result<(Vec<f64>, f64, f64), Undone> {
    use serde_json::json;
    ask(this, cx, pane, who, "DOM.scrollIntoViewIfNeeded", json!({ "backendNodeId": node }))
        .await
        .map_err(gone(node))?;
    let quad = node_quad(this, cx, pane, who, node).await.map_err(gone(node))?;
    if quad.len() != 8 {
        return Err(Undone::early(format!("node {node} is not drawn: nothing to act on")));
    }
    let (x, y) = middle(&quad);
    on_top(this, cx, pane, who, node, (x, y)).await?;
    Ok((quad, x, y))
}

/// What is drawn at (x, y), `node`'s middle, must be it (or inside it): a dialog over it gets nothing.
async fn on_top(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    who: (TaskId, Option<&Pass>, Level),
    node: u64,
    (x, y): (f64, f64),
) -> Result<(), Undone> {
    use serde_json::json;
    let object =
        ask(this, cx, pane, who, "DOM.resolveNode", json!({ "backendNodeId": node })).await.map_err(gone(node))?;
    let hit = json!({
        "objectId": object["object"]["objectId"],
        "functionDeclaration": HIT,
        "arguments": [{ "value": x }, { "value": y }],
        "returnByValue": true,
    });
    let hit = ask(this, cx, pane, who, "Runtime.callFunctionOn", hit).await.map_err(gone(node))?;
    if hit["result"]["value"] != json!(true) {
        let why = format!("something else is drawn over node {node} (a dialog?): nothing done");
        return Err(Undone::early(why));
    }
    Ok(())
}

/// A task's act on its web page, step by step through DevTools. `sent`: once it reached the page,
/// its ghost cursor's number, time and aim. `may`: asked just before its first event (a list of
/// steps stopped meanwhile, or out of time): refused, nothing reaches the page. Done, what the task
/// should know of it, if anything (`NO_MENU`).
async fn web_act(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    (task, pass): (TaskId, Option<&Pass>),
    act: WebAct,
    may: &dyn Fn(&Workspace) -> Result<(), String>,
    sent: &mut Option<Sent>,
) -> Result<Option<&'static str>, Undone> {
    use serde_json::json;
    let who = (task, pass, Level::Act);
    match act {
        WebAct::Click(node, button) => {
            let name = if button == Button::Right { "right" } else { "left" };
            let (quad, x, y) = reachable(this, cx, pane, who, node).await?;
            let mouse =
                |kind: &str, button: &str| json!({ "type": kind, "x": x, "y": y, "button": button, "clickCount": 1 });
            let act = stamp(this, cx, may)?;
            let moved = ask(this, cx, pane, who, "Input.dispatchMouseEvent", mouse("mouseMoved", "none")).await;
            *sent = mark_sent(&moved, act, Aim::After(node, quad_box(&quad)));
            moved?;
            ask(this, cx, pane, who, "Input.dispatchMouseEvent", mouse("mousePressed", name)).await?;
            // Pressed, it is let go whatever happens: an Off meanwhile must not leave the button down.
            let release = this.update(cx, |this, _| {
                this.web.devtools(pane, "Input.dispatchMouseEvent", mouse("mouseReleased", name))
            });
            if let Ok(Some(answer)) = release {
                let released = cx.background_executor().spawn(async move { answer.recv_timeout(WEB_WAIT) }).await;
                released.ok().and_then(Result::ok).ok_or_else(|| undone(this, cx, pane, "the release"))?;
            }
            if button == Button::Right {
                // Chromium asks for its menu apart from its answer to the press: a moment for it.
                cx.background_executor().timer(MENU_WAIT).await;
                if this.read_with(cx, |this, _| this.web.menu_refused(pane, (x, y))).unwrap_or(false) {
                    return Ok(Some(NO_MENU));
                }
            }
        }
        WebAct::Hover(node) => {
            let (quad, x, y) = reachable(this, cx, pane, who, node).await?;
            let act = stamp(this, cx, may)?;
            // Before the move: the user's own right after it ends this hover, and is noted.
            let _ = this.update(cx, |this, _| this.web.hover(pane, true));
            let event = json!({ "type": "mouseMoved", "x": x, "y": y, "button": "none" });
            let moved = ask(this, cx, pane, who, "Input.dispatchMouseEvent", event).await;
            *sent = mark_sent(&moved, act, Aim::After(node, quad_box(&quad)));
            moved?;
        }
        WebAct::Drag { node, to, by } => {
            // `to` in view first, then `node`, which the press needs: then where `to` is now.
            if let Some(to) = to {
                ask(this, cx, pane, who, "DOM.scrollIntoViewIfNeeded", json!({ "backendNodeId": to }))
                    .await
                    .map_err(gone(to))?;
            }
            let (_, x, y) = reachable(this, cx, pane, who, node).await?;
            let (to_x, to_y) = match to {
                Some(to) => {
                    let quad = node_quad(this, cx, pane, who, to).await.map_err(gone(to))?;
                    if quad.len() != 8 {
                        return Err(Undone::early(format!("node {to} is not drawn: nothing to drop on")));
                    }
                    middle(&quad)
                }
                None => (x, y),
            };
            let end = (to_x + by.0, to_y + by.1);
            let seen = page_box(this, cx, pane)
                .is_none_or(|[_, _, w, h]| (0. ..w).contains(&end.0) && (0. ..h).contains(&end.1));
            if !seen {
                return Err(Undone::early(
                    "where it ends is out of view while its target is in it: nothing done".into(),
                ));
            }
            if let (Some(to), (0., 0.)) = (to, by) {
                on_top(this, cx, pane, who, to, end).await?;
            }
            let act = stamp(this, cx, may)?;
            // Its cursor goes to where the drop was.
            let aim = Aim::After(node, Some([end.0, end.1, 0., 0.]));
            let carried = carry(this, cx, pane, who, ((x, y), end), may, (act, aim), sent).await;
            // Whatever happened, nothing stays held.
            let _ = this.update(cx, |this, _| this.web.carried(pane, carried.is_ok()));
            carried?;
        }
        WebAct::Type { node, text, replace, shown } => {
            let (_, name, attributes) =
                describe(this, cx, pane, who, json!({ "backendNodeId": node })).await.map_err(gone(node))?;
            if !ottospace_core::ax_web::typable(&name, &attributes) {
                return Err(format!("node {node} is not a text field a task types into (never a password)").into());
            }
            if shown && focused(this, cx, pane, who).await?.0 != Some(node) {
                reachable(this, cx, pane, who, node).await?;
            }
            ask(this, cx, pane, who, "DOM.focus", json!({ "backendNodeId": node })).await.map_err(gone(node))?;
            // What has the keys now, just before the text: that field still (a page may move focus,
            // or change the field, on focus).
            let takes = |(id, name, attributes): (Option<u64>, String, Vec<String>)| {
                id == Some(node) && ottospace_core::ax_web::typable(&name, &attributes)
            };
            let astray = || format!("node {node} did not take the keys as itself: nothing typed");
            if !takes(focused(this, cx, pane, who).await?) {
                return Err(Undone::early(astray()));
            }
            let act = stamp(this, cx, may)?;
            if replace {
                select_all(this, cx, pane, who, node, &name).await?;
                if !takes(focused(this, cx, pane, who).await?) {
                    return Err(astray().into());
                }
            }
            if let (true, Some(delete)) = (replace && text.is_empty(), ottospace_core::ax_web::key("delete")) {
                press(this, cx, pane, who, &delete, (act, Aim::After(node, None)), sent).await?;
                return Ok(None);
            }
            let typed = ask(this, cx, pane, who, "Input.insertText", json!({ "text": text })).await;
            *sent = mark_sent(&typed, act, Aim::After(node, None));
            typed?;
        }
        WebAct::Select(node, option) => {
            let (quad, ..) = reachable(this, cx, pane, who, node).await?;
            let object = ask(this, cx, pane, who, "DOM.resolveNode", json!({ "backendNodeId": node }));
            let object = object.await.map_err(gone(node))?["object"]["objectId"].clone();
            let call = |script: &str, arguments: serde_json::Value, acts: bool| {
                json!({ "objectId": object, "functionDeclaration": script, "arguments": arguments,
                        "returnByValue": true, "userGesture": acts })
            };
            let read = ask(this, cx, pane, who, "Runtime.callFunctionOn", call(OPTIONS, json!([]), false)).await;
            let options = read.map_err(gone(node))?["result"]["value"].take();
            let Ok(options) = serde_json::from_value::<Vec<ottospace_core::web_steps::Choice>>(options) else {
                return Err(format!("node {node} is no native <select>: click it, then its option").into());
            };
            let at = ottospace_core::web_steps::choose(&options, &option).map_err(|why| {
                let label =
                    |choice: &ottospace_core::web_steps::Choice| choice.label.chars().take(LABEL_MOST).collect();
                let options = options.iter().filter(|choice| !choice.off).take(OPTIONS_MOST).map(label).collect();
                // The page may still be filling it.
                Undone { options: Some(options), ..Undone::early(format!("{why} (`captured.options`)")) }
            })?;
            let act = stamp(this, cx, may)?;
            let arguments = json!([{ "value": at }, { "value": options[at].label }]);
            let chose = ask(this, cx, pane, who, "Runtime.callFunctionOn", call(CHOOSE, arguments, true)).await;
            *sent = mark_sent(&chose, act, Aim::After(node, quad_box(&quad)))
                .map(|sent| Sent { chose: Some(options[at].label.clone()), ..sent });
            match chose?["result"]["value"].as_str() {
                Some("chosen") => {}
                Some("already") => return Ok(Some(CHOSEN)),
                _ => return Err(Undone::early("its options changed meanwhile".into())),
            }
        }
        WebAct::Key(name) => {
            let key = ottospace_core::ax_web::key(&name).ok_or_else(|| format!("no key {name:?}"))?;
            if ottospace_core::ax_web::edits(&key) {
                // Only into a text field it knows (`typable`): anything else (unknown, a frame that
                // hides what has its keys, a credential field) is refused. A button is clicked.
                let (id, name, attributes) = focused(this, cx, pane, who).await?;
                if id.is_none() || !ottospace_core::ax_web::typable(&name, &attributes) {
                    return Err("no text field has the keys (never a password): web_type, or web_click a button".into());
                }
            }
            let act = stamp(this, cx, may)?;
            // What has the keys once pressed (asked after the reply, never before the act).
            press(this, cx, pane, who, &key, (act, Aim::Focused), sent).await?;
        }
        WebAct::Scroll(dy) => {
            let metrics = ask(this, cx, pane, who, "Page.getLayoutMetrics", json!({})).await?;
            let view = &metrics["cssVisualViewport"];
            let (w, h) = (view["clientWidth"].as_f64().unwrap_or(800.), view["clientHeight"].as_f64().unwrap_or(600.));
            let event = json!({ "type": "mouseWheel", "x": w / 2., "y": h / 2., "deltaX": 0, "deltaY": dy });
            let act = stamp(this, cx, may)?;
            let wheeled = ask(this, cx, pane, who, "Input.dispatchMouseEvent", event).await;
            *sent = mark_sent(&wheeled, act, Aim::Nothing);
            wheeled?;
        }
        WebAct::Go(url) => {
            let reach = |this: &gpui::WeakEntity<Workspace>, cx: &mut gpui::AsyncApp| {
                this.read_with(cx, |this, _| this.pane_reach(pane)).map_err(|_| "the window is gone".to_string())
            };
            let (url, lookup) = ottospace_core::ax_web::agent_address(&url, reach(this, cx)?)?;
            // Newer than any `web_go` before it on this pane: an older one still looking up then sends nothing.
            let go = this
                .update(cx, |this, _| {
                    let last = this.web_goes.entry(pane).or_default();
                    *last += 1;
                    *last
                })
                .map_err(|_| "the window is gone")?;
            // A name is looked up first: one of `127.0.0.1` is this Mac's, one rebinding to `10.x` refused.
            if let Some(host) = lookup {
                let named = host.clone();
                let found = cx
                    .background_executor()
                    .spawn(async move {
                        use std::net::ToSocketAddrs;
                        (host.as_str(), 0).to_socket_addrs().map(|found| found.map(|a| a.ip()).collect::<Vec<_>>())
                    })
                    .await
                    .unwrap_or_default();
                // The reach as it is now: the user may have narrowed it during the lookup.
                let now = reach(this, cx)?;
                ottospace_core::ax_web::agent_address(&url, now)?;
                ottospace_core::ax_web::agent_resolved(&found, now)?;
                // Its answers passed: the page's steps there go without a second lookup.
                this.update(cx, |this, _| this.web.checked(pane, named, now)).map_err(|_| "Taloplex is closing")?;
            }
            if this.read_with(cx, |this, _| this.web_goes.get(&pane) != Some(&go)).unwrap_or(true) {
                return Err("a newer web_go on this pane came first: not sent".into());
            }
            // Where it was sent: a dev server's own certificate there passes (`ax_web::certificate_passes`).
            this.update(cx, |this, _| this.web.asked(pane, &url)).map_err(|_| "Taloplex is closing".to_string())?;
            let act = stamp(this, cx, may)?;
            let went = ask(this, cx, pane, who, "Page.navigate", json!({ "url": url })).await;
            // A page that could not load answers with `errorText` (`net::ERR_NAME_NOT_RESOLVED`): failed.
            let went = went.and_then(|r| match r["errorText"].as_str().filter(|e| !e.is_empty()) {
                Some(why) => Err(format!("{PAGE_FAILED} {url}: {why}")),
                None => Ok(r),
            });
            *sent = mark_sent(&went, act, Aim::Nothing);
            went?;
        }
    }
    Ok(None)
}

/// A drag from `from` to `to`, pressed, moved and let go; a page's own (HTML5) too, which DevTools' pointer
/// carries and drops. An error leaves it held: the caller ends it (`Pages::carried`).
#[allow(clippy::too_many_arguments)]
async fn carry(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    who: (TaskId, Option<&Pass>, Level),
    (from, to): ((f64, f64), (f64, f64)),
    may: &dyn Fn(&Workspace) -> Result<(), String>,
    (act, aim): (Option<u64>, Aim),
    sent: &mut Option<Sent>,
) -> Result<(), Undone> {
    let mouse = |kind: &str, (x, y): (f64, f64), button: &str, buttons: u32| serde_json::json!({ "type": kind, "x": x, "y": y, "button": button, "buttons": buttons, "clickCount": 1 });
    let free = this.update(cx, |this, _| this.web.carry_from(pane, from)).map_err(|_| "Taloplex is closing")?;
    free.map_err(|why| Undone::early(why.into()))?;
    let moved = ask(this, cx, pane, who, "Input.dispatchMouseEvent", mouse("mouseMoved", from, "none", 0)).await;
    *sent = mark_sent(&moved, act, aim);
    moved?;
    // The user's hand may have ended it during that move: pressed after, nothing would let it go.
    carry_on(this, cx, pane, may)?;
    ask(this, cx, pane, who, "Input.dispatchMouseEvent", mouse("mousePressed", from, "left", 1)).await?;
    let path = ottospace_core::web_steps::path(from, to);
    for (n, at) in path.iter().enumerate() {
        // Asked at each move: a stop, a lowered grant or the time up ends it here.
        carry_on(this, cx, pane, may)?;
        ask(this, cx, pane, who, "Input.dispatchMouseEvent", mouse("mouseMoved", *at, "left", 1)).await?;
        // At the end the page says whether it takes a drop there.
        let wait = if n + 2 >= path.len() { DRAG_WAIT } else { DRAG_EVERY };
        cx.background_executor().timer(wait).await;
    }
    carry_on(this, cx, pane, may)?;
    if this.read_with(cx, |this, _| this.web.carry_refused(pane)).unwrap_or(false) {
        return Err("the page takes no drop there: the drag was cancelled".into());
    }
    ask(this, cx, pane, who, "Input.dispatchMouseEvent", mouse("mouseReleased", to, "left", 0)).await?;
    Ok(())
}

/// Whether a drag may go on: what `may` asks, and no hand of the user's in the page.
fn carry_on(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    may: &dyn Fn(&Workspace) -> Result<(), String>,
) -> Result<(), String> {
    let on = this.read_with(cx, |this, _| match this.web.carry_lost(pane) {
        true => Err(CARRY_LOST.to_string()),
        false => may(this),
    });
    on.unwrap_or_else(|_| Err("Taloplex is closing".into()))
}

/// A key, down and up; `sent` once it reached the page, by the act's stamp and aim.
async fn press(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    who: (TaskId, Option<&Pass>, Level),
    key: &ottospace_core::ax_web::Key,
    (act, aim): (Option<u64>, Aim),
    sent: &mut Option<Sent>,
) -> Result<(), String> {
    use serde_json::json;
    let down = if key.text.is_some() { "keyDown" } else { "rawKeyDown" };
    let mut aim = Some(aim);
    for kind in [down, "keyUp"] {
        let mut event = json!({ "type": kind, "key": key.key, "code": key.code, "windowsVirtualKeyCode": key.windows });
        if let (Some(text), true) = (key.text, kind == "keyDown") {
            event["text"] = text.into();
        }
        let pressed = ask(this, cx, pane, who, "Input.dispatchKeyEvent", event).await;
        if let Some(aim) = aim.take() {
            *sent = mark_sent(&pressed, act, aim);
        }
        pressed?;
    }
    Ok(())
}

/// All that focused field `node` holds selected, for text in its place: an input's own `select`; any
/// other's by ⌘A, which an editor answers itself (one that draws some of its lines, or takes its keys in
/// a small text area).
async fn select_all(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    who: (TaskId, Option<&Pass>, Level),
    node: u64,
    name: &str,
) -> Result<(), String> {
    use serde_json::json;
    if name.eq_ignore_ascii_case("INPUT") {
        let object = ask(this, cx, pane, who, "DOM.resolveNode", json!({ "backendNodeId": node })).await?;
        let select = json!({
            "objectId": object["object"]["objectId"],
            "functionDeclaration": "function () { this.select(); }",
        });
        return ask(this, cx, pane, who, "Runtime.callFunctionOn", select).await.map(drop);
    }
    for (kind, commands) in [("rawKeyDown", json!(["selectAll"])), ("keyUp", json!([]))] {
        // 4: ⌘ held.
        let event = json!({
            "type": kind, "key": "a", "code": "KeyA", "windowsVirtualKeyCode": 65, "modifiers": 4, "commands": commands,
        });
        ask(this, cx, pane, who, "Input.dispatchKeyEvent", event).await?;
    }
    Ok(())
}

/// A web page's tree for its task, its credential fields' values left out, and where the page is:
/// the address it committed (not one still loading), no query or fragment (a sign-in link's token).
async fn web_read(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    (task, pass): (TaskId, Option<&Pass>),
    limits: ottospace_core::ax::Limits,
    until: Option<std::time::Instant>,
) -> Result<(Tree, (Option<String>, Option<&'static str>)), String> {
    use serde_json::json;
    let who = (task, pass, Level::See);
    let history = ask(this, cx, pane, who, "Page.getNavigationHistory", json!({})).await?;
    let at = history["currentIndex"].as_u64().unwrap_or_default() as usize;
    let url = history["entries"][at]["url"].as_str().and_then(|url| url.split(['?', '#']).next()).map(str::to_string);
    #[derive(serde::Deserialize)]
    struct Full {
        nodes: Vec<ottospace_core::ax_web::CdpNode>,
    }
    let full = ask(this, cx, pane, who, "Accessibility.getFullAXTree", json!({})).await?;
    // Off the UI thread, as the tree below: a large page's takes long.
    let full = cx.background_executor().spawn(async move { serde_json::from_value::<Full>(full) }).await;
    let full = full.map_err(|_| "the page's tree could not be read")?;
    // Each node of this tree with a value asked of the DOM, whatever its role: a credential field (a
    // password, shown as text or not, a one-time code) keeps no value. One the DOM cannot describe,
    // or past the most asked, is taken for one.
    let mut secret = Vec::new();
    for (at, id) in
        full.nodes.iter().filter(|node| node.valued()).filter_map(|node| node.backend_dom_node_id).enumerate()
    {
        // Past `until` (a wait's end) none is asked: each taken for a credential field.
        let late = until.is_some_and(|until| std::time::Instant::now() >= until);
        let attributes = match at < ottospace_core::ax_web::FIELDS_ASKED && !late {
            true => ask(this, cx, pane, who, "DOM.describeNode", json!({ "backendNodeId": id })).await.ok(),
            false => None,
        };
        let attributes: Option<Vec<String>> = attributes.and_then(|node| {
            let list = node["node"]["attributes"].as_array()?;
            Some(list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        });
        if attributes.is_none_or(|attributes| ottospace_core::ax_web::secret(&attributes)) {
            secret.push(id);
        }
    }
    let refused = this.update(cx, |this, _| this.web.refused(pane)).ok().flatten();
    let tree = cx.background_executor().spawn(async move { ottospace_core::ax_web::tree(full.nodes, limits, &secret) });
    Ok((tree.await, (url, refused)))
}

/// Is the element drawn at (x, y) this node, inside it, or the element holding this text? Asked of
/// the node's own root (a shadow root's elements are its own).
const HIT: &str = "function (x, y) { const root = this.getRootNode(); \
    const hit = (root.elementFromPoint ? root : document).elementFromPoint(x, y); \
    return !!hit && (hit === this || this.contains(hit) || (this.nodeType === 3 && hit.contains(this))); }";

/// A native `<select>`'s options (`web_steps::Choice`), each `label` as it is drawn; anything else: null.
const OPTIONS: &str = "function () { return this.localName !== 'select' ? null : Array.from(this.options, o => \
    ({ label: o.label, off: o.matches(':disabled') || o.hidden })); }";

/// Chooses the option at `at` if, given the keys, it still says `label`, as a hand does: then `input` and
/// `change`; neither if it was chosen already. Its list is the system's own popup, which no event of
/// the page's reaches, and a page off show opens none.
const CHOOSE: &str = "function (at, label) { this.focus(); const o = this.options[at]; \
    if (!o || o.label !== label || o.matches(':disabled') || o.hidden) return 'gone'; \
    if (o.selected && this.selectedOptions.length === 1) return 'already'; this.selectedIndex = at; \
    this.dispatchEvent(new Event('input', { bubbles: true, composed: true })); \
    this.dispatchEvent(new Event('change', { bubbles: true })); return 'chosen'; }";

/// What has the keys in the page, followed into shadow roots: its node id, name and attributes.
const ACTIVE: &str = "(() => { let e = document.activeElement; \
    while (e && e.shadowRoot && e.shadowRoot.activeElement) e = e.shadowRoot.activeElement; return e; })()";

/// A node's `backendNodeId`, `nodeName` and attributes (`DOM.describeNode`).
async fn describe(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    who: (TaskId, Option<&Pass>, Level),
    which: serde_json::Value,
) -> Result<(Option<u64>, String, Vec<String>), String> {
    let described = ask(this, cx, pane, who, "DOM.describeNode", which).await?;
    let node = &described["node"];
    let name = node["nodeName"].as_str().unwrap_or_default().to_string();
    let attributes =
        node["attributes"].as_array().map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect());
    Ok((node["backendNodeId"].as_u64(), name, attributes.unwrap_or_default()))
}

/// The element with the page's keys (`ACTIVE`): its `backendNodeId`, name and attributes.
async fn focused(
    this: &gpui::WeakEntity<Workspace>,
    cx: &mut gpui::AsyncApp,
    pane: PaneId,
    who: (TaskId, Option<&Pass>, Level),
) -> Result<(Option<u64>, String, Vec<String>), String> {
    let active = ask(this, cx, pane, who, "Runtime.evaluate", serde_json::json!({ "expression": ACTIVE })).await?;
    let Some(object) = active["result"]["objectId"].as_str() else { return Ok((None, String::new(), Vec::new())) };
    describe(this, cx, pane, who, serde_json::json!({ "objectId": object })).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each use has a time of its own, and a clock set back an hour is not waited out.
    #[test]
    fn a_uses_time_is_its_own_and_follows_a_clock_set_back() {
        let mut looks = Looks::default();
        let (first, second) = (looks.used_at(), looks.used_at());
        assert!(second > first);
        looks.used = now_ms() + 3_600_000;
        assert!(looks.used_at() <= now_ms());
    }
}
