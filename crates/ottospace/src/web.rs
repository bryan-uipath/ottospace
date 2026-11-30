//! Web panes (`web_panes`): Chromium (CEF) renders each page offscreen and the pane draws its
//! frames, GPU surfaces as they come. Read-only for now: no input reaches the page.
//! Only a build with `--features web`, run from the bundle `scripts/web-bundle` lays out.

use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, rgb};
#[cfg(not(feature = "web"))]
use ottospace_core::model::PaneId;

use crate::theme;

/// Why a web pane shows no page.
fn unavailable(why: &str, url: &str) -> AnyElement {
    div()
        .p_3()
        .flex()
        .flex_col()
        .gap_1()
        .text_sm()
        .text_color(rgb(theme::MUTED))
        .child(why.to_string())
        .child(url.to_string())
        .into_any_element()
}

#[cfg(not(feature = "web"))]
#[derive(Default)]
pub(crate) struct Pages;

#[cfg(not(feature = "web"))]
impl Pages {
    pub(crate) fn running(&self) -> bool {
        false
    }

    pub(crate) fn painted(&mut self) -> bool {
        false
    }

    pub(crate) fn start(&mut self) {}

    pub(crate) fn sync(&mut self, _panes: Vec<(PaneId, &str, bool)>) {}

    pub(crate) fn body(&self, _pane: PaneId, url: &str) -> AnyElement {
        unavailable("This build has no browser: scripts/web-bundle builds one", url)
    }
}

#[cfg(feature = "web")]
pub(crate) use cef_pages::Pages;

#[cfg(feature = "web")]
mod cef_pages {
    use std::{cell::RefCell, collections::HashMap, rc::Rc};

    use cef::{args::Args, *};
    use core_foundation::base::TCFType;
    use core_video::pixel_buffer::{CVPixelBuffer, CVPixelBufferRef};
    use gpui::{AnyElement, IntoElement, ObjectFit, ParentElement, Styled, canvas, div, prelude::*, surface};
    use ottospace_core::model::PaneId;

    use super::unavailable;

    /// What a page's render handler writes and its pane reads; both on the main thread.
    struct Frame {
        /// The pane's size in points, as `view_rect` tells Chromium.
        size: (i32, i32),
        scale: f32,
        /// Chromium's newest IOSurface, wrapped, not copied.
        surface: Option<CVPixelBuffer>,
        fresh: bool,
    }

    pub(crate) struct Page {
        browser: Browser,
        frame: Rc<RefCell<Frame>>,
        /// Told Chromium it is not on show: it paints nothing meanwhile.
        hidden: bool,
    }

    #[derive(Default)]
    pub(crate) enum Pages {
        /// Not started: `web_panes` was off as the app started.
        #[default]
        Idle,
        /// Why no page is drawn: a test run, or no framework beside the app.
        Off(&'static str),
        Running(HashMap<PaneId, Page>),
    }

    #[derive(Clone)]
    struct Host;

    wrap_app! {
        struct HostApp { app: Host }

        impl App {
            fn on_before_command_line_processing(
                &self,
                _process_type: Option<&CefStringUtf16>,
                command_line: Option<&mut CommandLine>,
            ) {
                // No keychain prompt for Chromium's own storage.
                if let Some(line) = command_line {
                    line.append_switch(Some(&"use-mock-keychain".into()));
                }
            }
        }
    }

    #[derive(Clone)]
    struct Painter {
        frame: Rc<RefCell<Frame>>,
    }

    wrap_render_handler! {
        struct PainterHandler { painter: Painter }

        impl RenderHandler {
            fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
                let Some(rect) = rect else { return };
                let (width, height) = self.painter.frame.borrow().size;
                (rect.width, rect.height) = (width.max(1), height.max(1));
            }

            fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> ::std::os::raw::c_int {
                let Some(info) = info else { return 0 };
                info.device_scale_factor = self.painter.frame.borrow().scale;
                1
            }

            // A GPU frame: Chromium's IOSurface (BGRA), drawn by GPUI's surface as is.
            fn on_accelerated_paint(
                &self,
                _browser: Option<&mut Browser>,
                type_: PaintElementType,
                _dirty_rects: Option<&[Rect]>,
                info: Option<&AcceleratedPaintInfo>,
            ) {
                // A popup (a <select>'s list) is a second frame: not drawn yet.
                let Some(info) = info.filter(|info| !info.shared_texture_io_surface.is_null()) else { return };
                if type_ != PaintElementType::default() {
                    return;
                }
                let mut buffer: CVPixelBufferRef = std::ptr::null_mut();
                // SAFETY: CEF's IOSurface, valid for this call; the pixel buffer retains it.
                let status = unsafe {
                    core_video::pixel_buffer_io_surface::CVPixelBufferCreateWithIOSurface(
                        std::ptr::null(),
                        info.shared_texture_io_surface as _,
                        std::ptr::null(),
                        &mut buffer,
                    )
                };
                if status != 0 || buffer.is_null() {
                    return;
                }
                let mut frame = self.painter.frame.borrow_mut();
                // SAFETY: made above, owned here.
                frame.surface = Some(unsafe { CVPixelBuffer::wrap_under_create_rule(buffer) });
                frame.fresh = true;
            }
        }
    }

    wrap_client! {
        struct PageClient { render_handler: RenderHandler }

        impl Client {
            fn render_handler(&self) -> Option<RenderHandler> {
                Some(self.render_handler.clone())
            }
        }
    }

    impl Pages {
        /// Starts Chromium, once, on the main thread after GPUI made `NSApp` (its class speaks
        /// Chromium's `CrAppProtocol`), as the app starts: started later (in a draw), Chromium's
        /// run-loop observer trips a check and the app crashes. A test run starts none, unless it asks (`OTTOSPACE_E2E_WEB`),
        /// its profile then in the folder it names (`OTTOSPACE_HOME`).
        pub(crate) fn start(&mut self) {
            if let Pages::Idle = self {
                *self = Pages::started();
            }
        }

        fn started() -> Self {
            if std::env::var_os("OTTOSPACE_E2E").is_some() && std::env::var_os("OTTOSPACE_E2E_WEB").is_none() {
                return Pages::Off("A test run starts no browser");
            }
            let Ok(exe) = std::env::current_exe() else { return Pages::Off("No path to this app") };
            // `LibraryLoader::new` panics on a framework that is not there: looked for first.
            let framework = "../Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework";
            if exe.parent().is_none_or(|dir| dir.join(framework).canonicalize().is_err()) {
                return Pages::Off("Chromium is not beside this app: run the bundle scripts/web-bundle makes");
            }
            // Kept loaded for the app's life.
            let loader = Box::leak(Box::new(library_loader::LibraryLoader::new(&exe, false)));
            if !loader.load() {
                return Pages::Off("Chromium is not beside this app: run the bundle scripts/web-bundle makes");
            }
            let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
            // Chromium's profile in ottospace's folder: by default CEF writes ~/Library/Application Support/CEF.
            let Some(home) = crate::config::loaded().and_then(|config| config.home.clone()) else {
                return Pages::Off("No ottospace folder to keep the browser's profile in");
            };
            let settings = Settings {
                root_cache_path: home.join("web").to_string_lossy().as_ref().into(),
                // An event-driven pump comes next.
                windowless_rendering_enabled: 1,
                external_message_pump: 1,
                ..Default::default()
            };
            let args = Args::new();
            let started = initialize(
                Some(args.as_main_args()),
                Some(&settings),
                Some(&mut HostApp::new(Host)),
                std::ptr::null_mut(),
            );
            if started != 1 {
                return Pages::Off("Chromium did not start");
            }
            pump();
            Pages::Running(HashMap::new())
        }

        pub(crate) fn running(&self) -> bool {
            matches!(self, Pages::Running(_))
        }

        /// True if a page painted since the last call.
        pub(crate) fn painted(&mut self) -> bool {
            let Pages::Running(pages) = self else { return false };
            // Taken here, not by the draw: a page not on show must not ask for frames forever.
            pages.values().filter(|page| std::mem::take(&mut page.frame.borrow_mut().fresh)).count() > 0
        }

        /// A page for each web pane in `panes` (pane, url, on show); the page of a pane gone is
        /// closed, and one not on show is hidden: Chromium paints nothing for it meanwhile.
        pub(crate) fn sync(&mut self, panes: Vec<(PaneId, &str, bool)>) {
            let Pages::Running(pages) = self else { return };
            pages.retain(|pane, page| {
                let kept = panes.iter().any(|(id, ..)| id == pane);
                if !kept && let Some(host) = page.browser.host() {
                    host.close_browser(1);
                }
                kept
            });
            for (pane, url, shown) in panes {
                if !pages.contains_key(&pane)
                    && let Some(page) = open(url)
                {
                    pages.insert(pane, page);
                }
                if let Some(page) = pages.get_mut(&pane)
                    && page.hidden == shown
                    && let Some(host) = page.browser.host()
                {
                    page.hidden = !shown;
                    host.was_hidden(page.hidden.into());
                }
            }
        }

        /// Pane `pane`'s page of `url`; it follows the pane's size.
        pub(crate) fn body(&self, pane: PaneId, url: &str) -> AnyElement {
            let pages = match self {
                Pages::Idle => return unavailable("Chromium starts with the app: restart ottospace", url),
                Pages::Off(why) => return unavailable(why, url),
                Pages::Running(pages) => pages,
            };
            let Some(page) = pages.get(&pane) else { return unavailable("Chromium did not open the page", url) };
            let (frame, host) = (page.frame.clone(), page.browser.host());
            let surface_now = page.frame.borrow().surface.clone();
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                // Tracks the pane's size and scale: a change and Chromium asks `view_rect` again.
                .child(
                    canvas(
                        move |bounds, window, _| {
                            let size = (f32::from(bounds.size.width) as i32, f32::from(bounds.size.height) as i32);
                            let scale = window.scale_factor();
                            let changed = {
                                let mut frame = frame.borrow_mut();
                                let changed = (frame.size, frame.scale) != (size, scale);
                                (frame.size, frame.scale) = (size, scale);
                                changed
                            };
                            // Not while borrowed: Chromium asks `view_rect` and `screen_info` at once.
                            if changed && let Some(host) = &host {
                                host.notify_screen_info_changed();
                                host.was_resized();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .size_full(),
                )
                .when_some(surface_now, |d, buffer| {
                    d.child(div().absolute().inset_0().child(surface(buffer).size_full().object_fit(ObjectFit::Fill)))
                })
                .into_any_element()
        }
    }

    /// Chromium's work, ~120 times a second, from a main run loop timer: outside GPUI's updates.
    /// The work runs AppKit's events; inside an update GPUI could not take them and dropped them
    /// (every key). Default mode: not inside a menu's or a modal's loop.
    fn pump() {
        use core_foundation::{date::CFDate, runloop::*};
        extern "C" fn work(_: CFRunLoopTimerRef, _: *mut std::ffi::c_void) {
            thread_local!(static BUSY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
            // Not again inside itself: a nested loop of Chromium's can run this timer.
            if !BUSY.replace(true) {
                do_message_loop_work();
                BUSY.set(false);
            }
        }
        let timer = CFRunLoopTimer::new(CFDate::now().abs_time(), 0.008, 0, 0, work, std::ptr::null_mut());
        // SAFETY: a constant of CoreFoundation's. The run loop retains the timer, for the app's life.
        CFRunLoop::get_main().add_timer(&timer, unsafe { kCFRunLoopDefaultMode });
    }

    /// A browser for `url`, offscreen, its frames as GPU surfaces.
    fn open(url: &str) -> Option<Page> {
        let frame = Rc::new(RefCell::new(Frame { size: (800, 600), scale: 2., surface: None, fresh: false }));
        let window_info =
            WindowInfo { windowless_rendering_enabled: 1, shared_texture_enabled: 1, ..Default::default() };
        let settings = BrowserSettings { windowless_frame_rate: 60, ..Default::default() };
        let mut client = PageClient::new(PainterHandler::new(Painter { frame: frame.clone() }));
        let browser = browser_host_create_browser_sync(
            Some(&window_info),
            Some(&mut client),
            Some(&url.into()),
            Some(&settings),
            None,
            None,
        )?;
        Some(Page { browser, frame, hidden: false })
    }
}
