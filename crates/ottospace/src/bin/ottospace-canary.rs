//! Canary: a tiny app whose windows ottospace can host in tests, so the tests never touch the
//! user's real windows. Each window records the keys, clicks and scrolls it receives. A control socket
//! reports that record and opens or closes windows on request.
//!
//! One JSON request per line on `$CANARY_SOCKET`, one JSON reply per line:
//! `{"cmd":"state"}`, `{"cmd":"open_window"}`, `{"cmd":"close_window","index":1}`, `{"cmd":"quit"}`.
//! A window that refuses a pane's size: `{"cmd":"open_window","min":[900,700]}` cannot be made
//! smaller than that; `{"cmd":"open_window","fixed":[240,180]}` cannot be resized at all.
//! `{"cmd":"dialog","at":[x,y]}` opens a 700×450 window Accessibility reads as an `AXDialog`
//! (`"subrole":"AXSystemDialog"` another: Zoom's popped-out chat is one).
//! `{"cmd":"retitle","index":0,"title":"Private"}` gives a window another title.
//! `{"cmd":"move","index":0,"to":[x,y]}` and `{"cmd":"recreate","index":0,"at":[x,y]}` put a
//! window, or a new one in its place, anywhere, off screen too. `{"cmd":"hang","ms":8000}` makes
//! the app too busy to answer Accessibility calls for that long. `{"cmd":"minimize","index":0}`
//! puts a window in the Dock: the app runs with none on screen. `{"cmd":"play","path":"x.aiff"}`
//! plays a sound file in the canary's own process; with `"child":true` from a child process
//! (`afplay`), as a browser's or an Electron app's helper plays it; with `"app":true` from a child
//! that is an app ScreenCaptureKit offers (this binary with `CANARY_PLAY`), as Zoom's `aomhost`.
//!
//! File ▸ New Window (⌘N) opens another window, as `open_window` does: an app's own way to a new
//! one. `{"cmd":"edited","index":0,"on":true}` marks a window as having unsaved changes (the dot
//! in its close button), as a document app does: ottospace reads it over Accessibility.
//!
//! With `CANARY_BUTTON` set, the first window has a native button titled "Canary button" in
//! its content: a control its accessibility tree names. Below it, a checkbox "Canary press"
//! (`pressed` in the state: whether it is on) and a disabled one, "Canary disabled"; and a text
//! field (`field` in the state: its value).
//! The state's `visible` and `bars_hidden`: the menu bar and the Dock, as another app sees them.
//! With `CANARY_PATTERN` set, the first window draws stripes one pixel wide, of its display's
//! pixels: columns above, rows below, white on black. A picture of it that is not 1:1 greys them.
//! The state's `scale`: each window's pixels a point.
//! With `CANARY_AX_MANUAL` set (`on` or `off`, its start), the app answers `AXManualAccessibility`
//! as an Electron app does; the state's `manual` says what it holds and how many writes on and
//! off it took.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use gpui::{
    App, Application, Bounds, Context, FocusHandle, KeyBinding, KeyDownEvent, Menu, MenuItem, MouseButton,
    MouseDownEvent, ScrollWheelEvent, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, actions, div,
    prelude::*, px, rgb, size,
};
use serde::Deserialize;
use serde_json::json;

actions!(canary, [NewWindow]);

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    State,
    OpenWindow {
        #[serde(default)]
        min: Option<[f32; 2]>,
        #[serde(default)]
        fixed: Option<[f32; 2]>,
    },
    /// A 700×450 window of a fixed size that Accessibility reads as an `AXDialog`: a settings or
    /// join dialog. Listed with the others. `at`: where its top left goes, as `move` puts it.
    Dialog {
        #[serde(default)]
        at: Option<[f64; 2]>,
        #[serde(default)]
        subrole: Option<String>,
    },
    CloseWindow {
        index: usize,
    },
    Retitle {
        index: usize,
        title: String,
    },
    /// Moves a window's top left to `to`, in Accessibility's coordinates, off screen if asked.
    Move {
        index: usize,
        to: [f64; 2],
    },
    /// Closes a window and opens a new one at `at`, as an app that re-makes its window where
    /// the old one stood.
    Recreate {
        index: usize,
        at: [f64; 2],
    },
    /// Blocks the main thread for `ms` after replying: an app too busy for Accessibility calls.
    Hang {
        ms: u64,
    },
    Minimize {
        index: usize,
    },
    /// Says whether the window has unsaved changes, as a document app does.
    Edited {
        index: usize,
        on: bool,
    },
    /// Plays a sound file: in this process, or in a child (`afplay`, or with `app` this binary).
    Play {
        path: String,
        #[serde(default)]
        child: bool,
        #[serde(default)]
        app: bool,
    },
    Quit,
}

/// The window's `NSView`.
fn ns_view(window: &Window) -> Option<*mut std::ffi::c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::AppKit(appkit) => Some(appkit.ns_view.as_ptr()),
        _ => None,
    }
}

fn move_window(handle: WindowHandle<Canary>, to: [f64; 2], cx: &mut App) {
    let _ = handle.update(cx, |_, window, _| {
        if let Some(view) = ns_view(window) {
            unsafe { ottospace_mac::window::move_to(view, to[0], to[1]) };
        }
    });
}

/// One canary window: shows and records what it receives.
struct Canary {
    title: String,
    keys: Vec<String>,
    /// Click positions in window coordinates.
    clicks: Vec<[f32; 2]>,
    /// The scroll wheel's vertical deltas received, in points, added up.
    wheel: f32,
    /// The scroll wheel events received.
    wheels: u32,
    focus: FocusHandle,
    /// Draws `CANARY_PATTERN`'s stripes.
    pattern: bool,
}

/// `CANARY_PATTERN`'s stripes, in `bounds`: columns in its top half, rows in the bottom, one
/// device pixel each, so neighbouring pixels are white and black.
fn stripes(bounds: Bounds<gpui::Pixels>, window: &mut Window) {
    let scale = window.scale_factor();
    let pixel = px(1.0 / scale);
    let (w, h) = (bounds.size.width, bounds.size.height / 2.0);
    window.paint_quad(gpui::fill(bounds, gpui::black()));
    let white = gpui::white();
    for i in (0..(f32::from(w) * scale) as usize).step_by(2) {
        let at = gpui::point(bounds.origin.x + pixel * i as f32, bounds.origin.y);
        window.paint_quad(gpui::fill(Bounds::new(at, size(pixel, h)), white));
    }
    for i in (0..(f32::from(h) * scale) as usize).step_by(2) {
        let at = gpui::point(bounds.origin.x, bounds.origin.y + h + pixel * i as f32);
        window.paint_quad(gpui::fill(Bounds::new(at, size(w, pixel)), white));
    }
}

impl Render for Canary {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(rgb(0x1f2937))
            .text_color(rgb(0xf9fafb))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                this.keys.push(e.keystroke.key.clone());
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.clicks.push([e.position.x.into(), e.position.y.into()]);
                    cx.notify();
                }),
            )
            .on_scroll_wheel(cx.listener(|this, e: &ScrollWheelEvent, _, cx| {
                this.wheel += f32::from(e.delta.pixel_delta(px(16.)).y);
                this.wheels += 1;
                cx.notify();
            }))
            .child(div().text_xl().child(self.title.clone()))
            .child(format!("keys: {}", self.keys.join(" ")))
            .child(format!("clicks: {}", self.clicks.len()))
            .children(
                self.pattern.then(|| gpui::canvas(|_, _, _| {}, |b, _, w, _| stripes(b, w)).w(px(160.)).h(px(96.))),
            )
    }
}

type Windows = Rc<RefCell<Vec<WindowHandle<Canary>>>>;

thread_local! {
    /// The first window's checkboxes, with `CANARY_BUTTON`: "Canary press", "Canary disabled".
    static CHECKBOXES: RefCell<Vec<ottospace_mac::window::Checkbox>> = const { RefCell::new(Vec::new()) };
    /// Its text field, with `CANARY_BUTTON`.
    static FIELD: RefCell<Option<ottospace_mac::window::Field>> = const { RefCell::new(None) };
}

/// `at`: where its top left goes, as `move` puts it.
fn open(windows: &Windows, min: Option<[f32; 2]>, fixed: Option<[f32; 2]>, at: Option<[f64; 2]>, cx: &mut App) {
    let number = windows.borrow().len() + 1;
    let title = format!("Canary {number}");
    // Stagger the windows so each one is partly visible.
    let offset = px(40. * number as f32);
    let [width, height] = fixed.or(min).unwrap_or([640., 420.]);
    let mut bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    bounds.origin.x += offset;
    bounds.origin.y += offset;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some(title.clone().into()), ..Default::default() }),
        is_resizable: fixed.is_none(),
        window_min_size: min.map(|[width, height]| size(px(width), px(height))),
        // Placed at `at` before it is first seen: nothing reads it where GPUI put it.
        show: at.is_none(),
        ..Default::default()
    };
    let handle = cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus);
            let pattern = number == 1 && std::env::var_os("CANARY_PATTERN").is_some();
            Canary { title, keys: Vec::new(), clicks: Vec::new(), wheel: 0.0, wheels: 0, focus, pattern }
        })
    });
    if let Ok(handle) = handle {
        if number == 1 && std::env::var_os("CANARY_BUTTON").is_some() {
            let _ = handle.update(cx, |_, window, _| {
                if let Some(view) = ns_view(window) {
                    let at = [16., 150., 170., 30.];
                    unsafe { ottospace_mac::window::add_button(view, "Canary button", at) };
                    let add = |title, y, on| unsafe {
                        ottospace_mac::window::add_checkbox(view, title, [16., y, 170., 24.], on)
                    };
                    CHECKBOXES.with_borrow_mut(|boxes| {
                        boxes.extend(add("Canary press", 190., true));
                        boxes.extend(add("Canary disabled", 224., false));
                    });
                    let field = unsafe { ottospace_mac::window::add_field(view, [16., 258., 170., 24.]) };
                    FIELD.with_borrow_mut(|slot| *slot = field);
                }
            });
        }
        windows.borrow_mut().push(handle);
        // A moment later, once GPUI is done placing it: moved, shown, and moved again in case
        // showing it put it on screen.
        if let Some(at) = at {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                let _ = handle.update(cx, |_, window, _| {
                    if let Some(view) = ns_view(window) {
                        unsafe {
                            ottospace_mac::window::move_to(view, at[0], at[1]);
                            ottospace_mac::window::order_front(view);
                            ottospace_mac::window::move_to(view, at[0], at[1]);
                        }
                    }
                });
            })
            .detach();
        }
    }
}

/// Each open window's record and frame `[x, y, w, h]`. Closed windows are dropped from the list.
fn state(windows: &Windows, cx: &mut App) -> String {
    let mut open_windows = Vec::new();
    windows.borrow_mut().retain(|handle| {
        let entry = handle.update(cx, |canary, window, _| {
            let scale = window.scale_factor();
            let b = window.bounds();
            let frame: [f32; 4] = [b.origin.x.into(), b.origin.y.into(), b.size.width.into(), b.size.height.into()];
            // `active`: this window has the keyboard. A test waits for it before typing.
            let active = window.is_window_active();
            // `frame`: as Accessibility has it, global, so a test can tell whether it is on a screen.
            let global = ns_view(window).and_then(|view| unsafe { ottospace_mac::window::frame(view) });
            json!({ "title": canary.title, "keys": canary.keys, "clicks": canary.clicks, "wheel": canary.wheel, "wheels": canary.wheels, "bounds": frame, "frame": global, "active": active, "scale": scale })
        });
        entry.map(|entry| open_windows.push(entry)).is_ok()
    });
    // Whether "Canary press" is on: a press reached it.
    let pressed = CHECKBOXES.with_borrow(|boxes| boxes.first().map(|b| b.on()));
    let field = FIELD.with_borrow(|field| field.as_ref().map(|f| f.value()));
    // As this app sees the system: `visible`, what the menu bar and the Dock leave of the main
    // screen when they show; `bars_hidden`, whether the app in front keeps them away now.
    let visible = ottospace_mac::recovery::screens().main;
    let visible = [visible.x, visible.y, visible.w, visible.h];
    let bars_hidden = ottospace_mac::window::bars_hidden();
    let manual = std::env::var_os("CANARY_AX_MANUAL").map(|_| {
        let (on, ons, offs) = ottospace_mac::window::manual_accessibility();
        json!({ "on": on, "ons": ons, "offs": offs })
    });
    json!({ "ok": true, "windows": open_windows, "pressed": pressed, "field": field, "visible": visible, "bars_hidden": bars_hidden, "manual": manual })
        .to_string()
}

fn serve(calls: &Receiver<(Request, Sender<String>)>, windows: &Windows, cx: &mut App) {
    for (request, reply) in calls.try_iter() {
        match request {
            Request::State => {}
            Request::OpenWindow { min, fixed } => open(windows, min, fixed, None, cx),
            Request::Dialog { at, subrole } => {
                let subrole = subrole.unwrap_or_else(|| "AXDialog".into());
                open(windows, None, Some([700., 450.]), at, cx);
                let handle = windows.borrow().last().copied();
                let _ = handle.map(|handle| {
                    handle.update(cx, |_, window, _| {
                        if let Some(view) = ns_view(window) {
                            unsafe { ottospace_mac::window::set_subrole(view, &subrole) };
                        }
                    })
                });
            }
            Request::CloseWindow { index } => {
                let handle = windows.borrow().get(index).copied();
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }
            Request::Retitle { index, title } => {
                let handle = windows.borrow().get(index).copied();
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |canary, window, cx| {
                        window.set_window_title(&title);
                        canary.title = title;
                        cx.notify();
                    });
                }
            }
            Request::Move { index, to } => {
                let handle = windows.borrow().get(index).copied();
                if let Some(handle) = handle {
                    move_window(handle, to, cx);
                }
            }
            Request::Recreate { index, at } => {
                let handle = windows.borrow().get(index).copied();
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                    open(windows, None, None, Some(at), cx);
                }
            }
            Request::Edited { index, on } => {
                let handle = windows.borrow().get(index).copied();
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |_, window, _| window.set_window_edited(on));
                }
            }
            Request::Minimize { index } => {
                let handle = windows.borrow().get(index).copied();
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |_, window, _| window.minimize_window());
                }
            }
            Request::Play { path, app: true, .. } => {
                let me = std::env::current_exe().expect("the canary's path");
                let _ = std::process::Command::new(me).env_remove("CANARY_SOCKET").env("CANARY_PLAY", &path).spawn();
            }
            Request::Play { path, child: false, .. } => {
                // A sound that does not play fails the request, not the test's measure later.
                if !ottospace_mac::app_audio::play(&path) {
                    let _ = reply.send(json!({ "ok": false, "error": "the sound did not play" }).to_string());
                    continue;
                }
            }
            Request::Play { path, child: true, .. } => {
                let _ = std::process::Command::new("/usr/bin/afplay").arg(&path).spawn();
            }
            Request::Hang { ms } => {
                let _ = reply.send(state(windows, cx));
                std::thread::sleep(Duration::from_millis(ms.min(30_000)));
                continue;
            }
            Request::Quit => {
                let _ = reply.send(json!({ "ok": true }).to_string());
                // Quit a moment later, so the connection thread can write the reply first.
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                    let _ = cx.update(|cx| cx.quit());
                })
                .detach();
                return;
            }
        }
        let _ = reply.send(state(windows, cx));
    }
}

fn listen(path: String, calls: Sender<(Request, Sender<String>)>) {
    // Remove only a stale socket, never some other file the path names.
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_socket()) {
        let _ = std::fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path).expect("bind $CANARY_SOCKET");
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let calls = calls.clone();
            std::thread::spawn(move || handle(stream, calls));
        }
    });
}

fn handle(stream: UnixStream, calls: Sender<(Request, Sender<String>)>) {
    let Ok(mut out) = stream.try_clone() else { return };
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        let reply = match serde_json::from_str(&line) {
            Ok(request) => {
                let (reply, answer) = channel();
                if calls.send((request, reply)).is_err() {
                    return;
                }
                answer.recv().unwrap_or_else(|_| json!({ "ok": false }).to_string())
            }
            Err(err) => json!({ "ok": false, "error": err.to_string() }).to_string(),
        };
        if writeln!(out, "{reply}").is_err() {
            return;
        }
    }
}

fn main() {
    // The child of a `play` with `app`: plays, then ends.
    if let Ok(path) = std::env::var("CANARY_PLAY") {
        std::process::exit(if ottospace_mac::app_audio::play_as_app(&path) { 0 } else { 1 });
    }
    let (calls, requests) = channel();
    if let Ok(path) = std::env::var("CANARY_SOCKET") {
        listen(path, calls);
    }
    Application::new().run(move |cx: &mut App| {
        if let Ok(start) = std::env::var("CANARY_AX_MANUAL") {
            ottospace_mac::window::answer_manual_accessibility(start == "on");
        }
        let windows: Windows = Rc::default();
        open(&windows, None, None, None, cx);
        // File ▸ New Window, ⌘N: the menu item ottospace's "New window" presses.
        let menu_windows = windows.clone();
        cx.on_action(move |_: &NewWindow, cx| open(&menu_windows, None, None, None, cx));
        cx.bind_keys([KeyBinding::new("cmd-n", NewWindow, None)]);
        let file = Menu { name: "File".into(), items: vec![MenuItem::action("New Window", NewWindow)] };
        cx.set_menus(vec![Menu { name: "Canary".into(), items: vec![] }, file]);
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                if cx.update(|cx| serve(&requests, &windows, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.activate(true);
    });
}
