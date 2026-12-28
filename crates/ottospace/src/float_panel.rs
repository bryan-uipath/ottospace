//! A floating panel: a small borderless window of ottospace's over a live app's window, for what
//! must stay in view there (a card of the toast). Non-activating: it never takes the keyboard or
//! brings ottospace forward, and a click on it reaches what it draws. It is sized to what it
//! draws, so a click beside that goes to the window under it: what has gaps takes a panel a
//! piece. Generic: the workspace draws it (`Draw`) and says where it goes; what to show, and
//! when, is the caller's.

use gpui::{
    AnyElement, AnyView, AnyWindowHandle, Bounds, Context, Entity, Render, StyleRefinement, WeakEntity, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, point, prelude::*, px, size,
};
use ottospace_core::ax::Frame;
use ottospace_core::cadence;
use ottospace_core::model::city::At;

use crate::{Marks, Workspace, ns_view};

/// Draws the content of the caller's panel `at`, in the panel's window.
pub(crate) type Draw = fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>) -> AnyElement;
/// The panel `at` of those a workspace keeps for one use.
pub(crate) type Slot = fn(&mut Workspace, usize) -> &mut Panel;
/// A key (`"enter"`, no modifier) pressed while the panel is key: true if the workspace took it.
/// A ⌘ key in a panel that takes text.
pub(crate) type Typed = fn(&mut Workspace, &gpui::Keystroke, &mut Window, &mut Context<Workspace>);
pub(crate) type Keys = fn(&mut Workspace, &str, &mut Window, &mut Context<Workspace>) -> bool;

/// The panel's root: the workspace draws it.
struct View {
    ws: WeakEntity<Workspace>,
    draw: Draw,
    at: usize,
    /// A redraw is on its way (`backdrop_told`).
    waits: bool,
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (draw, at) = (self.draw, self.at);
        let drawn = self.ws.update(cx, |ws, cx| draw(ws, at, window, cx));
        drawn.unwrap_or_else(|_| div().into_any_element())
    }
}

/// The backdrop's root: `View` drawn again only when told (`backdrop_told`). GPUI draws a window again whenever
/// an entity it read changes, here the workspace: at each key.
struct Backdrop(Entity<View>);

impl Render for Backdrop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        AnyView::from(self.0.clone()).cached(StyleRefinement::default().size_full())
    }
}

/// The workspace changed: the backdrop is drawn again, a little later while the person types in the main window,
/// unless its city's camera moves (`]t`), or a pane is there: it may be what they type in.
fn backdrop_told(view: &mut View, cx: &mut Context<View>) {
    if view.ws.upgrade().is_some_and(|ws| ws.read(cx).city_easing(At::Rail) || ws.read(cx).model.stage().is_some()) {
        return cx.notify();
    }
    if view.waits {
        return;
    }
    let since = ottospace_mac::app_input::last().map(|at| at.elapsed());
    if !cadence::backdrop_waits(since) {
        return cx.notify();
    }
    view.waits = true;
    cx.spawn(async move |view, cx| {
        cx.background_executor().timer(cadence::BACKDROP_TYPING).await;
        let _ = view.update(cx, |view, cx| {
            view.waits = false;
            cx.notify();
        });
    })
    .detach();
}

/// One panel: closed, opening, or open at `frame`.
#[derive(Default)]
pub(crate) struct Panel {
    handle: Option<AnyWindowHandle>,
    opening: bool,
    /// Where it is, in Accessibility's coordinates (global, from the main screen's top left).
    frame: Option<Frame>,
    /// Where its parts are drawn, from the panel's top left.
    pub(crate) marks: Marks,
    /// One of the Curtain's (`ottospace_mac::window::curtain_panel`): else over a live app.
    pub(crate) cover: bool,
    /// The side rail's (`ottospace_mac::window::rail_panel`): on every Space, over full screen too.
    pub(crate) rail: bool,
    /// Its window level, set before it opens: else the floating one.
    pub(crate) level: Option<i64>,
    /// The side rail's code: under every app's window (`ottospace_mac::window::backdrop_panel`).
    pub(crate) backdrop: bool,
    /// The side rail's, it takes clicks from the start; it is drawn again whenever the workspace is
    /// (the backdrop: `backdrop_told`).
    pub(crate) clicks: bool,
    /// Keys it takes while key (Ask's ↵ and Esc), set before it opens.
    pub(crate) keys: Option<Keys>,
    /// It takes text: every ⌘ key pressed in it (the rest reach its own handlers), and it is drawn
    /// again as `clicks` says.
    pub(crate) typed: Option<Typed>,
    /// Every key pressed in it, caught before ottospace's bindings: ⌘Q meant for the app under it
    /// never quits ottospace.
    intercept: Option<gpui::Subscription>,
    /// The theme it was drawn with (`look::id`).
    theme: usize,
}

impl Panel {
    /// Where it shows, while it is open or opening.
    pub(crate) fn frame(&self) -> Option<Frame> {
        self.frame.filter(|_| self.handle.is_some() || self.opening)
    }

    /// Its window, while open.
    pub(crate) fn handle(&self) -> Option<AnyWindowHandle> {
        self.handle
    }

    /// Where it shows, once it has drawn what it shows (its marks noted).
    pub(crate) fn drawn(&self) -> Option<Frame> {
        self.frame.filter(|_| self.handle.is_some() && !self.marks.borrow().is_empty())
    }

    /// Drawn again after the step, a backdrop kept as it was drawn too.
    pub(crate) fn redraw(&self, cx: &mut Context<Workspace>) {
        if let Some(handle) = self.handle {
            cx.defer(move |cx| drop(handle.update(cx, |_, window, _| window.refresh())));
        }
    }

    /// Open at `want`, moved there, or closed (`None`); drawn again with `redraw`. Windows open
    /// and close after the step, outside the update that asks.
    pub(crate) fn sync(
        &mut self,
        want: Option<Frame>,
        redraw: bool,
        at: usize,
        draw: Draw,
        slot: Slot,
        cx: &mut Context<Workspace>,
    ) {
        let Some(frame) = want else {
            self.frame = None;
            // Opened again, it has drawn nothing yet.
            self.marks.borrow_mut().clear();
            self.intercept = None;
            if let Some(handle) = self.handle.take() {
                cx.defer(move |cx| drop(handle.update(cx, |_, window, _| window.remove_window())));
            }
            return;
        };
        let moved = self.frame != Some(frame);
        // Another theme: drawn again, whatever it shows.
        let redraw = redraw | (std::mem::replace(&mut self.theme, crate::look::id()) != crate::look::id());
        self.frame = Some(frame);
        match self.handle {
            Some(handle) if moved || redraw => {
                if moved {
                    place(handle, frame, cx);
                }
                self.redraw(cx);
            }
            Some(_) => {}
            None if !self.opening => {
                self.opening = true;
                let ws = cx.entity().downgrade();
                cx.defer(move |cx| open(ws, frame, at, draw, slot, cx));
            }
            None => {}
        }
    }
}

/// Moves the panel's window to `frame`, from a task: outside any update, so AppKit's resize
/// reaches GPUI and it lays the panel out at its new size. From inside one GPUI misses it.
fn place(handle: AnyWindowHandle, frame: Frame, cx: &mut gpui::App) {
    cx.spawn(async move |cx| {
        let view = handle.update(cx, |_, window, _| ns_view(window)).ok().flatten();
        if let Some(view) = view {
            // SAFETY: GPUI's own view of a live window, on the main thread.
            unsafe { ottospace_mac::window::set_frame(view, frame) };
        }
    })
    .detach();
}

fn open(ws: WeakEntity<Workspace>, frame: Frame, at: usize, draw: Draw, slot: Slot, cx: &mut gpui::App) {
    let bounds = Bounds {
        origin: point(px(frame.x as f32), px(frame.y as f32)),
        size: size(px(frame.w as f32), px(frame.h as f32)),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: true,
        // A non-activating panel (GPUI's pop-up), floated as a hosted window is (`place`).
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let view = ws.clone();
    let kind = ws.update(cx, |ws, _| {
        let panel = slot(ws, at);
        (panel.cover, panel.rail, panel.backdrop, panel.clicks, panel.level, panel.keys, panel.typed)
    });
    let (cover, rail, backdrop, clicks, level, keys, typed) = kind.unwrap_or_default();
    let content = move |cx: &mut gpui::App| {
        cx.new(|cx| {
            if let Some(ws) = view.upgrade().filter(|_| typed.is_some() || clicks || cover) {
                // The Curtain's, while it shows a city: its pictures and agents come with the workspace's frames.
                let shows = move |ws: &Workspace| !cover || ws.cover_city(at);
                cx.observe(&ws, move |view, ws, cx| match backdrop {
                    true => backdrop_told(view, cx),
                    false if shows(ws.read(cx)) => cx.notify(),
                    false => {}
                })
                .detach();
            }
            View { ws: view, draw, at, waits: false }
        })
    };
    let handle: Option<AnyWindowHandle> = if backdrop {
        let root = |_: &mut Window, cx: &mut gpui::App| {
            let view = content(cx);
            cx.new(|_| Backdrop(view))
        };
        cx.open_window(options, root).ok().map(Into::into)
    } else {
        cx.open_window(options, |_, cx| content(cx)).ok().map(Into::into)
    };
    let intercept = handle.zip(keys).map(|(handle, keys)| {
        let ws = ws.clone();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle {
                return;
            }
            let plain = event.keystroke.modifiers == gpui::Modifiers::default();
            let key = event.keystroke.key.clone();
            if plain {
                let _ = ws.update(cx, |ws, cx| keys(ws, &key, window, cx));
            }
            cx.stop_propagation();
        })
    });
    let typing = handle.zip(typed).map(|(handle, typed)| {
        let ws = ws.clone();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == handle && event.keystroke.modifiers.platform {
                let _ = ws.update(cx, |ws, cx| typed(ws, &event.keystroke, window, cx));
                cx.stop_propagation();
            }
        })
    });
    let intercept = intercept.or(typing);
    if let Some(handle) = handle {
        let _ = handle.update(cx, |_, window, _| {
            if let Some(view) = ns_view(window) {
                // SAFETY: GPUI's own view, on the main thread. Over other apps' windows, then placed.
                match (cover, rail) {
                    (true, _) => unsafe { ottospace_mac::window::curtain_panel(view) },
                    (_, true) => unsafe {
                        ottospace_mac::window::rail_panel(view);
                        // One that takes text takes clicks.
                        ottospace_mac::window::click_through(view, typed.is_none() && !clicks);
                        if backdrop {
                            ottospace_mac::window::backdrop_panel(view);
                        }
                    },
                    _ => unsafe { ottospace_mac::window::float_panel(view) },
                }
                // Ask's: its card draws its own edge.
                if keys.is_some() {
                    // SAFETY: as above.
                    unsafe { ottospace_mac::window::bare_panel(view) };
                }
                if let Some(level) = level {
                    // SAFETY: as above.
                    unsafe { ottospace_mac::window::curtain_level(view, level) };
                }
            }
        });
        place(handle, frame, cx);
    }
    let _ = ws.update(cx, |ws, cx| {
        let panel = slot(ws, at);
        panel.opening = false;
        match (handle, panel.frame) {
            (Some(handle), Some(now)) => {
                panel.handle = Some(handle);
                panel.intercept = intercept;
                // Moved while it opened.
                if now != frame {
                    place(handle, now, cx);
                }
            }
            // Not wanted any more, or no window: none is kept.
            (Some(handle), None) => cx.defer(move |cx| drop(handle.update(cx, |_, window, _| window.remove_window()))),
            (None, _) => panel.frame = None,
        }
        cx.notify();
    });
}
