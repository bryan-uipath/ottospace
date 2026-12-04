//! Comment anywhere, the shell's half (`docs/ai/comment-anywhere.md`): a clear panel over every
//! display while the core's comment mode is on, the window under the pointer and its tree, the
//! outline of the block the core chose, and the picture of the window a click took. Read-only:
//! nothing in another app is pressed, set or moved. In a test run no panel opens and no real
//! window is read: `comment_fixture` stands for the screen, `comment_input` for the user's hand.

use gpui::{
    AnyElement, AnyView, Context, MouseButton, ScrollWheelEvent, Window, actions, div, prelude::*, px, rgb, rgba,
};
use ottospace_core::ax::{Frame, Node};
use ottospace_core::block::{self, Listed};
use ottospace_core::capture::Source;
use ottospace_core::model::comment::ScreenWindow;
use ottospace_core::{Action, Origin, rules, theme};
use ottospace_mac::hotkey::{self, CommentKey};
use ottospace_mac::{ax, on_screen as screen};
use serde::Deserialize;

use crate::{Tooltip, Workspace, ax_debug, collect, config, float_panel, now_ms};

actions!(ottospace, [CommentAnywhere]);

/// A made-up window on screen in a test run (`comment_fixture`), frontmost first.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct FixtureWindow {
    pub(crate) id: u32,
    pub(crate) frame: Frame,
    pub(crate) app: String,
    #[serde(default)]
    pub(crate) title: String,
    pub(crate) tree: Node,
}

/// The user's hand over the panels, in a test run (`comment_input`): the pointer at, a key, a click.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Input {
    At([f64; 2]),
    Key(Key),
    /// `left` takes, `right` ends.
    Click(Click),
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Key {
    Escape,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Click {
    Left,
    Right,
}

/// The process a fixture's windows belong to: never ottospace's.
const FIXTURE_PID: i32 = 1;

/// What the shell holds while comment mode is on.
#[derive(Default)]
pub(crate) struct Comments {
    /// One panel a display, over all of it.
    panels: Vec<float_panel::Panel>,
    /// The displays the panels cover, global points.
    covers: Vec<Frame>,
    /// Where the pointer was last told to the core.
    last: Option<[f64; 2]>,
    /// The window last found under it, its title asked once.
    known: Option<ScreenWindow>,
    /// The outline the panels last drew.
    drawn: Option<Frame>,
    pub(crate) fixture: Option<Vec<FixtureWindow>>,
}

impl Workspace {
    /// 💬: comment mode, as the user's (`origin`). `Err`: why nothing starts.
    pub(crate) fn comment_start(
        &mut self,
        origin: Origin,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let action = Action::CommentStart {
            draft: format!("draft-{}-{}", std::process::id(), now_ms()),
            word: collect::new_word().ok_or("comment: the system's random source could not be read")?,
            images: config::live().capture.keep_images && config::materials_dir().is_some(),
        };
        if let Some(why) = self.model.refusal(&action, origin) {
            return Err(why.into());
        }
        self.dispatch(action, origin, window, cx);
        Ok(())
    }

    /// `Effect::CommentOverlay`: the panels and the keys of comment mode, or none.
    pub(crate) fn comment_overlay(&mut self, on: bool, cx: &mut Context<Self>) {
        let test_run = std::env::var_os("OTTOSPACE_E2E").is_some();
        if !test_run {
            hotkey::comment_keys(on);
        }
        self.comments.covers = match on && !test_run {
            true => self.model.displays().iter().map(|display| display.frame).collect(),
            false => Vec::new(),
        };
        if !on {
            (self.comments.last, self.comments.known, self.comments.drawn) = (None, None, None);
        }
        self.sync_comment_panels(true, cx);
    }

    /// Opens, moves, draws again or closes the panels, as the displays covered say.
    fn sync_comment_panels(&mut self, redraw: bool, cx: &mut Context<Self>) {
        let wanted = self.comments.covers.len().max(self.comments.panels.len());
        self.comments.panels.resize_with(wanted, float_panel::Panel::default);
        for at in 0..wanted {
            let want = self.comments.covers.get(at).copied();
            let slot: float_panel::Slot = |ws, at| &mut ws.comments.panels[at];
            self.comments.panels[at].sync(want, redraw, at, Self::draw_comment_panel, slot, cx);
        }
    }

    /// Each tick while comment mode is on: its keys from any app, the pointer, the outline.
    pub(crate) fn comment_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.model.comment.is_none() {
            return;
        }
        let key = hotkey::take_comment_key().map(|key| match key {
            CommentKey::Escape => Key::Escape,
            CommentKey::Up => Key::Up,
            CommentKey::Down => Key::Down,
        });
        if let Some(key) = key {
            self.comment_input(Input::Key(key), window, cx);
        }
        if std::env::var_os("OTTOSPACE_E2E").is_none()
            && let Some(at) = screen::pointer()
        {
            self.comment_input(Input::At(at), window, cx);
        }
    }

    /// The user's hand in comment mode: the pointer, a key, a click.
    pub(crate) fn comment_input(&mut self, input: Input, window: &Window, cx: &mut Context<Self>) {
        let action = match input {
            Input::At(at) if self.comments.last == Some(at) => return,
            Input::At(at) => {
                self.comments.last = Some(at);
                Action::CommentPoint { at, window: self.window_under(at) }
            }
            Input::Key(Key::Escape) | Input::Click(Click::Right) => Action::CommentEnd,
            Input::Key(Key::Up) => Action::CommentWiden,
            Input::Key(Key::Down) => Action::CommentNarrow,
            Input::Click(Click::Left) => Action::CommentTake,
        };
        self.dispatch(action, Origin::User, window, cx);
        // The outline moved: the panels draw it again.
        let outline = self.model.comment.as_ref().and_then(|c| c.outline.as_ref()).map(|o| o.frame);
        if outline != self.comments.drawn && self.model.comment.is_some() {
            self.comments.drawn = outline;
            self.sync_comment_panels(true, cx);
        }
        cx.notify();
    }

    /// The frontmost ordinary window under `at` that is not ottospace's (the panels are), with
    /// its app, title and whether the window rules leave it alone. Its title is asked once.
    fn window_under(&mut self, at: [f64; 2]) -> Option<ScreenWindow> {
        let own = std::process::id() as i32;
        let listed: Vec<Listed> = match &self.comments.fixture {
            Some(windows) => {
                let listed = |w: &FixtureWindow| Listed { id: w.id, pid: FIXTURE_PID, layer: 0, frame: w.frame };
                windows.iter().map(listed).collect()
            }
            None if std::env::var_os("OTTOSPACE_E2E").is_some() => Vec::new(),
            None => screen::windows(),
        };
        let found = block::front_at(&listed, at, own)?;
        if let Some(known) = self.comments.known.as_ref().filter(|k| k.id == found.id && k.frame == found.frame) {
            return Some(known.clone());
        }
        let under = match &self.comments.fixture {
            Some(windows) => {
                let w = windows.iter().find(|w| w.id == found.id)?;
                let source = Source::App { name: w.app.clone(), bundle: None, title: w.title.clone() };
                ScreenWindow { id: w.id, pid: found.pid, frame: w.frame, source, ignored: false }
            }
            None => read_under(found),
        };
        self.comments.known = Some(under.clone());
        Some(under)
    }

    /// `Effect::CommentRead`: the window's tree, read off the main thread with the read-only
    /// reader, answered as `Action::CommentTree`. `"capture": {"ax": false}` reads none.
    pub(crate) fn comment_read(&mut self, id: u32, pid: i32, read: u64, window: &Window, cx: &mut Context<Self>) {
        let fixture =
            self.comments.fixture.as_ref().map(|windows| windows.iter().find(|w| w.id == id).map(|w| w.tree.clone()));
        if fixture.is_none() && !config::live().capture.ax {
            return;
        }
        let work = cx.background_executor().spawn(async move {
            match fixture {
                Some(tree) => tree.map(|root| (root, false)),
                None => ax_debug::read_window(pid, id).ok().map(|(_, tree)| {
                    let cut = tree.truncated;
                    (tree.root, cut.depth || cut.nodes || cut.timeout)
                }),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some((root, truncated)) = work.await else { return };
            let action = Action::CommentTree { window: id, read, root, truncated };
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(action, Origin::System, window, cx);
                let outline = this.model.comment.as_ref().and_then(|c| c.outline.as_ref()).map(|o| o.frame);
                this.comments.drawn = outline;
                this.sync_comment_panels(true, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `Effect::CommentShot`: one picture of window `id` (ScreenCaptureKit, that window alone),
    /// held for the box's pill and kept in the draft's folder; answered as `CaptureTaken`. A
    /// test run takes none.
    pub(crate) fn comment_shot(
        &mut self,
        draft: &str,
        n: u32,
        id: u32,
        [w, h]: [f64; 2],
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let scale = f64::from(window.scale_factor());
        let (pw, ph) = ((w * scale).round().max(1.0) as usize, (h * scale).round().max(1.0) as usize);
        let images = self.model.capture.as_ref().is_some_and(|bar| bar.images);
        let dir = collect::draft_dir(draft).filter(|_| images);
        let real = std::env::var_os("OTTOSPACE_E2E").is_none();
        let work = cx.background_executor().spawn(async move {
            let rgba = ottospace_mac::capture::window_rgba(id, pw, ph).ok().filter(|_| real)?;
            let png = ottospace_mac::image::png_from_rgba(pw, ph, &rgba)?;
            let failed = dir.as_ref().and_then(|dir| config::write_private(dir, &format!("{n}.png"), &png).err());
            Some((png, failed))
        });
        let draft = draft.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let shot = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let picture = shot.is_some();
                if let Some((png, failed)) = shot {
                    let png = Some(collect::png_image(png));
                    this.shots.insert(n, collect::Shot { frozen: collect::Frozen::Blank, png, scale });
                    if let Some(err) = failed {
                        this.error = Some(format!("comment: could not keep the picture: {err}"));
                    }
                }
                let taken = Action::CaptureTaken { draft, material: n, picture, stale: false };
                this.dispatch(taken, Origin::System, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 💬 in the status bar, while the flag is on: comment mode, as the user's click.
    pub(crate) fn comment_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let on = self.model.comment.is_some();
        let button = div()
            .id("status-comment")
            .relative()
            .flex_none()
            .cursor_pointer()
            .text_color(rgb(if on { theme::PRIMARY } else { theme::MUTED }))
            .child("💬")
            .child(self.controls.mark("status:comment"))
            .tooltip(|_, cx| {
                AnyView::from(cx.new(|_| Tooltip("Comment on any window: pick a block, file a task".into())))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.error = this.comment_start(this.input, window, cx).err();
                cx.notify();
            }));
        self.on(ottospace_core::features::Feature::CommentAnywhere).then(|| button.into_any_element())
    }

    /// A panel over display `at`: a faint wash, the outline of the block a click takes, and
    /// on the main display what the keys do. A click takes it, a right click or Esc ends, the
    /// wheel sizes it.
    fn draw_comment_panel(&mut self, at: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(cover) = self.comments.covers.get(at).copied() else { return div().into_any_element() };
        let outline = self.model.comment.as_ref().and_then(|c| c.outline.as_ref()).map(|o| o.frame);
        let outline = outline.filter(|f| f.intersects(&cover)).map(|f| {
            let (x, y) = ((f.x - cover.x) as f32, (f.y - cover.y) as f32);
            div()
                .absolute()
                .left(px(x - 2.))
                .top(px(y - 2.))
                .w(px(f.w as f32 + 4.))
                .h(px(f.h as f32 + 4.))
                .rounded(px(theme::RADIUS_SM))
                .border_2()
                .border_color(rgb(theme::PRIMARY))
                .bg(rgba((theme::PRIMARY << 8) | 0x1a))
        });
        let reading = self.model.comment.as_ref().is_some_and(|c| c.reading);
        let words = if reading { "Comment · reading…" } else { "Comment · click a block · ↑↓ size · Esc" };
        let pill = (at == 0).then(|| {
            div().absolute().top(px(12.)).w_full().flex().justify_center().child(
                div()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(rgb(theme::RAISED))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .text_xs()
                    .text_color(rgb(theme::TEXT))
                    .child(words),
            )
        });
        div()
            .id(("comment-panel", at))
            .size_full()
            .relative()
            .bg(rgba(0x0000_0008))
            .cursor_crosshair()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.comment_input(Input::Click(Click::Left), window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| this.comment_input(Input::Click(Click::Right), window, cx)),
            )
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, window, cx| {
                let dy = f32::from(event.delta.pixel_delta(px(16.)).y);
                if dy.abs() >= 1. {
                    let key = if dy > 0. { Key::Up } else { Key::Down };
                    this.comment_input(Input::Key(key), window, cx);
                }
            }))
            .children(outline)
            .children(pill)
            .into_any_element()
    }
}

/// A real window found under the pointer: its app's name and bundle, its title (asked with a
/// short wait), and whether a rule ignores it.
fn read_under(found: Listed) -> ScreenWindow {
    let (bundle, name) = ax::app_identity(found.pid);
    let name = name.or_else(|| ottospace_mac::capture::name_of(found.pid)).unwrap_or_default();
    let facts = ax::Window::find(found.pid, found.id).map(|w| {
        w.quick(|w| {
            (w.title().unwrap_or_default(), w.subrole().unwrap_or_else(|| "AXStandardWindow".into()), w.identifier())
        })
    });
    let (title, subrole, identifier) = facts.unwrap_or_default();
    let window = rules::Facts {
        app: &name,
        bundle: bundle.as_deref(),
        title: &title,
        subrole: &subrole,
        identifier: identifier.as_deref(),
    };
    let ignored = rules::ignores(&config::live().windows, &window);
    let source = Source::App { name: name.clone(), bundle: bundle.clone(), title: title.clone() };
    ScreenWindow { id: found.id, pid: found.pid, frame: found.frame, source, ignored }
}
