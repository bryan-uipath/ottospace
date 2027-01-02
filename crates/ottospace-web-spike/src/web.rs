use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cef::{args::Args, *};
use gpui::{
    App as Gpui, AppContext as _, Application, Bounds, Context, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    Render, RenderImage, ScrollWheelEvent, Styled, TitlebarOptions, Window, WindowBounds, WindowOptions, canvas, div,
    px, rgb, size,
};

/// Chromium's least pump rate, as its own sample's.
const PUMP: Duration = Duration::from_millis(4);

/// A page as last painted.
#[derive(Default)]
struct Frame {
    /// In points.
    size: (i32, i32),
    scale: f32,
    /// Its pixels, BGRA, and their size.
    pixels: Option<(Vec<u8>, u32, u32)>,
    paints: u32,
    title: String,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Frame>>);

wrap_app! {
    struct Host;

    impl App {
        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            None
        }
    }
}

wrap_render_handler! {
    struct Painter { frame: Shared }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            let Some(rect) = rect else { return };
            let (width, height) = self.frame.0.borrow().size;
            (rect.width, rect.height) = (width.max(1), height.max(1));
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> ::std::os::raw::c_int {
            let Some(info) = info else { return 0 };
            let frame = self.frame.0.borrow();
            info.device_scale_factor = frame.scale;
            info.rect = Rect { x: 0, y: 0, width: frame.size.0.max(1), height: frame.size.1.max(1) };
            info.available_rect = info.rect.clone();
            1
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: ::std::os::raw::c_int,
            height: ::std::os::raw::c_int,
        ) {
            // A `<select>`'s list is a second picture: not in this trial.
            if type_ != PaintElementType::default() || buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            // SAFETY: CEF's buffer, 4 bytes a pixel, valid for this call.
            let pixels = unsafe { std::slice::from_raw_parts(buffer, width as usize * height as usize * 4) }.to_vec();
            let mut frame = self.frame.0.borrow_mut();
            frame.pixels = Some((pixels, width as u32, height as u32));
            frame.paints += 1;
        }
    }
}

wrap_display_handler! {
    struct Titles { frame: Shared }

    impl DisplayHandler {
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            self.frame.0.borrow_mut().title = title.map(ToString::to_string).unwrap_or_default();
        }
    }
}

wrap_client! {
    struct Page { render: RenderHandler, display: DisplayHandler }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render.clone())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }
    }
}

pub(crate) fn main() -> i32 {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    // A child process of Chromium's: it runs to its end here.
    let child = execute_process(Some(args.as_main_args()), Some(&mut Host::new()), std::ptr::null_mut());
    if child >= 0 {
        return child;
    }
    let root = std::env::temp_dir().join(format!("ottospace-web-spike-{}", std::process::id()));
    let settings = Settings {
        // Windows' needs CEF's own launcher (`bootstrap.exe`): owed before any page not ours.
        no_sandbox: 1,
        windowless_rendering_enabled: 1,
        external_message_pump: 1,
        root_cache_path: root.to_string_lossy().as_ref().into(),
        ..Default::default()
    };
    if initialize(Some(args.as_main_args()), Some(&settings), Some(&mut Host::new()), std::ptr::null_mut()) != 1 {
        eprintln!("Chromium did not start (exit code {})", get_exit_code());
        return 1;
    }
    let given: Vec<String> = std::env::args().skip(1).collect();
    let code = match given.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--test", png] => match test(png) {
            Ok(said) => {
                println!("{said}");
                0
            }
            Err(why) => {
                eprintln!("failed: {why}");
                1
            }
        },
        [] => window("https://www.rust-lang.org/"),
        [url, ..] => window(url),
    };
    for _ in 0..10 {
        do_message_loop_work();
        std::thread::sleep(Duration::from_millis(20));
    }
    shutdown();
    let _ = std::fs::remove_dir_all(root);
    code
}

fn open(url: &str, frame: &Shared) -> Option<Browser> {
    let info = WindowInfo { windowless_rendering_enabled: 1, ..Default::default() };
    let settings = BrowserSettings { windowless_frame_rate: 60, background_color: 0xFFFF_FFFF, ..Default::default() };
    let mut client = Page::new(Painter::new(frame.clone()), Titles::new(frame.clone()));
    browser_host_create_browser_sync(Some(&info), Some(&mut client), Some(&url.into()), Some(&settings), None, None)
}

fn click(host: &BrowserHost, (x, y): (i32, i32), up: bool, clicks: i32, modifiers: u32) {
    let left = MouseButtonType::from(sys::cef_mouse_button_type_t::MBT_LEFT);
    host.send_mouse_click_event(Some(&MouseEvent { x, y, modifiers }), left, up.into(), clicks);
}

/// `key` (Windows' virtual key) down and up, with `text` what it types.
fn key(host: &BrowserHost, code: i32, text: Option<char>, modifiers: u32) {
    let event = |kind, code, character: u16| KeyEvent {
        size: size_of::<sys::cef_key_event_t>(),
        type_: KeyEventType::from(kind),
        modifiers,
        windows_key_code: code,
        character,
        unmodified_character: character,
        ..Default::default()
    };
    host.send_key_event(Some(&event(sys::cef_key_event_type_t::KEYEVENT_RAWKEYDOWN, code, 0)));
    if let Some(text) = text {
        for unit in text.encode_utf16(&mut [0; 2]) {
            // Windows' CHAR carries what is typed as its key code.
            host.send_key_event(Some(&event(sys::cef_key_event_type_t::KEYEVENT_CHAR, i32::from(*unit), *unit)));
        }
    }
    host.send_key_event(Some(&event(sys::cef_key_event_type_t::KEYEVENT_KEYUP, code, 0)));
}

/// Chromium's work until `done`, ten seconds at most.
fn until(what: &str, mut done: impl FnMut() -> bool) -> Result<(), String> {
    let late = Instant::now() + Duration::from_secs(10);
    while !done() {
        if Instant::now() > late {
            return Err(format!("{what}: not in ten seconds"));
        }
        do_message_loop_work();
        std::thread::sleep(PUMP);
    }
    Ok(())
}

const TEST: &str = "data:text/html,<title>new</title><body style='margin:0;font:20px sans-serif;background:%23eef'>\
    <button style='position:absolute;left:20px;top:20px;width:160px;height:40px' onclick=\"document.title='pressed'\">Press</button>\
    <input style='position:absolute;left:20px;top:80px;width:300px;height:36px;font:20px sans-serif' oninput='document.title=this.value'>\
    <p style='position:absolute;left:20px;top:130px'>Chromium in Taloplex on Windows</p>";

fn test(png: &str) -> Result<String, String> {
    let began = Instant::now();
    let frame = Shared(Rc::default());
    (frame.0.borrow_mut().size, frame.0.borrow_mut().scale) = ((480, 200), 2.);
    let browser = open(TEST, &frame).ok_or("no browser")?;
    let host = browser.host().ok_or("no browser host")?;
    let title = |want: &'static str| {
        let frame = frame.clone();
        move || frame.0.borrow().title == want
    };
    until("its first paint", || frame.0.borrow().paints > 0 && title("new")())?;
    let first = began.elapsed().as_millis();
    host.set_focus(1);
    click(&host, (100, 40), false, 1, 0);
    click(&host, (100, 40), true, 1, 0);
    until("a press", title("pressed"))?;
    click(&host, (100, 98), false, 1, 0);
    click(&host, (100, 98), true, 1, 0);
    for letter in "Hé 7".chars() {
        key(&host, letter.to_ascii_uppercase() as i32, Some(letter), 0);
    }
    until("typing", title("Hé 7"))?;
    key(&host, 0x08, Some('\u{8}'), 0);
    // A title has no space at its end.
    until("backspace", title("Hé"))?;
    let at = frame.0.borrow().paints;
    until("its last paint", || frame.0.borrow().paints > at)?;
    let (mut pixels, wide, high) = frame.0.borrow_mut().pixels.take().ok_or("no picture")?;
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    let picture = image::RgbaImage::from_raw(wide, high, pixels).ok_or("a picture of the wrong size")?;
    picture.save(png).map_err(|e| format!("{png}: {e}"))?;
    host.close_browser(1);
    Ok(format!("first paint {first} ms; pressed, typed and erased; {wide} by {high} pixels at 2x"))
}

struct View {
    browser: Browser,
    frame: Shared,
    image: Option<Arc<RenderImage>>,
    shown: u32,
    focus: FocusHandle,
    origin: Rc<RefCell<Point<Pixels>>>,
    wheel: (f32, f32),
}

impl View {
    fn at(&self, at: Point<Pixels>) -> (i32, i32) {
        let at = at - *self.origin.borrow();
        (f32::from(at.x) as i32, f32::from(at.y) as i32)
    }

    fn typed(&mut self, event: &KeyDownEvent) {
        let (Some(host), stroke) = (self.browser.host(), &event.keystroke) else { return };
        let named = [
            ("enter", 0x0D, Some('\r')),
            ("backspace", 0x08, Some('\u{8}')),
            ("tab", 0x09, Some('\t')),
            ("escape", 0x1B, None),
            ("left", 0x25, None),
            ("up", 0x26, None),
            ("right", 0x27, None),
            ("down", 0x28, None),
            ("home", 0x24, None),
            ("end", 0x23, None),
            ("pageup", 0x21, None),
            ("pagedown", 0x22, None),
            ("delete", 0x2E, None),
            ("space", 0x20, Some(' ')),
        ];
        let flags = flags(&stroke.modifiers);
        if let Some((_, code, text)) = named.iter().find(|(name, ..)| *name == stroke.key) {
            return key(&host, *code, *text, flags);
        }
        let code = stroke.key.chars().next().map_or(0, |c| c.to_ascii_uppercase() as i32);
        let text = stroke.key_char.as_ref().and_then(|text| text.chars().next());
        key(&host, code, text.filter(|_| !stroke.modifiers.control || stroke.modifiers.alt), flags);
    }
}

fn flags(modifiers: &Modifiers) -> u32 {
    let mut flags = 0;
    for (on, flag) in [
        (modifiers.shift, sys::cef_event_flags_t::EVENTFLAG_SHIFT_DOWN),
        (modifiers.control, sys::cef_event_flags_t::EVENTFLAG_CONTROL_DOWN),
        (modifiers.alt, sys::cef_event_flags_t::EVENTFLAG_ALT_DOWN),
    ] {
        flags |= if on { flag.0 as u32 } else { 0 };
    }
    flags
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut frame = self.frame.0.borrow_mut();
        window.set_window_title(&frame.title);
        if frame.paints != self.shown
            && let Some((pixels, wide, high)) = frame.pixels.take()
            && let Some(picture) = image::RgbaImage::from_raw(wide, high, pixels)
        {
            self.shown = frame.paints;
            // BGRA, as GPUI draws an image. The one before is let go of its atlas.
            let new = Arc::new(RenderImage::new(vec![image::Frame::new(picture)]));
            if let Some(old) = self.image.replace(new) {
                let _ = window.drop_image(old);
            }
        }
        drop(frame);
        let (shared, origin, host) = (self.frame.clone(), self.origin.clone(), self.browser.host());
        let image = self.image.clone();
        let page = canvas(
            move |bounds, window, _| {
                *origin.borrow_mut() = bounds.origin;
                let now = (
                    (f32::from(bounds.size.width) as i32, f32::from(bounds.size.height) as i32),
                    window.scale_factor(),
                );
                let changed = {
                    let mut frame = shared.0.borrow_mut();
                    let changed = (frame.size, frame.scale) != now;
                    (frame.size, frame.scale) = now;
                    changed
                };
                // Not while borrowed: Chromium asks its size at once.
                if changed && let Some(host) = &host {
                    host.notify_screen_info_changed();
                    host.was_resized();
                }
            },
            move |bounds, (), window, _| {
                if let Some(image) = image {
                    let picture = image.size(0).map(|side| px(i32::from(side) as f32 / window.scale_factor()));
                    let _ =
                        window.paint_image(Bounds::new(bounds.origin, picture), Default::default(), image, 0, false);
                }
            },
        );
        div()
            .size_full()
            .bg(rgb(0xff_ff_ff))
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _, _| this.typed(event)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, _| {
                    window.focus(&this.focus);
                    if let Some(host) = this.browser.host() {
                        host.set_focus(1);
                        click(&host, this.at(event.position), false, event.click_count as i32, flags(&event.modifiers));
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, _| {
                    if let Some(host) = this.browser.host() {
                        click(&host, this.at(event.position), true, event.click_count as i32, flags(&event.modifiers));
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
                let ((x, y), Some(host)) = (this.at(event.position), this.browser.host()) else { return };
                let held = event.pressed_button == Some(MouseButton::Left);
                let held = if held { sys::cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0 as u32 } else { 0 };
                host.send_mouse_move_event(Some(&MouseEvent { x, y, modifiers: flags(&event.modifiers) | held }), 0);
            }))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, _| {
                let ((x, y), Some(host)) = (this.at(event.position), this.browser.host()) else { return };
                let delta = event.delta.pixel_delta(px(40.));
                let (dx, dy) = (this.wheel.0 + f32::from(delta.x), this.wheel.1 + f32::from(delta.y));
                this.wheel = (dx.fract(), dy.fract());
                let event = MouseEvent { x, y, modifiers: flags(&event.modifiers) };
                host.send_mouse_wheel_event(Some(&event), dx.trunc() as i32, dy.trunc() as i32);
            }))
            .child(page.size_full())
    }
}

fn window(url: &str) -> i32 {
    let url = url.to_string();
    Application::new().run(move |cx: &mut Gpui| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1100.), px(760.)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("Taloplex web on Windows".into()), ..Default::default() }),
            focus: std::env::var_os("OTTOSPACE_WEB_SPIKE_UNFOCUSED").is_none(),
            ..Default::default()
        };
        let frame = Shared(Rc::default());
        (frame.0.borrow_mut().size, frame.0.borrow_mut().scale) = ((1100, 760), 1.);
        let Some(browser) = open(&url, &frame) else {
            eprintln!("no browser");
            return cx.quit();
        };
        let closing = browser.clone();
        cx.on_app_quit(move |_| {
            if let Some(host) = closing.host() {
                host.close_browser(1);
            }
            async {}
        })
        .detach();
        let shared = frame.clone();
        let opened = cx.open_window(options, |_, cx| {
            cx.new(|cx| View {
                browser,
                frame,
                image: None,
                shown: 0,
                focus: cx.focus_handle(),
                origin: Rc::default(),
                wheel: (0., 0.),
            })
        });
        let Ok(opened) = opened else { return cx.quit() };
        // Chromium's work between GPUI's own, never inside an update: it runs the window's messages.
        cx.spawn(async move |cx| {
            let mut seen = 0;
            loop {
                cx.background_executor().timer(PUMP).await;
                do_message_loop_work();
                let paints = shared.0.borrow().paints;
                if paints != seen {
                    seen = paints;
                    if opened.update(cx, |_, _, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            }
        })
        .detach();
    });
    0
}
