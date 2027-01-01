//! The dashboard: this machine at a glance, for a display of its own. Its agents and what each does,
//! the repositories its user shared, and the code city of the one at work, its changed files lit.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{
    App, Bounds, Context, Div, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ObjectFit, Pixels, Point, RenderImage, ScrollWheelEvent, TitlebarOptions, Window, WindowBounds, WindowOptions,
    canvas, div, img, prelude::*, px, rgb, size,
};
use ottospace_core::space::View;
use ottospace_worker_core::control::{JobRow, Req, State};

use super::city::{Ask, Renderer};
use super::client::Asked;
use super::look::{self, Kind};
use super::repos::{self, Found, Reader, Repo};
use super::{ask, awake, cover, curtain, home};

/// A picture is at most this many pixels wide or high: it is read back from the GPU.
const MOST_PX: f32 = 2560.;

pub(super) struct Dash {
    state: Option<State>,
    found: Found,
    /// The user's pick; none: it follows the agents.
    picked: Option<String>,
    view: View,
    /// The city's place in the window, in points, and the display's scale.
    room: (f32, f32),
    scale: f32,
    renderer: Arc<Mutex<Option<Renderer>>>,
    drawing: bool,
    drawn: Option<Ask>,
    picture: Option<Arc<RenderImage>>,
    /// Pictures replaced: let go of in the next render, which has the window.
    retired: Vec<Arc<RenderImage>>,
    no_city: Option<String>,
    drag: Option<Point<Pixels>>,
    /// *Keep screen on*, as picked, and whether it is held now (not while locked).
    keep_on: bool,
    held: bool,
    /// The Curtain's: no folder is named, and *Keep screen on* is not its own.
    quiet: bool,
    focus: FocusHandle,
}

/// *Keep screen on* is remembered by this file being there.
fn keep_on_file() -> std::path::PathBuf {
    home().join("worker-window-keep-on")
}

pub(super) fn open(cx: &mut App) {
    // One: its button again brings it to the front.
    if let Some(open) = cx.windows().into_iter().find_map(|w| w.downcast::<Dash>()) {
        let _ = open.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some("Taloplex worker dashboard".into()), ..Default::default() }),
        focus: std::env::var_os("OTTOSPACE_WORKER_WINDOW_UNFOCUSED").is_none(),
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let mut dash = Dash::new(cx);
            (dash.quiet, dash.keep_on) = (false, awake::CAN && keep_on_file().exists());
            window.focus(&dash.focus);
            dash
        })
    });
    if let Err(e) = opened {
        eprintln!("ottospace-worker-window: no dashboard: {e}");
        if cx.windows().is_empty() {
            cx.quit();
        }
    }
}

impl Dash {
    /// The Curtain's, until `open` makes it a window's.
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        cx.on_release(|dash, _| {
            if dash.held {
                awake::hold(false);
            }
        })
        .detach();
        // Its worker's state each second.
        cx.spawn(async move |this, cx| {
            loop {
                let asked = cx.background_executor().spawn(async { ask(&Req::State) }).await;
                let shown = this.update(cx, |this: &mut Dash, cx| {
                    match asked {
                        Asked::Reply(reply) => this.state = reply.state.map(|state| *state),
                        Asked::NotRunning => this.state = None,
                        Asked::NoAnswer => {}
                    }
                    this.hold();
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
        // Its repositories, by git, off this thread.
        cx.spawn(async move |this, cx| {
            let mut reader = Reader::default();
            // Its worker's first word, a moment at most: it says which folders.
            for _ in 0..20 {
                if this.update(cx, |this: &mut Dash, _| this.state.is_some()).unwrap_or(true) {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
            loop {
                let Ok((roots, shown, agents)) = this.update(cx, |this: &mut Dash, _| this.wants()) else { break };
                let pass = cx.background_executor().spawn(async move {
                    let found = reader.pass(&roots, shown.as_deref(), &agents);
                    (reader, found)
                });
                let found;
                (reader, found) = pass.await;
                let (empty, rough) = (found.repos.is_empty(), found.rough);
                let told = this.update(cx, |this: &mut Dash, cx| {
                    // A first look with nothing in it never takes what an open dashboard gave.
                    if !(empty && this.quiet) {
                        this.found = found;
                    }
                    this.draw(cx);
                    cx.notify();
                });
                if told.is_err() {
                    break;
                }
                if rough {
                    continue;
                }
                // Looked at again at once when another is picked; soon while there is nothing yet.
                for _ in 0..if empty { 4 } else { 20 } {
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                    let moved = this.update(cx, |this: &mut Dash, _| {
                        let shown = this.found.shown.as_ref().map(|shown| shown.0.clone());
                        this.wants().1.is_some_and(|wanted| Some(wanted) != shown)
                    });
                    if moved.unwrap_or(true) {
                        break;
                    }
                }
            }
        })
        .detach();
        Dash {
            state: None,
            found: Found::default(),
            picked: None,
            view: View::default(),
            room: (0., 0.),
            scale: 1.,
            renderer: Arc::default(),
            drawing: false,
            drawn: None,
            picture: None,
            retired: Vec::new(),
            no_city: None,
            drag: None,
            keep_on: false,
            held: false,
            quiet: true,
            focus,
        }
    }

    fn running(&self) -> impl Iterator<Item = &JobRow> {
        self.state.iter().flat_map(|state| &state.jobs).filter(|job| job.running)
    }

    /// What the reader looks at: the shared folders, the repository on show, the agents' folders.
    fn wants(&self) -> (Vec<String>, Option<String>, Vec<String>) {
        let policy = self.state.as_ref().map(|state| &state.policy);
        let folders = policy.into_iter().flat_map(|policy| policy.folders.iter().chain(policy.whole()));
        let mut agents: Vec<String> = self.running().map(|job| job.cwd.clone()).filter(|cwd| !cwd.is_empty()).collect();
        agents.sort();
        agents.dedup();
        let picked = self.picked.clone().filter(|path| self.found.repos.iter().any(|repo| repo.path == *path));
        let at_work = || self.running().find_map(|job| repos::of(&self.found.repos, &job.cwd)).map(|r| r.path.clone());
        // Nobody at work: the one on show stays.
        let shown = picked.or_else(at_work).or_else(|| self.found.shown.as_ref().map(|shown| shown.0.clone()));
        (folders.map(|folder| folder.path.clone()).collect(), shown, agents)
    }

    /// What an open dashboard has read and drawn with, so the Curtain's own city is there at once.
    pub(super) fn with_open(mut self, cx: &mut App) -> Self {
        let open = cx.windows().into_iter().find_map(|w| w.downcast::<Dash>());
        if let Some(Ok(open)) = open.map(|open| open.read(cx)) {
            (self.state, self.found, self.picked) = (open.state.clone(), open.found.clone(), open.picked.clone());
            self.renderer = open.renderer.clone();
        }
        self
    }

    /// Its agents at work, and those that wait on the Mac.
    pub(super) fn counted(&self) -> (usize, usize) {
        let waiting = self.running().filter(|job| job.waiting > 0).count();
        (self.running().count() - waiting, waiting)
    }

    pub(super) fn shown_name(&self) -> Option<String> {
        self.shown().map(|repo| repo.name.clone())
    }

    pub(super) fn turn(&mut self, by: f32, cx: &mut Context<Self>) {
        self.view = self.view.orbited(by, 0.);
        self.draw(cx);
    }

    /// Its city alone, for the Curtain; none until there is a picture of one, or on a machine that draws none.
    pub(super) fn render_quiet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        self.let_go(window);
        (self.no_city.is_none() && self.found.shown.is_some()).then(|| self.render_city(cx))
    }

    fn let_go(&mut self, window: &mut Window) {
        for picture in self.retired.drain(..) {
            let _ = window.drop_image(picture);
        }
    }

    /// The repository on show, as listed.
    fn shown(&self) -> Option<&Repo> {
        let (path, ..) = self.found.shown.as_ref()?;
        self.found.repos.iter().find(|repo| repo.path == *path)
    }

    /// Its changed files, each lit: an agent's over the user's own.
    fn lit(&self) -> Vec<(String, u32)> {
        let Some(repo) = self.shown() else { return Vec::new() };
        let mut lit = std::collections::BTreeMap::new();
        lit.extend(repo.status.changed.iter().map(|file| (file.clone(), look::WARN)));
        for (cwd, changed) in &self.found.agents {
            if repos::of(&self.found.repos, cwd) == Some(repo) {
                lit.extend(changed.iter().map(|file| (file.clone(), look::PRIMARY)));
            }
        }
        lit.into_iter().collect()
    }

    fn hold(&mut self) {
        // Locked: the screen may sleep.
        let hold = self.keep_on && self.state.as_ref().is_none_or(|state| !state.locked);
        if hold != self.held {
            self.held = awake::hold(hold) && hold;
        }
    }

    fn toggle_keep_on(&mut self) {
        self.keep_on = !self.keep_on;
        let _ = match self.keep_on {
            true => std::fs::create_dir_all(home()).and_then(|()| std::fs::write(keep_on_file(), "")),
            false => std::fs::remove_file(keep_on_file()),
        };
        self.hold();
    }

    /// The city drawn again if what it shows changed: one picture at a time, the newest wanted next.
    fn draw(&mut self, cx: &mut Context<Self>) {
        let Some((_, plan, _)) = &self.found.shown else { return };
        let (w, h) = (self.room.0 * self.scale, self.room.1 * self.scale);
        if self.drawing || self.no_city.is_some() || w < 16. || h < 16. {
            return;
        }
        let down = (MOST_PX / w.max(h)).min(1.);
        let size = ((w * down) as u32, (h * down) as u32);
        let (plan, view, scale) = (plan.clone(), self.view, self.scale * down);
        let want = Ask { plan, lit: self.lit(), view, size, scale, named: !self.quiet };
        if self.drawn.as_ref().is_some_and(|drawn| drawn.same(&want)) {
            return;
        }
        self.drawing = true;
        let (renderer, asked) = (self.renderer.clone(), want.clone());
        cx.spawn(async move |this, cx| {
            let made = cx.background_executor().spawn(async move {
                let mut renderer = renderer.lock().unwrap_or_else(|held| held.into_inner());
                if renderer.is_none() {
                    *renderer = Some(Renderer::new()?);
                }
                renderer.as_mut().ok_or("no renderer")?.picture(&asked)
            });
            let made: Result<Arc<RenderImage>, String> = made.await;
            let _ = this.update(cx, |this: &mut Dash, cx| {
                (this.drawing, this.drawn) = (false, Some(want));
                match made {
                    Ok(picture) => this.retired.extend(this.picture.replace(picture)),
                    Err(why) => this.no_city = Some(why),
                }
                this.draw(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn sized(&mut self, room: (f32, f32), scale: f32, cx: &mut Context<Self>) {
        if (self.room, self.scale) != (room, scale) {
            (self.room, self.scale) = (room, scale);
            self.draw(cx);
        }
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window) {
        match e.keystroke.key.as_str() {
            "f11" => window.toggle_fullscreen(),
            "escape" if window.is_fullscreen() => window.toggle_fullscreen(),
            _ => {}
        }
    }

    fn render_agents(&self) -> Div {
        let mut agents = look::section("Agents");
        let Some(state) = &self.state else { return agents.child(look::muted("The worker is not running.")) };
        // One that waits first, then those at work, then the last few that ended.
        let mut jobs: Vec<&JobRow> = state.jobs.iter().collect();
        jobs.sort_by_key(|job| (!job.running, job.waiting == 0));
        let ended = jobs.iter().filter(|job| !job.running).count();
        let running = jobs.len() - ended;
        if jobs.is_empty() {
            agents = agents.child(look::muted("None. Send this machine a task from your Mac."));
        }
        for job in jobs.into_iter().take(running + 3) {
            let (colour, word) = match (job.running, job.waiting) {
                (false, _) => (look::MUTED, "ended".to_string()),
                (true, 0) => (look::PRIMARY, "working".to_string()),
                (true, n) => (look::WARN, format!("waiting on your Mac ({n})")),
            };
            let task = if job.task.is_empty() { job.id.clone() } else { job.task.clone() };
            let runner = if job.runner.is_empty() { String::new() } else { format!("{} · ", job.runner) };
            agents = agents.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .p(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(if job.running { colour } else { look::BORDER }))
                    .bg(rgb(look::RAISED))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(task))
                    .child(look::said(colour, format!("● {word}")))
                    .child(look::muted(format!("{runner}{} · from {}", job.alias, job.main)))
                    .children((job.running && !job.said.is_empty()).then(|| look::muted(job.said.clone()))),
            );
        }
        agents
    }

    fn render_repos(&self, cx: &mut Context<Self>) -> Div {
        let mut list = look::section("Repositories");
        if self.found.repos.is_empty() {
            list = list.child(look::muted("None in the folders shared with your Mac."));
        }
        let shown = self.shown().map(|repo| repo.path.clone());
        for repo in &self.found.repos {
            let here = self.running().filter(|job| repos::of(&self.found.repos, &job.cwd) == Some(repo)).count();
            let mut facts = vec![repo.status.branch.clone()];
            let changed = repo.status.changed.len();
            facts.extend((changed > 0).then(|| format!("{changed} changed")));
            facts.extend((repo.status.ahead > 0).then(|| format!("↑{}", repo.status.ahead)));
            facts.extend((repo.status.behind > 0).then(|| format!("↓{}", repo.status.behind)));
            let (path, on) = (repo.path.clone(), shown.as_ref() == Some(&repo.path));
            list = list.child(
                div()
                    .id(gpui::SharedString::from(format!("repo-{path}")))
                    .flex()
                    .flex_col()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(look::SELECTED)))
                    .hover(|s| s.bg(rgb(look::SELECTED)))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(div().flex_1().child(repo.name.clone()))
                            .children((here > 0).then(|| look::said(look::PRIMARY, format!("● {here}")))),
                    )
                    .child(look::muted(facts.join(" · ")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // Its own again: it follows the agents.
                        this.picked = if this.picked.as_ref() == Some(&path) { None } else { Some(path.clone()) };
                        this.view = View::default();
                        cx.notify();
                    })),
            );
        }
        list
    }

    fn render_city(&self, cx: &mut Context<Self>) -> Div {
        let dash = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, cx| {
                let room = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let scale = window.scale_factor();
                let dash = dash.clone();
                cx.defer(move |cx| {
                    let _ = dash.update(cx, |this, cx| this.sized(room, scale, cx));
                });
            },
            |_, _, _, _| {},
        );
        let words = match (&self.no_city, &self.found.shown) {
            (Some(why), _) => Some(format!("No code city on this machine's GPU: {why}")),
            (None, None) => Some("Share a repository with your Mac to see its code city.".into()),
            _ => None,
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(measure.absolute().size_full())
            .children(
                self.picture
                    .clone()
                    .filter(|_| words.is_none())
                    .map(|picture| img(picture).absolute().top_0().left_0().size_full().object_fit(ObjectFit::Fill)),
            )
            .children(words.map(|words| {
                div().absolute().size_full().flex().items_center().justify_center().child(look::muted(words))
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.drag = Some(e.position);
                    if e.click_count == 2 {
                        this.view = View::default();
                        this.draw(cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let Some(from) = this.drag.filter(|_| e.pressed_button == Some(MouseButton::Left)) else {
                    this.drag = None;
                    return;
                };
                let by = e.position - from;
                this.drag = Some(e.position);
                this.view = this.view.orbited(f32::from(by.x) * -0.3, f32::from(by.y) * 0.3);
                this.draw(cx);
            }))
            .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, _, cx| {
                let by = f32::from(e.delta.pixel_delta(px(40.)).y);
                let [x, z] = this.view.pan;
                this.view = this.view.zoomed((-by / 400.).exp(), [x, this.view.elevation, z]);
                this.draw(cx);
            }))
    }
}

/// `at` as a row says it: `now`, `5m`, `3h`, `2d`.
fn ago(at: u64, now: u64) -> String {
    match now.saturating_sub(at) {
        s if s < 60 => "now".into(),
        s if s < 3_600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3_600),
        s => format!("{}d", s / 86_400),
    }
}

impl Render for Dash {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.let_go(window);
        let macs = self.state.iter().flat_map(|state| &state.mains);
        let up: Vec<String> = macs.filter(|m| m.connected).map(|m| m.name.clone()).collect();
        let link = match (&self.state, up.is_empty()) {
            (None, _) => (look::WARN, "Worker not running".to_string()),
            (Some(_), true) => (look::WARN, "No Mac connected".to_string()),
            (Some(_), false) => (look::OK, format!("Connected to {}", up.join(", "))),
        };
        let machine = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME"));
        let side = div()
            .id("side")
            .w(px(320.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p_4()
            .border_r_1()
            .border_color(rgb(look::BORDER))
            .child(div().text_xl().child(machine.unwrap_or_else(|_| "This machine".into())))
            .child(look::said(link.0, format!("● {}", link.1)))
            .child(self.render_agents())
            .child(self.render_repos(cx));
        let title = self.shown().map(|repo| format!("{} · {}", repo.name, repo.status.branch)).unwrap_or_default();
        let lit = self.lit();
        let agents = lit.iter().filter(|(_, colour)| *colour == look::PRIMARY).count();
        let legend = [(look::PRIMARY, agents, "changed by agents"), (look::WARN, lit.len() - agents, "changed here")];
        let legend = legend.into_iter().filter(|(_, n, _)| *n > 0);
        let head = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px_4()
            .py(px(10.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .children(legend.map(|(colour, n, words)| look::said(colour, format!("■ {n} {words}"))))
            .child(div().flex_1())
            .children(awake::CAN.then(|| {
                look::checkbox("keep-on", self.keep_on, "Keep screen on").text_size(px(12.)).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.toggle_keep_on();
                        cx.notify();
                    },
                ))
            }))
            .children(cover::CAN.then(|| {
                look::button("curtain", Kind::Ghost, "Draw the Curtain", None)
                    .on_click(|_, window, cx| curtain::ask_draw(window, cx))
            }))
            .child(
                look::button("full", Kind::Ghost, "Full screen", Some("F11"))
                    .on_click(|_, window, _| window.toggle_fullscreen()),
            );
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let commits = self.found.shown.iter().flat_map(|(_, _, commits)| commits).take(5).map(|commit| {
            div()
                .flex()
                .gap(px(10.))
                .child(look::muted(ago(commit.at, now)).w(px(32.)).flex_none())
                .child(div().text_size(px(12.)).flex_1().min_w_0().truncate().child(commit.subject.clone()))
        });
        let main = div().flex_1().min_w_0().h_full().flex().flex_col().child(head).child(self.render_city(cx)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .px_4()
                .py(px(10.))
                .border_t_1()
                .border_color(rgb(look::BORDER))
                .children(commits),
        );
        div()
            .size_full()
            .flex()
            .bg(rgb(look::BACKGROUND))
            .text_color(rgb(look::TEXT))
            .text_size(px(13.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, _| this.key(e, window)))
            .child(side)
            .child(main)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commits_age_is_short() {
        assert_eq!([0, 300, 7_200, 200_000].map(|s| ago(1_000_000, 1_000_000 + s)), ["now", "5m", "2h", "2d"]);
    }
}
