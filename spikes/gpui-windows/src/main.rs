//! Spike: an opaque backdrop window, then a full-screen overlay over it (transparent, click-through,
//! non-activating, topmost) drawing a cursor glyph moving between two points. On Windows it
//! prints what it verified (`probe:` lines), clicks through the overlay onto the backdrop, and
//! quits after `SPIKE_SECONDS` (default 10). Screenshots are the workflow's.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    App, Application, Bounds, Context, MouseButton, PathBuilder, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, canvas, div, point, prelude::*, px, rgb, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The backdrop saw a left click: one that went through the overlay.
static CLICKED: AtomicBool = AtomicBool::new(false);

struct Backdrop;

impl Render for Backdrop {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x1f8a70))
            .on_mouse_down(MouseButton::Left, |_, _, _| CLICKED.store(true, Ordering::SeqCst))
    }
}

/// The overlay: nothing but the glyph, gliding from `A` to `B` and back every 2 s.
struct Ghost {
    start: Instant,
}

const A: (f32, f32) = (220., 220.);
const B: (f32, f32) = (760., 520.);

impl Render for Ghost {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        window.request_animation_frame();
        let t = (self.start.elapsed().as_secs_f32() / 2.0) % 2.0;
        let t = if t > 1.0 { 2.0 - t } else { t };
        let t = t * t * (3.0 - 2.0 * t);
        let at = point(px(A.0 + (B.0 - A.0) * t), px(A.1 + (B.1 - A.1) * t));
        div().size_full().child(canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                // An arrow cursor, 1.5x: tip at `at`.
                let arrow = [(0., 0.), (0., 25.), (6., 19.), (11., 30.), (15., 28.), (10., 18.), (18., 18.)];
                let mut path = PathBuilder::fill();
                for (i, (x, y)) in arrow.iter().enumerate() {
                    let p = point(at.x + px(x * 1.5), at.y + px(y * 1.5));
                    if i == 0 { path.move_to(p) } else { path.line_to(p) }
                }
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(0xff6a00));
                }
            },
        ))
    }
}

/// The native window's handle, as an integer: 0 if not Win32.
fn hwnd(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

fn main() {
    let seconds: u64 = std::env::var("SPIKE_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
    Application::new().run(move |cx: &mut App| {
        let Some(display) = cx.primary_display() else {
            println!("probe: no display");
            return cx.quit();
        };
        let backdrop_bounds = Bounds { origin: point(px(100.), px(100.)), size: size(px(900.), px(600.)) };
        let backdrop = cx
            .open_window(
                WindowOptions { window_bounds: Some(WindowBounds::Windowed(backdrop_bounds)), ..Default::default() },
                |_, cx| cx.new(|_| Backdrop),
            )
            .expect("backdrop");
        let overlay = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(display.bounds())),
                    display_id: Some(display.id()),
                    titlebar: None,
                    window_background: WindowBackgroundAppearance::Transparent,
                    focus: false,
                    // Shown natively once its styles are set: GPUI's own show activates it.
                    show: cfg!(not(windows)),
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    ..Default::default()
                },
                |_, cx| cx.new(|_| Ghost { start: Instant::now() }),
            )
            .expect("overlay");
        let backdrop_hwnd = backdrop.update(cx, |_, window, _| hwnd(window)).unwrap_or(0);
        let (overlay_hwnd, scale) =
            overlay.update(cx, |_, window, _| (hwnd(window), window.scale_factor())).unwrap_or((0, 0.0));
        println!("probe: built and opened; display {:?}, gpui scale factor {scale}", display.bounds());
        native::overlay(overlay_hwnd);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            native::probe(overlay_hwnd, backdrop_hwnd);
            cx.background_executor().timer(Duration::from_millis(800)).await;
            println!("probe: backdrop got the click through the overlay: {}", CLICKED.load(Ordering::SeqCst));
            native::foreground(overlay_hwnd, backdrop_hwnd, "after the click");
            cx.background_executor().timer(Duration::from_secs(seconds.saturating_sub(4))).await;
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

#[cfg(windows)]
mod native {
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST,
        LWA_ALPHA, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetCursorPos, SetLayeredWindowAttributes,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        WindowFromPoint,
    };

    fn h(raw: isize) -> HWND {
        raw as HWND
    }

    /// Click-through (layered + transparent), never activated, topmost: what GPUI's options lack.
    pub(crate) fn overlay(raw: isize) {
        unsafe {
            let ex = GetWindowLongPtrW(h(raw), GWL_EXSTYLE);
            let add = (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST) as isize;
            SetWindowLongPtrW(h(raw), GWL_EXSTYLE, ex | add);
            // A layered window shows nothing until given its attributes: fully opaque, per-pixel alpha kept.
            let layered = SetLayeredWindowAttributes(h(raw), 0, 255, LWA_ALPHA);
            let topmost = SetWindowPos(h(raw), HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            ShowWindow(h(raw), SW_SHOWNOACTIVATE);
            println!(
                "probe: ex style {ex:#x} -> {:#x}; layered attrs ok {}; topmost ok {}",
                ex | add,
                layered != 0,
                topmost != 0
            );
        }
    }

    pub(crate) fn foreground(overlay: isize, backdrop: isize, when: &str) {
        let fg = unsafe { GetForegroundWindow() } as isize;
        println!(
            "probe: foreground {when}: overlay {}, backdrop {}, other {}",
            fg == overlay,
            fg == backdrop,
            fg != overlay && fg != backdrop
        );
    }

    /// What the window manager says, then a real click at the backdrop's middle, under the overlay.
    pub(crate) fn probe(overlay: isize, backdrop: isize) {
        unsafe {
            let ex = GetWindowLongPtrW(h(overlay), GWL_EXSTYLE) as u32;
            println!(
                "probe: overlay ex style {ex:#x}: layered {}, transparent {}, noactivate {}, topmost {}",
                ex & WS_EX_LAYERED != 0,
                ex & WS_EX_TRANSPARENT != 0,
                ex & WS_EX_NOACTIVATE != 0,
                ex & WS_EX_TOPMOST != 0
            );
            println!("probe: dpi overlay {}, backdrop {}", GetDpiForWindow(h(overlay)), GetDpiForWindow(h(backdrop)));
            foreground(overlay, backdrop, "after showing");
            let mut rect: RECT = std::mem::zeroed();
            GetWindowRect(h(backdrop), &mut rect);
            let mid = POINT { x: (rect.left + rect.right) / 2, y: (rect.top + rect.bottom) / 2 };
            let hit = GetAncestor(WindowFromPoint(mid), GA_ROOT) as isize;
            println!(
                "probe: hit test at the backdrop's middle ({}, {}): overlay {}, backdrop {}",
                mid.x,
                mid.y,
                hit == overlay,
                hit == backdrop
            );
            SetCursorPos(mid.x, mid.y);
            let click = |flags| INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 },
                },
            };
            let inputs = [click(MOUSEEVENTF_LEFTDOWN), click(MOUSEEVENTF_LEFTUP)];
            let sent = SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
            println!("probe: clicked ({sent} inputs sent)");
        }
    }
}

#[cfg(not(windows))]
mod native {
    pub(crate) fn overlay(_: isize) {
        println!("probe: not Windows: no native styles");
    }
    pub(crate) fn foreground(_: isize, _: isize, _: &str) {}
    pub(crate) fn probe(_: isize, _: isize) {}
}
